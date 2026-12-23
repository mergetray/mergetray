//! Tauri's signed updater behind the core's transport-independent adapter.
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use mergetray_core::error::CoreError;
use mergetray_core::settings::UpdateChannel;
use mergetray_core::updates::{AppUpdater, UpdateInfo};
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Where `preview-macos.yml` publishes builds of main. Signed with the same key
/// as releases. The stable feed is in `tauri.updater.conf.json`.
const PREVIEW_FEED: &str =
    "https://github.com/mergetray/mergetray/releases/download/preview/latest.json";

const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

struct DesktopUpdater {
    app: tauri::AppHandle,
    stable: ChannelFeed,
    preview: ChannelFeed,
    pending: Mutex<Option<Update>>,
    /// The channel `pending` came from.
    checked: Mutex<Option<UpdateChannel>>,
    cancellation: UpdateCancellation,
}

struct ChannelFeed {
    endpoints: Vec<reqwest::Url>,
    conditional: Option<Arc<ConditionalFeed>>,
}

impl ChannelFeed {
    fn new(endpoints: Vec<reqwest::Url>) -> Result<Self, CoreError> {
        let conditional = conditional_feed_url(&endpoints)
            .map(|url| ConditionalFeed::new(url, !cfg!(feature = "local-updater-test")))
            .transpose()?
            .map(Arc::new);
        Ok(Self {
            endpoints,
            conditional,
        })
    }
}

fn update_error(error: impl std::fmt::Display) -> CoreError {
    CoreError::Invalid(format!("App update failed: {error}"))
}

/// A build without an embedded feed/key has no updater. HTTP is permitted
/// only for the separately compiled, isolated local experiment.
pub(crate) fn configure(
    app: &tauri::App,
) -> Result<Option<Arc<dyn AppUpdater>>, Box<dyn std::error::Error>> {
    let Some(value) = app.config().plugins.0.get("updater") else {
        return Ok(None);
    };
    let config: tauri_plugin_updater::Config = serde_json::from_value(value.clone())?;
    if config.dangerous_accept_invalid_certs || config.dangerous_accept_invalid_hostnames {
        return Err("Updater TLS verification must remain enabled.".into());
    }
    if cfg!(feature = "local-updater-test") {
        if app.config().identifier != "com.mergetray.app.updater-test"
            || local_data_dir().is_err()
            || config
                .endpoints
                .iter()
                .any(|url| url.scheme() != "http" || url.host_str() != Some("127.0.0.1"))
        {
            return Err("Local updater tests require the test app identity, an explicit test data directory and a loopback feed.".into());
        }
    } else if config.dangerous_insecure_transport_protocol
        || config.endpoints.iter().any(|url| url.scheme() != "https")
    {
        return Err("Normal builds require HTTPS update transport.".into());
    }
    // Local tests never leave the loopback feed, whichever channel is chosen.
    let preview = if cfg!(feature = "local-updater-test") {
        config.endpoints.clone()
    } else {
        vec![PREVIEW_FEED.parse()?]
    };
    app.handle()
        .plugin(tauri_plugin_updater::Builder::new().build())?;
    Ok(Some(Arc::new(DesktopUpdater {
        app: app.handle().clone(),
        stable: ChannelFeed::new(config.endpoints)?,
        preview: ChannelFeed::new(preview)?,
        pending: Mutex::new(None),
        checked: Mutex::new(None),
        cancellation: UpdateCancellation::default(),
    })))
}

impl DesktopUpdater {
    const fn feed(&self, channel: UpdateChannel) -> &ChannelFeed {
        match channel {
            UpdateChannel::Stable => &self.stable,
            UpdateChannel::Preview => &self.preview,
        }
    }

    /// Forgets the last check when the channel changes: a feed's cached answer
    /// is only good while `pending` still holds the update it describes.
    fn switch_to(&self, channel: UpdateChannel) -> Result<(), CoreError> {
        let mut checked = self
            .checked
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        if *checked != Some(channel) {
            *self
                .pending
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)? = None;
            if let Some(feed) = &self.feed(channel).conditional {
                feed.clear();
            }
            *checked = Some(channel);
        }
        Ok(())
    }

    fn fetch_full_update(&self, channel: UpdateChannel) -> Result<Option<UpdateInfo>, CoreError> {
        let updater = self
            .app
            .updater_builder()
            .endpoints(self.feed(channel).endpoints.clone())
            .map_err(update_error)?
            .timeout(CHECK_TIMEOUT)
            .configure_client(|client| {
                client
                    .https_only(!cfg!(feature = "local-updater-test"))
                    .gzip(true)
            })
            .build()
            .map_err(update_error)?;
        let update = run_cancellable(&self.cancellation, async move { updater.check().await })?;
        if cfg!(feature = "local-updater-test")
            && update.as_ref().is_some_and(|update| {
                update.download_url.scheme() != "http"
                    || update.download_url.host_str() != Some("127.0.0.1")
            })
        {
            return Err(update_error("Local test artifacts must use loopback HTTP."));
        }
        let info = update.as_ref().map(|update| UpdateInfo {
            version: update.version.clone(),
            notes: update.body.clone(),
        });
        *self
            .pending
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)? = update;
        Ok(info)
    }
}

