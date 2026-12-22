//! The open stream's panel actions, at the top of the native `View` menu.
//!
//! Tool dock layout lives in the interface (`StreamToolDock`), so the
//! interface pushes the current stream's panel entries here whenever the dock
//! changes and clears them when no stream is open.

use std::sync::Mutex;

use mergetray_core::error::ApiError;
use serde::Deserialize;
use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, State};

/// Emitted when a person chooses a panel item in `View`. Payload is the item id.
pub(crate) const EVENT: &str = "mergetray://tool-menu";

const TOOL_ITEM_PREFIX: &str = "view-tool:";
const TOOL_HEADING_PREFIX: &str = "view-tool-heading:";

/// Managed handle to the `View` menu, and how many entries at its top are
/// the open stream's, so commands can replace them in place.
pub(crate) struct ToolsMenu {
    view: Submenu<tauri::Wry>,
    added: Mutex<usize>,
}

/// One panel entry in `View`, sent from the interface.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ToolMenuEntry {
    Item { id: String, label: String },
    Heading { label: String },
    Separator,
}

/// Finds the app's `View` menu, adding one if the default menu has none.
pub(crate) fn attach_to_view(
    handle: &AppHandle,
    menu: &Menu<tauri::Wry>,
) -> tauri::Result<ToolsMenu> {
    let view = menu.items()?.into_iter().find_map(|item| match item {
        MenuItemKind::Submenu(submenu) if submenu.text().is_ok_and(|text| text == "View") => {
            Some(submenu)
        }
        MenuItemKind::MenuItem(_)
        | MenuItemKind::Submenu(_)
        | MenuItemKind::Predefined(_)
        | MenuItemKind::Check(_)
        | MenuItemKind::Icon(_) => None,
    });
    let view = if let Some(view) = view {
        view
    } else {
        let view = Submenu::new(handle, "View", true)?;
        menu.append(&view)?;
        view
    };
    Ok(ToolsMenu {
        view,
        added: Mutex::new(0),
    })
}

impl ToolsMenu {
    /// The `View` menu itself.
    pub(crate) const fn view(&self) -> &Submenu<tauri::Wry> {
        &self.view
    }
}

/// A label shown as written: a lone `&` would mark a mnemonic and vanish.
fn menu_label(label: &str) -> String {
    label.replace('&', "&&")
}

/// Returns the interface's item id if `menu_id` belongs to a `View → Panels` action.
pub(crate) fn tool_item_id(menu_id: &str) -> Option<&str> {
    menu_id.strip_prefix(TOOL_ITEM_PREFIX)
}

/// Replaces the open stream's entries at the top of `View`, followed by a
/// separator, or removes them when `entries` is empty.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri command parameters are passed by value"
)]
pub(crate) fn set_tools_menu(
    handle: AppHandle,
    tools: State<'_, ToolsMenu>,
    entries: Vec<ToolMenuEntry>,
) -> Result<(), ApiError> {
    let mut added = tools
        .added
        .lock()
        .map_err(|_poisoned| ApiError::internal("Couldn't update the View menu"))?;
    for _ in 0..*added {
        let _removed = tools.view.remove_at(0).map_err(|error| failed(&error))?;
    }
    *added = 0;
    if entries.is_empty() {
        return Ok(());
    }
    for (index, entry) in entries.into_iter().enumerate() {
        match entry {
            ToolMenuEntry::Item { id, label } => {
                let item = MenuItem::with_id(
                    &handle,
                    format!("{TOOL_ITEM_PREFIX}{id}"),
                    menu_label(&label),
                    true,
                    None::<&str>,
                )
                .map_err(|error| failed(&error))?;
                tools
                    .view
                    .insert(&item, *added)
                    .map_err(|error| failed(&error))?;
            }
            ToolMenuEntry::Heading { label } => {
                let heading = MenuItem::with_id(
                    &handle,
                    format!("{TOOL_HEADING_PREFIX}{index}"),
                    menu_label(&label),
                    false,
                    None::<&str>,
                )
                .map_err(|error| failed(&error))?;
                tools
                    .view
                    .insert(&heading, *added)
                    .map_err(|error| failed(&error))?;
            }
            ToolMenuEntry::Separator => {
                let separator =
                    PredefinedMenuItem::separator(&handle).map_err(|error| failed(&error))?;
                tools
                    .view
                    .insert(&separator, *added)
                    .map_err(|error| failed(&error))?;
            }
        }
        *added += 1;
    }
    let separator = PredefinedMenuItem::separator(&handle).map_err(|error| failed(&error))?;
    tools
        .view
        .insert(&separator, *added)
        .map_err(|error| failed(&error))?;
    *added += 1;
    Ok(())
}

fn failed(error: &tauri::Error) -> ApiError {
    ApiError::internal(format!("Couldn't update the View menu: {error}"))
}
