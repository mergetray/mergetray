//! MergeTray desktop entry point.
//!
//! This crate is only the Tauri shell. Command handlers stay thin: they
//! translate between Tauri and [`mergetray_core::Core`] and nothing else, so
//! the same operations can later be exposed through another transport.

#[cfg(not(target_os = "macos"))]
compile_error!("MergeTray currently supports macOS only.");

mod clipboard;
mod commands;
mod hearing;
mod linear_handoff;
mod links;
mod logging;
mod notifications;
mod panel_window;
mod preview_canvas;
mod preview_view;
mod quit;
mod remote;
mod skin_worker;
mod telemetry;
mod undo;
mod updater;
#[cfg(feature = "local-updater-test")]
mod updater_smoke;
mod view_menu;
mod voice;
mod window_place;
mod zoom;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mergetray_core::queries::{BuildInfo, BuildKind};
use mergetray_core::runtime::Runtime;
use mergetray_core::signals::AgentSignals;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::{ChangeNotifier, CoreDeps};
use tauri::menu::{Menu, MenuItem, MenuItemKind};
use tauri::{Emitter, Manager, RunEvent};
use tauri_plugin_deep_link::DeepLinkExt;

/// Debug builds keep their own database and worktrees so development never
/// touches real data.
const DATABASE_FILE: &str = if cfg!(debug_assertions) {
    "mergetray-dev.sqlite"
} else {
    "mergetray.sqlite"
};
const WORKTREES_DIR: &str = if cfg!(debug_assertions) {
    ".mergetray/dev/worktrees"
} else {
    ".mergetray/worktrees"
};

const OPEN_SETTINGS: &str = "open-settings";

fn app_menu(handle: &tauri::AppHandle) -> tauri::Result<(Menu<tauri::Wry>, view_menu::ToolsMenu)> {
    let menu = Menu::default(handle)?;
    if let Some(MenuItemKind::Submenu(app)) = menu.items()?.into_iter().next() {
        app.insert(
            &MenuItem::with_id(handle, OPEN_SETTINGS, "Settings…", true, Some("Cmd+,"))?,
            2,
        )?;
    }
    quit::replace_menu_item(handle, &menu)?;
    undo::replace_menu_items(handle, &menu)?;
    let tools = view_menu::attach_to_view(handle, &menu)?;
    zoom::add_to_menu(handle, tools.view())?;
    Ok((menu, tools))
}

fn on_menu_event(handle: &tauri::AppHandle, event: &tauri::menu::MenuEvent) {
    if event.id() == OPEN_SETTINGS {
        links::open(
            handle,
            mergetray_core::links::OpenTarget::Settings { section: None },
        );
    } else if event.id() == quit::MENU_ID {
        quit::request(handle);
    } else if let Some(way) = undo::way(event.id().as_ref()) {
        undo::request(handle, way);
    } else if let Some(step) = zoom::menu_step(event.id().as_ref()) {
        zoom::step(handle, step);
    } else if let Some(id) = view_menu::tool_item_id(event.id().as_ref())
        && let Err(error) = handle.emit(view_menu::EVENT, id)
    {
        tracing::warn!(%error, "could not notify the interface of a tool menu choice");
    }
}

/// How agent sessions reach the local MCP bridge.
fn agent_signals(database: &std::path::Path) -> Option<AgentSignals> {
    let executable = match std::env::current_exe() {
        Ok(path) => path.display().to_string(),
        Err(error) => {
            tracing::error!(%error, "can't find MergeTray's executable for agent tools");
            return None;
        }
    };
    Some(AgentSignals {
        socket: database.with_extension("control.sock"),
        hook: vec![executable.clone()],
        forwarder: executable,
    })
}

/// Normal builds have separate fixed ports; throwaway instances coexist.
const fn webhook_port(debug: bool, isolated: bool) -> u16 {
    if isolated {
        0
    } else if debug {
        47322
    } else {
        47321
    }
}

const LEGACY_APP_IDENTIFIER: &str = "com.harvitronix.mergetray";
const CURRENT_APP_IDENTIFIER: &str = "com.mergetray.app";

