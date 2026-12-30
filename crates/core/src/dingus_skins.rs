//! Dingus skins: looks for Dingus that a person made by describing them, or
//! imported from a file.
//!
//! A skin is a JavaScript module the interface runs in a sandboxed worker
//! (`apps/desktop/src/lib/dingus/worker.ts`). The core can't run it, so it
//! checks what it can see: the module only exports a default function and
//! loads nothing, and it comes with a picture. The interface tests that it
//! actually draws before it offers to save it, and falls back to the wizard if
//! it fails later.

use std::fmt::Write as _;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::{ActionId, DingusSkinId};
use crate::service::Core;
use crate::time::Timestamp;

mod source;
pub use source::{SourceProblem, source_findings};

/// What the agent that writes skins is told.
const MAKER_INSTRUCTIONS: &str = include_str!("dingus_skins/maker.md");
/// Writing a whole module takes far longer than a title.
const GENERATION_TIMEOUT: Duration = Duration::from_secs(300);

/// The skin in use names the assistant, so its name has to fit a placeholder or a tab.
pub const MAX_NAME_CHARS: usize = 24;
pub const MAX_DESCRIPTION_CHARS: usize = 10_000;
pub const MAX_FEEDBACK_CHARS: usize = 10_000;
pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
pub const MAX_PICTURE_BYTES: usize = 512 * 1024;
const PICTURE_PREFIX: &str = "data:image/png;base64,";
/// A file holds one skin and a little JSON round it. Escaped as JSON, the module
/// can double, and a name or description character can take up to six bytes
/// (`\uXXXX`).
pub const MAX_FILE_BYTES: usize = MAX_SOURCE_BYTES * 2
    + MAX_PICTURE_BYTES
    + (MAX_NAME_CHARS + MAX_DESCRIPTION_CHARS) * 6
    + 64 * 1024;
const FILE_FORMAT: &str = "mergetray-dingus-skin";
const FILE_VERSION: u32 = 1;

/// A saved skin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DingusSkin {
    pub id: DingusSkinId,
    pub name: String,
    /// What the person asked for, kept so they can refine it later.
    pub description: String,
    /// The skin's JavaScript module.
    pub source: String,
    /// A PNG data URL, shown while it loads and wherever it can't draw.
    pub picture: String,
    /// What it couldn't do of what the person asked, and why, from its
    /// opening comment (see `left_out`).
    pub left_out: Vec<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The saved skins, newest first, and the one in use (none means the wizard).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DingusSkins {
    pub skins: Vec<DingusSkin>,
    pub active: Option<DingusSkinId>,
}

/// A module the agent wrote, and what's wrong with it as far as the core can tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DingusSkinDraft {
    pub source: String,
    pub problems: Vec<String>,
    /// What it couldn't do of what the person asked, and why.
    pub left_out: Vec<String>,
}

/// A skin as a file to share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DingusSkinFile {
    /// A suggested name for the file.
    pub file_name: String,
    pub contents: String,
}

/// What's in a skin file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileContents {
    format: String,
    version: u32,
    name: String,
    #[serde(default)]
    description: String,
    source: String,
    picture: String,
}

/// What a skin couldn't do of what the person asked, and why. The maker's
/// instructions have the agent open the module with a `/* Left out: … */`
/// comment, one `- ` line each, when it had to leave something out.
pub fn left_out(source: &str) -> Vec<String> {
    let Some(comment) = source.trim_start().strip_prefix("/*") else {
        return Vec::new();
    };
    let Some((comment, _)) = comment.split_once("*/") else {
        return Vec::new();
    };
    let mut lines = comment
        .lines()
        .map(|line| line.trim().trim_start_matches('*').trim());
    if !lines
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case("left out:"))
    {
        return Vec::new();
    }
    lines
        .filter_map(|line| line.strip_prefix('-').map(str::trim))
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What breaks the contract in `source`, in words. See `source.rs`.
pub fn source_problems(source: &str) -> Vec<String> {
    source_findings(source)
        .into_iter()
        .map(SourceProblem::message)
        .collect()
}

/// A skin's name is the assistant's name, so it stays short, on one line, and never empty.
fn validate_name(name: &str) -> Result<&str, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("Give the skin a name."));
    }
    if name.chars().any(char::is_control) {
        return Err(CoreError::invalid("A skin's name has to fit on one line."));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(CoreError::invalid(format!(
            "A skin's name can be at most {MAX_NAME_CHARS} characters."
        )));
    }
    Ok(name)
}

