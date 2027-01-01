//! Handles what agents report. Codex's notifications (here) and Claude Code's stream-json output
//! (`headless.rs`) become stored state, events, and live updates
//! for viewers; agent approval requests are stored for a person.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};

use rusqlite::Connection;
use serde_json::Value;

use super::store::{self, NewApproval};
use super::usage;
use super::{
    ApprovalKind, ApprovalStatus, Session, SessionEvent, SessionItemRecord, SessionProvider,
    SessionState, SessionSuggestion, StreamingText, TurnStatus,
};
use crate::codex::rpc::{Incoming, RpcConnection};
use crate::codex::{self, items};
use crate::db::{self, SESSION_WORKING_STATES};
use crate::domain::Attention;
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, ApprovalId, EventId, SessionId};
use crate::service::ChangeNotifier;
use crate::time::{Clock, Timestamp};

/// A viewer's sink found nobody listening (its window closed or reloaded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewerGone;

/// Receives live session events for one viewer. Must not block. Returns
/// `ViewerGone` once nobody is listening, and the viewer is dropped.
pub type SessionSink = Arc<dyn Fn(SessionEvent) -> Result<(), ViewerGone> + Send + Sync>;

const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;

pub(crate) struct SessionRuntime {
    pub(crate) conn: Arc<Mutex<Connection>>,
    pub(crate) clock: Arc<dyn Clock>,
    on_change: Option<ChangeNotifier>,
    pub(super) runner_signal: Arc<crate::workflows::runner::RunnerSignal>,
    sync_signal: Arc<crate::workflows::runner::RunnerSignal>,
    /// Everyone watching each conversation (a session panel, the Code tab), by token.
    viewers: Mutex<HashMap<SessionId, Vec<(u64, SessionSink)>>>,
    tokens: AtomicU64,
    codex_quota_reset: Mutex<Option<Timestamp>>,
    /// Agent messages being written, per session: item id → text so far.
    streaming: Mutex<HashMap<SessionId, Vec<StreamingText>>>,
    /// What each session's agent is currently doing (including in-progress
    /// items not yet saved to `session_items`), keyed with its turn id, so
    /// views show live work and hear when the line changes, and only then.
    doing: Mutex<HashMap<SessionId, (String, String)>>,
    /// Dingus sessions whose current turn was said aloud.
    spoken: Mutex<HashSet<SessionId>>,
    /// How each agent message of a spoken turn is split, by session and item.
    /// Locked only while holding `streaming`.
    voices: Mutex<HashMap<(SessionId, String), ItemVoice>>,
    /// Set while the app quits, so the closing connection isn't reported as a failure.
    pub(crate) quitting: AtomicBool,
    pub(crate) control_tokens: Mutex<HashMap<String, crate::external_actions::ControlToken>>,
    pub(crate) control_created: Mutex<HashMap<(SessionId, Option<String>), u32>>,
    /// Headless Claude Code processes, one per session that has one running.
    pub(super) claude: crate::claude::ClaudeProcesses,
    /// Pi processes, one per session that has one running.
    pub(super) pi: crate::pi::PiProcesses,
    pub(super) antigravity: super::processes::Processes<super::antigravity::Antigravity>,
    pub(super) diff_baselines:
        Mutex<HashMap<SessionId, Result<super::worktree_diff::Snapshot, String>>>,
    pub(super) tools: crate::tools::env::ToolPaths,
    /// Serialize parent loading and follow-up admission within each session.
    follow_up_admission: FollowUpAdmissions,
    /// Codex thread id → session, so high-frequency streaming deltas don't lock SQLite.
    thread_viewers: Mutex<HashMap<String, SessionId>>,
    /// Threads generating a stream title: thread id → where its
    /// notifications go. Dropped when Codex closes, which ends the wait.
    pub(crate) workflow_observations: crate::stream_workflow::WorkflowSessionObservations,
    pub(crate) title_threads: Mutex<HashMap<String, mpsc::Sender<(String, Value)>>>,
    /// Harness-pushed composer suggestions for idle sessions, keyed by session.
    suggestions: Mutex<HashMap<SessionId, SessionSuggestion>>,
}

impl SessionRuntime {
    pub(crate) fn remove_headless(&self, session_id: SessionId) {
        self.claude.remove(session_id);
        self.pi.remove(session_id);
        self.antigravity.remove(session_id);
        self.clear_suggestion(session_id);
    }

    pub(crate) fn stop_headless(&self) {
        self.claude.stop_all();
        self.pi.stop_all();
        self.antigravity.stop_all();
    }
}

impl std::fmt::Debug for SessionRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionRuntime").finish_non_exhaustive()
    }
}

/// How an agent message in a spoken turn reaches the chat.
#[derive(Debug)]
enum ItemVoice {
    /// Its opening `<spoken>` line is said aloud as soon as it closes, and
    /// opens the message in the chat, without its tags. `gap` is set once the
    /// line went out and the rest hasn't started, so a blank line goes first.
    Split {
        splitter: crate::voice::spoken::SpokenSplitter,
        gap: bool,
    },
    /// It was already streaming when the turn became spoken; left as it is.
    Whole,
    /// It finished and its line was said. Agents that report a message again
    /// (Claude Code's final answer) get the same text without saying it twice.
    Said,
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, CoreError> {
    mutex.lock().map_err(|_poisoned| CoreError::LockPoisoned)
}

#[derive(Default)]
pub(super) struct FollowUpAdmissions {
    locks: Mutex<HashMap<SessionId, Arc<Mutex<()>>>>,
}

impl FollowUpAdmissions {
    pub(super) fn acquire(
        &self,
        session_id: SessionId,
    ) -> Result<FollowUpAdmission<'_>, CoreError> {
        let mutex = Arc::clone(lock(&self.locks)?.entry(session_id).or_default());
        Ok(FollowUpAdmission {
            locks: &self.locks,
            session_id,
            mutex: Some(mutex),
        })
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.locks.lock().map_or(0, |locks| locks.len())
    }
}

pub(super) struct FollowUpAdmission<'a> {
    locks: &'a Mutex<HashMap<SessionId, Arc<Mutex<()>>>>,
    session_id: SessionId,
    mutex: Option<Arc<Mutex<()>>>,
}

