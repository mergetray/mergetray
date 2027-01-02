//! Full-text history search over SQLite FTS5 indexes.
//!
//! Spans past Dingus (Oracle) conversations, regular stream context docs
//! (titles, context Markdown, and notes), and regular stream session
//! transcripts. Every query enforces caller visibility so ordinary sessions
//! can never observe Oracle data.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db;
use crate::domain::Attention;
use crate::error::CoreError;
use crate::ids::{RepositoryId, SessionId, StreamId};
use crate::service::Core;
use crate::sessions::{Session, SessionProvider, store as session_store};
use crate::time::Timestamp;

/// Maximum number of terms included in a single FTS5 query.
const MAX_QUERY_TERMS: usize = 24;
/// Maximum number of hits returned by `search_history`.
pub(crate) const MAX_SEARCH_LIMIT: u32 = 50;
/// Maximum page size returned by `oracle_chats`.
const MAX_ORACLE_CHAT_PAGE: u32 = 100;
/// Candidate rows fetched per FTS5 source before cross-source merging.
const CANDIDATE_MULTIPLIER: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistorySearchScope {
    /// All sources visible to the caller.
    #[default]
    All,
    /// Only past Oracle/Dingus conversations (Oracle callers only).
    Chats,
    /// Only regular streams (context docs and session transcripts).
    Streams,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistorySearchKind {
    /// Both stream context docs and session transcripts.
    #[default]
    All,
    /// Only stream context docs (titles, context Markdown, notes).
    Context,
    /// Only session titles and transcripts.
    Sessions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryHitKind {
    OracleChat,
    StreamContext,
    StreamSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryHit {
    pub kind: HistoryHitKind,
    pub stream_id: StreamId,
    pub stream_title: String,
    pub stream_attention: Option<Attention>,
    pub repository_id: Option<RepositoryId>,
    pub session_id: Option<SessionId>,
    pub session_title: Option<String>,
    pub provider: Option<SessionProvider>,
    pub item_type: Option<String>,
    pub snippet: String,
    pub timestamp: Timestamp,
}

/// Caller visibility boundary for workspace history search.
#[derive(Debug, Clone)]
pub(crate) enum SearchVisibility {
    /// Oracle caller: searches its own past conversations plus all regular streams.
    Oracle { oracle_stream_id: StreamId },
    /// Ordinary non-Oracle caller with cross-stream reads enabled: all regular streams, never Oracle.
    AllRegularStreams,
    /// Ordinary non-Oracle caller restricted to its stream tree: only these non-Oracle streams.
    StreamTree(HashSet<StreamId>),
}

pub(crate) struct HistorySearchOptions<'a> {
    pub query: &'a str,
    pub scope: HistorySearchScope,
    pub kind: HistorySearchKind,
    pub stream_id: Option<StreamId>,
    pub repository_id: Option<RepositoryId>,
    pub since: Option<Timestamp>,
    pub limit: u32,
    /// Session to omit from session hits (for example, the caller's live chat).
    pub exclude_session_id: Option<SessionId>,
    pub visibility: SearchVisibility,
}

/// One past Dingus conversation in the Past Chats browser or search results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OracleChatHit {
    pub session: Session,
    pub snippet: Option<String>,
    pub matched_at: Option<Timestamp>,
}

/// A page of past Dingus conversations, optionally filtered by FTS5 search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OracleChatPage {
    pub items: Vec<OracleChatHit>,
    pub total: u32,
    pub has_more: bool,
}

/// Turns free-form user or agent text into a safe FTS5 `MATCH` expression.
///
/// Quoted phrases stay phrases; unquoted terms become quoted prefix tokens
/// (`"term"*`) joined with implicit `AND`. Punctuation-only input returns `None`
/// so callers never hit SQLite FTS5 syntax errors.
pub(crate) fn fts_query(input: &str) -> Option<String> {
    let mut terms = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if terms.len() >= MAX_QUERY_TERMS {
            break;
        }
        if ch.is_whitespace() {
            let _ws = chars.next();
            continue;
        }
        if ch == '"' {
            let _open = chars.next();
            let mut phrase = String::new();
            for next in chars.by_ref() {
                if next == '"' {
                    break;
                }
                phrase.push(next);
            }
            let cleaned = phrase.trim();
            if cleaned.chars().any(char::is_alphanumeric) {
                let escaped = cleaned.replace('"', "\"\"");
                terms.push(format!("\"{escaped}\""));
            }
            continue;
        }
        let mut token = String::new();
        while let Some(&next) = chars.peek() {
            if next.is_whitespace() || next == '"' {
                break;
            }
            let _ch = chars.next();
            token.push(next);
        }
        let trimmed = token.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.chars().any(char::is_alphanumeric) {
            let escaped = trimmed.replace('"', "\"\"");
            terms.push(format!("\"{escaped}\"*"));
        }
    }
    (!terms.is_empty()).then(|| terms.join(" "))
}

