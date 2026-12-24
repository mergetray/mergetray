//! App-wide page zoom: View → Actual Size (⌘0), Zoom In (⌘= or ⌘+), Zoom Out (⌘-).
//!
//! One level for the whole app, applied as `WKWebView` page zoom to the main
//! window and every undocked panel's window, never to the Design preview,
//! which shows the person's own site. It's a per-device interface
//! preference, saved in a small file beside the window state, not core state.
//!
//! The interface measures in CSS pixels, which page zoom scales, so the
//! places where it trades positions and sizes with Rust convert with
//! [`current`].

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mergetray_core::error::ApiError;
use serde::Deserialize;
use tauri::menu::{MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Webview};

/// Emitted with the new level whenever it changes.
pub(crate) const EVENT: &str = "mergetray://zoom";

const ACTUAL_SIZE: &str = "zoom-actual-size";
const ZOOM_IN: &str = "zoom-in";
const ZOOM_OUT: &str = "zoom-out";

/// The saved level, beside the window plugin's `.window-state.json`.
const FILE: &str = ".zoom-level";

/// The levels ⌘+ and ⌘- step through. Below 75% the title row gets too short
/// for the macOS window buttons, which don't scale.
const LEVELS: [f64; 9] = [0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
const ACTUAL: f64 = 1.0;
/// Close enough to a level to count as it.
const NEAR: f64 = 0.001;

/// One change to the zoom level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Step {
    In,
    Out,
    Reset,
}

/// The level after `step` from `level`. Stops at the smallest and largest.
fn stepped(level: f64, step: Step) -> f64 {
    match step {
        Step::Reset => ACTUAL,
        Step::In => LEVELS
            .iter()
            .copied()
            .find(|&next| next > level + NEAR)
            .unwrap_or(level),
        Step::Out => LEVELS
            .iter()
            .rev()
            .copied()
            .find(|&next| next < level - NEAR)
            .unwrap_or(level),
    }
}

/// A saved level, or actual size when the file is missing, garbled, or
/// holds a level that isn't one of ours.
fn parse_saved(text: Option<&str>) -> f64 {
    text.and_then(|text| text.trim().parse::<f64>().ok())
        .and_then(|saved| {
            LEVELS
                .iter()
                .copied()
                .find(|&level| (level - saved).abs() < NEAR)
        })
        .unwrap_or(ACTUAL)
}

/// The app's zoom level, and where it's saved.
pub(crate) struct Zoom {
    level: Mutex<f64>,
    file: Option<PathBuf>,
}

impl Zoom {
    /// Reads the saved level from `dir`, or starts at actual size.
    pub(crate) fn load(dir: Option<&Path>) -> Self {
        let file = dir.map(|dir| dir.join(FILE));
        let text = file
            .as_deref()
            .and_then(|file| std::fs::read_to_string(file).ok());
        Self {
            level: Mutex::new(parse_saved(text.as_deref())),
            file,
        }
    }

    pub(crate) fn level(&self) -> f64 {
        self.level.lock().map_or(ACTUAL, |level| *level)
    }

    /// Applies `step` and saves the result. Returns the new level, or `None`
    /// when it didn't change.
    fn step(&self, step: Step) -> Option<f64> {
        let mut level = self.level.lock().ok()?;
        let next = stepped(*level, step);
        if (next - *level).abs() < NEAR {
            return None;
        }
        *level = next;
        drop(level);
        self.save(next);
        Some(next)
    }

    fn save(&self, level: f64) {
        let Some(file) = &self.file else {
            return;
        };
        // Nothing else creates the config folder until the window plugin
        // saves on exit, so on a fresh profile it may not exist yet.
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, level.to_string()));
        if let Err(error) = written {
            tracing::warn!(%error, "could not save the zoom level");
        }
    }
}

/// Whether the webview labelled `label` shows the app's own interface.
fn is_app_view(label: &str) -> bool {
    label == "main" || crate::panel_window::is_panel_window(label)
}

/// The app's zoom level: how many points one CSS pixel takes up.
pub(crate) fn current(app: &AppHandle) -> f64 {
    app.try_state::<Zoom>().map_or(ACTUAL, |zoom| zoom.level())
}

/// A script that sets the interface's `--app-zoom` to `level` before the page
/// runs, so the room kept for the window buttons is right from the first
/// frame instead of jumping once the interface asks for the level.
pub(crate) fn style_script(level: f64) -> String {
    let level = if level.is_finite() { level } else { ACTUAL };
    format!("document.documentElement.style.setProperty(\"--app-zoom\", \"{level}\");")
}

/// Zooms one of the app's own web views to the current level.
pub(crate) fn apply_to(app: &AppHandle, webview: &Webview) {
    if let Err(error) = webview.set_zoom(current(app)) {
        tracing::warn!(%error, "could not zoom a window");
    }
}

/// Changes the app's zoom level and zooms every window to it.
pub(crate) fn step(app: &AppHandle, step: Step) {
    let Some(level) = app.try_state::<Zoom>().and_then(|zoom| zoom.step(step)) else {
        return;
    };
    for (label, webview) in app.webviews() {
        if is_app_view(&label) {
            apply_to(app, &webview);
        }
    }
    if let Err(error) = app.emit(EVENT, level) {
        tracing::warn!(%error, "could not tell the interface the zoom level");
    }
}

