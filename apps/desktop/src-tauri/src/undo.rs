//! Edit › Undo and Redo, for the Design canvas as well as text.
//!
//! macOS gives ⌘Z to the menu before any web view, and the menu's own Undo only
//! knows about typing. So these items ask the view with the keyboard: the
//! canvas undoes the last change to the page, and anything else undoes typing,
//! as before.

use tauri::menu::{Menu, MenuItem, MenuItemKind};
use tauri::{AppHandle, Manager, Wry};

use crate::preview_view;

const UNDO: &str = "undo-edit";
const REDO: &str = "redo-edit";

/// What a view other than the canvas does. It answers `false` when it has the
/// keyboard but nothing is being typed in, so the change may be the canvas's.
const IN_TEXT: &str = "(() => {
  if (!document.hasFocus()) return null;
  const at = document.activeElement;
  if (!at?.isContentEditable && !at?.matches('input, textarea')) return false;
  document.execCommand('WAY');
  return true;
})()";

/// Replaces the predefined Undo and Redo items with ones we handle.
pub(crate) fn replace_menu_items(handle: &AppHandle, menu: &Menu<Wry>) -> tauri::Result<()> {
    for item in menu.items()? {
        let MenuItemKind::Submenu(edit) = item else {
            continue;
        };
        if edit.text()? != "Edit" {
            continue;
        }
        for item in edit.items()? {
            if let MenuItemKind::Predefined(item) = item
                && matches!(item.text()?.replace('&', "").as_str(), "Undo" | "Redo")
            {
                edit.remove(&item)?;
            }
        }
        let undo = MenuItem::with_id(handle, UNDO, "Undo", true, Some("CmdOrCtrl+Z"))?;
        let redo = MenuItem::with_id(handle, REDO, "Redo", true, Some("CmdOrCtrl+Shift+Z"))?;
        edit.insert_items(&[&undo, &redo], 0)?;
    }
    Ok(())
}

/// Which way a menu item goes, if it's one of these.
pub(crate) fn way(id: &str) -> Option<&'static str> {
    match id {
        UNDO => Some("undo"),
        REDO => Some("redo"),
        _ => None,
    }
}

pub(crate) fn request(app: &AppHandle, way: &'static str) {
    for (label, view) in app.webviews() {
        let asked = if label == preview_view::LABEL {
            view.eval(format!(
                "if (document.hasFocus()) window.mergetrayUndo?.('{way}')"
            ))
        } else {
            let app = app.clone();
            view.eval_with_callback(IN_TEXT.replace("WAY", way), move |answer| {
                if answer != "false" {
                    return;
                }
                let Some(canvas) = app.get_webview(preview_view::LABEL) else {
                    return;
                };
                // Not while its tab is hidden: nobody would see what changed.
                if let Err(error) = canvas.eval(format!(
                    "if (!document.hidden) window.mergetrayUndo?.('{way}')"
                )) {
                    tracing::warn!(%error, way, "could not reach the canvas");
                }
            })
        };
        if let Err(error) = asked {
            tracing::warn!(%error, way, label, "could not reach a view");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_menu_items_undo_and_redo() {
        assert_eq!(way(UNDO), Some("undo"));
        assert_eq!(way(REDO), Some("redo"));
        assert_eq!(way("quit-app"), None);
    }
}