fn validate_description(description: &str) -> Result<&str, CoreError> {
    let description = description.trim();
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(CoreError::invalid(format!(
            "A description can be at most {MAX_DESCRIPTION_CHARS} characters."
        )));
    }
    Ok(description)
}

fn validate_source(source: &str) -> Result<(), CoreError> {
    let problems = source_problems(source);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(CoreError::invalid(problems.join(" ")))
    }
}

fn validate_picture(picture: &str) -> Result<(), CoreError> {
    let Some(data) = picture.strip_prefix(PICTURE_PREFIX) else {
        return Err(CoreError::invalid(
            "A skin needs a picture, as a PNG data URL.",
        ));
    };
    if data.is_empty() {
        return Err(CoreError::invalid("The skin's picture is empty."));
    }
    if picture.len() > MAX_PICTURE_BYTES {
        return Err(CoreError::invalid(format!(
            "The skin's picture is larger than {} KB.",
            MAX_PICTURE_BYTES / 1024
        )));
    }
    if !data
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
    {
        return Err(CoreError::invalid("The skin's picture isn't valid base64."));
    }
    Ok(())
}

/// The module out of an answer, without any Markdown fence round it.
fn module_from_answer(answer: &str) -> String {
    let trimmed = answer.trim();
    let Some(start) = trimmed.find("```") else {
        return trimmed.to_owned();
    };
    let after_fence = trimmed.get(start + 3..).unwrap_or_default();
    // Skip the fence's language tag.
    let body = after_fence
        .split_once('\n')
        .map_or(after_fence, |(_, body)| body);
    let body = body
        .find("```")
        .map_or(body, |end| body.get(..end).unwrap_or(body));
    body.trim().to_owned()
}

/// What the agent is given: the description first, then any skin to revise.
fn generation_input(description: &str, previous: Option<&str>, feedback: Option<&str>) -> String {
    let mut input = description.to_owned();
    if let Some(previous) = previous {
        let _infallible = write!(
            input,
            "\n\n# Current skin\n\n```js\n{}\n```",
            previous.trim()
        );
    }
    if let Some(feedback) = feedback {
        let _infallible = write!(input, "\n\n# Change\n\n{feedback}");
    }
    input
}

fn file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim();
    format!(
        "{}.dingus-skin.json",
        if safe.is_empty() { "Dingus" } else { safe }
    )
}

const COLUMNS: &str = "id, name, description, source, picture, created_at, updated_at";

fn skin_from_row(row: &Row<'_>) -> rusqlite::Result<DingusSkin> {
    let source: String = row.get(3)?;
    Ok(DingusSkin {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        left_out: left_out(&source),
        source,
        picture: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn load_skin(conn: &Connection, id: DingusSkinId) -> Result<DingusSkin, CoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM dingus_skins WHERE id = ?1"),
        params![id],
        skin_from_row,
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("Dingus skin", &id))
}

/// The name of the skin in use, which the assistant answers to, or `None` in the wizard.
pub(crate) fn active_name(conn: &Connection) -> Result<Option<String>, CoreError> {
    let name: Option<String> = conn
        .query_row(
            "SELECT name FROM dingus_skins WHERE in_use = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    // Names saved before the one-line limit are folded onto one line.
    Ok(name
        .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|name| !name.is_empty()))
}

pub(crate) fn load_skins(conn: &Connection) -> Result<DingusSkins, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM dingus_skins ORDER BY created_at DESC, id DESC"
    ))?;
    let skins = statement
        .query_map([], skin_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    let active = conn
        .query_row("SELECT id FROM dingus_skins WHERE in_use = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(DingusSkins { skins, active })
}

/// A skin to save, already checked.
struct NewSkin<'a> {
    name: &'a str,
    description: &'a str,
    source: &'a str,
    picture: &'a str,
}

fn checked<'a>(
    name: &'a str,
    description: &'a str,
    source: &'a str,
    picture: &'a str,
) -> Result<NewSkin<'a>, CoreError> {
    let name = validate_name(name)?;
    let description = validate_description(description)?;
    validate_source(source)?;
    validate_picture(picture)?;
    Ok(NewSkin {
        name,
        description,
        source,
        picture,
    })
}

impl Core {
    pub fn dingus_skins(&self) -> Result<DingusSkins, CoreError> {
        load_skins(&*self.lock()?)
    }

