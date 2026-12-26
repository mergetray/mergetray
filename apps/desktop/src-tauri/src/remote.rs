//! Thin desktop connection manager and per-device request router.
//!
//! Owns [`RemoteClientManager`] for the Tauri shell, forwards remote
//! `StateChanged` and `StreamGitChanged` notices to the webview, and routes
//! core-backed Tauri commands to either the local [`Core`] or a remote host by
//! optional [`DeviceId`].

use std::sync::Arc;

use mergetray_core::Core;
use mergetray_core::actions::{Action, ActionOutcome};
use mergetray_core::context_images;
use mergetray_core::error::{ApiError, CoreError};
use mergetray_core::ids::{DeviceId, SessionId, StreamId, TerminalId};
use mergetray_core::remote::{
    RemoteClientManager, RemoteConnectionChange, RemoteHostConnectionStatus, RemoteManagerEvent,
    RemoteManagerEventSink, RemoteManagerOptions, RemotePairTarget,
};
use mergetray_core::request::{Request, Response};
use mergetray_core::sessions::SessionSink;
use mergetray_core::terminals::TerminalSink;
use tauri::{AppHandle, Emitter};

use crate::commands::{REMOTE_CONNECTION_CHANGED, STATE_CHANGED, STREAM_GIT_CHANGED};

/// Translates one [`RemoteManagerEvent`] into the Tauri event name and JSON
/// payload expected by the webview.
fn forward_manager_event(event: RemoteManagerEvent, emit: &impl Fn(&str, serde_json::Value)) {
    match event {
        RemoteManagerEvent::StateChanged { device_id } => {
            tracing::debug!(%device_id, "forwarding remote state change to interface");
            emit(STATE_CHANGED, serde_json::Value::Null);
        }
        RemoteManagerEvent::StreamGitChanged {
            device_id,
            stream_id,
        } => {
            tracing::debug!(%device_id, %stream_id, "forwarding remote git change to interface");
            if let Ok(payload) = serde_json::to_value(stream_id) {
                emit(STREAM_GIT_CHANGED, payload);
            }
        }
        RemoteManagerEvent::ConnectionStatusChanged { device_id, state } => {
            tracing::debug!(%device_id, ?state, "forwarding remote connection status change to interface");
            if let Ok(payload) = serde_json::to_value(RemoteConnectionChange { device_id, state }) {
                emit(REMOTE_CONNECTION_CHANGED, payload);
            }
        }
    }
}

/// Routes core-backed Tauri commands to either the local [`Core`] or a
/// connected remote host managed by [`RemoteClientManager`].
#[derive(Debug, Clone)]
pub(crate) struct RemoteRouter {
    local: Arc<Core>,
    manager: Arc<RemoteClientManager>,
}

impl RemoteRouter {
    /// Starts the desktop remote connection manager and forwards remote change
    /// notices to the Tauri webview.
    pub(crate) fn start(local: Arc<Core>, handle: AppHandle) -> Result<Self, CoreError> {
        let sink: RemoteManagerEventSink = Arc::new(move |event| {
            forward_manager_event(event, &|name, payload| {
                if let Err(error) = handle.emit(name, payload) {
                    tracing::warn!(%error, event = name, "could not notify interface of remote event");
                }
            });
        });
        Self::start_with_sink(local, RemoteManagerOptions::default(), sink)
    }

    pub(crate) fn start_with_sink(
        local: Arc<Core>,
        options: RemoteManagerOptions,
        sink: RemoteManagerEventSink,
    ) -> Result<Self, CoreError> {
        let manager = RemoteClientManager::start(Arc::clone(&local), options, sink)?;
        Ok(Self {
            local,
            manager: Arc::new(manager),
        })
    }

    /// Returns `true` when `device_id` targets this machine (`None` or the local
    /// core's own [`DeviceId`]).
    pub(crate) fn is_local(&self, device_id: Option<DeviceId>) -> bool {
        device_id.is_none_or(|id| id == self.local.device_id())
    }

    /// Executes `request` against either the local [`Core`] or the remote host
    /// identified by `device_id`.
    pub(crate) fn handle(
        &self,
        device_id: Option<DeviceId>,
        request: Request,
    ) -> Result<Response, ApiError> {
        match device_id {
            None => self.local.handle(request).map_err(ApiError::from),
            Some(id) if id == self.local.device_id() => {
                self.local.handle(request).map_err(ApiError::from)
            }
            Some(remote_id) => self.manager.request(remote_id, request),
        }
    }

