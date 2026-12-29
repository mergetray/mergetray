//! Local triggers: `mergetray://` links and the `mergetray open` and
//! `mergetray hook` commands, for Shortcuts, Raycast, scripts, cron, and
//! other Mac apps.
//!
//! Three verbs, and nothing else:
//!
//! - `mergetray://stream/<stream id>` opens a stream.
//! - `mergetray://settings[/<section>]` opens Settings.
//! - `mergetray://hook/<trigger id>?token=…&key=value…` delivers to a
//!   trigger through its link source. The query becomes a JSON object body,
//!   or a `body` parameter carries raw JSON instead.
//!
//! Anything on this Mac, a web page included, can open a link. Opening a
//! view changes nothing, and a delivery is the same `ReceiveExternalEvent`
//! by `Actor::External` that the loopback port dispatches, through the
//! trigger's link source, so the token must match that source's and
//! matching and automations are unchanged. Nothing retries a link, so each
//! one is a new delivery. The app hands each link to [`Core::follow_link`]; the command
//! line sends the same [`Link`] over the control socket ([`run_command`]).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::{SessionId, StreamId, TriggerId, WorkflowId};
use crate::triggers::sources::SourceDefinition;
use crate::triggers::{self, DeliveryStatus, MAX_BODY_BYTES};

const SCHEME: &str = "mergetray";
/// Stands in for the link source's token in the examples Settings shows.
const SECRET_PLACEHOLDER: &str = "SECRET";
const TIMEOUT: Duration = Duration::from_secs(30);

/// A tab in Settings, as named in `mergetray://settings/<section>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SettingsSection {
    General,
    Agents,
    Dingus,
    Repositories,
    RemoteAccess,
    Triggers,
    Worktrees,
    Terminals,
    Completed,
    ActionLog,
}

impl SettingsSection {
    const ALL: [Self; 10] = [
        Self::General,
        Self::Agents,
        Self::Dingus,
        Self::Repositories,
        Self::RemoteAccess,
        Self::Triggers,
        Self::Worktrees,
        Self::Terminals,
        Self::Completed,
        Self::ActionLog,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Agents => "agents",
            Self::Dingus => "dingus",
            Self::Repositories => "repositories",
            Self::RemoteAccess => "remote-access",
            Self::Triggers => "triggers",
            Self::Worktrees => "worktrees",
            Self::Terminals => "terminals",
            Self::Completed => "completed",
            Self::ActionLog => "action-log",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|section| section.as_str().eq_ignore_ascii_case(text))
    }
}

/// A tool in a stream's window, as the Oracle names it in `open_stream`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum StreamTab {
    Context,
    Sessions,
    Design,
    Code,
    PullRequest,
    Workflow,
    Activity,
}

impl StreamTab {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Context => "Context",
            Self::Sessions => "Sessions",
            Self::Design => "Design",
            Self::Code => "Code",
            Self::PullRequest => "Pull Request",
            Self::Workflow => "Workflow",
            Self::Activity => "Activity",
        }
    }
}

/// A list on the Overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum OverviewMode {
    Inbox,
    PullRequests,
    Team,
    Snoozed,
    Done,
}

impl OverviewMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::PullRequests => "pull requests",
            Self::Team => "team",
            Self::Snoozed => "snoozed",
            Self::Done => "done",
        }
    }
}

/// A tab in Automations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AutomationsTab {
    Workflows,
    Routines,
    /// Shared nodes and triggers.
    Triggers,
}

impl AutomationsTab {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Workflows => "workflows",
            Self::Routines => "routines",
            Self::Triggers => "triggers",
        }
    }
}

