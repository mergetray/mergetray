//! Undocked panels. The stream dock undocks a panel with
//! `window.open("/popout.html")`; the panel moves into that window and keeps
//! running on the main window's JavaScript, so it needs no permissions of its
//! own. Every other `window.open` is refused, as it was before.

use std::sync::atomic::{AtomicU64, Ordering};

use mergetray_core::error::ApiError;
use serde::Serialize;
use tauri::webview::{NewWindowFeatures, NewWindowResponse, Url};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};

/// The page the dock opens; it lives in the interface's `public` folder.
const PAGE: &str = "/popout.html";
const LABEL_PREFIX: &str = "panel-";
static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// Undocked panel windows open where the dock asks, so they aren't restored.
pub(crate) fn is_panel_window(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port() == b.port()
}

/// The query's `left` and `top`, in logical pixels: from the content of the
/// window named by `from`, or from the screen's top left without one.
fn requested_spot(url: &Url) -> Option<(Option<String>, f64, f64)> {
    let mut from = None;
    let mut left = None;
    let mut top = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "from" => from = Some(value.into_owned()),
            "left" => left = value.parse::<f64>().ok(),
            "top" => top = value.parse::<f64>().ok(),
            _ => {}
        }
    }
    Some((from, left?, top?))
}

/// The window's id: the one the dock chose, so the interface can name the
/// window (to place Build & Preview's view in it), or a new one.
fn window_id(url: &Url) -> String {
    url.query_pairs()
        .find(|(key, _)| key == "window")
        .map(|(_, id)| id.into_owned())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 64
                && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        .unwrap_or_else(|| NEXT_WINDOW.fetch_add(1, Ordering::Relaxed).to_string())
}

/// The screen position for the panel's window: where the panel was, so it
/// opens on the same display, or where it was dropped on the desktop.
/// `WebKit` reports the `window.open` position bottom-up on macOS, so it isn't
/// used.
fn requested_position(app: &AppHandle, url: &Url) -> Option<(f64, f64)> {
    let (from, left, top) = requested_spot(url)?;
    let Some(from) = from else {
        return Some((left, top));
    };
    let window = app.get_window(&from)?;
    let scale = window.scale_factor().ok()?;
    let origin = window.inner_position().ok()?.to_logical::<f64>(scale);
    Some((origin.x + left, origin.y + top))
}

/// A display's area in logical points, measured top-down from the main
/// display's top left, like window positions.
#[derive(Debug, Clone, Copy)]
struct Display {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// Whether a window whose content starts at `left`, `top` would have the
/// start of its title bar on one of `displays`, so it can be grabbed. On
/// macOS the title bar sits above the content (about 28 points tall).
fn title_bar_on_a_display(left: f64, top: f64, displays: &[Display]) -> bool {
    // Past the traffic lights, and halfway up the title bar.
    let x = left + 80.0;
    let y = top - 14.0;
    displays.iter().any(|display| {
        let inside_x = x >= display.left && x < display.left + display.width;
        let inside_y = y >= display.top && y < display.top + display.height;
        inside_x && inside_y
    })
}

fn displays(app: &AppHandle) -> Vec<Display> {
    let monitors = match app.available_monitors() {
        Ok(monitors) => monitors,
        Err(error) => {
            tracing::warn!(%error, "couldn't list displays");
            return Vec::new();
        }
    };
    monitors
        .iter()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let position = monitor.position().to_logical::<f64>(scale);
            let size = monitor.size().to_logical::<f64>(scale);
            Display {
                left: position.x,
                top: position.y,
                width: size.width,
                height: size.height,
            }
        })
        .collect()
}

/// Where an undocked panel window is: the top left of its **content**, below
/// the title bar, in logical points from the main display's top left. That's
/// the point `WebviewWindowBuilder::position` places on macOS, so a window
/// opened with this `left` and `top` lands where it was; the outer position
/// would move it down by the title bar's height on every relaunch. The
/// interface saves this with the layout; `window.screenX` and `screenY` can't
/// be used, since `WebKit` measures them bottom-up on macOS.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PanelWindowPlace {
    left: f64,
    top: f64,
}

