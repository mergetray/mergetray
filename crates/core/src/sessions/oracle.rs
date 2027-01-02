//! Dingus's system prompt, composed from parts.
//!
//! The persona ships as a bundled default that a person can override in
//! Settings; the hard limits, style rules, and operating rules always come
//! from the bundled files, so no override can drop them. The learned "How
//! they talk" section is lifted out of his memory doc, and live workspace
//! state goes last so the stable text stays cacheable.

use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::ActionId;
use crate::service::Core;

/// The persona a new conversation gets unless the person customized it.
pub(crate) const DEFAULT_PERSONA: &str = include_str!("oracle/persona.md");
const LIMITS: &str = include_str!("oracle/limits.md");
const STYLE_RULES: &str = include_str!("oracle/style.md");
const OPERATING: &str = include_str!("oracle/operating.md");
const VOICE: &str = include_str!("oracle/voice.md");

/// The memory section Dingus keeps about how the person talks.
pub(crate) const STYLE_HEADING: &str = "How they talk";
const MAX_STYLE_CHARS: usize = 1_200;
const NO_STYLE_YET: &str = "Nothing learned yet. Start plain, short, and unhurried.";
const MAX_PERSONA_CHARS: usize = 20_000;
/// Number of recent Dingus conversations surfaced in each new brief for continuity.
const RECENT_ORACLE_CHATS: u32 = 5;
const MAX_RECENT_CHAT_TITLE_CHARS: usize = 120;

/// Where a part of the prompt comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PromptSource {
    /// Bundled with MergeTray, and could be customized.
    Default,
    /// The person's own text in place of the default.
    Customized,
    /// Bundled with MergeTray and never overridden.
    Fixed,
    /// Written into Dingus's memory, by him or the person.
    Learned,
    /// Workspace state read when the conversation starts.
    Live,
}

/// One labeled part of Dingus's prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PromptPart {
    pub title: String,
    pub source: PromptSource,
    pub text: String,
}

/// The persona in use and how it relates to the bundled default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DingusPersona {
    pub text: String,
    pub default_text: String,
    pub customized: bool,
    /// The bundled default changed since the person customized it.
    pub default_changed: bool,
}

/// What a new Dingus conversation is told, part by part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DingusPrompt {
    pub persona: DingusPersona,
    /// The learned "How they talk" lines, as his memory has them.
    pub style: Option<String>,
    pub parts: Vec<PromptPart>,
}

impl DingusPrompt {
    /// The prompt as one text, the way the agent receives it.
    pub(crate) fn text(&self) -> String {
        self.parts
            .iter()
            .map(|part| part.text.trim())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// A saved persona and the default it was written against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PersonaOverride {
    pub text: String,
    pub base_default_hash: String,
}

/// Everything the prompt is composed from.
pub(crate) struct OracleInputs<'a> {
    /// His memory doc (the Oracle stream's context doc).
    pub memory: &'a str,
    pub persona: Option<&'a PersonaOverride>,
    /// What the person named him: the skin in use's name, or `None` for Dingus.
    pub name: Option<&'a str>,
    pub repositories: &'a [String],
    pub open_streams: &'a [String],
    pub recent_chats: &'a [String],
    /// The Oracle scratch folder, once it exists.
    pub workspace: Option<&'a str>,
}

pub(crate) fn hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _written = write!(hex, "{byte:02x}");
    }
    hex
}

pub(crate) fn persona(saved: Option<&PersonaOverride>) -> DingusPersona {
    let default_text = DEFAULT_PERSONA.trim().to_owned();
    match saved {
        Some(saved) => DingusPersona {
            text: saved.text.trim().to_owned(),
            default_text,
            customized: true,
            default_changed: saved.base_default_hash != hash(DEFAULT_PERSONA),
        },
        None => DingusPersona {
            text: default_text.clone(),
            default_text,
            customized: false,
            default_changed: false,
        },
    }
}