    /// Dispatches `action` on either the local core or a remote host. When
    /// adding a context image to a remote stream, reads the local image bytes
    /// on this computer and uploads them so the webview never reads files.
    pub(crate) fn dispatch_action(
        &self,
        device_id: Option<DeviceId>,
        action: Action,
    ) -> Result<ActionOutcome, ApiError> {
        let action = if !self.is_local(device_id)
            && let Action::AddContextImage { stream_id, path } = action
        {
            let (file_name, data_base64) = context_images::read_local_image_upload(&path)?;
            Action::UploadContextImage {
                stream_id,
                file_name,
                data_base64,
            }
        } else {
            action
        };
        let response = self.handle(
            device_id,
            Request::Dispatch {
                action: Box::new(action),
            },
        )?;
        let Response::ActionOutcome(outcome) = response else {
            return Err(ApiError::internal(format!(
                "Unexpected response from core: {response:?}"
            )));
        };
        Ok(*outcome)
    }

    /// Uploads a local file on this computer to a remote stream so sessions and
    /// terminals on that host can inspect it by path. Returns `path` unchanged
    /// when targeting this computer.
    pub(crate) fn upload_stream_file(
        &self,
        device_id: Option<DeviceId>,
        stream_id: StreamId,
        path: &str,
    ) -> Result<String, ApiError> {
        if self.is_local(device_id) {
            return Ok(path.to_owned());
        }
        let (file_name, data_base64) = context_images::read_local_file_upload(path)?;
        let outcome = self.dispatch_action(
            device_id,
            Action::UploadStreamFile {
                stream_id,
                file_name,
                data_base64,
            },
        )?;
        let ActionOutcome::StreamFileUploaded { path, .. } = outcome else {
            return Err(ApiError::internal(format!(
                "Unexpected outcome from core: {outcome:?}"
            )));
        };
        Ok(path)
    }

    /// Streams a session's live events from whichever machine it's on. Detach
    /// with [`Request::DetachSession`] and the same `device_id`.
    pub(crate) fn attach_session(
        &self,
        device_id: Option<DeviceId>,
        session_id: SessionId,
        sink: SessionSink,
    ) -> Result<u64, ApiError> {
        match device_id.filter(|id| !self.is_local(Some(*id))) {
            None => Ok(self.local.attach_session(session_id, sink)?),
            Some(remote_id) => self.manager.attach_session(remote_id, session_id, sink),
        }
    }

    /// Streams a terminal from whichever machine it's on. Detach with
    /// [`Request::DetachTerminal`] and the same `device_id`.
    pub(crate) fn attach_terminal(
        &self,
        device_id: Option<DeviceId>,
        terminal_id: TerminalId,
        sink: TerminalSink,
    ) -> Result<Option<u64>, ApiError> {
        match device_id.filter(|id| !self.is_local(Some(*id))) {
            None => Ok(self.local.attach_terminal(terminal_id, &sink)?),
            Some(remote_id) => self.manager.attach_terminal(remote_id, terminal_id, sink),
        }
    }

    pub(crate) fn connections(&self) -> Result<Vec<RemoteHostConnectionStatus>, ApiError> {
        self.manager.connections()
    }

    pub(crate) fn pair_host(
        &self,
        target: RemotePairTarget,
        code: &str,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        self.manager.pair_host(target, code)
    }

    pub(crate) fn connect_host(
        &self,
        device_id: DeviceId,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        self.manager.connect_host(device_id)
    }

    pub(crate) fn disconnect_host(
        &self,
        device_id: DeviceId,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        self.manager.disconnect_host(device_id)
    }

