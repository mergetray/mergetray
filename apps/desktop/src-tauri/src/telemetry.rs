//! Best-effort counts of desktop app launches by release version.

use std::env;
use std::time::Duration;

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

const PLACEHOLDER_SITE: &str = "<plausible-site>";

/// Whether this build and environment can send launch counts, plus the exact
/// JSON payload that would be sent.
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
    /// Official release build with `MERGETRAY_PLAUSIBLE_SITE` configured and no opt-out env var.
    Supported,
    /// Debug build or local build with `MERGETRAY_PLAUSIBLE_SITE` unset.
    LocalBuild,
    /// Running with an isolated data directory (`MERGETRAY_DATA_DIR`).
    IsolatedDataDir,
    /// Disabled by an environment variable (`DO_NOT_TRACK`, `MERGETRAY_TELEMETRY`, or CI).
    DisabledByEnv { env_var: &'static str },
}

pub(super) fn status(version: &str, isolated: bool) -> LaunchTelemetryStatus {
    status_with(
        option_env!("MERGETRAY_PLAUSIBLE_SITE"),
        version,
        cfg!(debug_assertions),
        isolated,
        |key| env::var(key).ok(),
    )
}

pub(super) fn record_launch(current: &LaunchTelemetryStatus, setting_enabled: bool) {
    let Some(event) = event_for_status(current, setting_enabled) else {
        return;
    };
    let _task = tauri::async_runtime::spawn(async move {
        if let Err(error) = send(&event).await {
            tracing::debug!(%error, "could not report app launch");
        }
    });
}

fn event_for_status(current: &LaunchTelemetryStatus, setting_enabled: bool) -> Option<Value> {
    (setting_enabled && current.state == LaunchTelemetryState::Supported)
        .then(|| current.sample_payload.clone())
}

fn status_with<F>(
    site: Option<&str>,
    version: &str,
    debug_build: bool,
    isolated: bool,
    get_env: F,
) -> LaunchTelemetryStatus
where
    F: Fn(&str) -> Option<String>,
{
    let configured_site = site.map(str::trim).filter(|site| !site.is_empty());
    let state = if debug_build || configured_site.is_none() {
        LaunchTelemetryState::LocalBuild
    } else if isolated {
        LaunchTelemetryState::IsolatedDataDir
    } else if let Some(env_var) = env_opt_out_with(get_env) {
        LaunchTelemetryState::DisabledByEnv { env_var }
    } else {
        LaunchTelemetryState::Supported
    };
    let display_site = configured_site.unwrap_or(PLACEHOLDER_SITE);
    LaunchTelemetryStatus {
        state,
        sample_payload: payload(display_site, version),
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

fn payload(site: &str, version: &str) -> Value {
    json!({
        "name": "pageview",
        "domain": site,
        "url": format!("https://{site}/versions/{version}"),
    })
}

async fn send(event: &Value) -> Result<(), reqwest::Error> {
    // Use the same TLS provider as the updater, regardless of which runs first.
    #[expect(
        deprecated,
        reason = "matches tauri-plugin-updater's ring TLS provider until it migrates off ring"
    )]
    let _provider = rustls::crypto::ring::default_provider().install_default();
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .user_agent("MergeTray")
        .build()?
        .post("https://plausible.io/api/event")
        .json(event)
        .send()
        .await?
        .error_for_status()?;
    if response.headers().contains_key("x-plausible-dropped") {
        tracing::debug!("Plausible dropped the app launch event");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_string())
        }
    }

    #[test]
    fn launch_payload_has_exact_plausible_fields() {
        let supported = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            false,
            env_from(&[]),
        );
        let event = event_for_status(&supported, true).unwrap();
        let object = event.as_object().unwrap();
        assert_eq!(object.len(), 3);
        assert_eq!(object.get("name"), Some(&json!("pageview")));
        assert_eq!(object.get("domain"), Some(&json!("app.mergetray.com")));
        assert_eq!(
            object.get("url"),
            Some(&json!("https://app.mergetray.com/versions/0.4.2"))
        );
    }

    #[test]
    fn blank_site_is_treated_as_local_build() {
        let blank = status_with(Some("   "), "0.4.2", false, false, env_from(&[]));
        assert_eq!(blank.state, LaunchTelemetryState::LocalBuild);
        assert_eq!(event_for_status(&blank, true), None);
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
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            false,
            env_from(&[]),
        );
        assert_eq!(supported.state, LaunchTelemetryState::Supported);
        assert_eq!(
            supported.sample_payload,
            json!({
                "name": "pageview",
                "domain": "app.mergetray.com",
                "url": "https://app.mergetray.com/versions/0.4.2",
            })
        );

        let local = status_with(None, "0.4.2", false, false, env_from(&[]));
        assert_eq!(local.state, LaunchTelemetryState::LocalBuild);
        assert_eq!(
            local.sample_payload.get("url"),
            Some(&json!("https://<plausible-site>/versions/0.4.2"))
        );

        let debug = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            true,
            false,
            env_from(&[]),
        );
        assert_eq!(debug.state, LaunchTelemetryState::LocalBuild);

        let isolated = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            true,
            env_from(&[]),
        );
        assert_eq!(isolated.state, LaunchTelemetryState::IsolatedDataDir);

        let env_disabled = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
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
    fn event_for_status_only_sends_when_supported_and_enabled() {
        let supported = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            false,
            env_from(&[]),
        );
        assert_eq!(
            event_for_status(&supported, true),
            Some(json!({
                "name": "pageview",
                "domain": "app.mergetray.com",
                "url": "https://app.mergetray.com/versions/0.4.2",
            }))
        );
        assert_eq!(event_for_status(&supported, false), None);

        let local = status_with(None, "0.4.2", false, false, env_from(&[]));
        assert_eq!(event_for_status(&local, true), None);

        let isolated = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            true,
            env_from(&[]),
        );
        assert_eq!(event_for_status(&isolated, true), None);

        let dnt = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            false,
            env_from(&[("DO_NOT_TRACK", "1")]),
        );
        assert_eq!(event_for_status(&dnt, true), None);

        let opt_out = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            false,
            env_from(&[("MERGETRAY_TELEMETRY", "0")]),
        );
        assert_eq!(event_for_status(&opt_out, true), None);

        let ci = status_with(
            Some("app.mergetray.com"),
            "0.4.2",
            false,
            false,
            env_from(&[("CI", "true")]),
        );
        assert_eq!(event_for_status(&ci, true), None);
    }
}
