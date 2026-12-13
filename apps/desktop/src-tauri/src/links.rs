//! `mergetray://` links and the `mergetray open` and `mergetray hook`
//! commands. The core parses and follows them (`mergetray_core::links`);
//! this module hands links to it and shows the window what to open.
//!
//! What the window should show waits here until the interface takes it, so
//! a link that launches the app isn't lost while the interface loads.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mergetray_core::Core;
use mergetray_core::links::{LinkEvent, OpenHandler, OpenTarget};
use tauri::{AppHandle, Emitter, Manager, State};

/// Tells the interface that link events are waiting.
const EVENT: &str = "mergetray://link";

#[derive(Default)]
pub(crate) struct Mailbox {
    pending: Mutex<Vec<LinkEvent>>,
}

impl Mailbox {
    fn deliver(&self, handle: &AppHandle, event: LinkEvent) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push(event);
        }
        crate::notifications::bring_forward(handle);
        if let Err(error) = handle.emit(EVENT, ()) {
            tracing::warn!(%error, "could not tell the interface about a link");
        }
    }
}

/// How the core opens a view: through the mailbox.
pub(crate) fn open_handler(mailbox: Arc<Mailbox>, handle: AppHandle) -> OpenHandler {
    OpenHandler(Arc::new(move |target: OpenTarget| {
        mailbox.deliver(&handle, LinkEvent::Open { target });
    }))
}

/// Opens a view in the window: for links, notifications, and the menu alike.
pub(crate) fn open(handle: &AppHandle, target: OpenTarget) {
    if let Some(mailbox) = handle.try_state::<Arc<Mailbox>>() {
        mailbox.deliver(handle, LinkEvent::Open { target });
    } else {
        tracing::warn!("the window can't open views yet");
    }
}

/// Shows an error even when it arrives before the interface loads.
pub(crate) fn report_error(handle: &AppHandle, message: String) {
    if let Some(mailbox) = handle.try_state::<Arc<Mailbox>>() {
        mailbox.deliver(handle, LinkEvent::Report { ok: false, message });
    }
}

/// Follows links macOS hands the app, running or just launched.
pub(crate) fn follow(handle: &AppHandle, urls: Vec<String>) {
    let handle = handle.clone();
    let _task = tauri::async_runtime::spawn_blocking(move || {
        let (Some(core), Some(mailbox)) = (
            handle.try_state::<Arc<Core>>(),
            handle.try_state::<Arc<Mailbox>>(),
        ) else {
            tracing::error!("a link arrived before MergeTray started");
            return;
        };
        for url in urls {
            let result = mergetray_core::links::parse(&url).and_then(|link| core.follow_link(link));
            if let Err(error) = &result {
                tracing::warn!(%error, "could not follow a link");
            }
            if let Some(report) = LinkEvent::report(&result) {
                mailbox.deliver(&handle, report);
            }
        }
    });
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is passed by value"
)]
pub(crate) fn take_links(mailbox: State<'_, Arc<Mailbox>>) -> Vec<LinkEvent> {
    mailbox
        .pending
        .lock()
        .map_or_default(|mut pending| std::mem::take(&mut *pending))
}

/// Where a running app keeps its sockets: `MERGETRAY_DATA_DIR`, else the
/// app's data folder for `identifier`, named for this build's database.
pub(crate) fn socket_path(
    identifier: &str,
    database: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let dir = if let Some(path) = std::env::var_os("MERGETRAY_DATA_DIR") {
        PathBuf::from(path)
    } else {
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        Path::new(&home)
            .join("Library/Application Support")
            .join(identifier)
    };
    Ok(dir.join(database).with_extension(extension))
}

/// `mergetray open …` and `mergetray hook …`, sent to the running app.
pub(crate) fn run_command(
    args: &[String],
    identifier: &str,
    database: &str,
) -> Result<String, String> {
    let socket = socket_path(identifier, database, "control.sock")?;
    mergetray_core::links::run_command(args, &socket, &mut std::io::stdin())
}
