//! Quit confirmation when one or more streams are still working.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mergetray_core::Core;
use tauri::Manager;
use tauri::menu::{Menu, MenuItem, MenuItemKind};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub(crate) const MENU_ID: &str = "quit-app";

/// Guards against opening overlapping quit prompts if Cmd+Q is pressed again.
#[derive(Default)]
pub(crate) struct QuitPrompt(AtomicBool);

/// Replaces the default predefined Quit item (which invokes `terminate:`
/// directly on macOS, bypassing confirmation) with a menu item we handle.
pub(crate) fn replace_menu_item(
    handle: &tauri::AppHandle,
    menu: &Menu<tauri::Wry>,
) -> tauri::Result<()> {
    let Some(MenuItemKind::Submenu(submenu)) = menu.items()?.into_iter().next() else {
        return Ok(());
    };
    if let Some(MenuItemKind::Predefined(quit)) = submenu.items()?.pop() {
        submenu.remove(&quit)?;
    }
    let name = handle
        .config()
        .product_name
        .as_deref()
        .unwrap_or("MergeTray");
    submenu.append(&MenuItem::with_id(
        handle,
        MENU_ID,
        format!("Quit {name}"),
        true,
        Some("CmdOrCtrl+Q"),
    )?)?;
    Ok(())
}

fn confirmation_message(working_streams: usize) -> Option<String> {
    match working_streams {
        0 => None,
        1 => Some("1 stream is still working. Quitting will interrupt it.".to_owned()),
        count => Some(format!(
            "{count} streams are still working. Quitting will interrupt them."
        )),
    }
}

/// Quits immediately when idle, or asks for confirmation when streams are working.
pub(crate) fn request(handle: &tauri::AppHandle) {
    let working =
        handle
            .try_state::<Arc<Core>>()
            .map_or(0, |core| match core.working_stream_count() {
                Ok(count) => count,
                Err(error) => {
                    tracing::warn!(%error, "could not check for working streams before quitting");
                    0
                }
            });
    let Some(message) = confirmation_message(working) else {
        handle.exit(0);
        return;
    };
    if let Some(prompt) = handle.try_state::<QuitPrompt>()
        && prompt.0.swap(true, Ordering::AcqRel)
    {
        return;
    }
    let mut dialog = handle
        .dialog()
        .message(message)
        .title("Quit MergeTray?")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".to_owned(),
            "Cancel".to_owned(),
        ));
    // Look up the Window, not a WebviewWindow: when Build & Preview adds a child
    // webview to "main", Tauri stops reporting it from `get_webview_window`.
    if let Some(window) = handle.get_window("main").filter(|window| {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
    }) {
        dialog = dialog.parent(&window);
    }
    let app = handle.clone();
    dialog.show(move |confirmed| {
        if let Some(prompt) = app.try_state::<QuitPrompt>() {
            prompt.0.store(false, Ordering::Release);
        }
        if confirmed {
            app.exit(0);
        }
    });
}
