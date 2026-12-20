//! Best-effort anonymous pings for active desktop installs (DAU/WAU/MAU) and version adoption.

use std::env;
use std::sync::Arc;
use std::time::Duration;

use mergetray_core::Core;
use mergetray_core::time::{Clock, SystemClock, Timestamp};
use serde::Serialize;
use serde_json::{Value, json};

const CI_ENV_VARS: &[&str] = &[
    "CI",
    "GITHUB_ACTIONS",
    "GITLAB_CI",
    "CIRCLECI",
    "BUILDKITE",
    "JENKINS_URL",
    "TEAMCITY_VERSION",
];

const PLACEHOLDER_INSTALL_ID: &str = "<random-install-id>";
const PERIODIC_PING_INTERVAL_MS: i64 = 24 * 60 * 60 * 1_000;
const PERIODIC_PING_POLL_INTERVAL: Duration = Duration::from_hours(1);

/// Static process-level telemetry inputs stored in Tauri state.
#[derive(Debug, Clone)]
pub(crate) struct TelemetryConfig {
    pub(crate) version: String,
    pub(crate) isolated: bool,
}

/// Whether this build and environment can send pings, plus the exact JSON
/// payload that would be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LaunchTelemetryStatus {
    pub(crate) state: LaunchTelemetryState,
    pub(crate) sample_payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum LaunchTelemetryState {
    /// Official release build with `MERGETRAY_TELEMETRY_URL` configured and no opt-out env var.
    Supported,
    /// Debug build or local build with `MERGETRAY_TELEMETRY_URL` unset.
    LocalBuild,
    /// Running with an isolated data directory (`MERGETRAY_DATA_DIR`).
    IsolatedDataDir,
    /// Disabled by an environment variable (`DO_NOT_TRACK`, `MERGETRAY_TELEMETRY`, or CI).
    DisabledByEnv { env_var: &'static str },
}

pub(crate) fn status(
    version: &str,
    isolated: bool,
    install_id: Option<&str>,
) -> LaunchTelemetryStatus {
    status_with(
        option_env!("MERGETRAY_TELEMETRY_URL"),
        version,
        install_id,
        cfg!(debug_assertions),
        isolated,
        |key| env::var(key).ok(),
    )
}

/// Sends a ping on startup and once every 24 hours while the app stays open.
pub(super) fn start(core: Arc<Core>, config: TelemetryConfig) {
    let Some(endpoint) = configured_endpoint(
        option_env!("MERGETRAY_TELEMETRY_URL"),
        cfg!(debug_assertions),
        config.isolated,
        |key| env::var(key).ok(),
    ) else {
        return;
    };
    let endpoint = endpoint.to_owned();
    let result = std::thread::Builder::new()
        .name("mergetray-telemetry".to_owned())
        .spawn(move || {
            let mut last_ping = None;
            loop {
                if periodic_ping_due(&mut last_ping, SystemClock.now())
                    && let Ok(Some(install_id)) = core.telemetry_install_id()
                {
                    let event = payload(&install_id, &config.version);
                    if let Err(error) = tauri::async_runtime::block_on(send(&endpoint, &event)) {
                        tracing::debug!(%error, "could not send telemetry ping");
                    }
                }
                std::thread::sleep(PERIODIC_PING_POLL_INTERVAL);
            }
        });
    if let Err(error) = result {
        tracing::debug!(%error, "could not start telemetry thread");
    }
}

fn periodic_ping_due(last_ping: &mut Option<Timestamp>, now: Timestamp) -> bool {
    match *last_ping {
        None => {
            *last_ping = Some(now);
            true
        }
        Some(previous) if now < previous => {
            // System clock moved backwards; re-anchor so pings don't stall waiting for a future time.
            *last_ping = Some(now);
            false
        }
        Some(previous) => {
            if now.as_millis().saturating_sub(previous.as_millis()) >= PERIODIC_PING_INTERVAL_MS {
                *last_ping = Some(now);
                true
            } else {
                false
            }
        }
    }
}

fn configured_endpoint<F>(
    endpoint: Option<&str>,
    debug_build: bool,
    isolated: bool,
    get_env: F,
) -> Option<&str>
where
    F: Fn(&str) -> Option<String>,
{
    let configured = endpoint.map(str::trim).filter(|url| !url.is_empty());
    if debug_build || isolated || env_opt_out_with(get_env).is_some() {
        return None;
    }
    configured
}

fn status_with<F>(
    endpoint: Option<&str>,
    version: &str,
    install_id: Option<&str>,
    debug_build: bool,
    isolated: bool,
    get_env: F,
) -> LaunchTelemetryStatus
where
    F: Fn(&str) -> Option<String>,
{
    let configured_url = endpoint.map(str::trim).filter(|url| !url.is_empty());
    let state = if debug_build || configured_url.is_none() {
        LaunchTelemetryState::LocalBuild
    } else if isolated {
        LaunchTelemetryState::IsolatedDataDir
    } else if let Some(env_var) = env_opt_out_with(get_env) {
        LaunchTelemetryState::DisabledByEnv { env_var }
    } else {
        LaunchTelemetryState::Supported
    };
    let display_id = install_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(PLACEHOLDER_INSTALL_ID);
    LaunchTelemetryStatus {
        state,
        sample_payload: payload(display_id, version),
    }
}

fn env_opt_out_with<F>(get_env: F) -> Option<&'static str>
where
    F: Fn(&str) -> Option<String>,
{
    if get_env("DO_NOT_TRACK").is_some_and(|value| is_truthy(&value)) {
        return Some("DO_NOT_TRACK");
    }
    if get_env("MERGETRAY_TELEMETRY").is_some_and(|value| is_falsy(&value)) {
        return Some("MERGETRAY_TELEMETRY");
    }
    CI_ENV_VARS
        .iter()
        .copied()
        .find(|&name| get_env(name).is_some_and(|value| is_ci_active(&value)))
}

fn is_truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes"
    )
}