impl FollowUpAdmission<'_> {
    pub(super) fn lock(&self) -> Result<MutexGuard<'_, ()>, CoreError> {
        let mutex = self.mutex.as_ref().ok_or(CoreError::LockPoisoned)?;
        lock(mutex)
    }

    pub(super) fn try_lock(
        &self,
    ) -> Result<MutexGuard<'_, ()>, std::sync::TryLockError<MutexGuard<'_, ()>>> {
        match self.mutex.as_ref() {
            Some(mutex) => mutex.try_lock(),
            None => Err(std::sync::TryLockError::WouldBlock),
        }
    }
}

impl Drop for FollowUpAdmission<'_> {
    fn drop(&mut self) {
        drop(self.mutex.take());
        if let Ok(mut locks) = self.locks.lock()
            && locks
                .get(&self.session_id)
                .is_some_and(|entry| Arc::strong_count(entry) == 1)
        {
            let _removed = locks.remove(&self.session_id);
        }
    }
}

impl SessionRuntime {
    pub(super) fn follow_up_admission(
        &self,
        session_id: SessionId,
    ) -> Result<FollowUpAdmission<'_>, CoreError> {
        self.follow_up_admission.acquire(session_id)
    }

    /// Import provider observations without replaying historical completion events.
    pub(crate) fn import_codex_history(
        &self,
        session: &Session,
        response: &Value,
    ) -> Result<(), CoreError> {
        let Some(turns) = response.pointer("/thread/turns").and_then(Value::as_array) else {
            return Ok(());
        };
        let mut conn = lock(&self.conn)?;
        let tx = conn.transaction()?;
        let session_id = session.id;
        let oracle = db::is_oracle_stream(&tx, session.stream_id)?;
        let now = self.clock.now();
        for turn in turns {
            let Some(turn_id) = turn.get("id").and_then(Value::as_str) else {
                continue;
            };
            let status = items::turn_status(turn.get("status"));
            let _started = store::record_turn_started(&tx, session_id, turn_id, now)?;
            if status != TurnStatus::InProgress {
                let _finished =
                    store::record_turn_finished(&tx, session_id, turn_id, status, None, now)?;
            }
            if let Some(entries) = turn.get("items").and_then(Value::as_array) {
                // A spoken steer also makes the rest of its turn spoken.
                let mut spoken = false;
                for (item_id, mut item) in entries.iter().filter_map(items::normalize) {
                    if oracle && let super::SessionItem::UserMessage { text } = &item {
                        spoken |= crate::voice::note::strip(text).len() != text.len();
                    } else if spoken
                        && let super::SessionItem::AgentMessage { text, .. } = &mut item
                    {
                        let _speech = format_spoken_reply(text);
                    }
                    store::upsert_item(
                        &tx,
                        session_id,
                        &SessionItemRecord {
                            item_id,
                            turn_id: turn_id.to_owned(),
                            item,
                            completed_at: now,
                        },
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub(super) fn wake_for_turn(
        &self,
        tx: &rusqlite::Transaction<'_>,
        session: &Session,
        action_id: Option<ActionId>,
    ) -> Result<(), CoreError> {
        let now = self.clock.now();
        let snoozes = crate::snooze::load_tree(tx, now, session.stream_id)?;
        // The stream and its ancestors come back; siblings deferred by an
        // ancestor's branch snooze stay snoozed.
        let mut cursor = Some(session.stream_id);
        while let Some(stream_id) = cursor {
            let mut stream = db::require_stream(tx, stream_id)?;
            cursor = stream.parent_id;
            let Some(from) = crate::snooze::wake(
                &mut stream,
                snoozes.get(&stream_id),
                db::stream_has_open_descendants(tx, stream_id)?,
                now,
            ) else {
                continue;
            };
            db::update_stream(tx, &stream)?;
            if from == Attention::Done {
                crate::workflows::attached::resume_after_reopen(tx, action_id, &stream, now)?;
            }
            let mut event = self.event(
                session,
                EventPayload::AttentionChanged {
                    from,
                    to: Attention::Active,
                    snoozed_until: None,
                    scope: None,
                },
            );
            event.action_id = action_id;
            event.stream_id = Some(stream_id);
            event.repository_id = stream.repository_id;
            db::insert_event(tx, &event)?;
        }
        Ok(())
    }

    pub(crate) fn new(
        conn: Arc<Mutex<Connection>>,
        clock: Arc<dyn Clock>,
        on_change: Option<ChangeNotifier>,
        runner_signal: Arc<crate::workflows::runner::RunnerSignal>,
        sync_signal: Arc<crate::workflows::runner::RunnerSignal>,
        tools: crate::tools::env::ToolPaths,
    ) -> Self {
        Self {
            conn,
            clock,
            on_change,
            runner_signal,
            sync_signal,
            viewers: Mutex::new(HashMap::new()),
            tokens: AtomicU64::new(1),
            codex_quota_reset: Mutex::new(None),
            streaming: Mutex::new(HashMap::new()),
            doing: Mutex::new(HashMap::new()),
            spoken: Mutex::new(HashSet::new()),
            voices: Mutex::new(HashMap::new()),
            quitting: AtomicBool::new(false),
            control_tokens: Mutex::new(HashMap::new()),
            control_created: Mutex::new(HashMap::new()),
            claude: crate::claude::ClaudeProcesses::default(),
            pi: crate::pi::PiProcesses::default(),
            antigravity: super::processes::Processes::default(),
            diff_baselines: Mutex::new(HashMap::new()),
            tools,
            follow_up_admission: FollowUpAdmissions::default(),
            thread_viewers: Mutex::new(HashMap::new()),
            title_threads: Mutex::new(HashMap::new()),
            workflow_observations: crate::stream_workflow::WorkflowSessionObservations::default(),
            suggestions: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn record_suggestion(&self, session_id: SessionId, suggestion: SessionSuggestion) {
        if let Ok(mut suggestions) = self.suggestions.lock() {
            let _previous = suggestions.insert(session_id, suggestion);
        }
    }

    pub(crate) fn clear_suggestion(&self, session_id: SessionId) {
        if let Ok(mut suggestions) = self.suggestions.lock() {
            let _removed = suggestions.remove(&session_id);
        }
    }

    pub(crate) fn suggestion_for(&self, session_id: SessionId) -> Option<SessionSuggestion> {
        self.suggestions
            .lock()
            .ok()
            .and_then(|suggestions| suggestions.get(&session_id).cloned())
    }

    // ---- viewers -------------------------------------------------------------

    pub(crate) fn attach(
        &self,
        session_id: SessionId,
        sink: SessionSink,
    ) -> Result<u64, CoreError> {
        let token = self.tokens.fetch_add(1, Ordering::SeqCst);
        // Hold the streaming lock while registering so no delta slips between
        // the snapshot and the first live event.
        let streaming = lock(&self.streaming)?;
        let delivered = sink(SessionEvent::Snapshot {
            streaming: streaming.get(&session_id).cloned().unwrap_or_default(),
        });
        // A viewer gone before its first event has nothing to watch with;
        // detaching its token later is harmless.
        if delivered.is_ok() {
            lock(&self.viewers)?
                .entry(session_id)
                .or_default()
                .push((token, sink));
        }
        drop(streaming);
        Ok(token)
    }

    pub(crate) fn detach(&self, session_id: SessionId, token: u64) -> Result<(), CoreError> {
        let mut viewers = lock(&self.viewers)?;
        Self::drop_viewers(&mut viewers, session_id, &[token]);
        Ok(())
    }

    fn drop_viewers(
        viewers: &mut HashMap<SessionId, Vec<(u64, SessionSink)>>,
        session_id: SessionId,
        tokens: &[u64],
    ) {
        if let Some(sinks) = viewers.get_mut(&session_id) {
            sinks.retain(|(current, _)| !tokens.contains(current));
            if sinks.is_empty() {
                let _removed = viewers.remove(&session_id);
            }
        }
    }

    pub(crate) fn send(&self, session_id: SessionId, event: SessionEvent) {
        // Copied out, so a sink can attach or detach without deadlocking.
        let sinks: Vec<(u64, SessionSink)> = self
            .viewers
            .lock()
            .ok()
            .and_then(|viewers| {
                viewers.get(&session_id).map(|sinks| {
                    sinks
                        .iter()
                        .map(|(token, sink)| (*token, Arc::clone(sink)))
                        .collect()
                })
            })
            .unwrap_or_default();
        let mut gone = Vec::new();
        if let Some(((last_token, last), others)) = sinks.split_last() {
            for (token, sink) in others {
                if sink(event.clone()).is_err() {
                    gone.push(*token);
                }
            }
            if last(event).is_err() {
                gone.push(*last_token);
            }
        }
        // Viewers nobody is listening to anymore stop getting events.
        if !gone.is_empty()
            && let Ok(mut viewers) = self.viewers.lock()
        {
            Self::drop_viewers(&mut viewers, session_id, &gone);
        }
    }

    /// Tells views that state changed: attached viewers and the whole interface.
    pub(crate) fn changed(&self, session_id: SessionId) {
        self.send(session_id, SessionEvent::Changed);
        if let Some(notify) = &self.on_change {
            (notify.0)();
        }
    }

    pub(crate) fn wake_pull_request_sync(&self) {
        self.sync_signal.notify();
    }

    /// Locks the database for a write, unless the app is quitting. Checked
    /// after taking the lock, so no write can land after shutdown's own.
    pub(crate) fn writable(&self) -> Result<Option<MutexGuard<'_, Connection>>, CoreError> {
        let conn = lock(&self.conn)?;
        Ok((!self.quitting.load(Ordering::SeqCst)).then_some(conn))
    }

    // ---- incoming ------------------------------------------------------------

    pub(crate) fn handle(&self, rpc: &RpcConnection, incoming: Incoming) {
        let result = match incoming {
            Incoming::Notification { method, params } => {
                let title_thread =
                    params
                        .get("threadId")
                        .and_then(Value::as_str)
                        .and_then(|thread_id| {
                            let threads = self.title_threads.lock().ok()?;
                            threads.get(thread_id).cloned()
                        });
                if let Some(sender) = title_thread {
                    let _sent = sender.send((method, params));
                    return;
                }
                self.on_notification(rpc, &method, &params)
            }
            Incoming::Request { id, method, params } => self.on_request(rpc, &id, &method, &params),
            Incoming::Closed { reason } => {
                self.revoke_control_process(SessionProvider::Codex, rpc.generation);
                if let Ok(mut threads) = self.title_threads.lock() {
                    threads.clear();
                }
                if let Ok(mut viewers) = self.thread_viewers.lock() {
                    viewers.clear();
                }
                self.on_closed(&reason)
            }
        };
        if let Err(error) = result {
            tracing::error!(%error, "couldn't record a Codex update");
        }
    }

    fn session_for(&self, params: &Value) -> Result<Option<Session>, CoreError> {
        let Some(thread_id) = params.get("threadId").and_then(Value::as_str) else {
            return Ok(None);
        };
        store::session_by_thread(&*lock(&self.conn)?, thread_id)
    }

    fn viewer_for(&self, params: &Value) -> Result<Option<SessionId>, CoreError> {
        let Some(thread_id) = params.get("threadId").and_then(Value::as_str) else {
            return Ok(None);
        };
        if let Some(session_id) = lock(&self.thread_viewers)?.get(thread_id).copied() {
            return Ok(Some(session_id));
        }
        let session_id = self.session_for(params)?.map(|session| session.id);
        if let Some(session_id) = session_id {
            let _previous = lock(&self.thread_viewers)?.insert(thread_id.to_owned(), session_id);
        }
        Ok(session_id)
    }

    pub(super) fn event(&self, session: &Session, payload: EventPayload) -> Event {
        Event {
            id: EventId::generate(),
            stream_id: Some(session.stream_id),
            repository_id: None,
            action_id: None,
            payload,
            occurred_at: self.clock.now(),
        }
    }

    fn on_notification(
        &self,
        rpc: &RpcConnection,
        method: &str,
        params: &Value,
    ) -> Result<(), CoreError> {
        if method == "account/rateLimits/updated" {
            *lock(&self.codex_quota_reset)? = params
                .get("rateLimits")
                .and_then(super::refill::codex_reset);
            return Ok(());
        }
        if method == "thread/closed"
            && let Some(thread_id) = params.get("threadId").and_then(Value::as_str)
        {
            rpc.forget(thread_id);
            let _removed = lock(&self.thread_viewers)?.remove(thread_id);
            return Ok(());
        }
        if matches!(method, "item/agentMessage/delta" | "item/started") {
            let Some(viewer) = self.viewer_for(params)? else {
                return Ok(());
            };
            match method {
                "item/started" => self.item_started(viewer, params),
                "item/agentMessage/delta" => self.agent_delta(viewer, params),
                _ => {}
            }
            return Ok(());
        }
        let Some(session) = self.session_for(params)? else {
            return Ok(());
        };
        match method {
            "turn/started" => self.turn_started(session, params),
            "turn/completed" => self.turn_completed(rpc, session, params),
            "item/completed" => {
                self.item_completed(&session, params)?;
                self.async_questions(rpc, &session, params)
            }
            "thread/status/changed" => self.status_changed(&session, params),
            "serverRequest/resolved" => self.request_resolved(rpc, session, params),
            "error" => self.error(session, params),
            "thread/settings/updated" => self.settings_updated(&session, params),
            "thread/tokenUsage/updated" => self.token_usage_updated(&session, params),
            _ => Ok(()),
        }
    }

    fn turn_started(&self, mut session: Session, params: &Value) -> Result<(), CoreError> {
        let Some(turn_id) = params.pointer("/turn/id").and_then(Value::as_str) else {
            return Ok(());
        };
        let now = self.clock.now();
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(());
            };
            let tx = conn.transaction()?;
            session = store::require_session(&tx, session.id)?;
            // A replayed start is history. Only a newly observed turn can take ownership.
            if !store::record_turn_started(&tx, session.id, turn_id, now)? {
                return Ok(());
            }
            self.wake_for_turn(&tx, &session, None)?;
            db::insert_event(
                &tx,
                &self.event(
                    &session,
                    EventPayload::SessionTurnStarted {
                        session_id: session.id,
                        turn_id: turn_id.to_owned(),
                    },
                ),
            )?;
            super::results::bind_turn(&tx, &session, turn_id)?;
            session.state = SessionState::Working;
            session.state_detail = None;
            session.current_turn_id = Some(turn_id.to_owned());
            session.updated_at = now;
            store::settle_state(&tx, &mut session)?;
            store::save_session_state(&tx, &session)?;
            tx.commit()?;
        }
        self.changed(session.id);
        Ok(())
    }

    fn turn_completed(
        &self,
        rpc: &RpcConnection,
        mut session: Session,
        params: &Value,
    ) -> Result<(), CoreError> {
        let Some(turn_id) = params.pointer("/turn/id").and_then(Value::as_str) else {
            return Ok(());
        };
        let status = items::turn_status(params.pointer("/turn/status"));
        let error = items::turn_error(params);
        if session.current_turn_id.as_deref() == Some(turn_id) {
            self.finish_turn_diff(&session, turn_id)?;
        }
        let now = self.clock.now();
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(());
            };
            let tx = conn.transaction()?;
            session = store::require_session(&tx, session.id)?;
            let recorded = store::record_turn_finished(
                &tx,
                session.id,
                turn_id,
                status,
                error.as_deref(),
                now,
            )?;
            if status == TurnStatus::Failed
                && session.current_turn_id.as_deref() == Some(turn_id)
                && matches!(
                    params
                        .pointer("/turn/error/codexErrorInfo")
                        .and_then(Value::as_str),
                    Some("usageLimitExceeded" | "rateLimitExceeded")
                )
                && let Some(reset) = *lock(&self.codex_quota_reset)?
            {
                super::refill::schedule(&tx, &session, reset, now)?;
            }
            super::results::finish(&tx, &session, turn_id, status, recorded)?;
            if recorded {
                db::insert_event(
                    &tx,
                    &self.event(
                        &session,
                        EventPayload::SessionTurnFinished {
                            session_id: session.id,
                            turn_id: turn_id.to_owned(),
                            status,
                            error: error.clone(),
                        },
                    ),
                )?;
            }
            let settled =
                self.settle_current_turn(&tx, &mut session, turn_id, status, error, now)?;
            if settled {
                // Before the session reads as idle, so a follow-up resumes it.
                rpc.unload(&session.provider_thread_id);
                self.clear_streaming(session.id);
            }
            tx.commit()?;
            if settled && recorded && status == TurnStatus::Completed {
                self.workflow_observations
                    .completed(&conn, &session, turn_id);
                self.runner_signal.notify();
            }
        }
        self.changed(session.id);
        self.wake_pull_request_sync();
        Ok(())
    }

    /// Only the owner of current execution can clear it or expire its requests.
    pub(super) fn settle_current_turn(
        &self,
        tx: &rusqlite::Transaction<'_>,
        session: &mut Session,
        turn_id: &str,
        status: TurnStatus,
        error: Option<String>,
        now: Timestamp,
    ) -> Result<bool, CoreError> {
        if session.current_turn_id.as_deref() != Some(turn_id) {
            return Ok(false);
        }
        for approval_id in
            store::expire_pending_approvals(tx, session.id, now, status == TurnStatus::Completed)?
        {
            db::insert_event(
                tx,
                &self.approval_event(session, approval_id, ApprovalStatus::Expired),
            )?;
        }
        session.state = SessionState::after_turn(status);
        session.state_detail = error;
        session.current_turn_id = None;
        session.updated_at = now;
        store::settle_state(tx, session)?;
        store::save_session_state(tx, session)?;
        Ok(true)
    }

    /// Whether `item_id` already has buffered live streaming text for this session.
    pub(super) fn has_streaming_item(&self, session_id: SessionId, item_id: &str) -> bool {
        self.streaming.lock().is_ok_and(|streaming| {
            streaming
                .get(&session_id)
                .is_some_and(|entries| entries.iter().any(|entry| entry.item_id == item_id))
        })
    }

    /// Drops buffered streaming text and per-item voice splitters without
    /// changing whether the incoming turn is spoken.
    pub(super) fn clear_streaming_buffers(&self, session_id: SessionId) {
        if let Ok(mut doing) = self.doing.lock() {
            let _removed = doing.remove(&session_id);
        }
        if let Ok(mut streaming) = self.streaming.lock() {
            let had_entries = streaming
                .remove(&session_id)
                .is_some_and(|entries| !entries.is_empty());
            if let Ok(mut voices) = self.voices.lock() {
                voices.retain(|(id, _), _| *id != session_id);
            }
            if had_entries {
                self.send(
                    session_id,
                    SessionEvent::Snapshot {
                        streaming: Vec::new(),
                    },
                );
            }
        }
    }

    /// Forgets text being written for a session (its turn ended), and whether
    /// that turn was spoken: the next turn is typed unless a person says it.
    pub(crate) fn clear_streaming(&self, session_id: SessionId) {
        if let Ok(mut doing) = self.doing.lock() {
            let _removed = doing.remove(&session_id);
        }
        if let Ok(mut streaming) = self.streaming.lock() {
            let had_entries = streaming
                .remove(&session_id)
                .is_some_and(|entries| !entries.is_empty());
            if let Ok(mut voices) = self.voices.lock() {
                voices.retain(|(id, _), _| *id != session_id);
            }
            let _typed = self.set_spoken(session_id, false);
            if had_entries {
                self.send(
                    session_id,
                    SessionEvent::Snapshot {
                        streaming: Vec::new(),
                    },
                );
            }
        }
    }

    // ---- spoken turns ----------------------------------------------------------

    /// Marks whether a Dingus session's current turn is said aloud, from its
    /// next agent message on, until the turn ends. Returns what it was, so a
    /// refused turn can put it back.
    pub(crate) fn set_spoken(&self, session_id: SessionId, spoken: bool) -> bool {
        let Ok(mut sessions) = self.spoken.lock() else {
            return false;
        };
        if spoken {
            !sessions.insert(session_id)
        } else {
            sessions.remove(&session_id)
        }
    }

    fn is_spoken(&self, session_id: SessionId) -> bool {
        self.spoken
            .lock()
            .is_ok_and(|sessions| sessions.contains(&session_id))
    }

    /// A finished message's text as the chat keeps it: without the spoken
    /// line in a spoken turn.
    pub(super) fn chat_text<'t>(&self, session_id: SessionId, text: &'t str) -> Cow<'t, str> {
        if self.is_spoken(session_id) {
            Cow::Owned(crate::voice::spoken::split_message(text).1)
        } else {
            Cow::Borrowed(text)
        }
    }

    /// Splits a streaming delta of a spoken turn's message: the chat text,
    /// and the spoken line once it closes. Call while holding `streaming`.
    fn voice_delta<'d>(
        &self,
        session_id: SessionId,
        item_id: &str,
        delta: &'d str,
        started: bool,
    ) -> (Cow<'d, str>, Option<String>) {
        let Ok(mut voices) = self.voices.lock() else {
            return (Cow::Borrowed(delta), None);
        };
        let key = (session_id, item_id.to_owned());
        let voice = match voices.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                if !self.is_spoken(session_id) {
                    return (Cow::Borrowed(delta), None);
                }
                entry.insert(if started {
                    ItemVoice::Whole
                } else {
                    ItemVoice::Split {
                        splitter: crate::voice::spoken::SpokenSplitter::new(),
                        gap: false,
                    }
                })
            }
        };
        match voice {
            ItemVoice::Split { splitter, gap } => {
                let split = splitter.push(delta);
                let mut chat = String::new();
                if let Some(line) = &split.spoken {
                    chat.push_str(line);
                    *gap = true;
                }
                if !split.chat.is_empty() {
                    if std::mem::take(gap) {
                        chat.push_str("\n\n");
                    }
                    chat.push_str(&split.chat);
                }
                (Cow::Owned(chat), split.spoken)
            }
            ItemVoice::Whole | ItemVoice::Said => (Cow::Borrowed(delta), None),
        }
    }

    /// Before a finished agent message of a spoken turn is kept: its spoken
    /// line opens the text without its tags, and whatever wasn't said while
    /// streaming is said now. A short plain reply is read in full; when details
    /// are left on screen (a table, list, code, or a long reply), only the
    /// spoken line (or first sentences) is read, followed by a brief audible
    /// cue.
    pub(super) fn voice_item(&self, session_id: SessionId, record: &mut SessionItemRecord) {
        let super::SessionItem::AgentMessage { text, .. } = &mut record.item else {
            return;
        };
        // In order with the message's deltas.
        let Ok(streaming) = self.streaming.lock() else {
            return;
        };
        let Ok(mut voices) = self.voices.lock() else {
            return;
        };
        let key = (session_id, record.item_id.clone());
        let (line_said, reported_again) = match voices.get(&key) {
            Some(ItemVoice::Split { splitter, .. }) => (splitter.spoke(), false),
            Some(ItemVoice::Said) => (true, true),
            None if self.is_spoken(session_id) => (false, false),
            Some(ItemVoice::Whole) | None => return,
        };
        let _previous = voices.insert(key, ItemVoice::Said);
        drop(voices);
        let (line, rest) = format_spoken_reply(text);
        if reported_again {
            return;
        }
        let say = crate::voice::spoken::remaining_speech(line.as_deref(), line_said, &rest);
        for line in say {
            self.send(
                session_id,
                SessionEvent::Speech {
                    item_id: record.item_id.clone(),
                    text: line,
                },
            );
        }
        drop(streaming);
    }

    /// Sends a finished item to the viewer, which no longer streams it.
    pub(super) fn persist_item(
        conn: &Connection,
        session_id: SessionId,
        record: &SessionItemRecord,
    ) -> Result<bool, CoreError> {
        store::upsert_item(conn, session_id, record)?;
        let changed_code = matches!(
            &record.item,
            super::SessionItem::FileChange {
                changes,
                status: super::ItemStatus::Completed,
            }
            | super::SessionItem::TurnDiff { changes }
                if !changes.is_empty()
        );
        if changed_code {
            crate::workflows::attached::observe_session_code_change(
                conn,
                session_id,
                record.completed_at,
            )
        } else {
            Ok(false)
        }
    }

    pub(crate) fn item_done(&self, session_id: SessionId, record: SessionItemRecord) {
        let opened_pr = matches!(
            &record.item,
            super::SessionItem::Command { command, .. }
                if command.to_ascii_lowercase().contains("pr create")
        );
        if let Ok(mut streaming) = self.streaming.lock()
            && let Some(entries) = streaming.get_mut(&session_id)
        {
            entries.retain(|entry| entry.item_id != record.item_id);
        }
        let notify = self.note_doing(session_id, &record.turn_id, &record.item);
        self.send(session_id, SessionEvent::ItemCompleted { record });
        if opened_pr {
            self.wake_pull_request_sync();
        }
        // A working stream says what its agent is doing (`readiness`), from
        // its live and saved items: tell views when that changes, so they
        // refresh without polling. Viewers of the session already have the item.
        if notify {
            self.notify_change();
        }
    }

    /// What `session_id` is doing right now in `turn_id`, if observed live in
    /// this process (including in-progress commands and tools not yet written
    /// to `session_items`).
    pub(crate) fn doing_for(&self, session_id: SessionId, turn_id: &str) -> Option<String> {
        let doing = self.doing.lock().ok()?;
        let (active_turn, line) = doing.get(&session_id)?;
        (active_turn == turn_id).then(|| line.clone())
    }

    /// Records what the session's agent is doing in `turn_id` from `item`;
    /// true when that changes what views should show.
    pub(super) fn note_doing(
        &self,
        session_id: SessionId,
        turn_id: &str,
        item: &super::SessionItem,
    ) -> bool {
        crate::design_progress::status_line(item)
            .is_some_and(|line| self.doing_changed(session_id, turn_id, &line))
    }

    pub(super) fn notify_change(&self) {
        if let Some(notify) = &self.on_change {
            (notify.0)();
        }
    }

    /// Records `line` as what the session's agent is doing in `turn_id`;
    /// true when that's news.
    fn doing_changed(&self, session_id: SessionId, turn_id: &str, line: &str) -> bool {
        let Ok(mut doing) = self.doing.lock() else {
            return true;
        };
        let now = (turn_id.to_owned(), line.to_owned());
        doing.insert(session_id, now.clone()) != Some(now)
    }

    pub(crate) fn item_started(&self, session_id: SessionId, params: &Value) {
        let Some(item) = params.get("item") else {
            return;
        };
        let Some((item_id, normalized)) =
            items::normalize(item).map(|(id, item)| (id, crate::voice::note::strip_item(item)))
        else {
            return;
        };
        if let super::SessionItem::AgentMessage { text, .. } = &normalized
            && let Ok(mut streaming) = self.streaming.lock()
        {
            let entries = streaming.entry(session_id).or_default();
            if !entries.iter().any(|entry| entry.item_id == item_id) {
                entries.push(StreamingText {
                    item_id: item_id.clone(),
                    text: text.clone(),
                });
            }
        }
        let notify = params
            .get("turnId")
            .and_then(Value::as_str)
            .is_some_and(|turn_id| self.note_doing(session_id, turn_id, &normalized));
        self.send(
            session_id,
            SessionEvent::ItemStarted {
                item_id,
                item: normalized,
            },
        );
        if notify {
            self.notify_change();
        }
    }

    pub(crate) fn agent_delta(&self, session_id: SessionId, params: &Value) {
        let (Some(item_id), Some(delta)) = (
            params.get("itemId").and_then(Value::as_str),
            params.get("delta").and_then(Value::as_str),
        ) else {
            return;
        };
        // Update the buffer and send under the same lock that `attach` holds,
        // so a new viewer sees each delta exactly once.
        let Ok(mut streaming) = self.streaming.lock() else {
            return;
        };
        let entries = streaming.entry(session_id).or_default();
        let entry = entries.iter_mut().find(|entry| entry.item_id == item_id);
        let started = entry.as_ref().is_some_and(|entry| !entry.text.is_empty());
        let (delta, spoken) = self.voice_delta(session_id, item_id, delta, started);
        if let Some(text) = spoken {
            self.send(
                session_id,
                SessionEvent::Speech {
                    item_id: item_id.to_owned(),
                    text,
                },
            );
        }
        if delta.is_empty() {
            return;
        }
        match entry {
            Some(entry) => entry.text.push_str(&delta),
            None => entries.push(StreamingText {
                item_id: item_id.to_owned(),
                text: delta.clone().into_owned(),
            }),
        }
        self.send(
            session_id,
            SessionEvent::AgentDelta {
                item_id: item_id.to_owned(),
                delta: delta.into_owned(),
            },
        );
        drop(streaming);
    }

    fn item_completed(&self, session: &Session, params: &Value) -> Result<(), CoreError> {
        let (Some(item), Some(turn_id)) = (
            params.get("item"),
            params.get("turnId").and_then(Value::as_str),
        ) else {
            return Ok(());
        };
        let Some((item_id, normalized)) =
            items::normalize(item).map(|(id, item)| (id, crate::voice::note::strip_item(item)))
        else {
            return Ok(());
        };
        let mut record = SessionItemRecord {
            item_id,
            turn_id: turn_id.to_owned(),
            item: normalized,
            completed_at: self.clock.now(),
        };
        self.voice_item(session.id, &mut record);
        let Some(conn) = self.writable()? else {
            return Ok(());
        };
        if item.get("type").and_then(Value::as_str) == Some("agentMessage")
            && item.get("phase").and_then(Value::as_str) == Some("final_answer")
            && item.get("delivery").is_none_or(Value::is_null)
            && let Some(text) = item.get("text").and_then(Value::as_str)
        {
            super::results::capture(
                &conn,
                session.id,
                turn_id,
                &self.chat_text(session.id, text),
            )?;
        }
        let promoted = Self::persist_item(&conn, session.id, &record)?;
        drop(conn);
        self.item_done(session.id, record);
        if promoted {
            self.changed(session.id);
        }
        Ok(())
    }

    fn async_questions(
        &self,
        rpc: &RpcConnection,
        session: &Session,
        params: &Value,
    ) -> Result<(), CoreError> {
        let Some(item) = params
            .get("item")
            .filter(|item| item.get("type").and_then(Value::as_str) == Some("agentMessage"))
        else {
            return Ok(());
        };
        let Some(questions) = item
            .get("questions")
            .and_then(Value::as_array)
            .filter(|q| !q.is_empty())
        else {
            return Ok(());
        };
        let request = serde_json::json!({
            "async": true,
            "itemId": item.get("id"),
            "questions": questions.iter().enumerate().map(|(index, question)| serde_json::json!({
                "id": index.to_string(),
                "header": "Question",
                "question": question.get("title"),
                "isOther": true,
                "isSecret": false,
                "options": question.get("options").and_then(Value::as_array).map(|options| options.iter().map(|label| serde_json::json!({"label": label, "description": ""})).collect::<Vec<_>>()),
            })).collect::<Vec<_>>(),
        });
        let request_id = serde_json::json!({"asyncItemId": item.get("id")});
        let _admitted = self.record_approval(&NewApproval {
            id: ApprovalId::generate(),
            session_id: session.id,
            turn_id: params
                .get("turnId")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            kind: ApprovalKind::Question,
            rpc_request_id: &request_id,
            connection_generation: rpc.generation,
            request: &request,
            created_at: self.clock.now(),
        })?;
        Ok(())
    }

    fn status_changed(&self, session: &Session, params: &Value) -> Result<(), CoreError> {
        let status = params.pointer("/status/type").and_then(Value::as_str);
        let waiting_on_input = params
            .pointer("/status/activeFlags")
            .and_then(Value::as_array)
            .is_some_and(|flags| {
                flags
                    .iter()
                    .any(|flag| flag.as_str() == Some("waitingOnUserInput"))
            });
        let next = match status {
            Some("active") if waiting_on_input => SessionState::WaitingForInput,
            Some("active") if session.state == SessionState::WaitingForInput => {
                SessionState::Working
            }
            Some("systemError") => SessionState::Failed,
            _ => return Ok(()),
        };
        if next == session.state {
            return Ok(());
        }
        {
            let Some(conn) = self.writable()? else {
                return Ok(());
            };
            let mut current = store::require_session(&conn, session.id)?;
            current.state = next;
            if next == SessionState::Failed {
                current.state_detail =
                    Some("Codex reported a system error for this session.".to_owned());
            }
            current.updated_at = self.clock.now();
            store::settle_state(&conn, &mut current)?;
            store::save_session_state(&conn, &current)?;
        }
        self.changed(session.id);
        Ok(())
    }

    fn request_resolved(
        &self,
        rpc: &RpcConnection,
        mut session: Session,
        params: &Value,
    ) -> Result<(), CoreError> {
        let Some(request_id) = params.get("requestId") else {
            return Ok(());
        };
        let now = self.clock.now();
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(());
            };
            let tx = conn.transaction()?;
            session = store::require_session(&tx, session.id)?;
            // Answered by MergeTray already, or withdrawn by Codex: either way, no longer pending.
            let Some(approval_id) =
                store::pending_approval_by_request(&tx, session.id, rpc.generation, request_id)?
            else {
                return Ok(());
            };
            if store::resolve_approval(&tx, approval_id, ApprovalStatus::Expired, None, now)? {
                db::insert_event(
                    &tx,
                    &self.approval_event(&session, approval_id, ApprovalStatus::Expired),
                )?;
            }
            session.updated_at = now;
            store::settle_state(&tx, &mut session)?;
            store::save_session_state(&tx, &session)?;
            tx.commit()?;
        }
        self.changed(session.id);
        Ok(())
    }

    fn error(&self, mut session: Session, params: &Value) -> Result<(), CoreError> {
        let Some(detail) = codex::error_detail(params) else {
            return Ok(());
        };
        let Some(conn) = self.writable()? else {
            return Ok(());
        };
        session = store::require_session(&conn, session.id)?;
        session.state_detail = Some(detail);
        session.updated_at = self.clock.now();
        store::save_session_state(&conn, &session)?;
        drop(conn);
        self.changed(session.id);
        Ok(())
    }

    /// Codex reports the model and effort in use when they change.
    fn settings_updated(&self, session: &Session, params: &Value) -> Result<(), CoreError> {
        let (model, effort) = codex::updated_settings(params);
        {
            let Some(conn) = self.writable()? else {
                return Ok(());
            };
            store::save_session_model(&conn, session.id, model, effort)?;
        }
        self.changed(session.id);
        Ok(())
    }

    /// Codex reports the thread's running token total as it works.
    fn token_usage_updated(&self, session: &Session, params: &Value) -> Result<(), CoreError> {
        let (Some(thread_id), Some(turn_id)) = (
            params.get("threadId").and_then(Value::as_str),
            params.get("turnId").and_then(Value::as_str),
        ) else {
            return Ok(());
        };
        let Some(total) = usage::codex_breakdown(params.pointer("/tokenUsage/total")) else {
            return Ok(());
        };
        let last = usage::codex_breakdown(params.pointer("/tokenUsage/last")).unwrap_or_default();
        let Some(mut conn) = self.writable()? else {
            return Ok(());
        };
        // The model and effort in use now, which the settings notification keeps current.
        let current = store::require_session(&conn, session.id)?;
        usage::record_thread_total(
            &mut conn,
            &usage::UsageTarget {
                session_id: session.id,
                conversation_id: thread_id,
                turn_id,
                effort: current.reasoning_effort.as_deref(),
            },
            current.model.as_deref().unwrap_or_default(),
            total,
            last,
            self.clock.now(),
        )
    }

    pub(super) fn approval_event(
        &self,
        session: &Session,
        approval_id: ApprovalId,
        status: ApprovalStatus,
    ) -> Event {
        self.event(
            session,
            EventPayload::ApprovalResolved {
                session_id: session.id,
                approval_id,
                status,
                kind: None,
            },
        )
    }

    fn on_request(
        &self,
        rpc: &RpcConnection,
        id: &Value,
        method: &str,
        params: &Value,
    ) -> Result<(), CoreError> {
        let kind = match method {
            "item/commandExecution/requestApproval" => Some(ApprovalKind::Command),
            "item/fileChange/requestApproval" => Some(ApprovalKind::FileChange),
            "item/permissions/requestApproval" => Some(ApprovalKind::Permissions),
            "item/tool/requestUserInput" => Some(ApprovalKind::Question),
            _ => None,
        };
        let session = self.session_for(params)?;
        let (Some(kind), Some(session)) = (kind, session) else {
            // Anything else would leave Codex waiting forever; say no clearly.
            tracing::info!(method, "declining a Codex request MergeTray doesn't handle");
            rpc.respond_error(
                id,
                METHOD_NOT_FOUND,
                &format!("MergeTray doesn't handle `{method}` yet."),
            )?;
            return Ok(());
        };
        let turn_id = params
            .get("turnId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if !self.record_approval(&NewApproval {
            id: ApprovalId::generate(),
            session_id: session.id,
            turn_id: &turn_id,
            kind,
            rpc_request_id: id,
            connection_generation: rpc.generation,
            request: params,
            created_at: self.clock.now(),
        })? {
            rpc.respond_error(
                id,
                INVALID_REQUEST,
                "This request is for a turn that is no longer current.",
            )?;
        }
        Ok(())
    }

    pub(super) fn record_approval(&self, approval: &NewApproval<'_>) -> Result<bool, CoreError> {
        Ok(self.admit_approval(approval)?.is_some())
    }

    pub(crate) fn admit_approval(
        &self,
        approval: &NewApproval<'_>,
    ) -> Result<Option<ApprovalId>, CoreError> {
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(None);
            };
            let tx = conn.transaction()?;
            let mut session = store::require_session(&tx, approval.session_id)?;
            if session.current_turn_id.as_deref() != Some(approval.turn_id) {
                return Ok(None);
            }
            if let Some(existing) = store::pending_approval_by_request(
                &tx,
                approval.session_id,
                approval.connection_generation,
                approval.rpc_request_id,
            )? {
                return Ok(Some(existing));
            }
            store::insert_approval(&tx, approval)?;
            db::insert_event(
                &tx,
                &self.event(
                    &session,
                    EventPayload::ApprovalRequested {
                        session_id: session.id,
                        approval_id: approval.id,
                        kind: approval.kind,
                    },
                ),
            )?;
            session.updated_at = approval.created_at;
            store::settle_state(&tx, &mut session)?;
            store::save_session_state(&tx, &session)?;
            let stream = db::require_stream(&tx, session.stream_id)?;
            if stream.attention == Attention::Done
                && stream.closure.as_ref().is_some_and(|closure| {
                    closure.closed_by == Some(crate::actions::ActorKind::Agent)
                })
            {
                self.wake_for_turn(&tx, &session, None)?;
            }
            tx.commit()?;
        }
        self.changed(approval.session_id);
        Ok(Some(approval.id))
    }

    fn on_closed(&self, reason: &str) -> Result<(), CoreError> {
        if self.quitting.load(Ordering::SeqCst) {
            return Ok(());
        }
        let message = if reason.is_empty() {
            "Codex stopped unexpectedly.".to_owned()
        } else {
            format!("Codex stopped unexpectedly: {reason}")
        };
        let working: Vec<Session> = {
            let conn = lock(&self.conn)?;
            working_codex_sessions(&conn)?
                .into_iter()
                .map(|id| store::require_session(&conn, id))
                .collect::<Result<Vec<_>, _>>()?
        };
        for session in &working {
            if let Some(turn_id) = session.current_turn_id.as_deref() {
                self.finish_turn_diff(session, turn_id)?;
            }
        }
        let now = self.clock.now();
        let affected: Vec<SessionId> = {
            let Some(mut conn) = self.writable()? else {
                return Ok(());
            };
            let tx = conn.transaction()?;
            let mut affected = Vec::new();
            for id in working_codex_sessions(&tx)? {
                let mut session = store::require_session(&tx, id)?;
                for approval_id in store::expire_pending_approvals(&tx, session.id, now, false)? {
                    db::insert_event(
                        &tx,
                        &self.approval_event(&session, approval_id, ApprovalStatus::Expired),
                    )?;
                }
                if let Some(turn_id) = session.current_turn_id.clone() {
                    let recorded = store::record_turn_finished(
                        &tx,
                        session.id,
                        &turn_id,
                        TurnStatus::Failed,
                        Some(&message),
                        now,
                    )?;
                    super::results::finish(&tx, &session, &turn_id, TurnStatus::Failed, recorded)?;
                    if recorded {
                        db::insert_event(
                            &tx,
                            &self.event(
                                &session,
                                EventPayload::SessionTurnFinished {
                                    session_id: session.id,
                                    turn_id,
                                    status: TurnStatus::Failed,
                                    error: Some(message.clone()),
                                },
                            ),
                        )?;
                    }
                }
                session.state = SessionState::Failed;
                session.state_detail = Some(message.clone());
                session.current_turn_id = None;
                session.updated_at = now;
                store::settle_state(&tx, &mut session)?;
                store::save_session_state(&tx, &session)?;
                db::insert_event(
                    &tx,
                    &self.event(
                        &session,
                        EventPayload::SessionFailed {
                            session_id: session.id,
                            message: message.clone(),
                        },
                    ),
                )?;
                affected.push(session.id);
            }
            tx.commit()?;
            affected
        };
        for &session_id in &affected {
            self.clear_streaming(session_id);
            self.changed(session_id);
        }
        if !affected.is_empty() {
            self.wake_pull_request_sync();
        }
        Ok(())
    }
}