    /// Saves a new skin, or replaces a saved one's look when refining it.
    pub(crate) fn save_dingus_skin(
        &self,
        id: ActionId,
        skin_id: Option<DingusSkinId>,
        name: &str,
        description: &str,
        source: &str,
        picture: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let skin = checked(name, description, source, picture)?;
        self.commit(id, |tx| {
            let now = self.now();
            let skin_id = match skin_id {
                Some(existing) => {
                    let _found = load_skin(tx, existing)?;
                    let _rows = tx.execute(
                        "UPDATE dingus_skins
                         SET name = ?2, description = ?3, source = ?4, picture = ?5, updated_at = ?6
                         WHERE id = ?1",
                        params![
                            existing,
                            skin.name,
                            skin.description,
                            skin.source,
                            skin.picture,
                            now
                        ],
                    )?;
                    existing
                }
                None => insert_skin(tx, &skin, now)?,
            };
            Ok(ActionOutcome::DingusSkinSaved {
                skin: load_skin(tx, skin_id)?,
            })
        })
    }

    pub(crate) fn rename_dingus_skin(
        &self,
        id: ActionId,
        skin_id: DingusSkinId,
        name: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let name = validate_name(name)?;
        self.commit(id, |tx| {
            let rows = tx.execute(
                "UPDATE dingus_skins SET name = ?2, updated_at = ?3 WHERE id = ?1",
                params![skin_id, name, self.now()],
            )?;
            if rows == 0 {
                return Err(CoreError::not_found("Dingus skin", &skin_id));
            }
            Ok(ActionOutcome::DingusSkinSaved {
                skin: load_skin(tx, skin_id)?,
            })
        })
    }

    /// Edits what a skin was asked to be. The skin itself is left as it is.
    pub(crate) fn describe_dingus_skin(
        &self,
        id: ActionId,
        skin_id: DingusSkinId,
        description: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let description = validate_description(description)?;
        self.commit(id, |tx| {
            let rows = tx.execute(
                "UPDATE dingus_skins SET description = ?2, updated_at = ?3 WHERE id = ?1",
                params![skin_id, description, self.now()],
            )?;
            if rows == 0 {
                return Err(CoreError::not_found("Dingus skin", &skin_id));
            }
            Ok(ActionOutcome::DingusSkinSaved {
                skin: load_skin(tx, skin_id)?,
            })
        })
    }