fn part(title: &str, source: PromptSource, text: String) -> PromptPart {
    PromptPart {
        title: title.to_owned(),
        source,
        text,
    }
}

/// Composes Dingus's prompt: persona, hard limits, style, operating rules,
/// memory, then live state.
pub(crate) fn compose(inputs: &OracleInputs<'_>) -> DingusPrompt {
    let persona = persona(inputs.persona);
    let (style, memory) = crate::context::take_section(inputs.memory, STYLE_HEADING);
    let style_text = style.as_deref().map_or_else(
        || NO_STYLE_YET.to_owned(),
        |style| super::brief::clip(style, MAX_STYLE_CHARS),
    );
    let mut parts = vec![
        part(
            "Persona",
            if persona.customized {
                PromptSource::Customized
            } else {
                PromptSource::Default
            },
            persona.text.clone(),
        ),
        part("Hard limits", PromptSource::Fixed, LIMITS.trim().to_owned()),
    ];
    // The persona stays as written; the name a skin gives him goes beside it.
    if let Some(name) = inputs.name {
        parts.insert(
            1,
            part(
                "Name",
                PromptSource::Live,
                format!("The person has named you {name}; answer to it."),
            ),
        );
    }
    parts.extend([
        part(
            "How they talk",
            if style.is_some() {
                PromptSource::Learned
            } else {
                PromptSource::Fixed
            },
            format!("{}\n\n## {STYLE_HEADING}\n{style_text}", STYLE_RULES.trim()),
        ),
        part(
            "How you work",
            PromptSource::Fixed,
            OPERATING.trim().to_owned(),
        ),
        // Always included: a conversation typed to for a while can turn
        // spoken at any time, and the rules only apply to spoken turns.
        part("Voice", PromptSource::Fixed, VOICE.trim().to_owned()),
    ]);
    if !memory.is_empty() {
        parts.push(part(
            "Memory",
            PromptSource::Learned,
            format!("Your memory at session start:\n{memory}"),
        ));
    }
    parts.push(part("Workspace", PromptSource::Live, live_state(inputs)));
    DingusPrompt {
        persona,
        style,
        parts,
    }
}

/// A stream as Dingus cites it: a Markdown link the chat shows as a card.
fn stream_link(title: &str, id: crate::ids::StreamId) -> String {
    let mut label = String::with_capacity(title.len());
    for character in title.chars() {
        if matches!(character, '\\' | '[' | ']') {
            label.push('\\');
        }
        label.push(character);
    }
    format!("[{label}](mergetray://stream/{id})")
}

fn format_recent_chat(
    session_id: crate::ids::SessionId,
    title: &str,
    updated_at: crate::time::Timestamp,
) -> String {
    let cleaned = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = if cleaned.is_empty() {
        "Conversation".to_owned()
    } else {
        super::brief::clip(&cleaned, MAX_RECENT_CHAT_TITLE_CHARS)
    };
    let timestamp = jiff::Timestamp::from_millisecond(updated_at.as_millis()).map_or_else(
        |_error| format!("{} ms", updated_at.as_millis()),
        |instant| instant.strftime("%Y-%m-%d %H:%M UTC").to_string(),
    );
    format!("{label} ({timestamp}, session {session_id})")
}

fn live_state(inputs: &OracleInputs<'_>) -> String {
    let mut out = Vec::new();
    if !inputs.repositories.is_empty() {
        out.push("Registered repositories at session start:".to_owned());
        out.extend(inputs.repositories.iter().map(|repo| format!("- {repo}")));
        out.push(String::new());
    }
    if !inputs.open_streams.is_empty() {
        out.push("Open streams at session start (call list_streams for live details):".to_owned());
        out.extend(inputs.open_streams.iter().map(|line| format!("- {line}")));
        out.push(String::new());
    }
    if !inputs.recent_chats.is_empty() {
        out.push(
            "Recent conversations at session start (call search_history or read_session for details):"
                .to_owned(),
        );
        out.extend(inputs.recent_chats.iter().map(|line| format!("- {line}")));
        out.push(String::new());
    }
    out.push(inputs.workspace.map_or_else(
        || {
            "Workspace: the Oracle scratch folder, made when his first conversation starts."
                .to_owned()
        },
        |path| format!("Workspace: {path} (persistent Oracle scratch folder, no git repository)."),
    ));
    out.join("\n")
}

