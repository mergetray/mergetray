//! Optional composer text sampled from a completed Codex conversation.
use std::time::Duration;

use serde_json::{Value, json};

use super::{SessionProvider, SessionState, store};
use crate::actions::ActionOutcome;
use crate::codex::{REQUEST_TIMEOUT, rpc::RpcError};
use crate::error::CoreError;
use crate::ids::{ActionId, SessionId};
use crate::service::Core;

const PROMPT: &str = "Suggest the most likely useful next message the user would type. Return only one short sentence, without quotes or formatting, or NONE if none is apparent. Preserve the user's scope and decision boundaries; don't invent authorization to implement, publish, or send anything. Don't answer the message, use tools, or do any work.";

impl Core {
    pub(crate) fn suggest_session_follow_up(
        &self,
        id: ActionId,
        session_id: SessionId,
        turn_id: &str,
    ) -> Result<ActionOutcome, CoreError> {
        // Only admission and cleanup share the follow-up lock. Sampling must
        // never hold up the person's next message.
        let admission_lock = self.sessions.follow_up_admission(session_id)?;
        let admission = admission_lock.lock()?;
        let session = store::require_session(&*self.lock()?, session_id)?;
        if session.provider != SessionProvider::Codex
            || !self.suggestion_is_current(session_id, turn_id)?
        {
            return Err(CoreError::invalid(
                "Suggestions need an idle Codex session's latest completed turn.",
            ));
        }
        let rpc = self.codex.connection()?;
        let thread_id = &session.provider_thread_id;
        if !rpc.is_loaded(thread_id) {
            rpc.settle_unload(thread_id, REQUEST_TIMEOUT);
            let environment = self.usable_environment(&session)?;
            let settings = self.resume_settings(&rpc, &session, &environment, true)?;
            let resumed = rpc
                .request("thread/resume", &settings, REQUEST_TIMEOUT)
                .inspect_err(|_| self.revoke_control_session(session_id))?;
            super::policy::verify_settings(&resumed, &session.execution_policy)?;
            rpc.mark_loaded(thread_id);
        }
        let pending = rpc.send(
            "thread/sample",
            &json!({
                "threadId": thread_id, "expectedTurnId": turn_id,
                "prompt": PROMPT, "effort": "low", "disableMcp": true,
                "threadSource": "composer_predictions",
            }),
        );
        drop(admission);
        let result = pending.and_then(|pending| {
            let request_id = pending.id;
            let result = rpc.wait(pending, Duration::from_secs(30));
            if matches!(result, Err(RpcError::Timeout { .. })) {
                let _cancelled = rpc.request(
                    "thread/sample/cancel",
                    &json!({ "requestId": request_id }),
                    Duration::from_secs(5),
                );
            }
            result
        });
        let _admission = admission_lock.lock()?;
        let current = self.suggestion_is_current(session_id, turn_id)?;
        if !store::require_session(&*self.lock()?, session_id)?
            .state
            .is_active()
        {
            rpc.unload(thread_id);
        }
        let answer = result?;
        let text = answer
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty() && *text != "NONE" && text.chars().count() <= 500)
            .filter(|_| {
                current && answer.get("sourceTurnId").and_then(Value::as_str) == Some(turn_id)
            })
            .map(str::to_owned);
        self.commit(id, |_tx| {
            Ok(ActionOutcome::SessionSuggestion {
                session_id,
                turn_id: turn_id.to_owned(),
                text,
            })
        })
    }

    fn suggestion_is_current(
        &self,
        session_id: SessionId,
        turn_id: &str,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let session = store::require_session(&conn, session_id)?;
        Ok(session.state == SessionState::Idle
            && session.ended_at.is_none()
            && store::latest_turn(&conn, session_id)?.as_deref() == Some(turn_id)
            && store::latest_finished_turn(&conn, session_id)?.as_deref() == Some(turn_id))
    }
}