/// Resolves the previous `com.harvitronix.mergetray` data directory next to
/// `target_dir` when running a normal (non-isolated) `com.mergetray.app` build.
fn legacy_data_dir_for(
    identifier: &str,
    target_dir: &std::path::Path,
    isolated: bool,
) -> Option<PathBuf> {
    if isolated || identifier != CURRENT_APP_IDENTIFIER {
        return None;
    }
    target_dir
        .parent()
        .map(|parent| parent.join(LEGACY_APP_IDENTIFIER))
}

/// The database and the worktrees root. `MERGETRAY_DATA_DIR` puts both in one
/// throwaway directory.
fn data_paths(app: &tauri::App) -> Result<(PathBuf, PathBuf), Box<dyn std::error::Error>> {
    if cfg!(feature = "local-updater-test") {
        let dir = updater::local_data_dir()?;
        return Ok((dir.join(DATABASE_FILE), dir.join("worktrees")));
    }
    Ok(match std::env::var_os("MERGETRAY_DATA_DIR") {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            (dir.join(DATABASE_FILE), dir.join("worktrees"))
        }
        None => (
            app.path().app_data_dir()?.join(DATABASE_FILE),
            app.path().home_dir()?.join(WORKTREES_DIR),
        ),
    })
}

/// Which build this is, for the footer: dev or release, and the commit
/// `pnpm install:app` built it from.
fn build_info() -> BuildInfo {
    BuildInfo {
        kind: if cfg!(debug_assertions) {
            BuildKind::Dev
        } else {
            BuildKind::Release
        },
        // Set by `pnpm install:app`; see build.rs.
        commit: option_env!("MERGETRAY_BUILD_COMMIT").map(ToOwned::to_owned),
    }
}

fn forwarder_command(identifier: &str) -> bool {
    use std::io::Write;
    let verb = std::env::args_os().nth(1);
    let result = match verb.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("linear-handoff") => linear_handoff::forward_from_env(identifier).map(|()| None),
        Some("open" | "hook") => {
            let args: Result<Vec<String>, _> = std::env::args_os()
                .skip(1)
                .map(std::ffi::OsString::into_string)
                .collect();
            args.map_err(|_not_utf8| "Arguments must be UTF-8 text.".to_owned())
                .and_then(|args| links::run_command(&args, identifier, DATABASE_FILE))
                .map(Some)
        }
        Some("mcp") => mergetray_core::external_actions::forward_mcp_from_env()
            .map(|()| None)
            .map_err(|error| error.to_string()),
        _ => return false,
    };
    match result {
        Ok(Some(message)) => {
            let _written = writeln!(std::io::stdout(), "{message}");
        }
        Ok(None) => {}
        Err(error) => {
            let _written = writeln!(std::io::stderr(), "{error}");
            std::process::exit(1);
        }
    }
    true
}

/// Release builds log at `info` by default; debug builds keep `mergetray_core=debug`.
const fn default_log_filter(debug: bool) -> &'static str {
    if debug {
        "info,mergetray_core=debug"
    } else {
        "info"
    }
}

/// Resolves the tracing filter from `RUST_LOG` when set and valid, else the build default.
fn log_filter(rust_log: Option<&str>, debug: bool) -> tracing_subscriber::EnvFilter {
    rust_log
        .and_then(|value| tracing_subscriber::EnvFilter::try_new(value).ok())
        .unwrap_or_else(|| tracing_subscriber::EnvFilter::new(default_log_filter(debug)))
}

/// Process-wide setup: logging, then limits every tool inherits.
fn init_process() {
    let rust_log = std::env::var(tracing_subscriber::EnvFilter::DEFAULT_ENV).ok();
    let debug = cfg!(debug_assertions);
    logging::init(log_filter(rust_log.as_deref(), debug), debug);
    // Before any tool starts, so Codex and the rest inherit it.
    mergetray_core::tools::limits::raise_open_file_limit();
}