/// Where the window goes: for a link, a notification, the menu, or the
/// Oracle's `open_stream` and `open_view`. Links name only streams and
/// Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum OpenTarget {
    Stream {
        stream_id: StreamId,
        /// The tool to bring forward; the stream's last tool when absent.
        #[serde(default)]
        tab: Option<StreamTab>,
        /// A session to show in Sessions.
        #[serde(default)]
        session_id: Option<SessionId>,
        /// A file to show in Code, from the repository's root.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        file: Option<String>,
    },
    Overview {
        mode: Option<OverviewMode>,
    },
    Metrics,
    Automations {
        tab: Option<AutomationsTab>,
    },
    Workflow {
        workflow_id: WorkflowId,
    },
    Settings {
        section: Option<SettingsSection>,
    },
}

impl OpenTarget {
    /// A stream with nothing else chosen.
    pub const fn stream(stream_id: StreamId) -> Self {
        Self::Stream {
            stream_id,
            tab: None,
            session_id: None,
            file: None,
        }
    }

    /// What opening this showed, naming the stream or workflow when known.
    fn describe(&self, name: Option<&str>) -> String {
        match self {
            Self::Stream { stream_id, tab, .. } => {
                let name = name.map_or_else(|| stream_id.to_string(), ToOwned::to_owned);
                match tab {
                    Some(tab) => format!("Opened stream {name} ({}).", tab.label()),
                    None => format!("Opened stream {name}."),
                }
            }
            Self::Overview { mode: None } => "Opened Overview.".to_owned(),
            Self::Overview { mode: Some(mode) } => format!("Opened Overview ({}).", mode.label()),
            Self::Metrics => "Opened Metrics.".to_owned(),
            Self::Automations { tab: None } => "Opened Automations.".to_owned(),
            Self::Automations { tab: Some(tab) } => {
                format!("Opened Automations ({}).", tab.label())
            }
            // Triggers moved to Automations; the old link still opens them there.
            Self::Settings {
                section: Some(SettingsSection::Triggers),
            } => "Opened Automations (triggers).".to_owned(),
            Self::Workflow { workflow_id } => format!(
                "Opened workflow {}.",
                name.map_or_else(|| workflow_id.to_string(), ToOwned::to_owned)
            ),
            Self::Settings { section: None } => "Opened Settings.".to_owned(),
            Self::Settings {
                section: Some(section),
            } => format!("Opened Settings ({}).", section.as_str()),
        }
    }
}

/// A delivery to a trigger through its link source, with that source's
/// token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookCall {
    pub trigger_id: TriggerId,
    pub token: Option<String>,
    pub body: String,
}

impl std::fmt::Debug for HookCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HookCall")
            .field("trigger_id", &self.trigger_id)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .field("body", &self.body)
            .finish()
    }
}

/// One local trigger, from a `mergetray://` link or the command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Open(OpenTarget),
    Hook(HookCall),
}

/// Opens a view in the app's window. The app sets it; the core calls it
/// after checking the target, so a link and the command line open the same
/// way.
#[derive(Clone)]
pub struct OpenHandler(pub Arc<dyn Fn(OpenTarget) + Send + Sync>);

impl std::fmt::Debug for OpenHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenHandler")
    }
}

/// What following a link did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    Opened(OpenTarget),
    Delivered {
        trigger: String,
        status: DeliveryStatus,
        detail: Option<String>,
    },
}

impl Followed {
    /// False when the trigger rejected the delivery or already had it: a
    /// local trigger that records nothing has failed.
    pub fn ok(&self) -> bool {
        !matches!(
            self,
            Self::Delivered {
                status: DeliveryStatus::Rejected | DeliveryStatus::Duplicate,
                ..
            }
        )
    }

    pub fn message(&self) -> String {
        match self {
            Self::Opened(target) => target.describe(None),
            Self::Delivered {
                trigger,
                status,
                detail,
            } => match status {
                DeliveryStatus::Accepted => format!("Delivered to {trigger}."),
                DeliveryStatus::Unmatched => format!(
                    "Delivered to {trigger}. It didn't match the trigger's rule, so no automation runs."
                ),
                DeliveryStatus::Duplicate => format!(
                    "{trigger} already has this delivery, so nothing was recorded and no automation runs."
                ),
                DeliveryStatus::Rejected => format!(
                    "{trigger} rejected the delivery: {}",
                    detail.as_deref().unwrap_or("the token doesn't match.")
                ),
            },
        }
    }
}

