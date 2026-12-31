//! System notifications: a chime and a banner when a stream starts to need
//! you. Clicking one brings the window forward and opens that stream.
//!
//! The core decides which streams newly need you ([`NeedsYouWatch`]); this
//! module only looks after every state change and talks to macOS through
//! `UNUserNotificationCenter`. Its delegate shows banners and plays sounds
//! even while MergeTray is frontmost. Every failure is logged (see
//! [`crate::logging`]) and kept for Settings to show.

use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mac_usernotifications::{
    AuthorizationStatus, Notification, NotificationSettingStatus, NotificationSettings,
};
use mergetray_core::Core;
use mergetray_core::ids::StreamId;
use mergetray_core::links::OpenTarget;
use mergetray_core::notifications::{
    NeedsYou, NeedsYouWatch, NotificationPermission, NotificationStatus, needs_you_count,
};
use mergetray_core::settings::Settings;
use objc2_app_kit::NSSound;
use objc2_foundation::NSString;
use tauri::{AppHandle, Listener, Manager};

use crate::commands::{ACTION_DISPATCHED, STATE_CHANGED};

/// A burst of changes (an agent finishing, a sync) settles before looking.
const SETTLE: Duration = Duration::from_millis(500);
/// Looks this often even without a change, since a timed snooze expires
/// without one.
const RECHECK: Duration = Duration::from_secs(60);
/// More arrivals than this at once become a single notification.
const MAX_SEPARATE: usize = 3;
/// How long a posted notification waits for a click. Past this it's cleared
/// from Notification Center. Waiting costs nothing but a small entry; without
/// a limit, the notifications library polls macOS until it's dismissed.
const CLICK_WAIT: Duration = Duration::from_hours(24);
/// MergeTray's own chime, bundled at `Contents/Resources` (see
/// `scripts/generate-notification-sound.mjs`). macOS finds a banner's named
/// sound in the app bundle, not in `/System/Library/Sounds`, so a system
/// sound name could play nothing. The banner takes the file name; the app,
/// while focused, looks up the same sound by its name without the extension.
const SOUND_FILE: &str = "mergetray-chime.wav";
const SOUND: &str = "mergetray-chime";