/// The main window comes from `tauri.conf.json` but is built here, so it can
/// answer the dock's request to undock a panel into a window of its own.
fn open_main_window(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or("tauri.conf.json has no main window")?;
    let handle = app.handle().clone();
    let window = tauri::WebviewWindowBuilder::from_config(app.handle(), config)?
        .on_new_window(move |url, features| panel_window::open(&handle, url, features))
        .on_web_resource_request(|request, response| {
            skin_worker::add_policy(&request, response);
        })
        // The room for the window buttons scales against the zoom; set it
        // before the page runs, or it shows at actual size until asked.
        .initialization_script(zoom::style_script(zoom::current(app.handle())))
        .build()?;
    // Before the page loads, so it doesn't open at actual size and then jump.
    zoom::apply_to(app.handle(), window.as_ref());
    Ok(())
}

/// What the core gets from this machine: its tools, agent signals, build, and voice.
fn system_deps(tools: ToolPaths, worktrees_root: PathBuf, database: &std::path::Path) -> CoreDeps {
    let mut deps = CoreDeps::system(tools, worktrees_root);
    deps.signals = agent_signals(database);
    deps.build = build_info();
    deps.voice = voice::provider();
    deps
}

/// Opens the core and starts everything beside the interface.
fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let (database, worktrees_root) = data_paths(app)?;
    let isolated =
        std::env::var_os("MERGETRAY_DATA_DIR").is_some() || cfg!(feature = "local-updater-test");
    if let Some(target_dir) = database.parent()
        && let Some(legacy_dir) =
            legacy_data_dir_for(&app.config().identifier, target_dir, isolated)
    {
        let _outcome =
            mergetray_core::migrate_legacy_data_dir(&legacy_dir, target_dir, DATABASE_FILE)?;
    }
    // Reopens the window where and at the size it was left. Registered after
    // legacy migration so it loads any copied `.window-state.json` before the
    // main window opens. Rust-side only; the interface gets no permissions.
    app.handle().plugin(
        tauri_plugin_window_state::Builder::default()
            .with_filename(window_place::STATE_FILE)
            .with_filter(|label| !panel_window::is_panel_window(label))
            .build(),
    )?;
    let _previous = app.manage(window_place::WindowPlaceSaver::new(app.handle()));
    // Beside the window plugin's saved state.
    let config_dir = app.path().app_config_dir().ok();
    let _previous = app.manage(zoom::Zoom::load(config_dir.as_deref()));
    open_main_window(app)?;
    let (menu, tools_menu) = app_menu(app.handle())?;
    let _previous = app.set_menu(menu)?;
    let _previous = app.manage(tools_menu);
    let _previous = app.manage(quit::QuitPrompt::default());
    let tools = ToolPaths::resolve();
    tracing::info!(
        database = %database.display(),
        worktrees = %worktrees_root.display(),
        git = ?tools.git().ok(),
        gh = ?tools.gh,
        claude = ?tools.claude,
        pi = ?tools.pi,
        "starting MergeTray"
    );
    let handle = app.handle().clone();
    let mailbox = Arc::new(links::Mailbox::default());
    let _previous = app.manage(Arc::clone(&mailbox));
    let mut deps = system_deps(tools, worktrees_root, &database);
    deps.on_open = Some(links::open_handler(mailbox, handle.clone()));
    deps.app_version = app.package_info().version.to_string();
    deps.updater = updater::configure(app)?;
    deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        if let Err(error) = handle.emit(commands::STATE_CHANGED, ()) {
            tracing::warn!(%error, "could not notify the interface of a state change");
        }
    })));
    if !isolated && let Ok(home) = app.path().home_dir() {
        let _tightened = mergetray_core::fs_security::ensure_private_dir(&home.join(".mergetray"));
        if cfg!(debug_assertions) {
            let _tightened =
                mergetray_core::fs_security::ensure_private_dir(&home.join(".mergetray/dev"));
        }
    }
    let port = webhook_port(cfg!(debug_assertions), isolated);
    let runtime = if isolated {
        Runtime::start_in_data_dir(&database, deps, port)?
    } else {
        Runtime::start(&database, deps, port)?
    };
    if let Some(error) = runtime.webhook_error() {
        tracing::error!(%error, port, "could not open the HTTP trigger port");
        let recovery = if error.kind() == std::io::ErrorKind::AddrInUse {
            "Quit the other MergeTray instance or free this port, then restart MergeTray."
        } else {
            "Resolve this error, then restart MergeTray."
        };
        links::report_error(
            app.handle(),
            format!("Could not open the webhook port at 127.0.0.1:{port}: {error}. {recovery}"),
        );
    }
    if let Some(error) = runtime.remote_host_error() {
        tracing::error!(%error, "could not start the remote access listener");
        links::report_error(app.handle(), error);
    }
    let inbox =
        linear_handoff::Inbox::start(database.with_extension("linear.sock"), app.handle().clone())?;
    let _previous = app.manage(inbox);
    let core = Arc::clone(runtime.core());
    let telemetry_config = telemetry::TelemetryConfig {
        version: app.package_info().version.to_string(),
        isolated,
    };
    let _previous = app.manage(telemetry_config.clone());
    notifications::start(Arc::clone(&core), app.handle().clone());
    #[cfg(feature = "local-updater-test")]
    updater_smoke::start(Arc::clone(&core), app.handle().clone());
    telemetry::start(Arc::clone(&core), telemetry_config);
    let remote_router = remote::RemoteRouter::start(Arc::clone(&core), app.handle().clone())?;
    let _previous = app.manage(remote_router);
    let _previous = app.manage(core);
    let _previous = app.manage(Mutex::new(runtime));
    // Registered last, so a link that launched the app finds the core. On
    // macOS a launch link arrives as an open-URL event after setup returns,
    // through this listener like any other (the plugin's `get_current` is
    // still empty here), so it isn't read separately.
    let links_handle = app.handle().clone();
    let _listener = app.deep_link().on_open_url(move |event| {
        links::follow(
            &links_handle,
            event.urls().iter().map(ToString::to_string).collect(),
        );
    });
    Ok(())
}