/// What the window shows for a link: a view to open, or how a delivery or
/// a bad link went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum LinkEvent {
    Open { target: OpenTarget },
    Report { ok: bool, message: String },
}

impl LinkEvent {
    /// The report for a followed link. Opening a view reports nothing; the
    /// view opening is the report.
    pub fn report(result: &Result<Followed, CoreError>) -> Option<Self> {
        match result {
            Ok(Followed::Opened(_)) => None,
            Ok(followed) => Some(Self::Report {
                ok: followed.ok(),
                message: followed.message(),
            }),
            Err(error) => Some(Self::Report {
                ok: false,
                message: error.to_string(),
            }),
        }
    }
}

const VERBS: &str = "MergeTray links open a stream (mergetray://stream/<stream id>), open Settings (mergetray://settings/<section>), or deliver to a trigger (mergetray://hook/<trigger id>?token=…).";

/// A link for an error message, without its query, which may hold a token.
fn redacted(text: &str) -> String {
    match text.trim().split_once('?') {
        Some((head, _query)) => format!("{head}?…"),
        None => text.trim().to_owned(),
    }
}

/// Parses a `mergetray://` link. Anything but the three verbs is an error.
pub fn parse(text: &str) -> Result<Link, CoreError> {
    let url = url::Url::parse(text.trim())
        .map_err(|error| CoreError::invalid(format!("Not a link ({error}): {}", redacted(text))))?;
    if !url.scheme().eq_ignore_ascii_case(SCHEME) {
        return Err(CoreError::invalid(format!(
            "Not a mergetray:// link: {}",
            redacted(text)
        )));
    }
    let mut parts: Vec<String> = url
        .host_str()
        .into_iter()
        .map(ToOwned::to_owned)
        .chain(url.path().split('/').map(ToOwned::to_owned))
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(CoreError::invalid(VERBS));
    }
    let verb = parts.remove(0).to_ascii_lowercase();
    let mut query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    match verb.as_str() {
        "stream" => {
            no_query(&verb, &query)?;
            let [id] = parts.as_slice() else {
                return Err(CoreError::invalid(
                    "Name one stream: mergetray://stream/<stream id>.",
                ));
            };
            let stream_id = StreamId::parse(id)
                .map_err(|_invalid| CoreError::invalid(format!("Not a stream ID: {id}")))?;
            Ok(Link::Open(OpenTarget::stream(stream_id)))
        }
        "settings" => {
            no_query(&verb, &query)?;
            let section = match parts.as_slice() {
                [] => None,
                [name] => Some(SettingsSection::parse(name).ok_or_else(|| {
                    CoreError::invalid(format!(
                        "Settings has no section {name}. Choose {}.",
                        SettingsSection::ALL.map(SettingsSection::as_str).join(", ")
                    ))
                })?),
                _ => {
                    return Err(CoreError::invalid(
                        "Name one section: mergetray://settings/<section>.",
                    ));
                }
            };
            Ok(Link::Open(OpenTarget::Settings { section }))
        }
        "hook" => {
            if url.fragment().is_some() {
                return Err(CoreError::invalid(
                    "Hook links cannot have a fragment. Encode # as %23 in field values.",
                ));
            }
            let [id] = parts.as_slice() else {
                return Err(CoreError::invalid(
                    "Name one trigger: mergetray://hook/<trigger id>?token=….",
                ));
            };
            let trigger_id = parse_trigger(id)?;
            let token = take(&mut query, "token")?;
            let raw = take(&mut query, "body")?;
            Ok(Link::Hook(HookCall {
                trigger_id,
                token,
                body: hook_body(query, raw)?,
            }))
        }
        _ => Err(CoreError::invalid(format!(
            "Unknown link {}. {VERBS}",
            redacted(text)
        ))),
    }
}