impl AppUpdater for DesktopUpdater {
    fn cancel_pending(&self) {
        self.cancellation.cancel();
    }

    fn current_version(&self) -> String {
        self.app.package_info().version.to_string()
    }

    fn check(&self, channel: UpdateChannel) -> Result<Option<UpdateInfo>, CoreError> {
        if self.cancellation.is_cancelled() {
            return Err(update_error("The engine is stopping."));
        }
        self.switch_to(channel)?;
        if let Some(feed) = &self.feed(channel).conditional {
            feed.check_with(&self.cancellation, || self.fetch_full_update(channel))
        } else {
            self.fetch_full_update(channel)
        }
    }

    fn download(&self, progress: &dyn Fn(usize, Option<u64>)) -> Result<Vec<u8>, CoreError> {
        let update = self
            .pending
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .clone()
            .ok_or_else(|| update_error("Check for updates first."))?;
        let mut downloaded = 0;
        tauri::async_runtime::block_on(update.download(
            |chunk, total| {
                downloaded += chunk;
                progress(downloaded, total);
            },
            || {},
        ))
        .map_err(|error| {
            // The updater exposes HTTP download failures as Network strings.
            if matches!(&error, tauri_plugin_updater::Error::Network(message)
                if message == "Download request failed with status: 404 Not Found")
            {
                for feed in [&self.stable, &self.preview] {
                    if let Some(feed) = &feed.conditional {
                        feed.clear();
                    }
                }
                CoreError::UpdateDownloadNotFound
            } else {
                update_error(error)
            }
        })
    }

    fn install(&self, bytes: &[u8]) -> Result<(), CoreError> {
        self.pending
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .as_ref()
            .ok_or_else(|| update_error("Check for updates first."))?
            .install(bytes)
            .map_err(update_error)
    }

    fn restart(&self) {
        self.app.restart();
    }
}

impl std::fmt::Debug for DesktopUpdater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopUpdater").finish_non_exhaustive()
    }
}

// Arguments survive Tauri's macOS LaunchServices restart; shell environment
// overrides do not. This path is used only by the isolated test feature.
pub(crate) fn local_data_dir() -> Result<std::path::PathBuf, CoreError> {
    std::env::args()
        .find_map(|arg| {
            arg.strip_prefix("--local-update-data-dir=")
                .map(std::path::PathBuf::from)
        })
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            update_error("Provide --local-update-data-dir with an absolute throwaway path.")
        })
}

#[derive(Clone, Default)]
struct UpdateCancellation {
    state: Arc<Mutex<CancelState>>,
}

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    next_waiter: u64,
    waiters: Vec<(u64, Waker)>,
}

impl UpdateCancellation {
    fn cancel(&self) {
        let wakers: Vec<Waker> = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.cancelled {
                return;
            }
            state.cancelled = true;
            std::mem::take(&mut state.waiters)
                .into_iter()
                .map(|(_, waker)| waker)
                .collect()
        };
        for waker in wakers {
            waker.wake();
        }
    }

    fn is_cancelled(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancelled
    }

    fn waiter(&self) -> CancelWaiter {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = state.next_waiter;
        state.next_waiter = state.next_waiter.wrapping_add(1);
        CancelWaiter {
            cancellation: self.clone(),
            id,
        }
    }

    #[cfg(test)]
    fn waiter_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .waiters
            .len()
    }
}

struct CancelWaiter {
    cancellation: UpdateCancellation,
    id: u64,
}

impl CancelWaiter {
    fn poll_cancelled(&self, cx: &Context<'_>) -> bool {
        let mut state = self
            .cancellation
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.cancelled {
            return true;
        }
        if let Some((_, existing)) = state.waiters.iter_mut().find(|(id, _)| *id == self.id) {
            existing.clone_from(cx.waker());
        } else {
            state.waiters.push((self.id, cx.waker().clone()));
        }
        false
    }
}

impl Drop for CancelWaiter {
    fn drop(&mut self) {
        let mut state = self
            .cancellation
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.waiters.retain(|(id, _)| *id != self.id);
    }
}