    /// Deletes a skin. Deleting the one in use puts Dingus back in the wizard.
    pub(crate) fn delete_dingus_skin(
        &self,
        id: ActionId,
        skin_id: DingusSkinId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let rows = tx.execute("DELETE FROM dingus_skins WHERE id = ?1", params![skin_id])?;
            if rows == 0 {
                return Err(CoreError::not_found("Dingus skin", &skin_id));
            }
            Ok(ActionOutcome::DingusSkinDeleted { skin_id })
        })
    }

    /// Puts a skin on Dingus, or the wizard when `skin_id` is `None`.
    pub(crate) fn use_dingus_skin(
        &self,
        id: ActionId,
        skin_id: Option<DingusSkinId>,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            if let Some(skin_id) = skin_id {
                let _found = load_skin(tx, skin_id)?;
            }
            let _cleared = tx.execute("UPDATE dingus_skins SET in_use = 0 WHERE in_use = 1", [])?;
            if let Some(skin_id) = skin_id {
                let _set = tx.execute(
                    "UPDATE dingus_skins SET in_use = 1 WHERE id = ?1",
                    params![skin_id],
                )?;
            }
            Ok(ActionOutcome::DingusSkinChosen { skin_id })
        })
    }

    /// Saves the skin in a shared file as a new skin.
    pub(crate) fn import_dingus_skin(
        &self,
        id: ActionId,
        contents: &str,
    ) -> Result<ActionOutcome, CoreError> {
        if contents.len() > MAX_FILE_BYTES {
            return Err(CoreError::invalid("That file is too large to be a skin."));
        }
        let file: FileContents = serde_json::from_str(contents)
            .map_err(|_error| CoreError::invalid("That file isn't a Dingus skin."))?;
        if file.format != FILE_FORMAT {
            return Err(CoreError::invalid("That file isn't a Dingus skin."));
        }
        if file.version != FILE_VERSION {
            return Err(CoreError::invalid(
                "That skin was made by a newer MergeTray. Update MergeTray to use it.",
            ));
        }
        let skin = checked(&file.name, &file.description, &file.source, &file.picture)?;
        self.commit(id, |tx| {
            let skin_id = insert_skin(tx, &skin, self.now())?;
            Ok(ActionOutcome::DingusSkinSaved {
                skin: load_skin(tx, skin_id)?,
            })
        })
    }

    pub fn export_dingus_skin(&self, skin_id: DingusSkinId) -> Result<DingusSkinFile, CoreError> {
        let skin = load_skin(&*self.lock()?, skin_id)?;
        let contents = serde_json::to_string_pretty(&FileContents {
            format: FILE_FORMAT.to_owned(),
            version: FILE_VERSION,
            name: skin.name.clone(),
            description: skin.description,
            source: skin.source,
            picture: skin.picture,
        })?;
        Ok(DingusSkinFile {
            file_name: file_name(&skin.name),
            contents,
        })
    }

    /// Has the default agent write a skin from `description`, or revise
    /// `previous` as `feedback` asks. Nothing is saved.
    pub fn generate_dingus_skin(
        &self,
        description: &str,
        previous: Option<&str>,
        feedback: Option<&str>,
    ) -> Result<DingusSkinDraft, CoreError> {
        let description = validate_description(description)?;
        let feedback = feedback.map(str::trim);
        match (previous, feedback) {
            (None, Some(_)) => {
                return Err(CoreError::invalid("There's no skin yet to change."));
            }
            (Some(_), Some("") | None) => {
                return Err(CoreError::invalid("Say what to change."));
            }
            (None, None) if description.is_empty() => {
                return Err(CoreError::invalid("Describe the skin you want."));
            }
            _ => {}
        }
        if feedback.is_some_and(|feedback| feedback.chars().count() > MAX_FEEDBACK_CHARS) {
            return Err(CoreError::invalid(format!(
                "A change can be at most {MAX_FEEDBACK_CHARS} characters."
            )));
        }
        if previous.is_some_and(|previous| previous.len() > MAX_SOURCE_BYTES) {
            return Err(CoreError::invalid(
                "The current skin is too large to revise.",
            ));
        }
        let mut model = self.default_answer_model()?;
        // A whole module deserves the agent's usual effort, not a title's.
        model.effort = None;
        let answer = self.ephemeral_answer_within(
            model,
            MAKER_INSTRUCTIONS,
            &generation_input(description, previous, feedback),
            "the skin",
            None,
            GENERATION_TIMEOUT,
        )?;
        let source = module_from_answer(&answer);
        let problems = source_problems(&source);
        let left_out = left_out(&source);
        Ok(DingusSkinDraft {
            source,
            problems,
            left_out,
        })
    }
}

fn insert_skin(
    tx: &Connection,
    skin: &NewSkin<'_>,
    now: Timestamp,
) -> Result<DingusSkinId, CoreError> {
    let skin_id = DingusSkinId::generate();
    let _rows = tx.execute(
        "INSERT INTO dingus_skins (id, name, description, source, picture, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![
            skin_id,
            skin.name,
            skin.description,
            skin.source,
            skin.picture,
            now
        ],
    )?;
    Ok(skin_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_module_out_of_a_fenced_answer() {
        assert_eq!(
            module_from_answer("Here it is:\n```javascript\nexport default 1;\n```\nEnjoy."),
            "export default 1;"
        );
        assert_eq!(
            module_from_answer("  export default 1;\n"),
            "export default 1;"
        );
    }

    #[test]
    fn puts_the_description_first_then_the_skin_to_revise() {
        assert_eq!(generation_input("An orb", None, None), "An orb");
        assert_eq!(
            generation_input("An orb", Some("export default 1;\n"), Some("Louder")),
            "An orb\n\n# Current skin\n\n```js\nexport default 1;\n```\n\n# Change\n\nLouder"
        );
    }

    #[test]
    fn reads_what_was_left_out_only_from_the_opening_comment() {
        let source = "\n/* Left out:\n * - Cursor tracking: no pointer input.\n * - A backdrop: draws only itself.\n */\nexport default 1;";
        assert_eq!(
            left_out(source),
            [
                "Cursor tracking: no pointer input.",
                "A backdrop: draws only itself."
            ]
        );
        assert!(left_out("export default 1;\n/* Left out:\n- Something\n*/").is_empty());
        assert!(left_out("/* A paperclip skin. */\nexport default 1;").is_empty());
        assert!(left_out("/* left out:\n*/\nexport default 1;").is_empty());
    }

    #[test]
    fn names_files_safely() {
        assert_eq!(file_name("Orb"), "Orb.dingus-skin.json");
        assert_eq!(file_name("a/b:c"), "a-b-c.dingus-skin.json");
        assert_eq!(file_name("   "), "Dingus.dingus-skin.json");
    }
}