fn no_query(verb: &str, query: &[(String, String)]) -> Result<(), CoreError> {
    if query.is_empty() {
        Ok(())
    } else {
        Err(CoreError::invalid(format!(
            "mergetray://{verb} links take no query parameters."
        )))
    }
}

fn parse_trigger(id: &str) -> Result<TriggerId, CoreError> {
    TriggerId::parse(id).map_err(|_invalid| CoreError::invalid(format!("Not a trigger ID: {id}")))
}

/// Removes the one `name` parameter. Blank counts as missing; twice is an error.
fn take(query: &mut Vec<(String, String)>, name: &str) -> Result<Option<String>, CoreError> {
    let (found, rest): (Vec<_>, Vec<_>) = query.drain(..).partition(|(key, _)| key == name);
    *query = rest;
    match found.as_slice() {
        [] => Ok(None),
        [(_, value)] => Ok(Some(value.clone()).filter(|value| !value.trim().is_empty())),
        _ => Err(CoreError::invalid(format!("Give {name} once."))),
    }
}

/// The delivery body: `raw` JSON when given, else the fields as a JSON
/// object of strings. Either way it must fit a trigger's limit.
fn hook_body(fields: Vec<(String, String)>, raw: Option<String>) -> Result<String, CoreError> {
    let body = if let Some(raw) = raw {
        let _checked: Value = serde_json::from_str(&raw)
            .map_err(|error| CoreError::invalid(format!("The body isn't JSON: {error}")))?;
        raw
    } else {
        fields_body(fields)?
    };
    if body.len() > MAX_BODY_BYTES {
        return Err(too_large());
    }
    Ok(body)
}

fn too_large() -> CoreError {
    CoreError::invalid(format!(
        "Bodies are limited to {} KB.",
        MAX_BODY_BYTES / 1024
    ))
}

fn fields_body(fields: Vec<(String, String)>) -> Result<String, CoreError> {
    let mut object = BTreeMap::new();
    for (key, value) in fields {
        if key.trim().is_empty() {
            return Err(CoreError::invalid(
                "Each field needs a name, as in key=value.",
            ));
        }
        if object.contains_key(&key) {
            return Err(CoreError::invalid(format!("Give {key} once.")));
        }
        let _previous = object.insert(key, Value::String(value));
        if object.len() > 200 {
            return Err(CoreError::invalid("A delivery can have up to 200 fields."));
        }
    }
    Ok(serde_json::to_string(&object)?)
}