/// Emitted when an undocked panel window moves or changes size, so the
/// interface always has its current place to save, even if it never loses
/// focus before the app quits.
const MOVED_EVENT: &str = "mergetray://panel-window-moved";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PanelWindowMoved {
    label: String,
    place: PanelWindowPlace,
}

fn place_of(window: &Window) -> tauri::Result<PanelWindowPlace> {
    let scale = window.scale_factor()?;
    let origin = window.inner_position()?.to_logical::<f64>(scale);
    Ok(PanelWindowPlace {
        left: origin.x,
        top: origin.y,
    })
}

/// Where the undocked panel window `label` is, if it's open.
#[tauri::command]
pub(crate) async fn panel_window_place(
    app: AppHandle,
    label: String,
) -> Result<Option<PanelWindowPlace>, ApiError> {
    if !is_panel_window(&label) {
        return Err(ApiError::internal(format!("{label} isn't a panel window")));
    }
    let Some(window) = app.get_window(&label) else {
        return Ok(None);
    };
    place_of(&window)
        .map(Some)
        .map_err(|error| ApiError::internal(format!("Couldn't find the window: {error}")))
}

/// Tells the interface where the panel window `label` is now.
fn report_place(app: &AppHandle, label: &str) {
    let Some(window) = app.get_window(label) else {
        return;
    };
    let place = match place_of(&window) {
        Ok(place) => place,
        Err(error) => {
            tracing::warn!(%error, "couldn't find an undocked window's place");
            return;
        }
    };
    let moved = PanelWindowMoved {
        label: label.to_owned(),
        place,
    };
    if let Err(error) = app.emit(MOVED_EVENT, moved) {
        tracing::warn!(%error, "couldn't report an undocked window's place");
    }
}

/// Which of the app's windows is under the pointer, and where in it, in
/// logical pixels from its content. Without one, `x` and `y` are the pointer's
/// place on the screen.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PointerSpot {
    window: Option<String>,
    x: f64,
    y: f64,
}

/// Where a panel dragged out of its window was let go. Panel windows are
/// checked before the main window, since they float over it.
#[tauri::command]
pub(crate) async fn window_under_pointer(app: AppHandle) -> Result<PointerSpot, ApiError> {
    let failed =
        |error: tauri::Error| ApiError::internal(format!("Couldn't find the pointer: {error}"));
    let cursor = app.cursor_position().map_err(failed)?;
    // Windows, not webview windows: a window holding the Build & Preview
    // view has two webviews, and Tauri doesn't count it as a webview window.
    let mut windows: Vec<_> = app
        .windows()
        .into_iter()
        .filter(|(label, _)| label == "main" || is_panel_window(label))
        .collect();
    windows.sort_by_key(|(label, _)| label == "main");
    for (label, window) in windows {
        if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true) {
            continue;
        }
        let origin = window.inner_position().map_err(failed)?;
        let size = window.inner_size().map_err(failed)?;
        let x = cursor.x - f64::from(origin.x);
        let y = cursor.y - f64::from(origin.y);
        if x >= 0.0 && y >= 0.0 && x < f64::from(size.width) && y < f64::from(size.height) {
            let scale = window.scale_factor().map_err(failed)?;
            return Ok(PointerSpot {
                window: Some(label),
                x: x / scale,
                y: y / scale,
            });
        }
    }
    let scale = app
        .monitor_from_point(cursor.x, cursor.y)
        .map_err(failed)?
        .map_or(1.0, |monitor| monitor.scale_factor());
    Ok(PointerSpot {
        window: None,
        x: cursor.x / scale,
        y: cursor.y / scale,
    })
}

