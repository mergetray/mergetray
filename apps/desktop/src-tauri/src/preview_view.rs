//! The Design tab's page: a native web view laid over the interface.
//!
//! An iframe can't show a site that forbids framing (`X-Frame-Options`,
//! `frame-ancestors`), and many real apps send those even in development.
//! The browser then shows nothing. A child web view isn't a frame, so it
//! shows any page the way a browser tab would.
//!
//! The view sits above the interface's HTML, so the interface reports where
//! it goes and hides it while anything (a menu, a dialog) would cover it.
//! It gets no IPC: the app's capabilities cover only its own pages.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use mergetray_core::error::{ApiError, ApiErrorKind};
use serde::Deserialize;
use tauri::webview::{
    Color, NewWindowResponse, PermissionKind, PermissionResponse, WebviewBuilder,
};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl, Window};

/// The one preview view; only one stream's tab shows at a time.
pub(crate) const LABEL: &str = "preview";
const MAIN_WINDOW: &str = "main";

/// Dedicated persistent `WKWebsiteDataStore` identifiers so previewed local
/// apps keep cookies and storage across reloads without sharing the main
/// MergeTray webview's store. Debug and release builds stay isolated.
const RELEASE_DATA_STORE_ID: [u8; 16] = [
    0x7f, 0x3b, 0x9c, 0x1e, 0x4a, 0x82, 0x4d, 0x61, 0x9e, 0x05, 0x2c, 0xb4, 0x81, 0xf3, 0x60, 0xd9,
];
const DEBUG_DATA_STORE_ID: [u8; 16] = [
    0x2a, 0x91, 0x5e, 0x70, 0x13, 0xc8, 0x4b, 0x94, 0xa2, 0x7d, 0x6f, 0x10, 0x38, 0xe4, 0x52, 0xc7,
];

/// Where the view goes: which window (`main`, or an undocked panel's), and
/// where in it, in CSS pixels from the top-left corner of the window's page.
/// [`place`] converts them to points at the app's zoom level.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Bounds {
    window: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    /// The page's height (`innerHeight`). The page fills the window below
    /// any native title bar, so this tells how far down the page starts.
    viewport_height: f64,
}

/// Opens `url` in the view, creating it if needed, and shows it at `bounds`,
/// or keeps it hidden while `None` (something covers its place).
/// Opening the page it already shows reloads it.
#[tauri::command]
pub(crate) async fn preview_view_open(
    app: AppHandle,
    url: String,
    bounds: Option<Bounds>,
) -> Result<(), ApiError> {
    let url = web_address(&url)?;
    let view = if let Some(view) = app.get_webview(LABEL) {
        view.navigate(url).map_err(|error| failed(&error))?;
        view
    } else {
        let window = app
            .get_window(MAIN_WINDOW)
            .ok_or_else(|| ApiError::internal("The main window isn't open."))?;
        let builder = WebviewBuilder::new(LABEL, WebviewUrl::External(url))
            .initialization_script_for_all_frames(crate::preview_canvas::helper()?)
            // No white of its own before the canvas paints: on macOS this stops
            // WKWebView drawing its default background, so the Design tab's
            // surface beneath shows through, light or dark as the app is.
            .background_color(Color(0, 0, 0, 0));
        // Keep preview storage isolated from the main app's default webview data store.
        // `profile_identifier` requires macOS 14+ (WKWebsiteDataStore.dataStoreForIdentifier);
        // fall back to an ephemeral non-persistent store rather than wry's default-store fallback.
        let builder = match data_store_for_os(macos_major_version(), cfg!(debug_assertions)) {
            PreviewDataStore::Persistent(id) => builder.profile_identifier(id),
            PreviewDataStore::Ephemeral => builder.incognito(true),
        }
        // Deny camera, microphone, geolocation, notifications, and other
        // browser device permissions inside previewed pages.
        .on_permission_request(|_, kind| permission_decision(kind))
        // Links may lead anywhere on the web, but not to files or app URLs.
        .on_navigation(is_web)
        // Deny popups (`window.open`, `target="_blank"`) inside previewed pages.
        .on_new_window(|url, _| new_window_decision(&url));
        // Created hidden somewhere harmless; `place` below moves it to its
        // window, or hides it until the interface reports a place.
        let start = LogicalPosition::new(0.0, 0.0);
        window
            .add_child(builder, start, LogicalSize::new(1.0, 1.0))
            .map_err(|error| failed(&error))?
    };
    place(&app, &view, bounds.as_ref())
}

