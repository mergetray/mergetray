use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::CoreError;

/// Specialized session capabilities that unlock extra MergeTray MCP tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each session capability independently enables its scoped MCP tool group"
)]
pub(crate) struct SessionToolScope {
    pub(crate) ordinary: bool,
    pub(crate) preview_setup: bool,
    pub(crate) active_review: bool,
    pub(crate) workflow_memory: bool,
    pub(crate) cross_stream_and_automation: bool,
}

impl SessionToolScope {
    #[cfg(test)]
    pub(crate) const ALL: Self = Self {
        ordinary: true,
        preview_setup: true,
        active_review: true,
        workflow_memory: true,
        cross_stream_and_automation: true,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolScope {
    Session,
    Ordinary,
    PreviewSetup,
    ActiveReview,
    WorkflowMemory,
    CrossStreamAndAutomation,
}

impl ToolScope {
    const fn matches(self, scope: SessionToolScope) -> bool {
        match self {
            Self::Session => true,
            Self::Ordinary => scope.ordinary,
            Self::PreviewSetup => scope.preview_setup,
            Self::ActiveReview => scope.active_review,
            Self::WorkflowMemory => scope.workflow_memory,
            Self::CrossStreamAndAutomation => scope.cross_stream_and_automation,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Session,
    Orchestration,
    Streams,
    Configuration,
    History,
    Reviews,
    Context,
}

#[derive(Deserialize)]
struct Source {
    #[serde(default, rename = "$defs")]
    definitions: Value,
    tools: Vec<Descriptor>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Annotations {
    read_only_hint: bool,
    destructive_hint: bool,
    open_world_hint: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Descriptor {
    name: String,
    description: String,
    input_schema: serde_json::Map<String, Value>,
    annotations: Annotations,
}

struct Tool {
    scope: ToolScope,
    group: Group,
    descriptor: Descriptor,
    validator: jsonschema::Validator,
}

pub(super) struct Catalog(Vec<Tool>);

impl Catalog {
    fn load() -> Result<Self, String> {
        let mut tools = Vec::new();
        let groups: &[(Group, &str)] = &[
            (Group::Session, include_str!("session.json")),
            (Group::Orchestration, include_str!("orchestration.json")),
            (Group::Streams, include_str!("streams.json")),
            (Group::Configuration, include_str!("configuration.json")),
            (Group::History, include_str!("history.json")),
            (Group::Reviews, include_str!("reviews.json")),
            (Group::Context, include_str!("context.json")),
        ];
        for &(group, source) in groups {
            let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
            for mut descriptor in source.tools {
                let scope = session_tool_scope(group, descriptor.name.as_str());
                let mut selected = serde_json::Map::new();
                for value in descriptor.input_schema.values() {
                    referenced_definitions(value, &source.definitions, &mut selected);
                }
                if !selected.is_empty() {
                    let _previous = descriptor
                        .input_schema
                        .insert("$defs".to_owned(), Value::Object(selected));
                }
                let validator = jsonschema::validator_for(&json!(descriptor.input_schema))
                    .map_err(|error| format!("Invalid schema for {}: {error}", descriptor.name))?;
                tools.push(Tool {
                    scope,
                    group,
                    descriptor,
                    validator,
                });
            }
        }
        Ok(Self(tools))
    }

    pub(super) fn list(&self, scope: SessionToolScope) -> impl Iterator<Item = &Descriptor> {
        self.0
            .iter()
            .filter(move |tool| tool.scope.matches(scope))
            .map(|tool| &tool.descriptor)
    }

    pub(super) fn contains(&self, scope: SessionToolScope, name: &str) -> bool {
        self.0
            .iter()
            .any(|tool| tool.scope.matches(scope) && tool.descriptor.name == name)
    }

    pub(super) fn validate(
        &self,
        scope: SessionToolScope,
        name: &str,
        args: &Value,
    ) -> Result<Group, CoreError> {
        let tool = self
            .0
            .iter()
            .find(|tool| tool.scope.matches(scope) && tool.descriptor.name == name)
            .ok_or_else(|| CoreError::invalid("Unknown MergeTray tool."))?;
        tool.validator.validate(args).map_err(|error| {
            CoreError::invalid(format!(
                "Invalid {name} arguments at {}.",
                error.instance_path()
            ))
        })?;
        Ok(tool.group)
    }
}

fn session_tool_scope(group: Group, name: &str) -> ToolScope {
    match (group, name) {
        (_, "save_preview_command") => ToolScope::PreviewSetup,
        (_, "read_review_diff" | "add_review_comment" | "report_review_coverage") => {
            ToolScope::ActiveReview
        }
        (_, "start_local_review" | "re_review_pull_request") => ToolScope::Ordinary,
        (_, "save_workflow_memory") => ToolScope::WorkflowMemory,
        (Group::Orchestration, "create_stream") | (Group::Configuration, _) => {
            ToolScope::CrossStreamAndAutomation
        }
        (Group::Orchestration | Group::History | Group::Streams, _) => ToolScope::Ordinary,
        _ => ToolScope::Session,
    }
}

pub(super) fn get() -> Result<&'static Catalog, CoreError> {
    static CATALOG: LazyLock<Result<Catalog, String>> = LazyLock::new(Catalog::load);
    CATALOG
        .as_ref()
        .map_err(|error| CoreError::invalid(error.as_str()))
}

// Each tool carries only its reachable definitions, keeping tools/list small.
fn referenced_definitions(
    value: &Value,
    catalog: &Value,
    selected: &mut serde_json::Map<String, Value>,
) {
    match value {
        Value::Object(object) => {
            if let Some(name) = object
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/$defs/"))
                && !selected.contains_key(name)
                && let Some(definition) = catalog.get(name)
            {
                let _previous = selected.insert(name.to_owned(), definition.clone());
                referenced_definitions(definition, catalog, selected);
            }
            for value in object.values() {
                referenced_definitions(value, catalog, selected);
            }
        }
        Value::Array(array) => {
            for value in array {
                referenced_definitions(value, catalog, selected);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

#[cfg(test)]
mod docs {
    use std::fmt::Write;

    fn render() -> String {
        let mut doc = String::from(
            "# MergeTray MCP tools\n\nGenerated from the runtime catalog. See [MCP](MCP.md) for scopes, authorization and regeneration. \
             A trailing `?` marks an optional argument. Each group links to its full input schemas.\n",
        );
        let mut group = None;
        for tool in &super::get().unwrap().0 {
            if group != Some(tool.group) {
                group = Some(tool.group);
                let label = format!("{:?}", tool.group);
                writeln!(
                    doc,
                    "\n## [{label}](../crates/core/src/external_actions/{}.json)",
                    label.to_lowercase()
                )
                .unwrap();
            }
            let descriptor = &tool.descriptor;
            let schema = &descriptor.input_schema;
            let required = schema.get("required").and_then(serde_json::Value::as_array);
            let args = schema["properties"]
                .as_object()
                .unwrap()
                .keys()
                .map(|name| {
                    if required.is_some_and(|keys| keys.iter().any(|key| key == name)) {
                        name.clone()
                    } else {
                        format!("{name}?")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let hints = descriptor.annotations;
            let mut labels = format!("**{:?}**", tool.scope);
            if hints.read_only_hint {
                labels.push_str(" · read-only");
            }
            if hints.destructive_hint {
                labels.push_str(" · destructive");
            }
            if hints.open_world_hint {
                labels.push_str(" · open world");
            }
            writeln!(
                doc,
                "\n### `{}`\n\n{labels} · `({args})`\n\n{}",
                descriptor.name, descriptor.description
            )
            .unwrap();
        }
        doc
    }

    const PATH: &str = "../../docs/MCP-TOOLS.md";

    #[test]
    fn catalog_is_current() {
        let actual = std::fs::read_to_string(PATH).expect("read docs/MCP-TOOLS.md");
        assert!(
            actual == render(),
            "Run cargo test -p mergetray-core --lib regenerate_mcp_catalog -- --ignored"
        );
    }

    #[test]
    #[ignore = "writes docs/MCP-TOOLS.md"]
    fn regenerate_mcp_catalog() {
        std::fs::write(PATH, render()).unwrap();
    }
}