/// The last notification macOS refused while permission looked fine, and why.
/// Cleared by the next one that posts. Permission and build problems aren't
/// kept here: [`status`] reads them live, so they can't go stale.
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Starts watching. The first look only sets the baseline, so streams already
/// waiting at launch aren't announced. Asks macOS for permission first, if
/// notifications are on and it hasn't been asked.
pub(crate) fn start(core: Arc<Core>, handle: AppHandle) {
    let (changed_tx, changed_rx) = mpsc::channel::<()>();
    let dispatched_tx = changed_tx.clone();
    let _listener = handle.listen_any(STATE_CHANGED, move |_event| {
        let _sent = changed_tx.send(());
    });
    let _dispatched = handle.listen_any(ACTION_DISPATCHED, move |_event| {
        let _sent = dispatched_tx.send(());
    });
    if core
        .settings()
        .is_ok_and(|settings| settings.notifications_enabled)
    {
        // Answering the prompt can take a while; the watch takes its baseline
        // and keeps the badge current meanwhile.
        let _task = tauri::async_runtime::spawn(async {
            let status = ask_if_unasked().await;
            tracing::info!(permission = ?status.permission, banners = status.banners, sounds = status.sounds, "notifications");
        });
    }
    let spawned = std::thread::Builder::new()
        .name("notifications".to_owned())
        .spawn(move || {
            let mut watch = NeedsYouWatch::default();
            loop {
                if core.is_stopping() {
                    return;
                }
                match core.list_streams() {
                    Ok(streams) => {
                        update_badge(&handle, needs_you_count(&streams));
                        let arrivals = watch.observe(&streams);
                        match core.settings() {
                            Ok(settings) if settings.notifications_enabled => {
                                notify(&handle, &settings, arrivals);
                            }
                            Ok(_) => {}
                            Err(error) => {
                                tracing::warn!(%error, "could not read notification settings");
                            }
                        }
                    }
                    Err(error) => tracing::warn!(%error, "could not check what needs you"),
                }
                match changed_rx.recv_timeout(RECHECK) {
                    Ok(()) => {
                        std::thread::sleep(SETTLE);
                        while changed_rx.try_recv().is_ok() {}
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not start notifications");
    }
}

/// Whether macOS lets MergeTray notify, and the last failure.
pub(crate) async fn status() -> NotificationStatus {
    let last_error = last_error();
    let log_path = crate::logging::log_path().map(|path| path.display().to_string());
    let unavailable = |last_error| NotificationStatus {
        permission: NotificationPermission::Unavailable,
        banners: false,
        sounds: false,
        last_error,
        log_path: log_path.clone(),
    };
    if !bundled() {
        return unavailable(Some(UNBUNDLED.to_owned()));
    }
    match mac_usernotifications::get_notification_settings().await {
        Ok(settings) => NotificationStatus {
            permission: permission(settings),
            banners: settings.alert_enabled == NotificationSettingStatus::Enabled,
            sounds: settings.sound_enabled == NotificationSettingStatus::Enabled,
            last_error,
            log_path,
        },
        Err(error) => {
            tracing::error!(%error, "could not read macOS notification settings");
            unavailable(Some(format!(
                "Couldn't read macOS notification settings: {error}"
            )))
        }
    }
}

/// Asks macOS for permission if it hasn't been asked, then reports.
pub(crate) async fn ask_if_unasked() -> NotificationStatus {
    let current = status().await;
    if current.permission != NotificationPermission::NotAsked {
        return current;
    }
    match mac_usernotifications::request_auth().await {
        Ok(granted) => tracing::info!(granted, "asked macOS for notification permission"),
        // Not kept as the last failure: the permission Settings reads stays
        // "not asked", which already says what's wrong and offers to ask again.
        Err(error) => tracing::error!(%error, "could not ask macOS for notification permission"),
    }
    status().await
}

/// Posts a test notification now, focused or not, and reports why it can't.
/// Problems that come from the permission or the build aren't kept as the
/// last failure, since Settings reads them live and they'd go stale once fixed.
pub(crate) async fn send_test(handle: &AppHandle, sound: bool) -> Result<(), String> {
    let status = ask_if_unasked().await;
    if let Some(problem) = blocked(&status) {
        tracing::warn!(%problem, "not sending the test notification");
        return Err(problem);
    }
    let chime = Chime::new(sound && status.sounds, window_focused(handle));
    chime.play_here(handle);
    let sent = notification(
        "MergeTray".to_owned(),
        "Notifications are working.".to_owned(),
        chime,
    )
    .send()
    .await;
    match sent {
        Ok(_handle) => {
            clear_failure();
            Ok(())
        }
        Err(error) => {
            let problem = failure(&error);
            record_failure(problem.clone());
            Err(problem)
        }
    }
}

const UNBUNDLED: &str =
    "This build runs outside an app bundle, so macOS won't take its notifications.";

/// Why macOS won't show MergeTray's notifications, if it won't.
fn blocked(status: &NotificationStatus) -> Option<String> {
    match status.permission {
        NotificationPermission::Allowed | NotificationPermission::Quiet => None,
        NotificationPermission::NotAsked | NotificationPermission::Denied => Some(
            "macOS has notifications turned off for MergeTray. Turn them on in System Settings."
                .to_owned(),
        ),
        NotificationPermission::Unavailable => Some(
            status
                .last_error
                .clone()
                .unwrap_or_else(|| "macOS notifications aren't available.".to_owned()),
        ),
    }
}

fn permission(settings: NotificationSettings) -> NotificationPermission {
    match settings.authorization_status {
        AuthorizationStatus::NotDetermined => NotificationPermission::NotAsked,
        AuthorizationStatus::Authorized | AuthorizationStatus::Ephemeral => {
            NotificationPermission::Allowed
        }
        AuthorizationStatus::Provisional => NotificationPermission::Quiet,
        AuthorizationStatus::Denied => NotificationPermission::Denied,
        AuthorizationStatus::Unknown => NotificationPermission::Unavailable,
    }
}

/// `UNUserNotificationCenter` raises an exception, which aborts, in a process
/// that isn't an app bundle, like `pnpm dev`'s binary.
fn bundled() -> bool {
    std::env::current_exe().is_ok_and(|exe| inside_app_bundle(&exe))
}

/// Whether `exe` is `<Name>.app/Contents/MacOS/<binary>`.
fn inside_app_bundle(exe: &Path) -> bool {
    let Some(macos) = exe.parent() else {
        return false;
    };
    let Some(contents) = macos.parent() else {
        return false;
    };
    macos.file_name().is_some_and(|name| name == "MacOS")
        && contents.file_name().is_some_and(|name| name == "Contents")
        && contents
            .parent()
            .and_then(Path::extension)
            .is_some_and(|extension| extension == "app")
}

/// How a notification sounds. macOS can stay silent for the frontmost app
/// (Focus, a suppressed banner), so while focused MergeTray plays the sound
/// itself and posts the banner without one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Chime {
    banner_sound: bool,
    play_here: bool,
}

impl Chime {
    fn new(sound: bool, focused: bool) -> Self {
        Self {
            banner_sound: sound && !focused,
            play_here: sound && focused,
        }
    }

    fn play_here(self, handle: &AppHandle) {
        if !self.play_here {
            return;
        }
        let ran = handle.run_on_main_thread(|| {
            let played =
                NSSound::soundNamed(&NSString::from_str(SOUND)).is_some_and(|sound| sound.play());
            if !played {
                tracing::warn!(sound = SOUND, "could not play the notification sound");
            }
        });
        if let Err(error) = ran {
            tracing::warn!(%error, "could not play the notification sound");
        }
    }
}

fn notification(title: String, message: String, chime: Chime) -> Notification {
    let notification = Notification::new()
        .title(title)
        .message(message)
        .timeout(CLICK_WAIT);
    if chime.banner_sound {
        notification.sound(SOUND_FILE)
    } else {
        notification
    }
}

fn update_badge(handle: &AppHandle, count: usize) {
    let badge = i64::try_from(count).ok().filter(|count| *count > 0);
    if let Some(window) = handle.get_window("main")
        && let Err(error) = window.set_badge_count(badge)
    {
        tracing::warn!(%error, "could not update the dock badge");
    }
}

fn window_focused(handle: &AppHandle) -> bool {
    handle
        .get_window("main")
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false)
}

/// Announces `arrivals` if the settings want it now and macOS will take it.
/// Runs on the watch thread, so it can wait for macOS's settings.
fn notify(handle: &AppHandle, settings: &Settings, arrivals: Vec<NeedsYou>) {
    let focused = window_focused(handle);
    if arrivals.is_empty() || (focused && !settings.notify_when_focused) {
        return;
    }
    let current = tauri::async_runtime::block_on(status());
    if let Some(problem) = blocked(&current) {
        // Settings shows this from the live status, so it isn't kept as the
        // last failure.
        tracing::warn!(%problem, arrivals = arrivals.len(), "not notifying");
        return;
    }
    // No chime of our own when macOS has MergeTray's sounds off.
    let chime = Chime::new(settings.notification_sound && current.sounds, focused);
    announce(handle, arrivals, chime);
}

fn announce(handle: &AppHandle, arrivals: Vec<NeedsYou>, chime: Chime) {
    // One sound for the batch, however many banners.
    chime.play_here(handle);
    if arrivals.len() > MAX_SEPARATE {
        let titles: Vec<&str> = arrivals.iter().map(|a| a.title.as_str()).collect();
        post(
            handle,
            format!("{} streams need you", arrivals.len()),
            titles.join(", "),
            None,
            chime,
        );
        return;
    }
    for arrival in arrivals {
        post(
            handle,
            arrival.title,
            arrival.next_action,
            Some(arrival.stream_id),
            chime,
        );
    }
}

/// Posts one notification and, until [`CLICK_WAIT`] passes, waits for a click
/// to open the stream.
fn post(
    handle: &AppHandle,
    title: String,
    message: String,
    stream: Option<StreamId>,
    chime: Chime,
) {
    let handle = handle.clone();
    let _task = tauri::async_runtime::spawn(async move {
        let sent = match notification(title, message, chime).send().await {
            Ok(sent) => sent,
            Err(error) => {
                let problem = failure(&error);
                record_failure(problem);
                return;
            }
        };
        clear_failure();
        match sent.response().await {
            Ok(response) if response.is_default_action() => open(&handle, stream),
            Ok(_) => {}
            Err(error) => tracing::debug!(%error, "stopped waiting for a notification click"),
        }
    });
}

/// What went wrong posting, in words for Settings. macOS's own reason is in
/// the log, from the notifications library.
fn failure(error: &mac_usernotifications::Error) -> String {
    format!("macOS didn't post a notification: {error}")
}

fn record_failure(problem: String) {
    tracing::error!(%problem, "notification failed");
    if let Ok(mut last) = LAST_ERROR.lock() {
        *last = Some(problem);
    }
}

fn clear_failure() {
    if let Ok(mut last) = LAST_ERROR.lock() {
        *last = None;
    }
}

fn last_error() -> Option<String> {
    LAST_ERROR.lock().ok().and_then(|last| last.clone())
}

fn open(handle: &AppHandle, stream: Option<StreamId>) {
    match stream {
        Some(stream_id) => crate::links::open(handle, OpenTarget::stream(stream_id)),
        None => bring_forward(handle),
    }
}

/// Shows the window, restored and focused.
pub(crate) fn bring_forward(handle: &AppHandle) {
    if let Some(window) = handle.get_window("main") {
        let shown = window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus());
        if let Err(error) = shown {
            tracing::warn!(%error, "could not bring the window forward");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use mac_usernotifications::{
        AuthorizationStatus, NotificationSettingStatus, NotificationSettings,
    };
    use mergetray_core::notifications::NotificationPermission;

    use super::{Chime, inside_app_bundle, permission};

    #[test]
    fn only_an_app_bundle_can_post() {
        assert!(inside_app_bundle(Path::new(
            "/Applications/MergeTray.app/Contents/MacOS/mergetray"
        )));
        assert!(!inside_app_bundle(Path::new(
            "/Users/someone/mergetray/target/debug/mergetray"
        )));
        assert!(!inside_app_bundle(Path::new("/usr/local/bin/mergetray")));
    }

    fn settings(
        status: AuthorizationStatus,
        alerts: NotificationSettingStatus,
    ) -> NotificationSettings {
        NotificationSettings {
            authorization_status: status,
            alert_enabled: alerts,
            badge_enabled: NotificationSettingStatus::Enabled,
            sound_enabled: NotificationSettingStatus::Enabled,
            lock_screen_enabled: NotificationSettingStatus::Enabled,
            notification_center_enabled: NotificationSettingStatus::Enabled,
        }
    }

    #[test]
    fn macos_authorization_maps_to_what_settings_shows() {
        use AuthorizationStatus as Status;
        use NotificationSettingStatus::Enabled;
        assert_eq!(
            permission(settings(Status::NotDetermined, Enabled)),
            NotificationPermission::NotAsked
        );
        assert_eq!(
            permission(settings(Status::Authorized, Enabled)),
            NotificationPermission::Allowed
        );
        assert_eq!(
            permission(settings(Status::Ephemeral, Enabled)),
            NotificationPermission::Allowed
        );
        assert_eq!(
            permission(settings(Status::Provisional, Enabled)),
            NotificationPermission::Quiet
        );
        assert_eq!(
            permission(settings(Status::Denied, Enabled)),
            NotificationPermission::Denied
        );
        assert_eq!(
            permission(settings(Status::Unknown, Enabled)),
            NotificationPermission::Unavailable
        );
    }

    #[test]
    fn the_app_plays_the_sound_itself_while_focused() {
        assert_eq!(
            Chime::new(true, true),
            Chime {
                banner_sound: false,
                play_here: true
            }
        );
        assert_eq!(
            Chime::new(true, false),
            Chime {
                banner_sound: true,
                play_here: false
            }
        );
        assert_eq!(Chime::new(false, true), Chime::default());
        assert_eq!(Chime::new(false, false), Chime::default());
    }
}