/// Moves the view to `bounds`, or hides it while `None`.
#[tauri::command]
pub(crate) async fn preview_view_place(
    app: AppHandle,
    bounds: Option<Bounds>,
) -> Result<(), ApiError> {
    match app.get_webview(LABEL) {
        Some(view) => place(&app, &view, bounds.as_ref()),
        None => Ok(()),
    }
}

/// Before an undocked panel's window closes, brings the view back to the main
/// window, hidden, so the page survives while its panel returns to the dock.
pub(crate) fn rescue_from(window: &Window) {
    let app = window.app_handle();
    let Some(view) = app.get_webview(LABEL) else {
        return;
    };
    if view.window().label() != window.label() {
        return;
    }
    let result = match app.get_window(MAIN_WINDOW) {
        Some(main) => view.reparent(&main).and_then(|()| view.hide()),
        None => Ok(()),
    };
    if let Err(error) = result {
        tracing::warn!(%error, "could not bring the preview back to the main window");
    }
}

/// What the person would do with a browser's buttons.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Go {
    Back,
    Forward,
    Reload,
}

#[tauri::command]
pub(crate) async fn preview_view_go(app: AppHandle, go: Go) -> Result<(), ApiError> {
    let Some(view) = app.get_webview(LABEL) else {
        return Ok(());
    };
    let script = match go {
        Go::Back => "history.back()",
        Go::Forward => "history.forward()",
        Go::Reload => "location.reload()",
    };
    view.eval(script).map_err(|error| failed(&error))
}

/// A colour from the interface's theme.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct Rgb {
    red: u8,
    green: u8,
    blue: u8,
}

/// Fades a layer of `color` in over the page, or, with `None`, fades it out.
/// The interface veils the page before hiding it under Dingus or a dialog,
/// and lifts the veil once it shows the page again, so the page fades rather
/// than blinking out. It's the page's own layer because a native view can't
/// be faded from the interface.
#[tauri::command]
pub(crate) async fn preview_view_veil(app: AppHandle, color: Option<Rgb>) -> Result<(), ApiError> {
    match app.get_webview(LABEL) {
        Some(view) => view
            .eval(veil_script(color))
            .map_err(|error| failed(&error)),
        None => Ok(()),
    }
}

const VEIL: &str = r#"(() => {
  const color = COLOR;
  const id = "__mergetray_veil";
  let veil = document.getElementById(id);
  if (color === null) {
    if (veil === null) return;
    veil.style.opacity = "0";
    setTimeout(() => {
      if (veil.style.opacity === "0") veil.remove();
    }, 200);
    return;
  }
  if (veil === null) {
    veil = document.createElement("div");
    veil.id = id;
    veil.setAttribute("aria-hidden", "true");
    veil.style.cssText =
      "position:fixed;inset:0;z-index:2147483647;pointer-events:none;opacity:0;transition:opacity 150ms ease";
    document.documentElement.appendChild(veil);
    veil.getBoundingClientRect();
  }
  veil.style.background = color;
  veil.style.opacity = "1";
})()"#;

fn veil_script(color: Option<Rgb>) -> String {
    let color = color.map_or_else(
        || "null".to_owned(),
        |Rgb { red, green, blue }| format!("\"rgb({red}, {green}, {blue})\""),
    );
    VEIL.replace("COLOR", &color)
}