/// Quotes `text` for a shell command line when it needs it.
fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c))
    {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The `mergetray://hook` link for a trigger, with a placeholder token and
/// the field its match rule checks, when that's a top-level field.
pub(crate) fn hook_link(trigger: &triggers::Trigger) -> String {
    let mut link = format!("{SCHEME}://hook/{}?token={SECRET_PLACEHOLDER}", trigger.id);
    if let Some((key, value)) = example_field(trigger) {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        let _pair = query.append_pair(key, value);
        link.push('&');
        link.push_str(&query.finish());
    }
    link
}

/// The `mergetray hook` command line for a trigger, after the host's
/// `hook` prefix: its executable and any arguments that name this engine.
pub(crate) fn hook_command(prefix: &[String], trigger: &triggers::Trigger) -> String {
    let prefix = prefix
        .iter()
        .map(|arg| shell_quote(arg))
        .collect::<Vec<_>>()
        .join(" ");
    let mut command = format!("{prefix} hook {} --token {SECRET_PLACEHOLDER}", trigger.id);
    if let Some((key, value)) = example_field(trigger) {
        command.push(' ');
        command.push_str(&shell_quote(&format!("{key}={value}")));
    }
    command
}

fn example_field(trigger: &triggers::Trigger) -> Option<(&str, &str)> {
    let (path, equals) = match trigger.definition.match_rule.as_ref()? {
        triggers::MatchRule::Equals { path, equals } => (path, equals),
        triggers::MatchRule::All { all } => match all.as_slice() {
            [triggers::MatchCondition::Equals { path, equals }] => (path, equals),
            _ => return None,
        },
    };
    path.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        .then_some((path.as_str(), equals.as_str()))
}

impl Core {
    /// Opens a view or delivers to a trigger. A missing stream or trigger, a
    /// trigger without a link source, a missing token, and a window that
    /// can't open are errors; a rejected delivery is a
    /// [`Followed::Delivered`] that isn't [`Followed::ok`].
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "Link delivery expects an external event outcome."
    )]
    pub fn follow_link(&self, link: Link) -> Result<Followed, CoreError> {
        match link {
            Link::Open(target) => {
                let _shown = self.open_target(&target)?;
                Ok(Followed::Opened(target))
            }
            Link::Hook(call) => {
                let (name, source) = {
                    let conn = self.lock()?;
                    let trigger = triggers::store::require(&conn, call.trigger_id)?;
                    let source = triggers::sources::store::for_trigger(&conn, call.trigger_id)?
                        .into_iter()
                        .find(|source| matches!(source.definition, SourceDefinition::Link));
                    (trigger.definition.name, source)
                };
                let source = source.ok_or_else(|| {
                    CoreError::invalid(format!(
                        "{name} takes no links or commands. Add a link or command source to it in Automations, under Triggers."
                    ))
                })?;
                let token = call
                    .token
                    .as_deref()
                    .map(str::trim)
                    .filter(|token| !token.is_empty())
                    .ok_or_else(|| {
                        CoreError::invalid(format!(
                            "Deliveries to {name} need its token (token=… in a link, --token on the command line)."
                        ))
                    })?;
                let headers =
                    BTreeMap::from([("authorization".to_owned(), format!("Bearer {token}"))]);
                match self.deliver_external(
                    triggers::Transport::Link,
                    source.id,
                    headers,
                    call.body,
                )? {
                    ActionOutcome::ExternalEventReceived { status, detail, .. } => {
                        Ok(Followed::Delivered {
                            trigger: name,
                            status,
                            detail,
                        })
                    }
                    _ => Err(CoreError::invalid("Unexpected delivery result.")),
                }
            }
        }
    }
}

impl Core {
    /// Checks `target` and shows it in the window, returning what it
    /// showed. Opening a view changes nothing, so it isn't an action. A
    /// missing stream, session, or workflow and a window that can't open are
    /// errors.
    pub fn open_target(&self, target: &OpenTarget) -> Result<String, CoreError> {
        let name = {
            let conn = self.lock()?;
            match target {
                OpenTarget::Stream {
                    stream_id,
                    tab,
                    session_id,
                    file,
                } => {
                    let stream = crate::db::require_stream(&conn, *stream_id)?;
                    if file.is_some()
                        && (session_id.is_some() || tab.is_some_and(|tab| tab != StreamTab::Code))
                    {
                        return Err(CoreError::invalid(
                            "A file opens in Code. Leave out the session, and the tab or choose code.",
                        ));
                    }
                    if let Some(session_id) = session_id {
                        let session = crate::sessions::store::require_session(&conn, *session_id)?;
                        if session.stream_id != *stream_id {
                            return Err(CoreError::invalid(format!(
                                "Session {session_id} belongs to another stream."
                            )));
                        }
                        if tab.is_some_and(|tab| tab != StreamTab::Sessions) {
                            return Err(CoreError::invalid(
                                "A session opens in Sessions. Leave out tab, or choose sessions.",
                            ));
                        }
                    }
                    Some(stream.title)
                }
                OpenTarget::Workflow { workflow_id } => Some(
                    crate::workflows::store::require(&conn, *workflow_id)?
                        .definition
                        .name,
                ),
                OpenTarget::Overview { .. }
                | OpenTarget::Metrics
                | OpenTarget::Automations { .. }
                | OpenTarget::Settings { .. } => None,
            }
        };
        let open = self
            .deps
            .on_open
            .as_ref()
            .ok_or_else(|| CoreError::invalid("MergeTray has no window to open this in."))?;
        (open.0)(target.clone());
        Ok(target.describe(name.as_deref()))
    }
}