fn on_run_event(handle: &tauri::AppHandle, event: &RunEvent) {
    // The shell owns the remote router and runtime for as long as the app runs.
    if let RunEvent::Exit = event {
        if let Some(router) = handle.try_state::<remote::RemoteRouter>() {
            router.shutdown();
        }
        if let Some(runtime) = handle.try_state::<Mutex<Runtime>>()
            && let Ok(mut runtime) = runtime.lock()
        {
            runtime.shutdown();
        }
    }
}

fn run(app: tauri::Result<tauri::App>) {
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(%error, "MergeTray could not start");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| on_run_event(handle, &event));
}

fn main() {
    let context = tauri::generate_context!();
    if forwarder_command(&context.config().identifier) {
        return;
    }
    init_process();

    run(app_builder().build(context));
}

/// The app's plugins, window and menu handlers, and commands.
#[expect(
    clippy::too_many_lines,
    reason = "one flat list registers every command the interface can call"
)]
fn app_builder() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Registers `mergetray://` (CFBundleURLTypes, from tauri.conf.json).
        // macOS hands a link to the running app, or launches it with one.
        .plugin(tauri_plugin_deep_link::init())
        .on_window_event(window_place::on_window_event)
        .setup(setup)
        .on_menu_event(|handle, event| on_menu_event(handle, &event))
        .invoke_handler(tauri::generate_handler![
            commands::dispatch,
            commands::list_repositories,
            commands::list_merge_methods,
            commands::draft_pull_request,
            commands::list_reviewers,
            commands::settings,
            commands::device_identity,
            commands::remote_access_state,
            commands::remote_connections,
            commands::pair_remote_host,
            commands::connect_remote_host,
            commands::disconnect_remote_host,
            commands::tailscale_discovery,
            commands::launch_telemetry_status,
            commands::update_status,
            commands::list_streams,
            commands::oracle_stream,
            commands::oracle_chats,
            commands::dingus_prompt,
            commands::dingus_skins,
            commands::generate_dingus_skin,
            commands::save_dingus_skin_file,
            commands::pick_dingus_skin_file,
            commands::stream_detail,
            commands::stream_code,
            commands::context_history,
            commands::list_pull_requests,
            commands::list_triggers,
            commands::trigger_deliveries,
            commands::attached_workflows,
            commands::shared_nodes,
            commands::list_workflows,
            commands::stream_workflow_runs,
            commands::validate_workflow,
            commands::export_workflow,
            commands::save_workflow_yaml,
            commands::pick_workflow_yaml,
            commands::workflow,
            commands::metrics,
            commands::action_log,
            commands::worktrees,
            commands::running_terminals,
            commands::inspect_repository,
            commands::resolve_source,
            commands::inspect_environment,
            commands::stream_previews,
            commands::attach_terminal,
            commands::detach_terminal,
            commands::simulator_device,
            commands::attach_simulator,
            commands::detach_simulator,
            commands::write_terminal,
            commands::resize_terminal,
            commands::session_detail,
            commands::session_image,
            commands::pull_request_avatar,
            commands::comment_image,
            commands::attached_image,
            commands::upload_stream_file,
            commands::session_file_path,
            commands::reveal_path,
            commands::context_image,
            commands::attach_session,
            commands::detach_session,
            commands::voice_status,
            commands::voice_listen,
            commands::voice_hear,
            commands::voice_end_listening,
            commands::attach_voice,
            commands::detach_voice,
            commands::cancel_voice,
            commands::voice_sample,
            commands::open_microphone_settings,
            commands::notification_status,
            commands::request_notification_permission,
            commands::send_test_notification,
            commands::open_notification_settings,
            commands::list_models,
            commands::prompt_commands,
            commands::search_prompt_files,
            commands::observation_tools,
            commands::focus_stream,
            commands::diagnostics,
            commands::agent_tools,
            commands::setup_status,
            commands::running_setup_terminals,
            commands::clipboard_file_paths,
            panel_window::window_under_pointer,
            panel_window::close_panel_window,
            panel_window::start_panel_window_drag,
            panel_window::toggle_panel_window_zoom,
            panel_window::panel_window_place,
            preview_canvas::preview_canvas_port,
            preview_view::preview_view_open,
            preview_view::preview_view_place,
            preview_view::preview_view_veil,
            preview_view::preview_view_go,
            preview_view::preview_view_url,
            preview_view::preview_view_close,
            linear_handoff::take_linear_handoff,
            links::take_links,
            view_menu::set_tools_menu,
            zoom::interface_zoom,
            zoom::zoom_step,
        ])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{legacy_data_dir_for, log_filter};

    #[test]
    fn legacy_data_dir_resolves_only_for_non_isolated_current_identifier() {
        let target = Path::new("/Users/tester/Library/Application Support/com.mergetray.app");
        assert_eq!(
            legacy_data_dir_for("com.mergetray.app", target, false),
            Some(
                Path::new("/Users/tester/Library/Application Support/com.harvitronix.mergetray")
                    .to_path_buf()
            )
        );
        assert_eq!(legacy_data_dir_for("com.mergetray.app", target, true), None);
        assert_eq!(
            legacy_data_dir_for("com.mergetray.app.updater-test", target, false),
            None
        );
    }

    #[test]
    fn release_builds_default_to_info_while_keeping_rust_log_overrides() {
        use tracing::level_filters::LevelFilter;

        let release = log_filter(None, false);
        assert_eq!(release.to_string(), "info");
        assert_eq!(release.max_level_hint(), Some(LevelFilter::INFO));

        let debug = log_filter(None, true);
        assert_eq!(debug.to_string(), "mergetray_core=debug,info");
        assert_eq!(debug.max_level_hint(), Some(LevelFilter::DEBUG));

        let override_in_release = log_filter(Some("mergetray_core=debug"), false);
        assert_eq!(override_in_release.to_string(), "mergetray_core=debug");
        assert_eq!(
            override_in_release.max_level_hint(),
            Some(LevelFilter::DEBUG)
        );

        assert_eq!(log_filter(Some("warn"), true).to_string(), "warn");
        // An invalid RUST_LOG falls back to the build default.
        assert_eq!(
            log_filter(Some("mergetray_core=notalevel"), false).to_string(),
            "info"
        );
    }
}