/// The page's address, including in-page routes (`pushState`). `None` when
/// no view is open.
#[tauri::command]
pub(crate) async fn preview_view_url(app: AppHandle) -> Result<Option<String>, ApiError> {
    match app.get_webview(LABEL) {
        Some(view) => Ok(Some(
            view.url().map_err(|error| failed(&error))?.to_string(),
        )),
        None => Ok(None),
    }
}

/// How long closing waits for the canvas's style writes to reach the file.
const SAVE_WAIT: Duration = Duration::from_secs(2);

/// Closes the view, ending its page. The next open starts a new one.
/// The canvas first writes the style changes it was pausing on, since closing
/// the view ends them.
#[tauri::command]
pub(crate) async fn preview_view_close(app: AppHandle) -> Result<(), ApiError> {
    let Some(view) = app.get_webview(LABEL) else {
        return Ok(());
    };
    view.hide().map_err(|error| failed(&error))?;
    let saving = view.clone();
    let _waited = tauri::async_runtime::spawn_blocking(move || saved(&saving)).await;
    view.close().map_err(|error| failed(&error))
}

/// Asks the canvas to write what's waiting until it says nothing is, or
/// `SAVE_WAIT` passes. A page that isn't the canvas has nothing to write.
fn saved(view: &Webview) {
    let deadline = Instant::now() + SAVE_WAIT;
    while Instant::now() < deadline {
        let (tell, answer) = mpsc::channel();
        let asked = view.eval_with_callback("window.mergetraySave?.() === true", move |said| {
            let _sent = tell.send(said == "true");
        });
        if let Err(error) = asked {
            tracing::warn!(%error, "could not ask the canvas to write its changes");
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match answer.recv_timeout(left) {
            Ok(true) => std::thread::sleep(Duration::from_millis(50)),
            Ok(false) => return,
            Err(_) => break,
        }
    }
    tracing::warn!("closed the canvas before its style changes were written");
}

/// `bounds` in points: the page measures in CSS pixels, which the app's zoom
/// scales, while the view is placed in the window's points.
fn in_points(bounds: &Bounds, zoom: f64) -> Bounds {
    Bounds {
        window: bounds.window.clone(),
        x: bounds.x * zoom,
        y: bounds.y * zoom,
        width: bounds.width * zoom,
        height: bounds.height * zoom,
        viewport_height: bounds.viewport_height * zoom,
    }
}

fn place(app: &AppHandle, view: &Webview, bounds: Option<&Bounds>) -> Result<(), ApiError> {
    match bounds {
        Some(bounds) => {
            let bounds = &in_points(bounds, crate::zoom::current(app));
            if view.window().label() != bounds.window {
                let window = app.get_window(&bounds.window).ok_or_else(|| {
                    ApiError::internal(format!("The window {} isn't open.", bounds.window))
                })?;
                view.reparent(&window).map_err(|error| failed(&error))?;
            }
            let above_page = above_page(&view.window(), bounds)?;
            view.set_position(position(bounds, above_page))
                .map_err(|error| failed(&error))?;
            view.set_size(size(bounds))
                .map_err(|error| failed(&error))?;
            view.show().map_err(|error| failed(&error))
        }
        None => view.hide().map_err(|error| failed(&error)),
    }
}

/// `bounds` are measured in the page, which starts below a native title
/// bar; wry measures a child view from the top of the window's content view.
fn position(bounds: &Bounds, above_page: f64) -> LogicalPosition<f64> {
    LogicalPosition::new(bounds.x, bounds.y + above_page)
}

/// How far below the top of `window`'s content view its page starts, in
/// logical px. Tauri gives macOS windows a full-size content view, so the
/// content view includes the title bar while the page sits below it: the
/// difference between the two heights is the title bar.
///
/// The main window and undocked panel windows draw their page under their
/// title bar (`titleBarStyle: Overlay`), so they have none, and they get a
/// constant 0 rather than a
/// measurement: the page's height and the window's are read at different
/// moments, and during a live resize the difference between them would
/// make the view jump.
fn above_page(window: &Window, bounds: &Bounds) -> Result<f64, ApiError> {
    if draws_under_title_bar(window.label()) {
        return Ok(0.0);
    }
    let scale = window.scale_factor().map_err(|error| failed(&error))?;
    let inner = window.inner_size().map_err(|error| failed(&error))?;
    Ok(space_above(
        inner.to_logical::<f64>(scale).height,
        bounds.viewport_height,
    ))
}

/// Whether the window labelled `label` draws its page under its title bar.
fn draws_under_title_bar(label: &str) -> bool {
    label == MAIN_WINDOW || crate::panel_window::is_panel_window(label)
}

/// The room in a content view `content_height` tall above a page
/// `viewport_height` tall that fills it to the bottom.
fn space_above(content_height: f64, viewport_height: f64) -> f64 {
    if viewport_height <= 0.0 {
        return 0.0;
    }
    (content_height - viewport_height).round().max(0.0)
}

fn size(bounds: &Bounds) -> LogicalSize<f64> {
    LogicalSize::new(bounds.width.max(1.0), bounds.height.max(1.0))
}

const MIN_PERSISTENT_DATA_STORE_MACOS_MAJOR: u32 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreviewDataStore {
    Persistent([u8; 16]),
    Ephemeral,
}

const fn data_store_id(debug: bool) -> [u8; 16] {
    if debug {
        DEBUG_DATA_STORE_ID
    } else {
        RELEASE_DATA_STORE_ID
    }
}

const fn data_store_for_os(macos_major: Option<u32>, debug: bool) -> PreviewDataStore {
    match macos_major {
        Some(major) if major >= MIN_PERSISTENT_DATA_STORE_MACOS_MAJOR => {
            PreviewDataStore::Persistent(data_store_id(debug))
        }
        _ => PreviewDataStore::Ephemeral,
    }
}

fn macos_major_version() -> Option<u32> {
    let contents =
        std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    parse_macos_major_version(&contents)
}

fn parse_macos_major_version(plist_xml: &str) -> Option<u32> {
    let after_key = plist_xml.split_once("<key>ProductVersion</key>")?.1;
    let after_string = after_key.split_once("<string>")?.1;
    let version = after_string.split_once("</string>")?.0.trim();
    version.split('.').next()?.parse::<u32>().ok()
}

const fn permission_decision(_kind: PermissionKind) -> PermissionResponse {
    PermissionResponse::Deny
}

fn new_window_decision(url: &Url) -> NewWindowResponse<tauri::Wry> {
    tracing::warn!(%url, "denied popup window from preview webview");
    NewWindowResponse::Deny
}

fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

fn web_address(text: &str) -> Result<Url, ApiError> {
    match Url::parse(text) {
        Ok(url) if is_web(&url) => Ok(url),
        _ => Err(ApiError {
            kind: ApiErrorKind::Invalid,
            message: format!("{text} isn't an http:// or https:// address."),
            ..ApiError::internal("")
        }),
    }
}

fn failed(error: &tauri::Error) -> ApiError {
    ApiError::internal(format!("The preview view failed: {error}"))
}

#[cfg(test)]
mod tests {
    use tauri::Url;
    use tauri::webview::{NewWindowResponse, PermissionKind, PermissionResponse};

    use super::{
        Bounds, DEBUG_DATA_STORE_ID, PreviewDataStore, RELEASE_DATA_STORE_ID, Rgb,
        data_store_for_os, draws_under_title_bar, in_points, new_window_decision,
        parse_macos_major_version, permission_decision, space_above, veil_script, web_address,
    };

    #[test]
    fn the_veil_fades_in_over_the_page_in_the_given_colour() {
        let script = veil_script(Some(Rgb {
            red: 20,
            green: 20,
            blue: 22,
        }));
        assert!(script.contains("const color = \"rgb(20, 20, 22)\";"));
        assert!(script.contains("opacity 150ms"));
    }

    #[test]
    fn lifting_the_veil_fades_it_out() {
        assert!(veil_script(None).contains("const color = null;"));
    }

    #[test]
    fn bounds_measured_in_a_zoomed_page_become_points() {
        let bounds = Bounds {
            window: "panel-2".to_owned(),
            x: 10.0,
            y: 20.0,
            width: 300.0,
            height: 200.0,
            viewport_height: 600.0,
        };
        let zoomed = in_points(&bounds, 1.5);
        assert_eq!(zoomed.window, "panel-2");
        assert!((zoomed.x - 15.0).abs() < f64::EPSILON);
        assert!((zoomed.y - 30.0).abs() < f64::EPSILON);
        assert!((zoomed.width - 450.0).abs() < f64::EPSILON);
        assert!((zoomed.height - 300.0).abs() < f64::EPSILON);
        assert!((zoomed.viewport_height - 900.0).abs() < f64::EPSILON);
        let actual = in_points(&bounds, 1.0);
        assert!((actual.width - 300.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_main_and_panel_windows_draw_under_their_title_bars() {
        assert!(draws_under_title_bar("main"));
        assert!(draws_under_title_bar("panel-preview"));
        assert!(!draws_under_title_bar("settings"));
    }

    #[test]
    fn the_page_starts_below_the_title_bar() {
        // An undocked panel's window: the content view includes the title bar.
        assert!((space_above(828.0, 800.0) - 28.0).abs() < f64::EPSILON);
        // The main window draws its page under the title bar.
        assert!(space_above(800.0, 800.0).abs() < f64::EPSILON);
        // Never above the content view, and nothing to go by without a page.
        assert!(space_above(800.0, 828.0).abs() < f64::EPSILON);
        assert!(space_above(800.0, 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn opens_only_web_addresses() {
        assert!(web_address("http://localhost:3000/").is_ok());
        assert!(web_address("https://example.com/a?b").is_ok());
        assert!(web_address("file:///etc/hosts").is_err());
        assert!(web_address("tauri://localhost").is_err());
        assert!(web_address("localhost:3000").is_err());
    }

    #[test]
    fn denies_every_browser_permission_request() {
        let kinds = [
            PermissionKind::Microphone,
            PermissionKind::Camera,
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
            PermissionKind::ClipboardRead,
            PermissionKind::DisplayCapture,
            PermissionKind::FileSystemAccess,
            PermissionKind::Other,
        ];
        for kind in kinds {
            assert_eq!(permission_decision(kind), PermissionResponse::Deny);
        }
    }

    #[test]
    fn denies_popup_windows_from_preview() {
        let url = Url::parse("https://example.com/popup").unwrap();
        assert!(matches!(new_window_decision(&url), NewWindowResponse::Deny));
    }

    #[test]
    fn parses_macos_major_version_from_system_version_plist() {
        let plist = |version: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>ProductName</key>
    <string>macOS</string>
    <key>ProductVersion</key>
    <string>{version}</string>
</dict>
</plist>"#
            )
        };
        assert_eq!(parse_macos_major_version(&plist("13.6.7")), Some(13));
        assert_eq!(parse_macos_major_version(&plist("14.0")), Some(14));
        assert_eq!(parse_macos_major_version(&plist("15.4.1")), Some(15));
        assert_eq!(parse_macos_major_version(&plist("27.0.1")), Some(27));
        assert_eq!(parse_macos_major_version("<plist></plist>"), None);
        assert_eq!(parse_macos_major_version(&plist("invalid")), None);
    }

    #[test]
    fn preview_data_store_uses_persistent_store_on_macos_14_plus_and_ephemeral_otherwise() {
        assert_eq!(
            data_store_for_os(Some(14), false),
            PreviewDataStore::Persistent(RELEASE_DATA_STORE_ID)
        );
        assert_eq!(
            data_store_for_os(Some(15), true),
            PreviewDataStore::Persistent(DEBUG_DATA_STORE_ID)
        );
        assert_eq!(
            data_store_for_os(Some(13), false),
            PreviewDataStore::Ephemeral
        );
        assert_eq!(data_store_for_os(None, false), PreviewDataStore::Ephemeral);
    }
}