fn clean_snippet(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct RankedHit {
    rank: f64,
    hit: HistoryHit,
}

fn compare_ranked(a: &RankedHit, b: &RankedHit) -> Ordering {
    a.rank
        .total_cmp(&b.rank)
        .then_with(|| b.hit.timestamp.cmp(&a.hit.timestamp))
        .then_with(|| a.hit.stream_id.cmp(&b.hit.stream_id))
        .then_with(|| a.hit.session_id.cmp(&b.hit.session_id))
}

fn allowed_streams_json(visibility: &SearchVisibility) -> Result<Option<String>, CoreError> {
    match visibility {
        SearchVisibility::Oracle { .. } | SearchVisibility::AllRegularStreams => Ok(None),
        SearchVisibility::StreamTree(allowed) => {
            let ids: Vec<String> = allowed.iter().map(ToString::to_string).collect();
            Ok(Some(serde_json::to_string(&ids)?))
        }
    }
}

/// Runs a scoped workspace-wide FTS5 search over the database connection.
pub(crate) fn search_on(
    conn: &Connection,
    options: &HistorySearchOptions<'_>,
) -> Result<Vec<HistoryHit>, CoreError> {
    let Some(match_expr) = fts_query(options.query) else {
        return Ok(Vec::new());
    };
    let limit = options.limit.clamp(1, MAX_SEARCH_LIMIT);
    let candidate_limit = limit.saturating_mul(CANDIDATE_MULTIPLIER).max(32);
    let allowed_json = allowed_streams_json(&options.visibility)?;

    let mut ranked: Vec<RankedHit> = Vec::new();

    if options.scope != HistorySearchScope::Chats && options.kind != HistorySearchKind::Sessions {
        collect_stream_context_hits(
            conn,
            &match_expr,
            options,
            allowed_json.as_deref(),
            candidate_limit,
            &mut ranked,
        )?;
    }

    if options.kind != HistorySearchKind::Context {
        let mut sessions: HashMap<SessionId, RankedHit> = HashMap::new();

        if let SearchVisibility::Oracle { oracle_stream_id } = options.visibility
            && options.scope != HistorySearchScope::Streams
            && options.repository_id.is_none()
            && options
                .stream_id
                .is_none_or(|stream_id| stream_id == oracle_stream_id)
        {
            collect_oracle_chat_hits(
                conn,
                &match_expr,
                oracle_stream_id,
                options.exclude_session_id,
                options.since,
                candidate_limit,
                &mut sessions,
            )?;
        }

        if options.scope != HistorySearchScope::Chats {
            collect_regular_session_hits(
                conn,
                &match_expr,
                options,
                allowed_json.as_deref(),
                candidate_limit,
                &mut sessions,
            )?;
        }

        ranked.extend(sessions.into_values());
    }

    ranked.sort_by(compare_ranked);
    ranked.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(ranked.into_iter().map(|entry| entry.hit).collect())
}

fn collect_stream_context_hits(
    conn: &Connection,
    match_expr: &str,
    options: &HistorySearchOptions<'_>,
    allowed_json: Option<&str>,
    candidate_limit: u32,
    out: &mut Vec<RankedHit>,
) -> Result<(), CoreError> {
    let mut stmt = conn.prepare(
        "SELECT
             s.id,
             s.title,
             s.attention,
             s.repository_id,
             s.updated_at,
             bm25(streams_fts, 3.0, 1.0, 1.5) AS rank,
             snippet(streams_fts, -1, '', '', '…', 24) AS snippet
         FROM streams_fts
         JOIN streams s ON s.rowid = streams_fts.rowid
         WHERE streams_fts MATCH ?1
           AND s.origin != 'oracle'
           AND (?2 IS NULL OR s.id = ?2)
           AND (?3 IS NULL OR s.repository_id = ?3)
           AND (?4 IS NULL OR s.updated_at >= ?4)
           AND (?5 IS NULL OR s.id IN (SELECT value FROM json_each(?5)))
         ORDER BY rank ASC, s.updated_at DESC
         LIMIT ?6",
    )?;
    let rows = stmt.query_map(
        params![
            match_expr,
            options.stream_id,
            options.repository_id,
            options.since,
            allowed_json,
            candidate_limit,
        ],
        |row| {
            let snippet_raw: String = row.get(6)?;
            Ok(RankedHit {
                rank: row.get(5)?,
                hit: HistoryHit {
                    kind: HistoryHitKind::StreamContext,
                    stream_id: row.get(0)?,
                    stream_title: row.get(1)?,
                    stream_attention: Some(row.get(2)?),
                    repository_id: row.get(3)?,
                    session_id: None,
                    session_title: None,
                    provider: None,
                    item_type: None,
                    snippet: clean_snippet(&snippet_raw),
                    timestamp: row.get(4)?,
                },
            })
        },
    )?;
    for row in rows {
        out.push(row?);
    }
    Ok(())
}

fn merge_session_hit(
    sessions: &mut HashMap<SessionId, RankedHit>,
    session_id: SessionId,
    candidate: RankedHit,
) {
    match sessions.get_mut(&session_id) {
        Some(existing) => {
            let better_rank = candidate.rank < existing.rank;
            let prefer_item_snippet = existing.hit.item_type.as_deref() == Some("title")
                && candidate.hit.item_type.as_deref() != Some("title");
            if better_rank {
                existing.rank = candidate.rank;
                if prefer_item_snippet || candidate.hit.item_type.as_deref() != Some("title") {
                    existing.hit.snippet = candidate.hit.snippet;
                    existing.hit.item_type = candidate.hit.item_type;
                    existing.hit.timestamp = candidate.hit.timestamp;
                }
            } else if prefer_item_snippet {
                existing.hit.snippet = candidate.hit.snippet;
                existing.hit.item_type = candidate.hit.item_type;
                existing.hit.timestamp = candidate.hit.timestamp;
            }
        }
        None => {
            let _prev = sessions.insert(session_id, candidate);
        }
    }
}

fn collect_oracle_chat_hits(
    conn: &Connection,
    match_expr: &str,
    oracle_stream_id: StreamId,
    exclude_session_id: Option<SessionId>,
    since: Option<Timestamp>,
    candidate_limit: u32,
    sessions: &mut HashMap<SessionId, RankedHit>,
) -> Result<(), CoreError> {
    collect_oracle_title_hits(
        conn,
        match_expr,
        oracle_stream_id,
        exclude_session_id,
        since,
        candidate_limit,
        sessions,
    )?;
    collect_oracle_item_hits(
        conn,
        match_expr,
        oracle_stream_id,
        exclude_session_id,
        since,
        candidate_limit,
        sessions,
    )
}

fn collect_oracle_title_hits(
    conn: &Connection,
    match_expr: &str,
    oracle_stream_id: StreamId,
    exclude_session_id: Option<SessionId>,
    since: Option<Timestamp>,
    candidate_limit: u32,
    sessions: &mut HashMap<SessionId, RankedHit>,
) -> Result<(), CoreError> {
    let mut title_stmt = conn.prepare(
        "SELECT
             s.id,
             s.stream_id,
             s.title,
             s.provider,
             s.updated_at,
             bm25(sessions_fts) * 2.0 AS rank,
             snippet(sessions_fts, 0, '', '', '…', 24) AS snippet
         FROM sessions_fts
         JOIN sessions s ON s.rowid = sessions_fts.rowid
         WHERE sessions_fts MATCH ?1
           AND s.stream_id = ?2
           AND (?3 IS NULL OR s.id != ?3)
           AND (?4 IS NULL OR s.updated_at >= ?4)
         ORDER BY rank ASC, s.updated_at DESC
         LIMIT ?5",
    )?;
    let title_rows = title_stmt.query_map(
        params![
            match_expr,
            oracle_stream_id,
            exclude_session_id,
            since,
            candidate_limit,
        ],
        |row| {
            let session_id: SessionId = row.get(0)?;
            let title: String = row.get(2)?;
            let snippet_raw: String = row.get(6)?;
            Ok((
                session_id,
                RankedHit {
                    rank: row.get(5)?,
                    hit: HistoryHit {
                        kind: HistoryHitKind::OracleChat,
                        stream_id: row.get(1)?,
                        stream_title: "Dingus".to_owned(),
                        stream_attention: None,
                        repository_id: None,
                        session_id: Some(session_id),
                        session_title: Some(title),
                        provider: Some(row.get(3)?),
                        item_type: Some("title".to_owned()),
                        snippet: clean_snippet(&snippet_raw),
                        timestamp: row.get(4)?,
                    },
                },
            ))
        },
    )?;
    for row in title_rows {
        let (session_id, candidate) = row?;
        merge_session_hit(sessions, session_id, candidate);
    }
    Ok(())
}

const ORACLE_ITEM_HITS_SQL: &str = "
WITH matched AS (
    SELECT
        s.id AS session_id,
        s.stream_id AS stream_id,
        s.title AS title,
        s.provider AS provider,
        i.completed_at AS completed_at,
        i.rowid AS item_rowid,
        json_extract(i.item_json, '$.type') AS item_type,
        bm25(session_items_fts) AS rank,
        snippet(session_items_fts, 0, '', '', '…', 28) AS snippet
    FROM session_items_fts
    JOIN session_items i ON i.rowid = session_items_fts.rowid
    JOIN sessions s ON s.id = i.session_id
    WHERE session_items_fts MATCH ?1
      AND s.stream_id = ?2
      AND (?3 IS NULL OR s.id != ?3)
      AND (?4 IS NULL OR i.completed_at >= ?4)
),
ranked AS (
    SELECT
        session_id,
        stream_id,
        title,
        provider,
        completed_at,
        item_type,
        rank,
        snippet,
        ROW_NUMBER() OVER (
            PARTITION BY session_id
            ORDER BY rank ASC, completed_at DESC, item_rowid DESC
        ) AS rn
    FROM matched
)
SELECT
    session_id,
    stream_id,
    title,
    provider,
    completed_at,
    item_type,
    rank,
    snippet
FROM ranked
WHERE rn = 1
ORDER BY rank ASC, completed_at DESC
LIMIT ?5";

fn collect_oracle_item_hits(
    conn: &Connection,
    match_expr: &str,
    oracle_stream_id: StreamId,
    exclude_session_id: Option<SessionId>,
    since: Option<Timestamp>,
    candidate_limit: u32,
    sessions: &mut HashMap<SessionId, RankedHit>,
) -> Result<(), CoreError> {
    let mut item_stmt = conn.prepare(ORACLE_ITEM_HITS_SQL)?;
    let item_rows = item_stmt.query_map(
        params![
            match_expr,
            oracle_stream_id,
            exclude_session_id,
            since,
            candidate_limit,
        ],
        |row| {
            let session_id: SessionId = row.get(0)?;
            let snippet_raw: String = row.get(7)?;
            Ok((
                session_id,
                RankedHit {
                    rank: row.get(6)?,
                    hit: HistoryHit {
                        kind: HistoryHitKind::OracleChat,
                        stream_id: row.get(1)?,
                        stream_title: "Dingus".to_owned(),
                        stream_attention: None,
                        repository_id: None,
                        session_id: Some(session_id),
                        session_title: Some(row.get(2)?),
                        provider: Some(row.get(3)?),
                        item_type: row.get(5)?,
                        snippet: clean_snippet(&snippet_raw),
                        timestamp: row.get(4)?,
                    },
                },
            ))
        },
    )?;
    for row in item_rows {
        let (session_id, candidate) = row?;
        merge_session_hit(sessions, session_id, candidate);
    }
    Ok(())
}

fn collect_regular_session_hits(
    conn: &Connection,
    match_expr: &str,
    options: &HistorySearchOptions<'_>,
    allowed_json: Option<&str>,
    candidate_limit: u32,
    sessions: &mut HashMap<SessionId, RankedHit>,
) -> Result<(), CoreError> {
    collect_regular_title_hits(
        conn,
        match_expr,
        options,
        allowed_json,
        candidate_limit,
        sessions,
    )?;
    collect_regular_item_hits(
        conn,
        match_expr,
        options,
        allowed_json,
        candidate_limit,
        sessions,
    )
}

fn collect_regular_title_hits(
    conn: &Connection,
    match_expr: &str,
    options: &HistorySearchOptions<'_>,
    allowed_json: Option<&str>,
    candidate_limit: u32,
    sessions: &mut HashMap<SessionId, RankedHit>,
) -> Result<(), CoreError> {
    let mut title_stmt = conn.prepare(
        "SELECT
             s.id,
             s.stream_id,
             st.title,
             st.attention,
             st.repository_id,
             s.title,
             s.provider,
             s.updated_at,
             bm25(sessions_fts) * 2.0 AS rank,
             snippet(sessions_fts, 0, '', '', '…', 24) AS snippet
         FROM sessions_fts
         JOIN sessions s ON s.rowid = sessions_fts.rowid
         JOIN streams st ON st.id = s.stream_id
         WHERE sessions_fts MATCH ?1
           AND st.origin != 'oracle'
           AND (?2 IS NULL OR s.stream_id = ?2)
           AND (?3 IS NULL OR st.repository_id = ?3)
           AND (?4 IS NULL OR s.id != ?4)
           AND (?5 IS NULL OR s.updated_at >= ?5)
           AND (?6 IS NULL OR st.id IN (SELECT value FROM json_each(?6)))
         ORDER BY rank ASC, s.updated_at DESC
         LIMIT ?7",
    )?;
    let title_rows = title_stmt.query_map(
        params![
            match_expr,
            options.stream_id,
            options.repository_id,
            options.exclude_session_id,
            options.since,
            allowed_json,
            candidate_limit,
        ],
        |row| {
            let session_id: SessionId = row.get(0)?;
            let snippet_raw: String = row.get(9)?;
            Ok((
                session_id,
                RankedHit {
                    rank: row.get(8)?,
                    hit: HistoryHit {
                        kind: HistoryHitKind::StreamSession,
                        stream_id: row.get(1)?,
                        stream_title: row.get(2)?,
                        stream_attention: Some(row.get(3)?),
                        repository_id: row.get(4)?,
                        session_id: Some(session_id),
                        session_title: Some(row.get(5)?),
                        provider: Some(row.get(6)?),
                        item_type: Some("title".to_owned()),
                        snippet: clean_snippet(&snippet_raw),
                        timestamp: row.get(7)?,
                    },
                },
            ))
        },
    )?;
    for row in title_rows {
        let (session_id, candidate) = row?;
        merge_session_hit(sessions, session_id, candidate);
    }
    Ok(())
}

const REGULAR_ITEM_HITS_SQL: &str = "
WITH matched AS (
    SELECT
        s.id AS session_id,
        s.stream_id AS stream_id,
        st.title AS stream_title,
        st.attention AS stream_attention,
        st.repository_id AS repository_id,
        s.title AS session_title,
        s.provider AS provider,
        i.completed_at AS completed_at,
        i.rowid AS item_rowid,
        json_extract(i.item_json, '$.type') AS item_type,
        bm25(session_items_fts) AS rank,
        snippet(session_items_fts, 0, '', '', '…', 28) AS snippet
    FROM session_items_fts
    JOIN session_items i ON i.rowid = session_items_fts.rowid
    JOIN sessions s ON s.id = i.session_id
    JOIN streams st ON st.id = s.stream_id
    WHERE session_items_fts MATCH ?1
      AND st.origin != 'oracle'
      AND (?2 IS NULL OR s.stream_id = ?2)
      AND (?3 IS NULL OR st.repository_id = ?3)
      AND (?4 IS NULL OR s.id != ?4)
      AND (?5 IS NULL OR i.completed_at >= ?5)
      AND (?6 IS NULL OR st.id IN (SELECT value FROM json_each(?6)))
),
ranked AS (
    SELECT
        session_id,
        stream_id,
        stream_title,
        stream_attention,
        repository_id,
        session_title,
        provider,
        completed_at,
        item_type,
        rank,
        snippet,
        ROW_NUMBER() OVER (
            PARTITION BY session_id
            ORDER BY rank ASC, completed_at DESC, item_rowid DESC
        ) AS rn
    FROM matched
)
SELECT
    session_id,
    stream_id,
    stream_title,
    stream_attention,
    repository_id,
    session_title,
    provider,
    completed_at,
    item_type,
    rank,
    snippet
FROM ranked
WHERE rn = 1
ORDER BY rank ASC, completed_at DESC
LIMIT ?7";

fn collect_regular_item_hits(
    conn: &Connection,
    match_expr: &str,
    options: &HistorySearchOptions<'_>,
    allowed_json: Option<&str>,
    candidate_limit: u32,
    sessions: &mut HashMap<SessionId, RankedHit>,
) -> Result<(), CoreError> {
    let mut item_stmt = conn.prepare(REGULAR_ITEM_HITS_SQL)?;
    let item_rows = item_stmt.query_map(
        params![
            match_expr,
            options.stream_id,
            options.repository_id,
            options.exclude_session_id,
            options.since,
            allowed_json,
            candidate_limit,
        ],
        |row| {
            let session_id: SessionId = row.get(0)?;
            let snippet_raw: String = row.get(10)?;
            Ok((
                session_id,
                RankedHit {
                    rank: row.get(9)?,
                    hit: HistoryHit {
                        kind: HistoryHitKind::StreamSession,
                        stream_id: row.get(1)?,
                        stream_title: row.get(2)?,
                        stream_attention: Some(row.get(3)?),
                        repository_id: row.get(4)?,
                        session_id: Some(session_id),
                        session_title: Some(row.get(5)?),
                        provider: Some(row.get(6)?),
                        item_type: row.get(8)?,
                        snippet: clean_snippet(&snippet_raw),
                        timestamp: row.get(7)?,
                    },
                },
            ))
        },
    )?;
    for row in item_rows {
        let (session_id, candidate) = row?;
        merge_session_hit(sessions, session_id, candidate);
    }
    Ok(())
}

/// Paginated browsing or FTS5 search over Dingus's past conversations.
pub(crate) fn oracle_chats_on(
    conn: &Connection,
    query: Option<&str>,
    limit: u32,
    offset: u32,
) -> Result<OracleChatPage, CoreError> {
    let Some(oracle_id) = db::oracle_stream_id(conn)? else {
        return Ok(OracleChatPage {
            items: Vec::new(),
            total: 0,
            has_more: false,
        });
    };
    let limit = limit.clamp(1, MAX_ORACLE_CHAT_PAGE);
    let trimmed = query.map(str::trim).filter(|q| !q.is_empty());

    let Some(search_text) = trimmed else {
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sessions WHERE stream_id = ?1",
            params![oracle_id],
            |row| row.get(0),
        )?;
        let total = u32::try_from(total).unwrap_or(u32::MAX);
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM sessions WHERE stream_id = ?1 ORDER BY updated_at DESC, created_at DESC, id DESC LIMIT ?2 OFFSET ?3",
            session_store::SESSION_COLUMNS
        ))?;
        let sessions = stmt
            .query_map(
                params![oracle_id, limit, offset],
                session_store::session_from_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let returned = u32::try_from(sessions.len()).unwrap_or(u32::MAX);
        let has_more = offset.saturating_add(returned) < total;
        let items = sessions
            .into_iter()
            .map(|session| OracleChatHit {
                session,
                snippet: None,
                matched_at: None,
            })
            .collect();
        return Ok(OracleChatPage {
            items,
            total,
            has_more,
        });
    };

    let Some(match_expr) = fts_query(search_text) else {
        return Ok(OracleChatPage {
            items: Vec::new(),
            total: 0,
            has_more: false,
        });
    };

    // Match across both session titles and transcript items, deduplicating per session.
    let mut matched: HashMap<SessionId, RankedHit> = HashMap::new();
    collect_oracle_chat_hits(
        conn,
        &match_expr,
        oracle_id,
        None,
        None,
        u32::try_from(i32::MAX).unwrap_or(u32::MAX),
        &mut matched,
    )?;

    let mut ordered: Vec<RankedHit> = matched.into_values().collect();
    ordered.sort_by(compare_ranked);
    let total = u32::try_from(ordered.len()).unwrap_or(u32::MAX);
    let start = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(ordered.len());
    let end = start
        .saturating_add(usize::try_from(limit).unwrap_or(usize::MAX))
        .min(ordered.len());
    let has_more = end < ordered.len();

    let mut items = Vec::with_capacity(end.saturating_sub(start));
    for entry in ordered.get(start..end).unwrap_or_default() {
        let Some(session_id) = entry.hit.session_id else {
            continue;
        };
        if let Some(session) = session_store::load_session(conn, session_id)? {
            let snippet = (!entry.hit.snippet.is_empty()).then(|| entry.hit.snippet.clone());
            items.push(OracleChatHit {
                session,
                snippet,
                matched_at: Some(entry.hit.timestamp),
            });
        }
    }
    Ok(OracleChatPage {
        items,
        total,
        has_more,
    })
}