/// Answers a link sent over the control socket.
pub(crate) fn serve(core: &Core, link: &Value) -> Result<Value, String> {
    let link = Link::deserialize(link).map_err(|error| error.to_string())?;
    let followed = core.follow_link(link).map_err(|error| error.to_string())?;
    Ok(json!({ "ok": followed.ok(), "message": followed.message() }))
}

const USAGE: &str = "Usage:
  mergetray open <stream id | mergetray:// link>
  mergetray hook <trigger id> --token <token> [key=value ...] [--body <json> | --body -]

--body - reads the JSON body from standard input. Without --body, the
key=value pairs become a JSON object.";

/// Turns `open` and `hook` arguments into a link, without the app.
fn command_link(args: &[String], stdin: &mut dyn Read) -> Result<Link, CoreError> {
    match args {
        [verb, target] if verb == "open" => {
            if target.contains(':') {
                parse(target)
            } else {
                StreamId::parse(target.trim())
                    .map(|stream_id| Link::Open(OpenTarget::stream(stream_id)))
                    .map_err(|_invalid| {
                        CoreError::invalid(format!(
                            "Not a stream ID or mergetray:// link: {target}"
                        ))
                    })
            }
        }
        [verb, trigger, rest @ ..] if verb == "hook" => {
            let trigger_id = parse_trigger(trigger)?;
            let mut token = None;
            let mut raw = None;
            let mut fields = Vec::new();
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                match arg.as_str() {
                    "--token" => {
                        let value = rest
                            .next()
                            .ok_or_else(|| CoreError::invalid("--token needs a value."))?;
                        if token.replace(value.clone()).is_some() {
                            return Err(CoreError::invalid("Give --token once."));
                        }
                    }
                    "--body" => {
                        let value = rest.next().ok_or_else(|| {
                            CoreError::invalid("--body needs JSON, or - to read standard input.")
                        })?;
                        if raw.is_some() {
                            return Err(CoreError::invalid("Give --body once."));
                        }
                        raw = Some(if value == "-" {
                            read_body(stdin)?
                        } else {
                            value.clone()
                        });
                    }
                    _ => {
                        let (key, value) = arg.split_once('=').ok_or_else(|| {
                            CoreError::invalid(format!(
                                "Expected key=value, --token, or --body: {arg}"
                            ))
                        })?;
                        fields.push((key.to_owned(), value.to_owned()));
                    }
                }
            }
            if raw.is_some() && !fields.is_empty() {
                return Err(CoreError::invalid(
                    "Give the body as --body or as key=value fields, not both.",
                ));
            }
            Ok(Link::Hook(HookCall {
                trigger_id,
                token,
                body: hook_body(fields, raw)?,
            }))
        }
        _ => Err(CoreError::invalid(USAGE)),
    }
}

fn read_body(stdin: &mut dyn Read) -> Result<String, CoreError> {
    let mut body = String::new();
    let limit = u64::try_from(MAX_BODY_BYTES).unwrap_or(u64::MAX) + 1;
    let _read = stdin.take(limit).read_to_string(&mut body)?;
    if body.len() > MAX_BODY_BYTES {
        return Err(too_large());
    }
    Ok(body)
}

/// Runs `mergetray open` or `mergetray hook` against the running app's
/// control socket. `Ok` is what to print; `Err` is the failure to report,
/// including a rejected delivery.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Other I/O errors use the same connection message."
)]
pub fn run_command(args: &[String], socket: &Path, stdin: &mut dyn Read) -> Result<String, String> {
    let link = command_link(args, stdin).map_err(|error| error.to_string())?;
    let reply =
        call(socket, &json!({ "link": link }), TIMEOUT).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                "MergeTray isn't running. Open it, then try again.".to_owned()
            }
            _ => format!("Could not reach MergeTray: {error}"),
        })?;
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        return Err(error.to_owned());
    }
    let result = reply.get("result").unwrap_or(&Value::Null);
    let message = result
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("MergeTray sent no reply.")
        .to_owned();
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(message)
    } else {
        Err(message)
    }
}

