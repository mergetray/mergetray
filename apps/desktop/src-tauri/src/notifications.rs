//! System notifications: a chime and a banner when a stream starts to need
//! you. Clicking one brings the window forward and opens that stream.
//!
//! The core decides which streams newly need you ([`NeedsYouWatch`]); this
//! module only looks after every state change and talks to macOS.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use mac_notification_sys::{Notification, NotificationResponse};
use mergetray_core::Core;
use mergetray_core::ids::StreamId;
use mergetray_core::links::OpenTarget;
use mergetray_core::notifications::{NeedsYou, NeedsYouWatch, needs_you_count};
use tauri::{AppHandle, Listener, Manager};

use crate::commands::{ACTION_DISPATCHED, STATE_CHANGED};

/// A burst of changes (an agent finishing, a sync) settles before looking.
const SETTLE: Duration = Duration::from_millis(500);
/// Looks this often even without a change, since a timed snooze expires
/// without one.
const RECHECK: Duration = Duration::from_secs(60);
/// More arrivals than this at once become a single notification.
const MAX_SEPARATE: usize = 3;
/// How many posted notifications may wait for a click at once. Waiting costs
/// the main thread: for each one, `mac_notification_sys` polls the
/// notification center twice a second with a synchronous XPC call, until the
/// banner is clicked or cleared from Notification Center, which can be never.
/// Dozens of them left the window unusable. Past this many, a notification is
/// posted without waiting; clicking it still brings MergeTray forward.
const MAX_WAITING: usize = 3;

/// Notifications currently waiting for a click.
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// Starts watching. The first look only sets the baseline, so streams already
/// waiting at launch aren't announced.
pub(crate) fn start(core: Arc<Core>, handle: AppHandle) {
    // Notifications are posted as this app, so they carry its name and icon.
    if let Err(error) = mac_notification_sys::set_application(&handle.config().identifier) {
        tracing::warn!(%error, "notifications may not show as MergeTray");
    }
    let (changed_tx, changed_rx) = mpsc::channel::<()>();
    let dispatched_tx = changed_tx.clone();
    let _listener = handle.listen_any(STATE_CHANGED, move |_event| {
        let _sent = changed_tx.send(());
    });
    let _dispatched = handle.listen_any(ACTION_DISPATCHED, move |_event| {
        let _sent = dispatched_tx.send(());
    });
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
                                if !arrivals.is_empty()
                                    && (settings.notify_when_focused || !window_focused(&handle))
                                {
                                    announce(&handle, arrivals, settings.notification_sound);
                                }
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

fn announce(handle: &AppHandle, arrivals: Vec<NeedsYou>, sound: bool) {
    if arrivals.len() > MAX_SEPARATE {
        let titles: Vec<&str> = arrivals.iter().map(|a| a.title.as_str()).collect();
        post(
            handle.clone(),
            format!("{} streams need you", arrivals.len()),
            titles.join(", "),
            None,
            sound,
        );
        return;
    }
    for arrival in arrivals {
        post(
            handle.clone(),
            arrival.title,
            arrival.next_action,
            Some(arrival.stream_id),
            sound,
        );
    }
}

/// Posts one notification. Up to [`MAX_WAITING`] of them wait for a click
/// (or for the person to clear it), each on its own thread, so the click can
/// open the stream. The rest are fire-and-forget.
fn post(handle: AppHandle, title: String, message: String, stream: Option<StreamId>, sound: bool) {
    let wait = reserve_wait();
    let spawned = std::thread::Builder::new()
        .name("notification".to_owned())
        .spawn(move || {
            let mut notification = Notification::new();
            let _configured = notification
                .title(&title)
                .message(&message)
                .wait_for_click(wait);
            if sound {
                let _configured = notification.default_sound();
            }
            let response = notification.send();
            if wait {
                let _previous = WAITING.fetch_sub(1, Ordering::SeqCst);
            }
            match response {
                Ok(NotificationResponse::Click | NotificationResponse::ActionButton(_)) => {
                    open(&handle, stream);
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "could not post a notification"),
            }
        });
    if let Err(error) = spawned {
        if wait {
            let _previous = WAITING.fetch_sub(1, Ordering::SeqCst);
        }
        tracing::warn!(%error, "could not post a notification");
    }
}

/// Takes a waiting slot if one is free.
fn reserve_wait() -> bool {
    WAITING
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |waiting| {
            (waiting < MAX_WAITING).then_some(waiting + 1)
        })
        .is_ok()
}

fn open(handle: &AppHandle, stream: Option<StreamId>) {
    match stream {
        Some(stream_id) => crate::links::open(handle, OpenTarget::Stream { stream_id }),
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