/// Keep the same text on completion and history import. Only live replies
/// need the spoken line and the rest separately for playback.
fn format_spoken_reply(text: &mut String) -> (Option<String>, String) {
    let (line, mut rest) = crate::voice::spoken::split_message(text);
    if let Some(line) = &line {
        rest = crate::voice::spoken::without_repeats(line, &rest);
    }
    *text = match &line {
        Some(line) if !rest.is_empty() => format!("{line}\n\n{rest}"),
        Some(line) => line.clone(),
        None => rest.clone(),
    };
    (line, rest)
}

fn working_codex_sessions(conn: &Connection) -> Result<Vec<SessionId>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT id FROM sessions WHERE provider = 'codex'
         AND state IN {SESSION_WORKING_STATES}"
    ))?;
    let ids = statement
        .query_map([], |row| row.get::<_, SessionId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_up_admission_serializes_concurrent_callers_and_evicts_when_last_holder_drops() {
        let admissions = FollowUpAdmissions::default();
        let session_id = SessionId::generate();

        let first = admissions.acquire(session_id).unwrap();
        let second = admissions.acquire(session_id).unwrap();
        assert_eq!(admissions.len(), 1);

        let guard = first.lock().unwrap();
        assert!(
            second.try_lock().is_err(),
            "concurrent callers for the same session must share one mutex"
        );
        drop(guard);
        drop(first);
        assert_eq!(
            admissions.len(),
            1,
            "entry must stay while another caller still holds a handle"
        );

        let second_guard = second.try_lock().unwrap();
        drop(second_guard);
        drop(second);
        assert_eq!(
            admissions.len(),
            0,
            "entry must be evicted once the last caller finishes"
        );

        for _ in 0..50 {
            let handle = admissions.acquire(SessionId::generate()).unwrap();
            let _guard = handle.lock().unwrap();
        }
        assert_eq!(
            admissions.len(),
            0,
            "completed sessions must not accumulate in follow_up_admission"
        );
    }
}