pub(crate) fn load_persona_override(
    conn: &Connection,
) -> Result<Option<PersonaOverride>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT text, base_default_hash FROM oracle_prompt_overrides WHERE part = 'persona'",
            [],
            |row| {
                Ok(PersonaOverride {
                    text: row.get(0)?,
                    base_default_hash: row.get(1)?,
                })
            },
        )
        .optional()?)
}

fn validate_persona(text: &str) -> Result<&str, CoreError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(CoreError::invalid(
            "Write a persona, or reset to the default.",
        ));
    }
    if text.chars().count() > MAX_PERSONA_CHARS {
        return Err(CoreError::invalid(format!(
            "A persona can be at most {MAX_PERSONA_CHARS} characters."
        )));
    }
    Ok(text)
}

impl Core {
    /// Saves the person's persona. Text matching the default resets to it,
    /// so a later default update reaches them.
    pub(crate) fn set_dingus_persona(
        &self,
        id: ActionId,
        text: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let text = validate_persona(text)?;
        if text == DEFAULT_PERSONA.trim() {
            return self.reset_dingus_persona(id);
        }
        self.commit(id, |tx| {
            let _rows = tx.execute(
                "INSERT INTO oracle_prompt_overrides (part, text, base_default_hash, updated_at)
                 VALUES ('persona', ?1, ?2, ?3)
                 ON CONFLICT (part) DO UPDATE SET
                     text = excluded.text,
                     base_default_hash = excluded.base_default_hash,
                     updated_at = excluded.updated_at",
                params![text, hash(DEFAULT_PERSONA), self.now()],
            )?;
            Ok(ActionOutcome::DingusPersonaSaved {
                persona: persona(load_persona_override(tx)?.as_ref()),
            })
        })
    }