fn is_falsy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "0" | "false" | "off" | "no"
    )
}

fn is_ci_active(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && !is_falsy(trimmed)
}

fn payload(install_id: &str, version: &str) -> Value {
    json!({
        "installId": install_id,
        "version": version,
    })
}

async fn send(endpoint: &str, event: &Value) -> Result<(), reqwest::Error> {
    // Use the same TLS provider as the updater, regardless of which runs first.
    #[expect(
        deprecated,
        reason = "matches tauri-plugin-updater's ring TLS provider until it migrates off ring"
    )]
    let _provider = rustls::crypto::ring::default_provider().install_default();
    let _response = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .user_agent("MergeTray")
        .build()?
        .post(endpoint)
        .json(event)
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_URL: &str = "https://mergetray-ping.example.workers.dev/ping";
    const SAMPLE_ID: &str = "550e8400-e29b-41d4-a716-446655440000";

    fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_string())
        }
    }

    #[test]
    fn ping_payload_has_exact_fields() {
        let supported = status_with(
            Some(SAMPLE_URL),
            "0.4.2",
            Some(SAMPLE_ID),
            false,
            false,
            env_from(&[]),
        );
        let object = supported.sample_payload.as_object().unwrap();
        assert_eq!(object.len(), 2);
        assert_eq!(object.get("installId"), Some(&json!(SAMPLE_ID)));
        assert_eq!(object.get("version"), Some(&json!("0.4.2")));
    }

    #[test]
    fn blank_endpoint_is_treated_as_local_build() {
        let blank = status_with(
            Some("   "),
            "0.4.2",
            Some(SAMPLE_ID),
            false,
            false,
            env_from(&[]),
        );
        assert_eq!(blank.state, LaunchTelemetryState::LocalBuild);
        assert_eq!(
            configured_endpoint(Some("   "), false, false, env_from(&[])),
            None
        );
    }

    #[test]
    fn env_opt_out_honors_do_not_track() {
        assert_eq!(
            env_opt_out_with(env_from(&[("DO_NOT_TRACK", "1")])),
            Some("DO_NOT_TRACK")
        );
        assert_eq!(
            env_opt_out_with(env_from(&[("DO_NOT_TRACK", " true ")])),
            Some("DO_NOT_TRACK")
        );
        assert_eq!(
            env_opt_out_with(env_from(&[("DO_NOT_TRACK", "YES")])),
            Some("DO_NOT_TRACK")
        );
        assert_eq!(env_opt_out_with(env_from(&[("DO_NOT_TRACK", "0")])), None);
        assert_eq!(env_opt_out_with(env_from(&[("DO_NOT_TRACK", "")])), None);
    }

    #[test]
    fn env_opt_out_honors_mergetray_telemetry() {
        assert_eq!(
            env_opt_out_with(env_from(&[("MERGETRAY_TELEMETRY", "0")])),
            Some("MERGETRAY_TELEMETRY")
        );
        assert_eq!(
            env_opt_out_with(env_from(&[("MERGETRAY_TELEMETRY", "false")])),
            Some("MERGETRAY_TELEMETRY")
        );
        assert_eq!(
            env_opt_out_with(env_from(&[("MERGETRAY_TELEMETRY", "OFF")])),
            Some("MERGETRAY_TELEMETRY")
        );
        assert_eq!(
            env_opt_out_with(env_from(&[("MERGETRAY_TELEMETRY", " no ")])),
            Some("MERGETRAY_TELEMETRY")
        );
        assert_eq!(
            env_opt_out_with(env_from(&[("MERGETRAY_TELEMETRY", "1")])),
            None
        );
    }

    #[test]
    fn env_opt_out_honors_ci_variables() {
        assert_eq!(env_opt_out_with(env_from(&[("CI", "true")])), Some("CI"));
        assert_eq!(
            env_opt_out_with(env_from(&[("GITHUB_ACTIONS", "true")])),
            Some("GITHUB_ACTIONS")
        );
        assert_eq!(env_opt_out_with(env_from(&[("CI", "")])), None);
        assert_eq!(env_opt_out_with(env_from(&[("CI", "0")])), None);
        assert_eq!(env_opt_out_with(env_from(&[("CI", "false")])), None);
    }

    #[test]
    fn status_reports_build_and_env_reasons() {
        let supported = status_with(
            Some(SAMPLE_URL),
            "0.4.2",
            Some(SAMPLE_ID),
            false,
            false,
            env_from(&[]),
        );
        assert_eq!(supported.state, LaunchTelemetryState::Supported);
        assert_eq!(
            supported.sample_payload,
            json!({
                "installId": SAMPLE_ID,
                "version": "0.4.2",
            })
        );

        let disabled_id = status_with(Some(SAMPLE_URL), "0.4.2", None, false, false, env_from(&[]));
        assert_eq!(
            disabled_id.sample_payload.get("installId"),
            Some(&json!(PLACEHOLDER_INSTALL_ID))
        );

        let local = status_with(None, "0.4.2", Some(SAMPLE_ID), false, false, env_from(&[]));
        assert_eq!(local.state, LaunchTelemetryState::LocalBuild);

        let debug = status_with(
            Some(SAMPLE_URL),
            "0.4.2",
            Some(SAMPLE_ID),
            true,
            false,
            env_from(&[]),
        );
        assert_eq!(debug.state, LaunchTelemetryState::LocalBuild);

        let isolated = status_with(
            Some(SAMPLE_URL),
            "0.4.2",
            Some(SAMPLE_ID),
            false,
            true,
            env_from(&[]),
        );
        assert_eq!(isolated.state, LaunchTelemetryState::IsolatedDataDir);

        let env_disabled = status_with(
            Some(SAMPLE_URL),
            "0.4.2",
            Some(SAMPLE_ID),
            false,
            false,
            env_from(&[("DO_NOT_TRACK", "1")]),
        );
        assert_eq!(
            env_disabled.state,
            LaunchTelemetryState::DisabledByEnv {
                env_var: "DO_NOT_TRACK"
            }
        );
    }

    #[test]
    fn configured_endpoint_gates_on_build_isolation_and_env() {
        assert_eq!(
            configured_endpoint(Some(SAMPLE_URL), false, false, env_from(&[])),
            Some(SAMPLE_URL)
        );
        assert_eq!(configured_endpoint(None, false, false, env_from(&[])), None);
        assert_eq!(
            configured_endpoint(Some(SAMPLE_URL), true, false, env_from(&[])),
            None
        );
        assert_eq!(
            configured_endpoint(Some(SAMPLE_URL), false, true, env_from(&[])),
            None
        );
        assert_eq!(
            configured_endpoint(
                Some(SAMPLE_URL),
                false,
                false,
                env_from(&[("DO_NOT_TRACK", "1")])
            ),
            None
        );
        assert_eq!(
            configured_endpoint(
                Some(SAMPLE_URL),
                false,
                false,
                env_from(&[("MERGETRAY_TELEMETRY", "0")])
            ),
            None
        );
        assert_eq!(
            configured_endpoint(Some(SAMPLE_URL), false, false, env_from(&[("CI", "true")])),
            None
        );
    }

    #[test]
    fn periodic_ping_due_tracks_wall_clock_interval_and_clock_rollback() {
        const HOUR_MS: i64 = 60 * 60 * 1_000;
        let start = Timestamp::from_millis(100 * HOUR_MS);
        let mut last_ping = None;

        // First check sends immediately and records the timestamp.
        assert!(periodic_ping_due(&mut last_ping, start));
        assert_eq!(last_ping, Some(start));

        // Less than 24 hours later does not send.
        assert!(!periodic_ping_due(
            &mut last_ping,
            start.plus_millis(23 * HOUR_MS)
        ));
        assert_eq!(last_ping, Some(start));

        // At 24 hours of wall-clock time (e.g. after overnight sleep), sends and advances.
        let next_day = start.plus_millis(PERIODIC_PING_INTERVAL_MS);
        assert!(periodic_ping_due(&mut last_ping, next_day));
        assert_eq!(last_ping, Some(next_day));

        // Clock moving backwards re-anchors without sending immediately.
        let rolled_back = Timestamp::from_millis(next_day.as_millis() - 2 * HOUR_MS);
        assert!(!periodic_ping_due(&mut last_ping, rolled_back));
        assert_eq!(last_ping, Some(rolled_back));

        // 24 hours after the re-anchored timestamp sends again.
        let after_rollback = rolled_back.plus_millis(PERIODIC_PING_INTERVAL_MS);
        assert!(periodic_ping_due(&mut last_ping, after_rollback));
        assert_eq!(last_ping, Some(after_rollback));
    }
}
