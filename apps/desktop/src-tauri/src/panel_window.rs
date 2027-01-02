//! Undocked panels. The stream dock undocks a panel with
//! `window.open("/popout.html")`; the panel moves into that window and keeps
//! running on the main window's JavaScript. `WebKit` gives the window the
//! main window's webview configuration, so any IPC from its page comes from
//! `main`: its drawn title bar moves and zooms it through
//! [`start_panel_window_drag`] and [`toggle_panel_window_zoom`], which name
//! the window by label, not through `data-tauri-drag-region`. Every other
//! `window.open` is refused, as it was before.

use std::sync::atomic::{AtomicU64, Ordering};

use mergetray_core::error::ApiError;
use serde::Serialize;
use tauri::utils::config::WindowConfig;
use tauri::webview::{NewWindowFeatures, NewWindowResponse, Url};
use tauri::{
    AppHandle, Emitter, Manager, TitleBarStyle, WebviewUrl, WebviewWindowBuilder, Window,
    WindowEvent,
};

/// The page the dock opens; it lives in the interface's `public` folder.
const PAGE: &str = "/popout.html";
const LABEL_PREFIX: &str = "panel-";
static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// The smallest usable panel window's content, in points. The interface holds
/// windows to the same minimum (`lib/panelWindows.ts`).
const MIN_WIDTH: f64 = 240.0;
const MIN_HEIGHT: f64 = 160.0;
/// The size a window opens at when the one asked for is missing or too small.
const DEFAULT_WIDTH: f64 = 640.0;
const DEFAULT_HEIGHT: f64 = 480.0;
/// How much of a window has to be on one display to count as usable.
const VISIBLE_WIDTH: f64 = 160.0;
const VISIBLE_HEIGHT: f64 = 80.0;

/// Whether a window whose content is `width` by `height` points can be used.
fn usable_size(width: f64, height: f64) -> bool {
    width.is_finite() && height.is_finite() && width >= MIN_WIDTH && height >= MIN_HEIGHT
}

/// The content size to open a window at: the one asked for, or the default
/// when it's missing or too small to use (a panel that was hidden or
/// collapsed when it was undocked, or a window saved with no size).
fn panel_size(requested: Option<(f64, f64)>) -> (f64, f64) {
    requested
        .filter(|&(width, height)| usable_size(width, height))
        .unwrap_or((DEFAULT_WIDTH, DEFAULT_HEIGHT))
}

/// Undocked panel windows open where the dock asks, so they aren't restored.
pub(crate) fn is_panel_window(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port() == b.port()
}

/// What a `window.open` from the dock asks for, in points.
#[derive(Debug, Default)]
struct Requested {
    /// The window `spot` is measured from, or the screen without one.
    from: Option<String>,
    /// The content's top left: from `from`'s content, or the screen's top left.
    spot: Option<(f64, f64)>,
    /// The content's size.
    size: Option<(f64, f64)>,
}

/// Reads the query's `from`, `left`, and `top`, and the features' size,
/// converting to points at the app's `zoom`. `units=page` marks the size as
/// measured in the page (a panel being undocked), where CSS pixels scale with
/// the zoom; so is a spot inside `from`. A spot on the screen came from
/// [`window_under_pointer`] or a saved place, and a saved size from
/// [`place_of`], so those are points already.
fn requested(url: &Url, size: Option<(f64, f64)>, zoom: f64) -> Requested {
    let mut asked = Requested::default();
    let mut left = None;
    let mut top = None;
    let mut in_page = false;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "from" => asked.from = Some(value.into_owned()),
            "left" => left = value.parse::<f64>().ok(),
            "top" => top = value.parse::<f64>().ok(),
            "units" => in_page = value == "page",
            _ => {}
        }
    }
    let spot_scale = if asked.from.is_some() { zoom } else { 1.0 };
    asked.spot = left
        .zip(top)
        .map(|(left, top)| (left * spot_scale, top * spot_scale));
    let size_scale = if in_page { zoom } else { 1.0 };
    asked.size = size.map(|(width, height)| (width * size_scale, height * size_scale));
    asked
}