impl Core {
    /// Lists or searches Dingus's past conversations, paginated beyond the
    /// default 20-session stream detail window.
    pub fn oracle_chats(
        &self,
        query: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> Result<OracleChatPage, CoreError> {
        let conn = self.lock()?;
        oracle_chats_on(&conn, query, limit, offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Environment, EnvironmentKind, EnvironmentState, Stream, StreamOrigin};
    use crate::ids::EnvironmentId;
    use crate::sessions::{
        ExecutionPolicy, SessionItem, SessionItemRecord, SessionState, store as session_store,
    };

    fn insert_stream(
        conn: &Connection,
        id: StreamId,
        origin: StreamOrigin,
        title: &str,
        intent: &str,
        note: Option<&str>,
        updated_at: i64,
    ) {
        let mut stream = Stream {
            id,
            repository_id: None,
            parent_id: None,
            parent_relation: crate::domain::ParentRelation::Work,
            title: title.to_owned(),
            intent: intent.to_owned(),
            note: note.map(|text| crate::domain::StreamNote {
                text: text.to_owned(),
                written_at: Timestamp::from_millis(updated_at),
            }),
            work_type: None,
            kind: crate::domain::StreamKind::Delivery,
            origin,
            attention: Attention::Active,
            snoozed_until: None,
            snooze_scope: None,
            snoozed_at: None,
            woken_at: None,
            closure: None,
            pinned_at: None,
            device_id: None,
            created_at: Timestamp::from_millis(updated_at),
            updated_at: Timestamp::from_millis(updated_at),
        };
        if origin == StreamOrigin::Oracle {
            stream.title = "Oracle".to_owned();
        }
        db::insert_stream(conn, &stream).unwrap();
    }

    fn insert_env(conn: &Connection, stream_id: StreamId) -> EnvironmentId {
        let env_id = EnvironmentId::generate();
        let env = Environment {
            id: env_id,
            stream_id,
            repository_id: None,
            kind: EnvironmentKind::Standalone,
            path: format!("/tmp/env-{env_id}"),
            branch: String::new(),
            base_ref: String::new(),
            base_commit: String::new(),
            state: EnvironmentState::Active,
            created_at: Timestamp::from_millis(1000),
            retired_at: None,
        };
        db::insert_environment(conn, &env).unwrap();
        env_id
    }

    fn insert_session(
        conn: &Connection,
        stream_id: StreamId,
        env_id: EnvironmentId,
        title: &str,
        ts: i64,
    ) -> SessionId {
        let id = SessionId::generate();
        let session = Session {
            id,
            stream_id,
            environment_id: env_id,
            provider: SessionProvider::ClaudeCode,
            execution_policy: ExecutionPolicy::Ordinary,
            provider_thread_id: format!("thread-{id}"),
            title: title.to_owned(),
            brief: String::new(),
            state: SessionState::Idle,
            state_detail: None,
            current_turn_id: None,
            model: None,
            reasoning_effort: None,
            approval_level: None,
            reviewed_turn_id: None,
            ended_at: None,
            task: None,
            created_at: Timestamp::from_millis(ts),
            updated_at: Timestamp::from_millis(ts),
        };
        session_store::insert_session(conn, &session).unwrap();
        id
    }

    fn add_message(
        conn: &Connection,
        session_id: SessionId,
        item_id: &str,
        item: SessionItem,
        ts: i64,
    ) {
        session_store::upsert_item(
            conn,
            session_id,
            &SessionItemRecord {
                item_id: item_id.to_owned(),
                turn_id: "turn-1".to_owned(),
                item,
                completed_at: Timestamp::from_millis(ts),
            },
        )
        .unwrap();
    }

    #[test]
    fn fts_query_sanitizes_punctuation_operators_and_phrases() {
        assert_eq!(fts_query("   "), None);
        assert_eq!(fts_query("--- () : *"), None);
        assert_eq!(
            fts_query("webhook retry"),
            Some("\"webhook\"* \"retry\"*".to_owned())
        );
        assert_eq!(
            fts_query("\"exact phrase\" autoMemoryEnabled"),
            Some("\"exact phrase\" \"autoMemoryEnabled\"*".to_owned())
        );
        assert_eq!(
            fts_query("crates/core/src/oracle.rs #235"),
            Some("\"crates/core/src/oracle.rs\"* \"235\"*".to_owned())
        );
        assert_eq!(
            fts_query("NOT OR AND -foo:bar"),
            Some("\"NOT\"* \"OR\"* \"AND\"* \"foo:bar\"*".to_owned())
        );
    }

    fn search_with(
        conn: &Connection,
        query: &str,
        scope: HistorySearchScope,
        kind: HistorySearchKind,
        visibility: SearchVisibility,
    ) -> Vec<HistoryHit> {
        search_on(
            conn,
            &HistorySearchOptions {
                query,
                scope,
                kind,
                stream_id: None,
                repository_id: None,
                since: None,
                limit: 10,
                exclude_session_id: None,
                visibility,
            },
        )
        .unwrap()
    }

    fn seed_search_fixture(conn: &Connection) -> (StreamId, StreamId, StreamId) {
        let oracle_id = StreamId::generate();
        let regular_a = StreamId::generate();
        let regular_b = StreamId::generate();
        insert_stream(
            conn,
            oracle_id,
            StreamOrigin::Oracle,
            "Oracle",
            "Secret oracle memory pineapple",
            None,
            1000,
        );
        insert_stream(
            conn,
            regular_a,
            StreamOrigin::User,
            "Billing retries",
            "Implement exponential backoff for Stripe webhooks.",
            Some("Check idempotency keys"),
            2000,
        );
        insert_stream(
            conn,
            regular_b,
            StreamOrigin::User,
            "Unrelated stream",
            "Something else entirely.",
            None,
            2500,
        );
        let oracle_env = insert_env(conn, oracle_id);
        let regular_env = insert_env(conn, regular_a);
        let oracle_chat = insert_session(conn, oracle_id, oracle_env, "Stripe release plan", 3000);
        add_message(
            conn,
            oracle_chat,
            "m1",
            SessionItem::UserMessage {
                text: "Remember our Stripe webhook retry checklist".to_owned(),
            },
            3100,
        );
        add_message(
            conn,
            oracle_chat,
            "m2",
            SessionItem::AgentMessage {
                text: "Got it, we also discussed pineapple release flags.".to_owned(),
                final_answer: true,
            },
            3200,
        );
        let regular_session = insert_session(conn, regular_a, regular_env, "Fix backoff", 4000);
        add_message(
            conn,
            regular_session,
            "r1",
            SessionItem::AgentMessage {
                text: "Added jittered retry backoff for Stripe webhooks.".to_owned(),
                final_answer: true,
            },
            4100,
        );
        (oracle_id, regular_a, regular_b)
    }

    #[test]
    fn oracle_search_spans_chats_and_streams_while_isolating_regular_callers() {
        let conn = db::open(None).unwrap();
        let (oracle_id, _regular_a, regular_b) = seed_search_fixture(&conn);
        let oracle_vis = SearchVisibility::Oracle {
            oracle_stream_id: oracle_id,
        };
        let oracle_hits = search_with(
            &conn,
            "Stripe retry",
            HistorySearchScope::All,
            HistorySearchKind::All,
            oracle_vis.clone(),
        );
        let kinds: HashSet<HistoryHitKind> = oracle_hits.iter().map(|hit| hit.kind).collect();
        assert!(
            kinds.contains(&HistoryHitKind::OracleChat),
            "{oracle_hits:?}"
        );
        assert!(
            kinds.contains(&HistoryHitKind::StreamContext),
            "{oracle_hits:?}"
        );
        assert!(
            kinds.contains(&HistoryHitKind::StreamSession),
            "{oracle_hits:?}"
        );

        // Oracle memory doc is excluded from streams_fts; regular agents never see Oracle.
        assert!(
            search_with(
                &conn,
                "pineapple",
                HistorySearchScope::All,
                HistorySearchKind::Context,
                oracle_vis,
            )
            .is_empty()
        );
        assert!(
            search_with(
                &conn,
                "pineapple",
                HistorySearchScope::All,
                HistorySearchKind::All,
                SearchVisibility::AllRegularStreams,
            )
            .is_empty()
        );
        assert!(
            search_with(
                &conn,
                "Stripe",
                HistorySearchScope::All,
                HistorySearchKind::All,
                SearchVisibility::StreamTree(HashSet::from([regular_b])),
            )
            .is_empty()
        );
    }

    #[test]
    fn stream_updates_and_special_characters_work_with_fts_triggers() {
        let conn = db::open(None).unwrap();
        let (oracle_id, regular_a, _regular_b) = seed_search_fixture(&conn);
        let _updated = conn
            .execute(
                "UPDATE streams SET intent = 'Switched to Linear webhooks' WHERE id = ?1",
                params![regular_a],
            )
            .unwrap();
        let after_update = search_with(
            &conn,
            "Linear webhooks",
            HistorySearchScope::Streams,
            HistorySearchKind::Context,
            SearchVisibility::AllRegularStreams,
        );
        assert_eq!(after_update.len(), 1);
        assert_eq!(after_update[0].stream_id, regular_a);

        // Punctuation/special characters never cause FTS5 syntax errors.
        let _weird = search_with(
            &conn,
            "Stripe-webhooks (retry:fast) \"idempotency\"",
            HistorySearchScope::All,
            HistorySearchKind::All,
            SearchVisibility::Oracle {
                oracle_stream_id: oracle_id,
            },
        );
    }

    #[test]
    fn oracle_chats_paginates_past_twenty_and_searches_transcripts() {
        let conn = db::open(None).unwrap();
        let oracle_id = StreamId::generate();
        insert_stream(
            &conn,
            oracle_id,
            StreamOrigin::Oracle,
            "Oracle",
            "",
            None,
            1000,
        );
        let env_id = insert_env(&conn, oracle_id);

        let mut ids = Vec::new();
        for index in 0..25_i64 {
            let sid = insert_session(
                &conn,
                oracle_id,
                env_id,
                &format!("Chat {index:02}"),
                10_000 + index * 100,
            );
            if index == 2 {
                add_message(
                    &conn,
                    sid,
                    "needle",
                    SessionItem::UserMessage {
                        text: "Let's check the quarterly billing migration plan".to_owned(),
                    },
                    10_000 + index * 100 + 5,
                );
            }
            ids.push(sid);
        }

        // Page 1 (first 20) + Page 2 (remaining 5) covers all 25 chats.
        let page1 = oracle_chats_on(&conn, None, 20, 0).unwrap();
        assert_eq!(page1.total, 25);
        assert_eq!(page1.items.len(), 20);
        assert!(page1.has_more);
        assert_eq!(page1.items[0].session.id, ids[24]);

        let page2 = oracle_chats_on(&conn, None, 20, 20).unwrap();
        assert_eq!(page2.total, 25);
        assert_eq!(page2.items.len(), 5);
        assert!(!page2.has_more);
        assert_eq!(page2.items[4].session.id, ids[0]);

        // Searching finds chat #2 (beyond the first 20 newest chats!) by transcript text.
        let found = oracle_chats_on(&conn, Some("billing migration"), 20, 0).unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.items.len(), 1);
        assert!(!found.has_more);
        assert_eq!(found.items[0].session.id, ids[2]);
        assert!(
            found.items[0]
                .snippet
                .as_deref()
                .is_some_and(|s| s.contains("billing migration"))
        );
    }

    fn seed_chatty_and_quiet_sessions(
        conn: &Connection,
        stream_id: StreamId,
        env_id: EnvironmentId,
        prefix: &str,
        base_ts: i64,
    ) -> (SessionId, SessionId) {
        let chatty = insert_session(
            conn,
            stream_id,
            env_id,
            &format!("Chatty {prefix}"),
            base_ts,
        );
        let quiet = insert_session(
            conn,
            stream_id,
            env_id,
            &format!("Quiet {prefix}"),
            base_ts + 100,
        );
        // 40 short, high-rank hits exceed the minimum candidate window (32) for small limits.
        for idx in 0..40_i64 {
            add_message(
                conn,
                chatty,
                &format!("{prefix}-{idx}"),
                SessionItem::UserMessage {
                    text: "telemetry".to_owned(),
                },
                base_ts + 1000 + idx,
            );
        }
        // Longer message gives a lower BM25 score so it would fall past the 40 items without SQL deduplication.
        add_message(
            conn,
            quiet,
            &format!("{prefix}-quiet"),
            SessionItem::AgentMessage {
                text: "We briefly reviewed the quarterly architecture notes and also mentioned telemetry at the end of the meeting.".to_owned(),
                final_answer: true,
            },
            base_ts + 1500,
        );
        (chatty, quiet)
    }

    #[test]
    fn chatty_session_does_not_crowd_out_other_matching_sessions() {
        let conn = db::open(None).unwrap();
        let oracle_id = StreamId::generate();
        let regular_id = StreamId::generate();
        insert_stream(
            &conn,
            oracle_id,
            StreamOrigin::Oracle,
            "Oracle",
            "",
            None,
            1000,
        );
        insert_stream(
            &conn,
            regular_id,
            StreamOrigin::User,
            "Observability",
            "Regular stream",
            None,
            1000,
        );
        let oracle_env = insert_env(&conn, oracle_id);
        let regular_env = insert_env(&conn, regular_id);
        let (chatty_oracle, quiet_oracle) =
            seed_chatty_and_quiet_sessions(&conn, oracle_id, oracle_env, "oracle", 2000);
        let (chatty_regular, quiet_regular) =
            seed_chatty_and_quiet_sessions(&conn, regular_id, regular_env, "stream", 4000);

        let oracle_hits = search_on(
            &conn,
            &HistorySearchOptions {
                query: "telemetry",
                scope: HistorySearchScope::Chats,
                kind: HistorySearchKind::Sessions,
                stream_id: None,
                repository_id: None,
                since: None,
                limit: 5,
                exclude_session_id: None,
                visibility: SearchVisibility::Oracle {
                    oracle_stream_id: oracle_id,
                },
            },
        )
        .unwrap();
        let oracle_session_ids: HashSet<SessionId> = oracle_hits
            .iter()
            .filter_map(|hit| hit.session_id)
            .collect();
        assert_eq!(
            oracle_session_ids,
            HashSet::from([chatty_oracle, quiet_oracle])
        );

        let regular_hits = search_on(
            &conn,
            &HistorySearchOptions {
                query: "telemetry",
                scope: HistorySearchScope::Streams,
                kind: HistorySearchKind::Sessions,
                stream_id: None,
                repository_id: None,
                since: None,
                limit: 5,
                exclude_session_id: None,
                visibility: SearchVisibility::AllRegularStreams,
            },
        )
        .unwrap();
        let regular_session_ids: HashSet<SessionId> = regular_hits
            .iter()
            .filter_map(|hit| hit.session_id)
            .collect();
        assert_eq!(
            regular_session_ids,
            HashSet::from([chatty_regular, quiet_regular])
        );
    }
}