    pub(crate) fn shutdown(&self) {
        self.manager.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use mergetray_core::actions::{Action, ActionOutcome, Actor};
    use mergetray_core::error::ApiErrorKind;
    use mergetray_core::ids::DeviceId;
    use mergetray_core::remote::{
        ClientOptions, RemoteConnectionState, RemoteHost, RemoteManagerEvent, RemoteManagerOptions,
        RemotePairTarget,
    };
    use mergetray_core::request::{Request, Response};
    use mergetray_core::tools::env::ToolPaths;
    use mergetray_core::{Core, CoreDeps};

    use super::RemoteRouter;

    fn open_core(dir: &std::path::Path, name: &str) -> Arc<Core> {
        let mut deps = CoreDeps::system(ToolPaths::resolve(), dir.join(format!("{name}-wt")));
        deps.default_device_name = Some(name.to_owned());
        Arc::new(Core::open(&dir.join(format!("{name}.sqlite")), deps).unwrap())
    }

    fn start_host(core: &Arc<Core>) -> RemoteHost {
        let _enabled = core
            .dispatch(
                Actor::Human,
                Action::SetRemoteAccessConfig {
                    enabled: true,
                    port: None,
                },
            )
            .unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        RemoteHost::serve_listener(Arc::clone(core), listener).unwrap()
    }

    fn pairing_code(core: &Core) -> String {
        let ActionOutcome::PairingCodeCreated { code, .. } = core
            .dispatch(Actor::Human, Action::CreatePairingCode)
            .unwrap()
        else {
            panic!("expected PairingCodeCreated");
        };
        code
    }

    fn create_stream(title: &str) -> Action {
        Action::CreateStream {
            title: title.to_owned(),
            intent: String::new(),
            repository_id: None,
            parent_id: None,
            source: None,
            kind: None,
            local_checkout: false,
        }
    }

    fn test_options(port: u16) -> RemoteManagerOptions {
        RemoteManagerOptions {
            client: ClientOptions {
                connect_timeout: Duration::from_secs(2),
                handshake_timeout: Duration::from_secs(3),
                request_timeout: Duration::from_secs(5),
                keepalive_interval: Duration::from_secs(30),
                keepalive_timeout: Duration::from_secs(5),
            },
            default_tailscale_port: port,
            reconnect_grace_period: Duration::from_millis(200),
            grace_retry_interval: Duration::from_millis(25),
            initial_retry_delay: Duration::from_millis(40),
            max_retry_delay: Duration::from_millis(120),
            reconcile_poll_interval: Duration::from_secs(10),
        }
    }

    fn wait_until(timeout: Duration, mut predicate: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if predicate() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        predicate()
    }

    #[test]
    fn router_routes_local_and_remote_requests_and_forwards_remote_notices() {
        let dir = tempfile::tempdir().unwrap();
        let local_core = open_core(dir.path(), "Laptop");
        let remote_core = open_core(dir.path(), "Studio");
        let host = start_host(&remote_core);
        let local_id = local_core.device_id();
        let remote_id = remote_core.device_id();

        let events = Arc::new(Mutex::new(Vec::<RemoteManagerEvent>::new()));
        let sink_events = Arc::clone(&events);
        let router = RemoteRouter::start_with_sink(
            Arc::clone(&local_core),
            test_options(host.address().port()),
            Arc::new(move |event| {
                sink_events.lock().unwrap().push(event);
            }),
        )
        .unwrap();

        assert!(router.is_local(None));
        assert!(router.is_local(Some(local_id)));
        assert!(!router.is_local(Some(remote_id)));
        assert!(matches!(
            router.handle(None, Request::DeviceIdentity).unwrap(),
            Response::DeviceIdentity(id) if id.id == local_id
        ));
        assert!(matches!(
            router
                .handle(Some(local_id), Request::DeviceIdentity)
                .unwrap(),
            Response::DeviceIdentity(id) if id.id == local_id
        ));
        assert_eq!(
            router
                .handle(Some(DeviceId::generate()), Request::ListStreams)
                .unwrap_err()
                .kind,
            ApiErrorKind::NotFound
        );

        let paired = router
            .pair_host(
                RemotePairTarget::Address {
                    address: host.address().to_string(),
                },
                &pairing_code(&remote_core),
            )
            .unwrap();
        assert_eq!(paired.device_id, remote_id);
        assert!(matches!(
            paired.state,
            RemoteConnectionState::Connected { .. }
        ));
        assert_eq!(router.connections().unwrap().len(), 1);

        let _local_created = router
            .handle(
                None,
                Request::Dispatch {
                    action: Box::new(create_stream("Local stream")),
                },
            )
            .unwrap();
        let _remote_created = router
            .handle(
                Some(remote_id),
                Request::Dispatch {
                    action: Box::new(create_stream("Remote stream")),
                },
            )
            .unwrap();

        assert!(matches!(
            router.handle(None, Request::ListStreams).unwrap(),
            Response::Streams(streams) if streams.len() == 1 && streams[0].stream.title == "Local stream"
        ));
        assert!(matches!(
            router.handle(Some(remote_id), Request::ListStreams).unwrap(),
            Response::Streams(streams) if streams.len() == 1 && streams[0].stream.title == "Remote stream"
        ));

        // Host-local mutation triggers a forwarded StateChanged event.
        events.lock().unwrap().clear();
        let _host_stream = remote_core
            .dispatch(Actor::Human, create_stream("Host-initiated stream"))
            .unwrap();
        assert!(wait_until(Duration::from_secs(2), || {
            events.lock().unwrap().iter().any(|event| {
                matches!(
                    event,
                    RemoteManagerEvent::StateChanged { device_id } if *device_id == remote_id
                )
            })
        }));

        router.shutdown();
        drop(host);
        local_core.shutdown();
        remote_core.shutdown();
    }

    #[test]
    fn router_serves_offline_stream_cache_fails_remote_actions_and_disconnects() {
        let dir = tempfile::tempdir().unwrap();
        let local_core = open_core(dir.path(), "Laptop");
        let remote_core = open_core(dir.path(), "Studio");
        let _local_seed = local_core
            .dispatch(Actor::Human, create_stream("Local stream"))
            .unwrap();
        let _remote_seed = remote_core
            .dispatch(Actor::Human, create_stream("Remote stream"))
            .unwrap();
        let host = start_host(&remote_core);
        let remote_id = remote_core.device_id();

        let router = RemoteRouter::start_with_sink(
            Arc::clone(&local_core),
            test_options(host.address().port()),
            Arc::new(|_| {}),
        )
        .unwrap();
        let _paired = router
            .pair_host(
                RemotePairTarget::Address {
                    address: host.address().to_string(),
                },
                &pairing_code(&remote_core),
            )
            .unwrap();
        let _warmed = router
            .handle(Some(remote_id), Request::ListStreams)
            .unwrap();

        drop(host);
        assert!(wait_until(Duration::from_secs(3), || {
            router.connections().unwrap().iter().any(|conn| {
                conn.device_id == remote_id
                    && matches!(conn.state, RemoteConnectionState::Offline { .. })
            })
        }));

        // Cached remote ListStreams still works, remote Dispatch fails, and local stays unaffected.
        assert!(matches!(
            router.handle(Some(remote_id), Request::ListStreams).unwrap(),
            Response::Streams(streams) if streams.len() == 1 && streams[0].stream.title == "Remote stream"
        ));
        assert_eq!(
            router
                .handle(
                    Some(remote_id),
                    Request::Dispatch {
                        action: Box::new(create_stream("Offline mutation")),
                    },
                )
                .unwrap_err()
                .kind,
            ApiErrorKind::Tool
        );
        assert!(matches!(
            router.handle(None, Request::ListStreams).unwrap(),
            Response::Streams(streams) if streams.len() == 1 && streams[0].stream.title == "Local stream"
        ));

        let disconnected = router.disconnect_host(remote_id).unwrap();
        assert_eq!(disconnected.state, RemoteConnectionState::Disconnected);

        router.shutdown();
        local_core.shutdown();
        remote_core.shutdown();
    }

    #[test]
    fn forward_manager_event_emits_connection_status_changed_payload() {
        use mergetray_core::ids::StreamId;
        use mergetray_core::remote::RemoteConnectionChange;

        use crate::commands::{REMOTE_CONNECTION_CHANGED, STATE_CHANGED, STREAM_GIT_CHANGED};

        let emitted = Mutex::new(Vec::<(String, serde_json::Value)>::new());
        let emit = |event: &str, payload: serde_json::Value| {
            emitted.lock().unwrap().push((event.to_owned(), payload));
        };

        let device_id = DeviceId::generate();
        let stream_id = StreamId::generate();
        let connected = RemoteConnectionState::Connected {
            address: "100.64.0.2:47323".to_owned(),
        };

        super::forward_manager_event(RemoteManagerEvent::StateChanged { device_id }, &emit);
        super::forward_manager_event(
            RemoteManagerEvent::StreamGitChanged {
                device_id,
                stream_id,
            },
            &emit,
        );
        super::forward_manager_event(
            RemoteManagerEvent::ConnectionStatusChanged {
                device_id,
                state: connected.clone(),
            },
            &emit,
        );

        let recorded = emitted.lock().unwrap();
        assert_eq!(recorded.len(), 3);
        assert_eq!(recorded[0].0, STATE_CHANGED);
        assert_eq!(recorded[1].0, STREAM_GIT_CHANGED);
        assert_eq!(recorded[1].1, serde_json::to_value(stream_id).unwrap());
        assert_eq!(recorded[2].0, REMOTE_CONNECTION_CHANGED);
        assert_eq!(
            recorded[2].1,
            serde_json::to_value(RemoteConnectionChange {
                device_id,
                state: connected,
            })
            .unwrap()
        );
    }

    #[test]
    fn router_uploads_local_context_images_and_stream_files_to_remote_host() {
        let dir = tempfile::tempdir().unwrap();
        let (local_core, remote_core) = (
            open_core(dir.path(), "Laptop"),
            open_core(dir.path(), "Studio"),
        );
        let host = start_host(&remote_core);
        let (local_id, remote_id) = (local_core.device_id(), remote_core.device_id());
        let router = RemoteRouter::start_with_sink(
            Arc::clone(&local_core),
            test_options(host.address().port()),
            Arc::new(|_| {}),
        )
        .unwrap();
        let target = RemotePairTarget::Address {
            address: host.address().to_string(),
        };
        let _paired = router
            .pair_host(target, &pairing_code(&remote_core))
            .unwrap();
        let ActionOutcome::StreamCreated { stream } = router
            .dispatch_action(Some(remote_id), create_stream("Remote uploads"))
            .unwrap()
        else {
            panic!("expected StreamCreated");
        };

        let client_files = tempfile::tempdir().unwrap();
        let client_image = client_files.path().join("mockup.png");
        let client_doc = client_files.path().join("spec.txt");
        let client_link = client_files.path().join("link.png");
        std::fs::write(&client_image, b"png-remote").unwrap();
        std::fs::write(&client_doc, b"spec-bytes").unwrap();
        std::os::unix::fs::symlink(&client_image, &client_link).unwrap();
        let (img_str, doc_str, link_str) = (
            client_image.to_str().unwrap(),
            client_doc.to_str().unwrap(),
            client_link.to_str().unwrap(),
        );

        let ActionOutcome::ContextImageAdded {
            path: remote_image, ..
        } = router
            .dispatch_action(
                Some(remote_id),
                Action::AddContextImage {
                    stream_id: stream.id,
                    path: img_str.to_owned(),
                },
            )
            .unwrap()
        else {
            panic!("expected ContextImageAdded");
        };
        assert_ne!(remote_image, img_str);

        let remote_doc = router
            .upload_stream_file(Some(remote_id), stream.id, doc_str)
            .unwrap();
        let remote_img_file = router
            .upload_stream_file(Some(remote_id), stream.id, img_str)
            .unwrap();
        assert_eq!(
            router.upload_stream_file(None, stream.id, doc_str).unwrap(),
            doc_str
        );

        // Delete client originals; remote host holds its own copies and serves them back.
        std::fs::remove_file(&client_image).unwrap();
        std::fs::remove_file(&client_doc).unwrap();
        assert_eq!(
            remote_core.context_image(stream.id, &remote_image).unwrap(),
            "data:image/png;base64,cG5nLXJlbW90ZQ=="
        );
        assert_eq!(std::fs::read(&remote_doc).unwrap(), b"spec-bytes");
        assert_eq!(
            remote_core.attached_image(&remote_img_file).unwrap(),
            "data:image/png;base64,cG5nLXJlbW90ZQ=="
        );

        let log = remote_core.action_log(5).unwrap();
        for kind in ["upload_context_image", "upload_stream_file"] {
            assert!(log.iter().any(|entry| {
                entry.kind == kind
                    && entry.actor_device_id == Some(local_id)
                    && entry.arguments.get("dataBase64").is_none()
            }));
        }

        // Client refuses symlinks before uploading.
        let link_img_err = router
            .dispatch_action(
                Some(remote_id),
                Action::AddContextImage {
                    stream_id: stream.id,
                    path: link_str.to_owned(),
                },
            )
            .unwrap_err();
        assert_eq!(link_img_err.kind, ApiErrorKind::Invalid);
        let link_file_err = router
            .upload_stream_file(Some(remote_id), stream.id, link_str)
            .unwrap_err();
        assert_eq!(link_file_err.kind, ApiErrorKind::Invalid);

        router.shutdown();
        drop(host);
        local_core.shutdown();
        remote_core.shutdown();
    }
}