/// Sends one JSON request over the control socket and reads its reply.
pub(crate) fn call(socket: &Path, request: &Value, timeout: Duration) -> std::io::Result<Value> {
    let mut stream = UnixStream::connect(socket)?;
    crate::local_socket::verify_same_user(&stream)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(request.to_string().as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    serde_json::from_reader(stream).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STREAM: &str = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
    const TRIGGER: &str = "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5c";

    fn hook(link: &str) -> HookCall {
        match parse(link).unwrap() {
            Link::Hook(call) => call,
            other @ Link::Open(_) => panic!("expected a hook, got {other:?}"),
        }
    }

    fn error(link: &str) -> String {
        parse(link).unwrap_err().to_string()
    }

    #[test]
    fn bad_links_say_what_is_wrong() {
        assert!(error("mergetray://run/rm-rf").contains("Unknown link"));
        // A token in a mistyped link stays out of the message.
        let typo = error(&format!("mergetray://hooks/{TRIGGER}?token=hunter2"));
        assert!(
            typo.contains("Unknown link") && !typo.contains("hunter2"),
            "{typo}"
        );
        let other = error("https://example.com/?token=hunter2");
        assert!(!other.contains("hunter2"), "{other}");
        assert!(error("mergetray://").contains("MergeTray links open"));
        assert!(error("https://example.com/stream/x").contains("Not a mergetray:// link"));
        assert!(error("not a link").contains("Not a link"));
        assert!(error("mergetray://stream/nope").contains("Not a stream ID"));
        assert!(error("mergetray://stream").contains("Name one stream"));
        assert!(error(&format!("mergetray://stream/{STREAM}/more")).contains("Name one stream"));
        assert!(error(&format!("mergetray://stream/{STREAM}?x=1")).contains("no query"));
        assert!(error("mergetray://settings/secrets").contains("no section secrets"));
        assert_eq!(
            parse("mergetray://settings/remote-access").unwrap(),
            Link::Open(OpenTarget::Settings {
                section: Some(SettingsSection::RemoteAccess),
            })
        );
        assert!(error("mergetray://hook").contains("Name one trigger"));
        assert!(error("mergetray://hook/abc?token=t").contains("Not a trigger ID"));
        let twice = format!("mergetray://hook/{TRIGGER}?token=a&token=b");
        assert!(error(&twice).contains("Give token once"));
        let bad_body = format!("mergetray://hook/{TRIGGER}?token=t&body=%7Bnope");
        assert!(error(&bad_body).contains("isn't JSON"));
    }

    #[test]
    fn hook_links_carry_the_token_and_a_body() {
        let call = hook(&format!(
            "mergetray://hook/{TRIGGER}?token=s%26cret&status=firing&note=two+words%21"
        ));
        assert_eq!(call.trigger_id, TriggerId::parse(TRIGGER).unwrap());
        assert_eq!(call.token.as_deref(), Some("s&cret"));
        assert_eq!(call.body, r#"{"note":"two words!","status":"firing"}"#);
        // A raw body takes precedence over the other fields.
        let call = hook(&format!(
            "mergetray://hook/{TRIGGER}?status=ignored&body=%7B%22n%22%3A1%7D"
        ));
        assert_eq!(call.token, None);
        assert_eq!(call.body, r#"{"n":1}"#);
        assert_eq!(hook(&format!("mergetray://hook/{TRIGGER}")).body, "{}");
        // The token never reaches debug output.
        let call = hook(&format!("mergetray://hook/{TRIGGER}?token=hunter2"));
        assert!(!format!("{call:?}").contains("hunter2"));
    }
}