/// Closes an undocked panel window. `window.close()` from the main window,
/// which opened it, doesn't close the native window.
#[tauri::command]
pub(crate) async fn close_panel_window(app: AppHandle, label: String) -> Result<(), ApiError> {
    if !is_panel_window(&label) {
        return Err(ApiError::internal(format!("{label} isn't a panel window")));
    }
    let Some(window) = app.get_window(&label) else {
        return Ok(());
    };
    window
        .close()
        .map_err(|error| ApiError::internal(format!("Couldn't close the window: {error}")))
}

/// Answers a `window.open` from the main window.
pub(crate) fn open(
    app: &AppHandle,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<tauri::Wry> {
    // The main window's own page, which the Build & Preview view shares the
    // window with.
    let Some(main) = app.get_webview("main") else {
        return NewWindowResponse::Deny;
    };
    let same_page = url.path() == PAGE && main.url().is_ok_and(|from| same_origin(&from, &url));
    if !same_page {
        tracing::warn!(%url, "refused to open a window");
        return NewWindowResponse::Deny;
    }
    // A saved place on a display that's gone opens at the default place
    // instead, rather than off the screen.
    let position = requested_position(app, &url)
        .filter(|&(x, y)| title_bar_on_a_display(x, y, &displays(app)));
    let label = format!("{LABEL_PREFIX}{}", window_id(&url));
    let mut builder = WebviewWindowBuilder::new(app, label.clone(), WebviewUrl::External(url))
        .window_features(features);
    if let Some((x, y)) = position {
        builder = builder.position(x, y);
    }
    // No title: the window's tabs say what's in it.
    let built = builder.title("").build();
    match built {
        Ok(window) => {
            let app = app.clone();
            window.on_window_event(move |event| {
                if matches!(event, WindowEvent::CloseRequested { .. }) {
                    if let Some(window) = app.get_window(&label) {
                        crate::preview_view::rescue_from(&window);
                    }
                } else if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
                    // Resizing from the top or left edge moves the content too.
                    report_place(&app, &label);
                }
            });
            NewWindowResponse::Create { window }
        }
        Err(error) => {
            tracing::warn!(%error, "could not open an undocked panel");
            NewWindowResponse::Deny
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Display, title_bar_on_a_display};

    const LAPTOP: Display = Display {
        left: 0.0,
        top: 0.0,
        width: 1512.0,
        height: 982.0,
    };
    // An external display above and to the right of the laptop's.
    const EXTERNAL: Display = Display {
        left: 1512.0,
        top: -1440.0,
        width: 2560.0,
        height: 1440.0,
    };

    #[test]
    fn a_window_on_any_display_keeps_its_place() {
        assert!(title_bar_on_a_display(100.0, 100.0, &[LAPTOP, EXTERNAL]));
        assert!(title_bar_on_a_display(2000.0, -1200.0, &[LAPTOP, EXTERNAL]));
        // Hanging off the left edge, with its title bar still showing.
        assert!(title_bar_on_a_display(-60.0, 300.0, &[LAPTOP]));
    }

    #[test]
    fn a_window_off_every_display_loses_its_place() {
        // The external display was unplugged.
        assert!(!title_bar_on_a_display(2000.0, -1200.0, &[LAPTOP]));
        // Below the bottom of the screen.
        assert!(!title_bar_on_a_display(100.0, 1000.0, &[LAPTOP]));
        assert!(!title_bar_on_a_display(100.0, 100.0, &[]));
    }

    #[test]
    fn the_title_bar_sits_above_the_content() {
        // `top` is where the content starts, so the title bar is above it.
        // Content right at the bottom edge still shows its title bar.
        assert!(title_bar_on_a_display(100.0, 980.0, &[LAPTOP]));
        // Content at the top edge would put the title bar off the screen.
        assert!(!title_bar_on_a_display(100.0, 5.0, &[LAPTOP]));
    }
}