fn run_cancellable<T, E, F>(cancellation: &UpdateCancellation, future: F) -> Result<T, CoreError>
where
    T: Send + 'static,
    E: std::fmt::Display + Send + 'static,
    F: Future<Output = Result<T, E>> + Send + 'static,
{
    if cancellation.is_cancelled() {
        return Err(update_error("The engine is stopping."));
    }
    let waiter = cancellation.waiter();
    tauri::async_runtime::block_on(async move {
        let mut future = std::pin::pin!(future);
        std::future::poll_fn(|cx| {
            if waiter.poll_cancelled(cx) {
                return Poll::Ready(Err(update_error("The engine is stopping.")));
            }
            match future.as_mut().poll(cx) {
                Poll::Ready(result) => Poll::Ready(result.map_err(update_error)),
                Poll::Pending => {
                    if waiter.cancellation.is_cancelled() {
                        Poll::Ready(Err(update_error("The engine is stopping.")))
                    } else {
                        Poll::Pending
                    }
                }
            }
        })
        .await
    })
}

/// Conditional `ETag` probing only applies to a single static feed endpoint
/// without Tauri template placeholders (`{{target}}`, `{{arch}}`, etc.).
fn conditional_feed_url(endpoints: &[reqwest::Url]) -> Option<reqwest::Url> {
    let [url] = endpoints else {
        return None;
    };
    let text = url.as_str();
    if text.contains("{{") || text.to_ascii_lowercase().contains("%7b%7b") {
        return None;
    }
    Some(url.clone())
}

#[derive(Debug, Clone)]
struct CachedFeedCheck {
    etag: String,
    last_result: Option<UpdateInfo>,
}

enum ProbeOutcome {
    NotModified(Option<UpdateInfo>),
    FetchNeeded { etag: Option<String> },
}

/// Reusable HTTP client that validates a static update feed with `HEAD` +
/// `If-None-Match` so unchanged 30-minute polls transfer 0 body bytes and skip
/// `tauri-plugin-updater`'s full manifest download.
struct ConditionalFeed {
    url: reqwest::Url,
    client: reqwest::Client,
    cached: Mutex<Option<CachedFeedCheck>>,
}

