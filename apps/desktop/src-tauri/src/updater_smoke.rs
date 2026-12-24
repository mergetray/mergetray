//! Opt-in packaged smoke driver, compiled out of normal builds. Uses the
//! same human actions as Settings and leaves evidence in the test directory.
use std::sync::Arc;

use mergetray_core::Core;
use mergetray_core::actions::{Action, Actor};
use mergetray_core::error::CoreError;

pub(crate) fn start(core: Arc<Core>, app: tauri::AppHandle) {
    if !std::env::args().any(|arg| arg == "--local-update-smoke") {
        return;
    }
    let _worker = std::thread::spawn(move || {
        let result = run(&core);
        if let Err(error) = &result {
            tracing::error!(%error, "local updater smoke");
        }
        let saved = super::updater::local_data_dir().and_then(|dir| {
            let status = core.update_status()?;
            let path = dir.join(format!("smoke-{}.json", app.package_info().version));
            let report = serde_json::json!({ "status": status, "error": result.err().map(|error| error.to_string()), "streams": core.list_streams()? });
            std::fs::write(path, serde_json::to_vec_pretty(&report)?)?;
            Ok(())
        });
        if let Err(error) = saved {
            tracing::error!(%error, "could not save local updater smoke evidence");
        }
        app.exit(0);
    });
}

fn run(core: &Core) -> Result<(), CoreError> {
    if core.list_streams()?.is_empty() {
        let _created = core.dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Updater smoke data".to_owned(),
                intent: "Preserve across restart".to_owned(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: None,
            },
        )?;
    }
    let _checked = core.dispatch(Actor::Human, Action::CheckForUpdates)?;
    if let Some(update) = core.update_status()?.update {
        let _updated = core.dispatch(
            Actor::Human,
            Action::UpdateAndRestart {
                version: update.version,
            },
        )?;
    }
    Ok(())
}