/// The window's id: the one the dock chose, so the interface can name the
/// window (to place Design's view in it), or a new one.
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
fn requested_position(app: &AppHandle, asked: &Requested) -> Option<(f64, f64)> {
    let (left, top) = asked.spot?;
    let Some(from) = &asked.from else {
        return Some((left, top));
    };
    let window = app.get_window(from)?;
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

/// Whether a window whose top left is at `left`, `top` would have the start
/// of its title bar on one of `displays`, so it can be grabbed. The page
/// draws the title bar across the window's top, like the main window's.
fn title_bar_on_a_display(left: f64, top: f64, displays: &[Display]) -> bool {
    // Past the traffic lights, and partway down the title bar.
    let x = left + 80.0;
    let y = top + 14.0;
    displays.iter().any(|display| {
        let inside_x = x >= display.left && x < display.left + display.width;
        let inside_y = y >= display.top && y < display.top + display.height;
        inside_x && inside_y
    })
}

/// Whether a window whose top left is at `left`, `top` and is `width` by
/// `height` can be grabbed and used: the start of its title bar is on a
/// display, and so is a usable part of it.
fn usable_on_a_display(left: f64, top: f64, width: f64, height: f64, displays: &[Display]) -> bool {
    if !usable_size(width, height) || !title_bar_on_a_display(left, top, displays) {
        return false;
    }
    let (window_left, window_right) = (left, left + width);
    let (window_top, window_bottom) = (top, top + height);
    displays.iter().any(|display| {
        let across = window_right.min(display.left + display.width) - window_left.max(display.left);
        let down = window_bottom.min(display.top + display.height) - window_top.max(display.top);
        across >= VISIBLE_WIDTH && down >= VISIBLE_HEIGHT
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

/// Where an undocked panel window is: the top left of its content, in
/// logical points from the main display's top left. The content fills the
/// whole window, title bar included (`titleBarStyle: Overlay`), so this is
/// also the window's top left, the point `WebviewWindowBuilder::position`
/// places, and a window opened with this `left` and `top` lands where it was.
/// The interface saves this with the layout; `window.screenX` and `screenY`
/// can't be used, since `WebKit` measures them bottom-up on macOS. `width` and
/// `height` are the content's size in points, or the default size while the
/// window is too small to use.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PanelWindowPlace {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// A window's place. The position is always kept, since it's correct even
/// when the size isn't, but a size too small to use is replaced with the
/// default, so a window with no size never reopens invisible.
fn place_from(left: f64, top: f64, width: f64, height: f64) -> PanelWindowPlace {
    let (width, height) = panel_size(Some((width, height)));
    PanelWindowPlace {
        left,
        top,
        width,
        height,
    }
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

/// The window's place, with the default size while it's too small to use.
fn place_of(window: &Window) -> tauri::Result<PanelWindowPlace> {
    let scale = window.scale_factor()?;
    let origin = window.inner_position()?.to_logical::<f64>(scale);
    let size = window.inner_size()?.to_logical::<f64>(scale);
    Ok(place_from(origin.x, origin.y, size.width, size.height))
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

/// A spot `x`, `y` points into a window's content, in the CSS pixels of its
/// page at the app's `zoom`.
fn page_point(x: f64, y: f64, zoom: f64) -> (f64, f64) {
    (x / zoom, y / zoom)
}

/// Which of the app's windows is under the pointer, and where in it, in
/// CSS pixels from its page. Without one, `x` and `y` are the pointer's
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
    // Windows, not webview windows: a window holding the Design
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
            let (x, y) = page_point(x / scale, y / scale, crate::zoom::current(&app));
            return Ok(PointerSpot {
                window: Some(label),
                x,
                y,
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

/// Moves the undocked panel window `label` with the pointer, from its drawn
/// title bar. The page can't use `data-tauri-drag-region`: `WebKit` gives a
/// `window.open` window the opener's configuration, so its IPC comes from
/// `main` and would move the main window instead. The label names the window.
#[tauri::command]
pub(crate) async fn start_panel_window_drag(app: AppHandle, label: String) -> Result<(), ApiError> {
    let Some(window) = panel_window(&app, &label)? else {
        return Ok(());
    };
    window
        .start_dragging()
        .map_err(|error| ApiError::internal(format!("Couldn't move the window: {error}")))
}

/// Zooms or unzooms the undocked panel window `label`, as double-clicking a
/// title bar does.
#[tauri::command]
pub(crate) async fn toggle_panel_window_zoom(
    app: AppHandle,
    label: String,
) -> Result<(), ApiError> {
    let Some(window) = panel_window(&app, &label)? else {
        return Ok(());
    };
    let failed =
        |error: tauri::Error| ApiError::internal(format!("Couldn't zoom the window: {error}"));
    if window.is_maximized().map_err(failed)? {
        window.unmaximize().map_err(failed)
    } else {
        window.maximize().map_err(failed)
    }
}

/// The undocked panel window `label`, if it's open.
fn panel_window(app: &AppHandle, label: &str) -> Result<Option<Window>, ApiError> {
    if !is_panel_window(label) {
        return Err(ApiError::internal(format!("{label} isn't a panel window")));
    }
    Ok(app.get_window(label))
}

/// The window `label`'s setup from `tauri.conf.json`.
fn configured_window<'a>(app: &'a AppHandle, label: &str) -> Option<&'a WindowConfig> {
    app.config()
        .app
        .windows
        .iter()
        .find(|window| window.label == label)
}

/// A panel window's setup: `url` in a `width` by `height` window whose page
/// draws the same title bar as the main window, under window buttons that sit
/// where the main window's do (`trafficLightPosition` in `tauri.conf.json`).
/// The buttons are placed at the window level, so they stay put when the
/// window lays out again (on resize, or when Design's view moves in). Nothing
/// else of the main window's setup applies.
fn panel_window_config(
    main: Option<&WindowConfig>,
    label: &str,
    url: Url,
    (width, height): (f64, f64),
) -> WindowConfig {
    WindowConfig {
        label: label.to_owned(),
        url: WebviewUrl::External(url),
        width,
        height,
        min_width: Some(MIN_WIDTH),
        min_height: Some(MIN_HEIGHT),
        // No title: the window's tabs say what's in it.
        title: String::new(),
        title_bar_style: TitleBarStyle::Overlay,
        hidden_title: true,
        traffic_light_position: main.and_then(|main| main.traffic_light_position.clone()),
        ..WindowConfig::default()
    }
}

/// Answers a `window.open` from the main window.
pub(crate) fn open(
    app: &AppHandle,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<tauri::Wry> {
    // The main window's own page, which the Design view shares the
    // window with.
    let Some(main) = app.get_webview("main") else {
        return NewWindowResponse::Deny;
    };
    let same_page = url.path() == PAGE && main.url().is_ok_and(|from| same_origin(&from, &url));
    if !same_page {
        tracing::warn!(%url, "refused to open a window");
        return NewWindowResponse::Deny;
    }
    // A missing, empty, or tiny size (a panel hidden when it was undocked,
    // or a window saved with no size) opens at the default size instead, so
    // the window is never too small to see.
    let asked = requested(
        &url,
        features.size().map(|size| (size.width, size.height)),
        crate::zoom::current(app),
    );
    let (width, height) = panel_size(asked.size);
    // A saved place on a display that's gone, or with too little of the
    // window on a display, opens at the default place instead, rather than
    // off the screen.
    let position = requested_position(app, &asked)
        .filter(|&(x, y)| usable_on_a_display(x, y, width, height, &displays(app)));
    let label = format!("{LABEL_PREFIX}{}", window_id(&url));
    let config = panel_window_config(configured_window(app, "main"), &label, url, (width, height));
    let mut builder = match WebviewWindowBuilder::from_config(app, &config) {
        Ok(builder) => builder,
        Err(error) => {
            tracing::warn!(%error, "could not open an undocked panel");
            return NewWindowResponse::Deny;
        }
    };
    // After the features, so this size replaces theirs.
    builder = builder
        .window_features(features)
        // Undocked panels can show Dingus too.
        .on_web_resource_request(|request, response| {
            crate::skin_worker::add_policy(&request, response);
        })
        .inner_size(width, height)
        .min_inner_size(MIN_WIDTH, MIN_HEIGHT);
    if let Some((x, y)) = position {
        builder = builder.position(x, y);
    }
    let built = builder.build();
    match built {
        Ok(window) => {
            // At the app's zoom, like every other window.
            crate::zoom::apply_to(app, window.as_ref());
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
    use super::{
        DEFAULT_HEIGHT, DEFAULT_WIDTH, Display, MIN_HEIGHT, MIN_WIDTH, page_point, panel_size,
        panel_window_config, place_from, requested, title_bar_on_a_display, usable_on_a_display,
    };
    use tauri::utils::config::{LogicalPosition, WindowConfig};
    use tauri::{TitleBarStyle, Url, WebviewUrl};

    fn url(query: &str) -> Url {
        Url::parse(&format!("http://localhost:1420/popout.html?{query}")).unwrap()
    }

    fn main_window() -> WindowConfig {
        serde_json::from_str(
            r#"{
                "label": "main",
                "create": false,
                "title": "MergeTray",
                "width": 1320,
                "height": 860,
                "minWidth": 960,
                "minHeight": 600,
                "titleBarStyle": "Overlay",
                "hiddenTitle": true,
                "trafficLightPosition": { "x": 14, "y": 21 }
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn a_panel_window_keeps_its_buttons_where_the_main_windows_are() {
        let page = url("window=a");
        let config = panel_window_config(
            Some(&main_window()),
            "panel-a",
            page.clone(),
            (640.0, 480.0),
        );
        assert_eq!(config.label, "panel-a");
        assert_eq!(config.url, WebviewUrl::External(page));
        assert_eq!(config.title, "");
        assert_eq!(config.title_bar_style, TitleBarStyle::Overlay);
        assert!(config.hidden_title);
        // At the window level, so the buttons stay put when the window
        // lays out again.
        assert_eq!(
            config.traffic_light_position,
            Some(LogicalPosition { x: 14.0, y: 21.0 })
        );
        assert_eq!((config.width, config.height), (640.0, 480.0));
        assert_eq!(config.min_width, Some(MIN_WIDTH));
        assert_eq!(config.min_height, Some(MIN_HEIGHT));
        // Nothing else of the main window's comes along.
        assert!(config.create && config.visible && config.focus);
    }

    #[test]
    fn a_panel_window_without_a_main_window_config_still_draws_its_own_title_bar() {
        let config = panel_window_config(None, "panel-a", url("window=a"), (640.0, 480.0));
        assert_eq!(config.title_bar_style, TitleBarStyle::Overlay);
        assert!(config.hidden_title);
        assert_eq!(config.traffic_light_position, None);
    }

    #[test]
    fn undocking_from_a_zoomed_window_converts_the_panels_place_to_points() {
        let asked = requested(
            &url("window=a&from=main&left=100&top=50&units=page"),
            Some((400.0, 300.0)),
            1.5,
        );
        assert_eq!(asked.from.as_deref(), Some("main"));
        assert_eq!(asked.spot, Some((150.0, 75.0)));
        assert_eq!(asked.size, Some((600.0, 450.0)));
    }

    #[test]
    fn a_panel_dropped_on_the_desktop_keeps_its_screen_spot_but_scales_its_size() {
        // The spot comes from `window_under_pointer`, already in points.
        let asked = requested(
            &url("window=a&left=900&top=400&units=page"),
            Some((400.0, 300.0)),
            1.5,
        );
        assert_eq!(asked.from, None);
        assert_eq!(asked.spot, Some((900.0, 400.0)));
        assert_eq!(asked.size, Some((600.0, 450.0)));
    }

    #[test]
    fn a_saved_window_reopens_where_it_was_at_any_zoom() {
        // Saved places are measured in points already.
        let asked = requested(&url("window=a&left=900&top=400"), Some((800.0, 600.0)), 1.5);
        assert_eq!(asked.spot, Some((900.0, 400.0)));
        assert_eq!(asked.size, Some((800.0, 600.0)));
        let unplaced = requested(&url("window=a"), None, 1.5);
        assert_eq!(unplaced.spot, None);
        assert_eq!(unplaced.size, None);
    }

    #[test]
    fn the_pointer_is_reported_in_the_zoomed_pages_pixels() {
        assert_eq!(page_point(150.0, 75.0, 1.5), (100.0, 50.0));
        assert_eq!(page_point(150.0, 75.0, 1.0), (150.0, 75.0));
    }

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
    fn the_title_bar_is_the_top_of_the_window() {
        // The page draws its own title bar, so `top` is the window's top.
        // A window at the top edge shows its title bar.
        assert!(title_bar_on_a_display(100.0, 0.0, &[LAPTOP]));
        // A window starting right at the bottom edge has its title bar below it.
        assert!(!title_bar_on_a_display(100.0, 975.0, &[LAPTOP]));
    }

    #[test]
    fn a_missing_size_opens_at_the_default_size() {
        assert_eq!(panel_size(None), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    }

    #[test]
    fn a_zero_size_opens_at_the_default_size() {
        assert_eq!(
            panel_size(Some((0.0, 0.0))),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        assert_eq!(
            panel_size(Some((800.0, 0.0))),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        assert_eq!(
            panel_size(Some((f64::NAN, 600.0))),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
    }

    #[test]
    fn a_tiny_size_opens_at_the_default_size() {
        assert_eq!(
            panel_size(Some((12.0, 8.0))),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        assert_eq!(
            panel_size(Some((MIN_WIDTH - 1.0, 600.0))),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        assert_eq!(
            panel_size(Some((800.0, MIN_HEIGHT - 1.0))),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
    }

    #[test]
    fn a_usable_size_is_kept() {
        assert_eq!(panel_size(Some((800.0, 600.0))), (800.0, 600.0));
        assert_eq!(
            panel_size(Some((MIN_WIDTH, MIN_HEIGHT))),
            (MIN_WIDTH, MIN_HEIGHT)
        );
    }

    #[test]
    fn a_window_too_small_to_use_keeps_its_position_at_the_default_size() {
        let place = |width, height| {
            let place = place_from(100.0, 120.0, width, height);
            (place.left, place.top, place.width, place.height)
        };
        let fallback = (100.0, 120.0, DEFAULT_WIDTH, DEFAULT_HEIGHT);
        assert_eq!(place(0.0, 0.0), fallback);
        assert_eq!(place(12.0, 8.0), fallback);
        assert_eq!(place(800.0, MIN_HEIGHT - 1.0), fallback);
        assert_eq!(place(800.0, 600.0), (100.0, 120.0, 800.0, 600.0));
    }

    #[test]
    fn a_window_mostly_on_a_display_is_usable() {
        assert!(usable_on_a_display(100.0, 100.0, 640.0, 480.0, &[LAPTOP]));
        assert!(usable_on_a_display(
            2000.0,
            -1200.0,
            640.0,
            480.0,
            &[LAPTOP, EXTERNAL]
        ));
        // Hanging off the left edge, with most of it still showing.
        assert!(usable_on_a_display(-60.0, 300.0, 640.0, 480.0, &[LAPTOP]));
    }

    #[test]
    fn a_window_with_no_size_isnt_usable() {
        assert!(!usable_on_a_display(100.0, 100.0, 0.0, 0.0, &[LAPTOP]));
        assert!(!usable_on_a_display(100.0, 100.0, 12.0, 8.0, &[LAPTOP]));
    }

    #[test]
    fn a_window_with_only_a_sliver_on_a_display_isnt_usable() {
        // Its title bar's start is on the laptop, but the rest is off the
        // right edge.
        assert!(title_bar_on_a_display(1400.0, 300.0, &[LAPTOP]));
        assert!(!usable_on_a_display(1400.0, 300.0, 640.0, 480.0, &[LAPTOP]));
        // Only the title bar shows above the bottom edge.
        assert!(!usable_on_a_display(100.0, 980.0, 640.0, 480.0, &[LAPTOP]));
    }

    #[test]
    fn a_window_off_every_display_isnt_usable() {
        assert!(!usable_on_a_display(
            2000.0,
            -1200.0,
            640.0,
            480.0,
            &[LAPTOP]
        ));
        assert!(!usable_on_a_display(100.0, 100.0, 640.0, 480.0, &[]));
    }
}