/// Adds the zoom items to `view`, at its top: the open stream's panel
/// entries go above them.
pub(crate) fn add_to_menu(handle: &AppHandle, view: &Submenu<tauri::Wry>) -> tauri::Result<()> {
    // ⌘+ zooms in too. Menu shortcuts name physical keys and `+` isn't one,
    // so the interface catches ⌘+ (`lib/zoom.ts`).
    let items = [
        (ACTUAL_SIZE, "Actual Size", "Cmd+0"),
        (ZOOM_IN, "Zoom In", "Cmd+="),
        (ZOOM_OUT, "Zoom Out", "Cmd+-"),
    ];
    for (index, (id, label, accelerator)) in items.into_iter().enumerate() {
        let item = MenuItem::with_id(handle, id, label, true, Some(accelerator))?;
        view.insert(&item, index)?;
    }
    view.insert(&PredefinedMenuItem::separator(handle)?, items.len())?;
    Ok(())
}

/// The zoom step a menu item asks for, if it's one of ours.
pub(crate) fn menu_step(menu_id: &str) -> Option<Step> {
    match menu_id {
        ACTUAL_SIZE => Some(Step::Reset),
        ZOOM_IN => Some(Step::In),
        ZOOM_OUT => Some(Step::Out),
        _ => None,
    }
}

/// The app's zoom level, for the interface's layout around the window buttons.
#[tauri::command]
pub(crate) async fn interface_zoom(app: AppHandle) -> Result<f64, ApiError> {
    Ok(current(&app))
}

/// Zooms in, out, or back to actual size, as the View menu does.
#[tauri::command]
pub(crate) async fn zoom_step(app: AppHandle, step: Step) -> Result<(), ApiError> {
    self::step(&app, step);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        ACTUAL, LEVELS, Step, Zoom, is_app_view, menu_step, parse_saved, stepped, style_script,
    };

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn steps_through_the_levels() {
        assert!(near(stepped(1.0, Step::In), 1.1));
        assert!(near(stepped(1.1, Step::In), 1.25));
        assert!(near(stepped(1.0, Step::Out), 0.9));
        assert!(near(stepped(0.9, Step::Out), 0.8));
    }

    #[test]
    fn stops_at_the_smallest_and_largest() {
        assert!(near(stepped(2.0, Step::In), 2.0));
        assert!(near(stepped(0.75, Step::Out), 0.75));
        assert!(LEVELS.iter().all(|level| (0.75..=2.0).contains(level)));
    }

    #[test]
    fn a_level_between_steps_moves_to_the_next_one() {
        assert!(near(stepped(1.05, Step::In), 1.1));
        assert!(near(stepped(1.05, Step::Out), 1.0));
    }

    #[test]
    fn reset_goes_back_to_actual_size() {
        assert!(near(stepped(1.75, Step::Reset), ACTUAL));
        assert!(near(stepped(0.75, Step::Reset), ACTUAL));
    }

    #[test]
    fn reads_a_saved_level() {
        assert!(near(parse_saved(Some("1.25")), 1.25));
        assert!(near(parse_saved(Some(" 0.9\n")), 0.9));
    }

    #[test]
    fn a_missing_or_garbled_file_is_actual_size() {
        assert!(near(parse_saved(None), ACTUAL));
        assert!(near(parse_saved(Some("")), ACTUAL));
        assert!(near(parse_saved(Some("big")), ACTUAL));
        assert!(near(parse_saved(Some("NaN")), ACTUAL));
        // Not one of the levels, so it can't be stepped from cleanly.
        assert!(near(parse_saved(Some("0.1")), ACTUAL));
        assert!(near(parse_saved(Some("7")), ACTUAL));
    }

    #[test]
    fn saves_each_change_and_reads_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let zoom = Zoom::load(Some(dir.path()));
        assert!(near(zoom.level(), ACTUAL));
        assert_eq!(zoom.step(Step::In), Some(1.1));
        assert_eq!(zoom.step(Step::In), Some(1.25));
        assert!(near(Zoom::load(Some(dir.path())).level(), 1.25));
        assert_eq!(zoom.step(Step::Reset), Some(ACTUAL));
        assert!(near(Zoom::load(Some(dir.path())).level(), ACTUAL));
    }

    #[test]
    fn saves_into_a_folder_that_does_not_exist_yet() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("not-yet").join("config");
        let zoom = Zoom::load(Some(&dir));
        assert_eq!(zoom.step(Step::Out), Some(0.9));
        assert!(near(Zoom::load(Some(&dir)).level(), 0.9));
    }

    #[test]
    fn a_step_that_changes_nothing_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let zoom = Zoom::load(Some(dir.path()));
        assert_eq!(zoom.step(Step::Reset), None);
        for _ in 0..LEVELS.len() {
            let _level = zoom.step(Step::In);
        }
        assert_eq!(zoom.step(Step::In), None);
    }

    #[test]
    fn the_style_script_sets_the_level_before_the_page_runs() {
        assert_eq!(
            style_script(1.25),
            "document.documentElement.style.setProperty(\"--app-zoom\", \"1.25\");"
        );
        assert!(style_script(1.0).contains("\"1\""));
        assert!(style_script(f64::NAN).contains("\"1\""));
    }

    #[test]
    fn zooms_only_the_apps_own_views() {
        assert!(is_app_view("main"));
        assert!(is_app_view("panel-3"));
        assert!(!is_app_view("preview"));
    }

    #[test]
    fn maps_menu_items_to_steps() {
        assert_eq!(menu_step("zoom-in"), Some(Step::In));
        assert_eq!(menu_step("zoom-out"), Some(Step::Out));
        assert_eq!(menu_step("zoom-actual-size"), Some(Step::Reset));
        assert_eq!(menu_step("view-tool:x"), None);
    }
}
