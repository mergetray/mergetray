//! Token usage, as agents report it. Codex gives running totals per thread;
//! Claude Code gives per-turn counts,
//! so each report records what grew since the last one, against the turn
//! running now. Repeated reports add nothing.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreError;
use crate::ids::SessionId;
use crate::time::Timestamp;

/// Token counts. Input includes cached input; output includes reasoning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TokenCounts {
    pub(crate) input: i64,
    pub(crate) cached_input: i64,
    pub(crate) output: i64,
    pub(crate) reasoning: i64,
}

impl TokenCounts {
    pub(crate) fn minus(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_sub(other.input),
            cached_input: self.cached_input.saturating_sub(other.cached_input),
            output: self.output.saturating_sub(other.output),
            reasoning: self.reasoning.saturating_sub(other.reasoning),
        }
    }

    /// Growth since the previous report, or the last turn's usage after a reset.
    pub(crate) fn increment(
        self,
        previous: Option<&(String, Self)>,
        turn_id: &str,
        last: Self,
    ) -> Self {
        let grown = self.minus(previous.map_or(Self::default(), |(_, counts)| *counts));
        if grown.any_negative()
            || (grown.is_zero() && previous.is_some_and(|(turn, _)| turn != turn_id))
        {
            last
        } else {
            grown
        }
    }

    pub(crate) fn is_zero(self) -> bool {
        self == Self::default()
    }

    pub(crate) fn any_negative(self) -> bool {
        self.input < 0 || self.cached_input < 0 || self.output < 0 || self.reasoning < 0
    }
}

/// Where a report's counts go. The model is given with the counts.
pub(crate) struct UsageTarget<'a> {
    pub(crate) session_id: SessionId,
    pub(crate) conversation_id: &'a str,
    pub(crate) turn_id: &'a str,
    /// The reasoning effort in use, when known.
    pub(crate) effort: Option<&'a str>,
}

/// A model id without its variant suffix: `claude-fable-5-1[1m]` → `claude-fable-5-1`.
pub(crate) fn base_model(id: &str) -> &str {
    id.split('[').next().unwrap_or(id).trim()
}

fn add(
    conn: &Connection,
    target: &UsageTarget<'_>,
    model: &str,
    counts: TokenCounts,
    now: Timestamp,
) -> Result<(), CoreError> {
    if counts.is_zero() || counts.any_negative() {
        return Ok(());
    }
    let _rows = conn.execute(
        "INSERT INTO session_usage (session_id, conversation_id, turn_id, model, input_tokens,
             cached_input_tokens, output_tokens, reasoning_tokens, recorded_at, reasoning_effort)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (session_id, conversation_id, turn_id, model) DO UPDATE SET
             input_tokens = input_tokens + excluded.input_tokens,
             cached_input_tokens = cached_input_tokens + excluded.cached_input_tokens,
             output_tokens = output_tokens + excluded.output_tokens,
             reasoning_tokens = reasoning_tokens + excluded.reasoning_tokens,
             recorded_at = excluded.recorded_at,
             reasoning_effort = COALESCE(excluded.reasoning_effort, reasoning_effort)",
        params![
            target.session_id,
            target.conversation_id,
            target.turn_id,
            base_model(model),
            counts.input,
            counts.cached_input,
            counts.output,
            counts.reasoning,
            now,
            target.effort
        ],
    )?;
    Ok(())
}

/// Records a Codex thread's running total. The growth goes to the model in
/// use now. Keep the provider total apart from charged usage so duplicate
/// reports still add nothing after Codex starts counting again on resume.
pub(crate) fn record_thread_total(
    conn: &mut Connection,
    target: &UsageTarget<'_>,
    model: &str,
    total: TokenCounts,
    last: TokenCounts,
    now: Timestamp,
) -> Result<(), CoreError> {
    let tx = conn.transaction()?;
    let previous: Option<(String, TokenCounts)> = tx
        .query_row(
            "SELECT turn_id, total_json FROM session_usage_totals
             WHERE session_id = ?1 AND conversation_id = ?2",
            params![target.session_id, target.conversation_id],
            |row| Ok((row.get(0)?, crate::db::json_column(row, 1)?)),
        )
        .optional()?;
    let counts = total.increment(previous.as_ref(), target.turn_id, last);
    add(&tx, target, model, counts, now)?;
    let _rows = tx.execute(
        "INSERT INTO session_usage_totals (session_id, conversation_id, turn_id, total_json)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (session_id, conversation_id) DO UPDATE SET
             turn_id = excluded.turn_id, total_json = excluded.total_json",
        params![
            target.session_id,
            target.conversation_id,
            target.turn_id,
            serde_json::to_string(&total)?
        ],
    )?;
    Ok(tx.commit()?)
}

/// Records the headless adapter's per-turn counts, after its process baseline.
pub(crate) fn record_model_counts(
    conn: &Connection,
    target: &UsageTarget<'_>,
    counts: &HashMap<String, TokenCounts>,
    now: Timestamp,
) -> Result<(), CoreError> {
    for (model, total) in counts {
        add(conn, target, model, *total, now)?;
    }
    Ok(())
}

fn number(value: &Value, pointer: &str) -> i64 {
    value.pointer(pointer).and_then(Value::as_i64).unwrap_or(0)
}