impl ConditionalFeed {
    fn new(url: reqwest::Url, https_only: bool) -> Result<Self, CoreError> {
        // Use the same TLS provider as tauri-plugin-updater, regardless of which runs first.
        #[expect(
            deprecated,
            reason = "matches tauri-plugin-updater's ring TLS provider until it migrates off ring"
        )]
        let _provider = rustls::crypto::ring::default_provider().install_default();
        let mut builder = reqwest::Client::builder()
            .https_only(https_only)
            .gzip(true)
            .timeout(PROBE_TIMEOUT)
            .user_agent(concat!("MergeTray/", env!("CARGO_PKG_VERSION")));
        if !https_only {
            builder = builder.redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    attempt.error("too many redirects")
                } else if attempt.url().scheme() == "http"
                    && attempt.url().host_str() == Some("127.0.0.1")
                {
                    attempt.follow()
                } else {
                    attempt.error("Local updater tests require a loopback feed.")
                }
            }));
        }
        let client = builder.build().map_err(update_error)?;
        Ok(Self {
            url,
            client,
            cached: Mutex::new(None),
        })
    }

    async fn probe(&self) -> Result<ProbeOutcome, CoreError> {
        let cached = self
            .cached
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .clone();
        let mut request = self
            .client
            .head(self.url.clone())
            .header(ACCEPT, "application/json");
        if let Some(cached) = &cached {
            request = request.header(IF_NONE_MATCH, &cached.etag);
        }
        match request.send().await {
            Ok(response) if response.status() == StatusCode::NOT_MODIFIED => Ok(cached
                .map_or(ProbeOutcome::FetchNeeded { etag: None }, |entry| {
                    ProbeOutcome::NotModified(entry.last_result)
                })),
            Ok(response) if response.status() == StatusCode::OK => {
                let etag = response
                    .headers()
                    .get(ETAG)
                    .and_then(|value| value.to_str().ok())
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
                if let (Some(entry), Some(response_etag)) = (&cached, &etag)
                    && entry.etag == *response_etag
                {
                    return Ok(ProbeOutcome::NotModified(entry.last_result.clone()));
                }
                Ok(ProbeOutcome::FetchNeeded { etag })
            }
            Ok(_other_status) => Ok(ProbeOutcome::FetchNeeded { etag: None }),
            Err(error) if error.is_timeout() => Err(update_error(error)),
            Err(error) => {
                tracing::debug!(%error, "updater HEAD probe failed; falling back to full check");
                Ok(ProbeOutcome::FetchNeeded { etag: None })
            }
        }
    }

    fn record(&self, etag: Option<String>, result: Option<UpdateInfo>) -> Result<(), CoreError> {
        let mut guard = self
            .cached
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        *guard = etag.map(|etag| CachedFeedCheck {
            etag,
            last_result: result,
        });
        Ok(())
    }

    fn check_with<F>(
        self: &Arc<Self>,
        cancellation: &UpdateCancellation,
        fetch_full: F,
    ) -> Result<Option<UpdateInfo>, CoreError>
    where
        F: FnOnce() -> Result<Option<UpdateInfo>, CoreError>,
    {
        let feed = Arc::clone(self);
        let observed_etag = match run_cancellable(cancellation, async move { feed.probe().await })?
        {
            ProbeOutcome::NotModified(cached) => return Ok(cached),
            ProbeOutcome::FetchNeeded { etag } => etag,
        };
        let info = fetch_full()?;
        self.record(observed_etag, info.clone())?;
        Ok(info)
    }

    fn clear(&self) {
        if let Ok(mut guard) = self.cached.lock() {
            *guard = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mergetray_core::error::CoreError;
    use mergetray_core::updates::UpdateInfo;

    use super::{ConditionalFeed, UpdateCancellation};

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        if_none_match: Option<String>,
    }

    #[derive(Clone)]
    struct MockResponse {
        status: &'static str,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
        delay: Duration,
    }

    struct TestServer {
        addr: SocketAddr,
        url: reqwest::Url,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
        stopped: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl TestServer {
        fn start(responses: Vec<MockResponse>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let recorded = Arc::clone(&requests);
            let stopped = Arc::new(AtomicBool::new(false));
            let stop_flag = Arc::clone(&stopped);
            let handle = std::thread::spawn(move || {
                for response in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut raw = Vec::new();
                    let mut buf = [0_u8; 4096];
                    loop {
                        let read = stream.read(&mut buf).unwrap();
                        if read == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buf[..read]);
                        if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&raw);
                    let mut lines = text.lines();
                    let method = lines
                        .next()
                        .and_then(|line| line.split_whitespace().next())
                        .unwrap_or("")
                        .to_owned();
                    let mut if_none_match = None;
                    for line in lines {
                        if let Some((name, value)) = line.split_once(':')
                            && name.eq_ignore_ascii_case("if-none-match")
                        {
                            if_none_match = Some(value.trim().to_owned());
                        }
                    }
                    recorded.lock().unwrap().push(RecordedRequest {
                        method: method.clone(),
                        if_none_match,
                    });
                    if !response.delay.is_zero() {
                        std::thread::sleep(response.delay);
                    }
                    let mut wire = format!(
                        "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        response.status,
                        response.body.len()
                    );
                    for (name, value) in &response.headers {
                        let _written = write!(wire, "{name}: {value}\r\n");
                    }
                    wire.push_str("\r\n");
                    let _write_head = stream.write_all(wire.as_bytes());
                    if method != "HEAD" && !response.body.is_empty() {
                        let _write_body = stream.write_all(&response.body);
                    }
                    let _flush = stream.flush();
                }
            });
            Self {
                addr,
                url: reqwest::Url::parse(&format!("http://{addr}/latest.json")).unwrap(),
                requests,
                stopped,
                handle: Some(handle),
            }
        }

        fn recorded(&self) -> Vec<RecordedRequest> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stopped.store(true, Ordering::SeqCst);
            let _wake = TcpStream::connect(self.addr);
            if let Some(handle) = self.handle.take() {
                let _joined = handle.join();
            }
        }
    }

    #[test]
    fn caches_etag_skips_full_check_on_304_and_refetches_when_etag_changes() {
        let server = TestServer::start(vec![
            MockResponse {
                status: "200 OK",
                headers: vec![("ETag", "\"v42\"".to_owned())],
                body: Vec::new(),
                delay: Duration::ZERO,
            },
            MockResponse {
                status: "304 Not Modified",
                headers: vec![("ETag", "\"v42\"".to_owned())],
                body: Vec::new(),
                delay: Duration::ZERO,
            },
            MockResponse {
                status: "200 OK",
                headers: vec![("ETag", "\"v42\"".to_owned())],
                body: Vec::new(),
                delay: Duration::ZERO,
            },
            MockResponse {
                status: "200 OK",
                headers: vec![("ETag", "\"v43\"".to_owned())],
                body: Vec::new(),
                delay: Duration::ZERO,
            },
        ]);
        let feed = Arc::new(ConditionalFeed::new(server.url.clone(), false).unwrap());
        let cancellation = UpdateCancellation::default();
        let full_checks = AtomicUsize::new(0);

        let v42 = UpdateInfo {
            version: "0.2.42".to_owned(),
            notes: Some("Notes 42".to_owned()),
        };
        let v43 = UpdateInfo {
            version: "0.2.43".to_owned(),
            notes: Some("Notes 43".to_owned()),
        };

        // 1. Initial check: HEAD captures ETag, runs full check once.
        let first = feed
            .check_with(&cancellation, || {
                let _prev = full_checks.fetch_add(1, Ordering::SeqCst);
                Ok(Some(v42.clone()))
            })
            .unwrap();
        assert_eq!(first, Some(v42.clone()));
        assert_eq!(full_checks.load(Ordering::SeqCst), 1);

        // 2. Unchanged feed (304 Not Modified): skips full check, returns cached UpdateInfo.
        let second = feed
            .check_with(&cancellation, || {
                let _prev = full_checks.fetch_add(1, Ordering::SeqCst);
                Err(CoreError::Invalid("should not fetch on 304".to_owned()))
            })
            .unwrap();
        assert_eq!(second, Some(v42.clone()));
        assert_eq!(full_checks.load(Ordering::SeqCst), 1);

        // 3. Server ignores If-None-Match on HEAD and returns 200 with identical ETag: still skips.
        let third = feed
            .check_with(&cancellation, || {
                let _prev = full_checks.fetch_add(1, Ordering::SeqCst);
                Err(CoreError::Invalid(
                    "should not fetch when ETag matches".to_owned(),
                ))
            })
            .unwrap();
        assert_eq!(third, Some(v42));
        assert_eq!(full_checks.load(Ordering::SeqCst), 1);

        // 4. New release (ETag changed): runs full check and caches new result.
        let fourth = feed
            .check_with(&cancellation, || {
                let _prev = full_checks.fetch_add(1, Ordering::SeqCst);
                Ok(Some(v43.clone()))
            })
            .unwrap();
        assert_eq!(fourth, Some(v43));
        assert_eq!(full_checks.load(Ordering::SeqCst), 2);

        let recorded = server.recorded();
        assert_eq!(recorded.len(), 4);
        assert_eq!(recorded[0].method, "HEAD");
        assert_eq!(recorded[0].if_none_match, None);
        assert_eq!(recorded[1].if_none_match.as_deref(), Some("\"v42\""));
        assert_eq!(recorded[2].if_none_match.as_deref(), Some("\"v42\""));
        assert_eq!(recorded[3].if_none_match.as_deref(), Some("\"v42\""));
    }

    #[test]
    fn enforces_https_only_when_enabled() {
        let http_url = reqwest::Url::parse("http://127.0.0.1:9/latest.json").unwrap();
        let feed = Arc::new(ConditionalFeed::new(http_url, true).unwrap());
        let cancellation = UpdateCancellation::default();
        // With https_only(true), a plain HTTP request must be rejected rather than sent.
        let outcome = tauri::async_runtime::block_on(async {
            feed.client
                .head("http://127.0.0.1:9/latest.json")
                .send()
                .await
        });
        assert!(outcome.is_err());
        // Cancelled check fails immediately without hitting the network.
        cancellation.cancel();
        let cancelled = feed.check_with(&cancellation, || Ok(None));
        assert!(cancelled.is_err());
    }

    #[test]
    fn cancels_in_flight_future_immediately_and_cleans_up_waiter() {
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let cancellation = UpdateCancellation::default();
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = DropFlag(Arc::clone(&dropped));
        let trigger = cancellation.clone();
        let started = std::time::Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            trigger.cancel();
        });

        let result = super::run_cancellable(&cancellation, async move {
            let _guard = flag;
            std::future::pending::<Result<(), &str>>().await
        });
        handle.join().unwrap();

        let error = result.unwrap_err().to_string();
        assert!(error.contains("The engine is stopping."), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "cancellation took too long: {:?}",
            started.elapsed()
        );
        assert!(
            dropped.load(Ordering::SeqCst),
            "cancelled future should be dropped immediately"
        );
        assert_eq!(cancellation.waiter_count(), 0);
    }

    #[test]
    fn completed_run_cancellable_removes_waiter_registration() {
        let cancellation = UpdateCancellation::default();
        let value = super::run_cancellable(&cancellation, async { Ok::<_, &str>(42) }).unwrap();
        assert_eq!(value, 42);
        assert_eq!(cancellation.waiter_count(), 0);
    }
}