    pub(crate) fn reset_dingus_persona(&self, id: ActionId) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let _rows = tx.execute(
                "DELETE FROM oracle_prompt_overrides WHERE part = 'persona'",
                [],
            )?;
            Ok(ActionOutcome::DingusPersonaSaved {
                persona: persona(None),
            })
        })
    }

    /// What a new Dingus conversation would be told now, part by part.
    pub fn dingus_prompt(&self) -> Result<DingusPrompt, CoreError> {
        let (stream, workspace) = {
            let conn = self.lock()?;
            let stream = crate::db::load_oracle_stream(&conn)?;
            let workspace = stream
                .as_ref()
                .map(|stream| crate::db::environment_for_stream(&conn, stream.id))
                .transpose()?
                .flatten()
                .map(|environment| environment.path);
            (stream, workspace)
        };
        self.oracle_prompt(
            stream.as_ref().map_or("", |s| s.intent.as_str()),
            workspace.as_deref(),
        )
    }

    /// Composes the prompt from current records: the one place both a new
    /// session's brief and the Settings preview come from.
    pub(crate) fn oracle_prompt(
        &self,
        memory: &str,
        workspace: Option<&str>,
    ) -> Result<DingusPrompt, CoreError> {
        let repositories: Vec<String> = self
            .list_repositories()?
            .into_iter()
            .map(|view| {
                let name = view
                    .repository
                    .repo
                    .as_ref()
                    .map_or_else(|| view.repository.clone_path.clone(), ToString::to_string);
                format!("{name} ({})", view.repository.id)
            })
            .collect();
        let open_streams: Vec<String> = self
            .list_streams()?
            .into_iter()
            .filter(|summary| summary.effective_attention != crate::domain::Attention::Done)
            .take(25)
            .map(|summary| {
                format!(
                    "{} ({:?}, {})",
                    stream_link(&summary.stream.title, summary.stream.id),
                    summary.effective_attention,
                    summary.readiness.next_action
                )
            })
            .collect();
        let (saved, name, recent_chats) = {
            let conn = self.lock()?;
            let recent_chats =
                crate::history_search::oracle_chats_on(&conn, None, RECENT_ORACLE_CHATS, 0)?
                    .items
                    .into_iter()
                    .map(|entry| {
                        format_recent_chat(
                            entry.session.id,
                            &entry.session.title,
                            entry.session.updated_at,
                        )
                    })
                    .collect::<Vec<_>>();
            (
                load_persona_override(&conn)?,
                crate::dingus_skins::active_name(&conn)?,
                recent_chats,
            )
        };
        Ok(compose(&OracleInputs {
            memory,
            persona: saved.as_ref(),
            name: name.as_deref(),
            repositories: &repositories,
            open_streams: &open_streams,
            recent_chats: &recent_chats,
            workspace,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs<'a>(memory: &'a str, persona: Option<&'a PersonaOverride>) -> OracleInputs<'a> {
        OracleInputs {
            memory,
            persona,
            name: None,
            repositories: &[],
            open_streams: &[],
            recent_chats: &[],
            workspace: Some("/tmp/oracle"),
        }
    }

    fn titles(prompt: &DingusPrompt) -> Vec<(&str, PromptSource)> {
        prompt
            .parts
            .iter()
            .map(|part| (part.title.as_str(), part.source))
            .collect()
    }

    #[test]
    fn default_prompt_has_every_part_in_order() {
        let repositories = vec!["mergetray/mergetray (repo-1)".to_owned()];
        let open_streams = vec!["[Payments](mergetray://stream/s-1) (Active, Review)".to_owned()];
        let prompt = compose(&OracleInputs {
            memory: "Prefers squash merges.",
            persona: None,
            name: None,
            repositories: &repositories,
            open_streams: &open_streams,
            recent_chats: &[],
            workspace: Some("/tmp/oracle"),
        });
        assert_eq!(
            titles(&prompt),
            vec![
                ("Persona", PromptSource::Default),
                ("Hard limits", PromptSource::Fixed),
                ("How they talk", PromptSource::Fixed),
                ("How you work", PromptSource::Fixed),
                ("Voice", PromptSource::Fixed),
                ("Memory", PromptSource::Learned),
                ("Workspace", PromptSource::Live),
            ]
        );
        let text = prompt.text();
        assert!(text.starts_with("# Who you are\n\nYou are Dingus, the MergeTray Oracle."));
        let order = [
            "# Who you are",
            "## Golden rule",
            "# Hard limits",
            "# Matching how they talk",
            "## How they talk\nNothing learned yet. Start plain, short, and unhurried.",
            "# How you work",
            "Your memory at session start:\nPrefers squash merges.",
            "Registered repositories at session start:\n- mergetray/mergetray (repo-1)",
            "Open streams at session start (call list_streams for live details):\n- [Payments](mergetray://stream/s-1) (Active, Review)",
            "Workspace: /tmp/oracle (persistent Oracle scratch folder, no git repository).",
        ];
        let positions: Vec<usize> = order
            .iter()
            .map(|needle| {
                text.find(needle)
                    .unwrap_or_else(|| panic!("{needle:?} missing:\n{text}"))
            })
            .collect();
        assert!(positions.is_sorted(), "parts out of order:\n{text}");
        assert!(text.ends_with("no git repository)."));
        assert!(!prompt.persona.customized && !prompt.persona.default_changed);
        assert_eq!(prompt.persona.text, DEFAULT_PERSONA.trim());
    }

    #[test]
    fn an_override_replaces_only_the_persona() {
        let saved = PersonaOverride {
            text: "  You are Dingus. Be brief.  ".to_owned(),
            base_default_hash: hash(DEFAULT_PERSONA),
        };
        let prompt = compose(&inputs("", Some(&saved)));
        assert_eq!(
            prompt.parts.first().map(|p| p.source),
            Some(PromptSource::Customized)
        );
        let text = prompt.text();
        assert!(text.starts_with("You are Dingus. Be brief.\n\n# Hard limits"));
        assert!(!text.contains("# Who you are"));
        for fixed in [LIMITS.trim(), STYLE_RULES.trim(), OPERATING.trim()] {
            assert!(text.contains(fixed));
        }
        assert!(prompt.persona.customized);
        assert!(!prompt.persona.default_changed);
        assert_eq!(prompt.persona.default_text, DEFAULT_PERSONA.trim());
        // No memory, no memory part.
        assert!(!titles(&prompt).contains(&("Memory", PromptSource::Learned)));
    }

    #[test]
    fn a_changed_default_is_noticed() {
        let saved = PersonaOverride {
            text: "Custom.".to_owned(),
            base_default_hash: hash("an older default"),
        };
        assert!(persona(Some(&saved)).default_changed);
    }

    #[test]
    fn how_they_talk_comes_out_of_memory_and_is_clipped() {
        let memory = "Prefers squash merges.\n\n## How they talk\n- Terse. (said)\n- Swears.\n\n## Repos\nmergetray first.";
        let prompt = compose(&inputs(memory, None));
        assert_eq!(prompt.style.as_deref(), Some("- Terse. (said)\n- Swears."));
        let text = prompt.text();
        assert!(text.contains("## How they talk\n- Terse. (said)\n- Swears.\n\n# How you work"));
        assert!(text.contains(
            "Your memory at session start:\nPrefers squash merges.\n\n## Repos\nmergetray first."
        ));
        assert_eq!(text.matches("- Swears.").count(), 1);
        assert!(titles(&prompt).contains(&("How they talk", PromptSource::Learned)));

        let long = format!("## How they talk\n{}", "x".repeat(MAX_STYLE_CHARS + 50));
        let text = compose(&inputs(&long, None)).text();
        assert!(text.contains(&format!("{} […]", "x".repeat(MAX_STYLE_CHARS))));
        assert!(!text.contains(&"x".repeat(MAX_STYLE_CHARS + 1)));
    }

    #[test]
    fn workspace_is_described_before_it_exists() {
        let prompt = compose(&OracleInputs {
            workspace: None,
            ..inputs("", None)
        });
        assert!(
            prompt
                .text()
                .ends_with("made when his first conversation starts.")
        );
    }

    #[test]
    fn personas_are_validated() {
        assert!(validate_persona("   ").is_err());
        assert!(validate_persona(&"a".repeat(MAX_PERSONA_CHARS + 1)).is_err());
        assert_eq!(validate_persona("  Be dry.\n").ok(), Some("Be dry."));
    }

    #[test]
    fn recent_chats_appear_in_live_workspace_part_and_format_deterministically() {
        let session_id = crate::ids::SessionId::generate();
        let formatted = format_recent_chat(
            session_id,
            "  Billing\nretries   plan  ",
            crate::time::Timestamp::from_millis(1_798_853_000_000),
        );
        assert_eq!(
            formatted,
            format!("Billing retries plan (2027-01-02 01:23 UTC, session {session_id})")
        );

        let untitled = format_recent_chat(
            session_id,
            "   ",
            crate::time::Timestamp::from_millis(1_798_853_000_000),
        );
        assert!(untitled.starts_with("Conversation (2027-01-02 01:23 UTC, session "));

        let recent_chats = vec![formatted.clone()];
        let prompt = compose(&OracleInputs {
            recent_chats: &recent_chats,
            ..inputs("", None)
        });
        let text = prompt.text();
        assert!(
            text.contains(
                "Recent conversations at session start (call search_history or read_session for details):"
            ),
            "{text}"
        );
        assert!(text.contains(&format!("- {formatted}")), "{text}");
        // Omitted when there are no prior chats.
        let empty = compose(&inputs("", None)).text();
        assert!(!empty.contains("Recent conversations at session start"));
    }
}