/// Reads one of Codex's `TokenUsageBreakdown`s.
pub(crate) fn codex_breakdown(value: Option<&Value>) -> Option<TokenCounts> {
    let value = value.filter(|value| value.is_object())?;
    Some(TokenCounts {
        input: number(value, "/inputTokens"),
        cached_input: number(value, "/cachedInputTokens"),
        output: number(value, "/outputTokens"),
        reasoning: number(value, "/reasoningOutputTokens"),
    })
}

/// Reads an ACP `PromptResponse.usage` object (Antigravity), one per turn.
/// ACP's schema has `inputTokens` exclude cached tokens and `outputTokens`
/// include `thoughtTokens`. When `totalTokens` equals input plus output
/// (with or without thoughts), input already counts the cache, so the cached
/// tokens aren't added again.
pub(crate) fn acp_usage(value: Option<&Value>) -> Option<TokenCounts> {
    let value = value.filter(|value| value.is_object())?;
    let input = number(value, "/inputTokens");
    let output = number(value, "/outputTokens");
    let reasoning = number(value, "/thoughtTokens");
    let cached_input = number(value, "/cachedReadTokens");
    let reported = input.saturating_add(output);
    let input_includes_cache = value
        .get("totalTokens")
        .and_then(Value::as_i64)
        .is_some_and(|total| total == reported || total == reported.saturating_add(reasoning));
    Some(TokenCounts {
        input: if input_includes_cache {
            input
        } else {
            input
                .saturating_add(number(value, "/cachedWriteTokens"))
                .saturating_add(cached_input)
        },
        cached_input,
        output,
        reasoning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The usage tables from the current schema, and one session for them.
    fn usage_table() -> (Connection, SessionId) {
        let conn = crate::db::open(None).unwrap();
        let session_id = SessionId::generate();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO sessions (
                     id, stream_id, environment_id, provider, provider_thread_id,
                     title, brief, state, created_at, updated_at
                 ) VALUES (?1, 'stream', 'env', 'codex', 'thread', '', '', 'idle', 0, 0)",
                params![session_id],
            )
            .unwrap();
        (conn, session_id)
    }

    fn rows(conn: &Connection) -> Vec<(String, String, i64, Option<String>)> {
        let mut statement = conn
            .prepare(
                "SELECT turn_id, model, input_tokens, reasoning_effort FROM session_usage
                 ORDER BY turn_id, model",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn input(input: i64) -> TokenCounts {
        TokenCounts {
            input,
            ..TokenCounts::default()
        }
    }

    #[test]
    fn running_totals_record_growth_with_model_and_effort() {
        let (mut conn, session_id) = usage_table();
        let target = |turn_id, effort| UsageTarget {
            session_id,
            conversation_id: "thread",
            turn_id,
            effort,
        };
        let now = Timestamp::from_millis(1);
        record_thread_total(
            &mut conn,
            &target("t1", Some("high")),
            "gpt",
            input(100),
            input(100),
            now,
        )
        .unwrap();
        // The same total again adds nothing.
        record_thread_total(
            &mut conn,
            &target("t1", Some("high")),
            "gpt",
            input(100),
            input(100),
            now,
        )
        .unwrap();
        // A switch of model mid-thread: the growth goes to the new one.
        record_thread_total(
            &mut conn,
            &target("t2", None),
            "mini",
            input(130),
            input(30),
            now,
        )
        .unwrap();
        // Counting restarted (a resumed thread): the last increment counts.
        record_thread_total(
            &mut conn,
            &target("t3", Some("low")),
            "mini",
            input(10),
            input(10),
            now,
        )
        .unwrap();
        // Duplicate reports after a reset must not charge the increment again.
        for (turn, total) in [("t3", 10), ("t4", 20), ("t4", 20), ("t5", 20)] {
            record_thread_total(
                &mut conn,
                &target(turn, Some("low")),
                "mini",
                input(total),
                input(10),
                now,
            )
            .unwrap();
        }
        assert_eq!(
            rows(&conn),
            [
                (
                    "t1".to_owned(),
                    "gpt".to_owned(),
                    100,
                    Some("high".to_owned())
                ),
                ("t2".to_owned(), "mini".to_owned(), 30, None),
                (
                    "t3".to_owned(),
                    "mini".to_owned(),
                    10,
                    Some("low".to_owned())
                ),
                (
                    "t4".to_owned(),
                    "mini".to_owned(),
                    10,
                    Some("low".to_owned())
                ),
                (
                    "t5".to_owned(),
                    "mini".to_owned(),
                    10,
                    Some("low".to_owned())
                ),
            ]
        );
    }

    #[test]
    fn acp_usage_does_not_count_cached_tokens_twice_when_input_includes_them() {
        for total in [1040, 1055] {
            let usage = serde_json::json!({
                "inputTokens": 1000, "outputTokens": 40, "cachedReadTokens": 600,
                "cachedWriteTokens": 200, "thoughtTokens": 15, "totalTokens": total
            });
            assert_eq!(
                acp_usage(Some(&usage)),
                Some(TokenCounts {
                    input: 1000,
                    cached_input: 600,
                    output: 40,
                    reasoning: 15,
                }),
                "totalTokens {total}"
            );
        }
    }
}
