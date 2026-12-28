//! Keeps the main window's saved place current while it moves.
//!
//! The window-state plugin writes its file only on quit, and the app adds a
//! save on blur. A dev rebuild kills the process without either, so a window
//! moved while it kept focus reopened where it was before. Saving shortly
//! after it stops moving or resizing keeps the file current.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use tauri::{Manager, Window, WindowEvent};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

/// Debug builds keep their own saved place, so the dev app and the installed
/// app (same bundle identifier, same config folder) don't move each other.
pub(crate) const STATE_FILE: &str = if cfg!(debug_assertions) {
    ".window-state-dev.json"
} else {
    tauri_plugin_window_state::DEFAULT_FILENAME
};

/// How long the window must sit still before its place is written.
const SETTLE: Duration = Duration::from_millis(500);

/// The window whose place is restored; undocked panels place themselves.
const MAIN_WINDOW: &str = "main";

/// Wakes a worker that runs its action once pokes stop for `delay`.
pub(crate) struct Debounced(Sender<()>);

impl Debounced {
    pub(crate) fn poke(&self) {
        // The worker only stops after this sender is gone.
        let _sent = self.0.send(());
    }
}

/// Starts the worker. A poke still pending when the [`Debounced`] is dropped
/// runs right away.
pub(crate) fn debounced(delay: Duration, mut action: impl FnMut() + Send + 'static) -> Debounced {
    let (poke, pokes) = mpsc::channel();
    let _worker = std::thread::spawn(move || {
        while pokes.recv().is_ok() {
            loop {
                match pokes.recv_timeout(delay) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => {
                        action();
                        break;
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        action();
                        return;
                    }
                }
            }
        }
    });
    Debounced(poke)
}

/// The saver for the app's windows, kept in Tauri state.
pub(crate) struct WindowPlaceSaver(Debounced);

impl WindowPlaceSaver {
    /// Only the wait runs on the worker; the save itself is sent to the main
    /// thread. The plugin holds its cache lock while it reads each window, and
    /// off the main thread those reads wait on the event loop, so a save here
    /// could deadlock against the blur, move, or exit saves that run there.
    pub(crate) fn new(app: &tauri::AppHandle) -> Self {
        let app = app.clone();
        Self(debounced(SETTLE, move || {
            let main_app = app.clone();
            if let Err(error) = app.run_on_main_thread(move || save(&main_app)) {
                tracing::warn!(%error, "could not schedule the window position save");
            }
        }))
    }
}

/// Saves the window state now, logging rather than failing.
pub(crate) fn save(app: &tauri::AppHandle) {
    if let Err(error) = app.save_window_state(StateFlags::all()) {
        tracing::warn!(%error, "could not save the window position");
    }
}

/// Saves when the main window loses focus, and shortly after it stops moving
/// or resizing.
pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    if matches!(event, WindowEvent::Focused(false)) {
        save(window.app_handle());
    } else if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_))
        && window.label() == MAIN_WINDOW
        && let Some(saver) = window.try_state::<WindowPlaceSaver>()
    {
        saver.0.poke();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::debounced;

    const DELAY: Duration = Duration::from_millis(50);
    const WAIT: Duration = Duration::from_secs(2);

    #[test]
    fn a_burst_of_moves_saves_once_after_it_settles() {
        let (on_save, saves) = mpsc::channel();
        let poke = debounced(DELAY, move || {
            let _sent = on_save.send(());
        });
        for _ in 0..20 {
            poke.poke();
        }
        assert_eq!(saves.recv_timeout(WAIT), Ok(()));
        assert!(saves.recv_timeout(DELAY * 4).is_err());
    }

    #[test]
    fn separate_bursts_save_separately() {
        let (on_save, saves) = mpsc::channel();
        let poke = debounced(DELAY, move || {
            let _sent = on_save.send(());
        });
        poke.poke();
        assert_eq!(saves.recv_timeout(WAIT), Ok(()));
        poke.poke();
        assert_eq!(saves.recv_timeout(WAIT), Ok(()));
    }

    #[test]
    fn nothing_saves_without_a_move() {
        let (on_save, saves) = mpsc::channel();
        let _poke = debounced(DELAY, move || {
            let _sent = on_save.send(());
        });
        assert!(saves.recv_timeout(DELAY * 4).is_err());
    }

    #[test]
    fn dropping_saves_a_pending_move() {
        let (on_save, saves) = mpsc::channel();
        let poke = debounced(Duration::from_secs(60), move || {
            let _sent = on_save.send(());
        });
        poke.poke();
        drop(poke);
        assert_eq!(saves.recv_timeout(WAIT), Ok(()));
    }
}
