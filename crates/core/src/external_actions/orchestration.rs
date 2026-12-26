//! Session and stream orchestration tools routed through core actions and policy.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Action, ActionOutcome, Actor, AttentionChange};
use crate::domain::SnoozeScope;
use crate::error::CoreError;
use crate::ids::{LinkId, RepositoryId, SessionId, StreamId};
use crate::service::Core;
use crate::sessions::{ApprovalLevel, ExecutionPolicy, SessionProvider, store};
use crate::status::Involvement;
use crate::time::Timestamp;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum AttentionState {
    Active,
    Snoozed,
    Done,
    Cancelled,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateStreamRequest {
    title: String,
    intent: String,
    repository_id: Option<RepositoryId>,
    #[serde(default)]
    start_work: bool,
    kind: Option<crate::domain::StreamKind>,
    provider: Option<SessionProvider>,
    model: Option<String>,
    effort: Option<String>,
    approval_level: Option<ApprovalLevel>,
}

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    StartSession {
        stream_id: StreamId,
        prompt: Option<String>,
        provider: Option<SessionProvider>,
        model: Option<String>,
        effort: Option<String>,
        approval_level: Option<ApprovalLevel>,
    },
    SendFollowUp {
        session_id: SessionId,
        text: String,
        model: Option<String>,
        effort: Option<String>,
        approval_level: Option<ApprovalLevel>,
    },
    QueueSessionMessage {
        session_id: SessionId,
        text: String,
    },
    SteerSession {
        session_id: SessionId,
        text: String,
    },
    CancelQueuedMessage {
        session_id: SessionId,
        message_id: String,
    },
    RetrySession {
        session_id: SessionId,
        model: Option<String>,
        effort: Option<String>,
        approval_level: Option<ApprovalLevel>,
    },
    InterruptSession {
        session_id: SessionId,
    },
    EndSession {
        session_id: SessionId,
    },
    ListRepositories {},
    CreateStream(CreateStreamRequest),
    SetStreamNote {
        stream_id: Option<StreamId>,
        text: String,
    },
    SetStreamWorkType {
        stream_id: Option<StreamId>,
        work_type: String,
    },
    SetStreamKind {
        stream_id: Option<StreamId>,
        kind: crate::domain::StreamKind,
    },
    SetStreamInvolvement {
        stream_id: Option<StreamId>,
        involvement: Option<Involvement>,
    },
    UnlinkIssue {
        stream_id: Option<StreamId>,
        link_id: LinkId,
    },
    MoveStream {
        stream_id: StreamId,
        repository_id: Option<RepositoryId>,
    },
    SetStreamParent {
        stream_ids: Vec<StreamId>,
        parent_stream_id: Option<StreamId>,
    },
    SetStreamAttention {
        stream_id: Option<StreamId>,
        state: AttentionState,
        until: Option<i64>,
        scope: Option<SnoozeScope>,
    },
    MarkStreamRead {
        stream_id: Option<StreamId>,
        #[serde(default = "default_true")]
        read: bool,
    },
    DiscardStream {
        stream_id: StreamId,
    },
}

#[expect(
    clippy::too_many_lines,
    reason = "one exhaustive router handles all orchestration MCP tools"
)]
pub(super) fn call(
    core: &Core,
    session_id: SessionId,
    root_id: StreamId,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    let actor = Actor::Agent { session_id };
    match request {
        Request::StartSession {
            stream_id,
            prompt,
            provider,
            model,
            effort,
            approval_level,
        } => {
            let provider = match provider {
                Some(provider) => provider,
                None => store::require_session(&*core.lock()?, session_id)?.provider,
            };
            let action = match prompt {
                Some(prompt) => Action::StartSession {
                    approval_level,
                    execution_policy: ExecutionPolicy::Ordinary,
                    provider,
                    stream_id,
                    prompt,
                    spoken: false,
                    files: Vec::new(),
                    model,
                    effort,
                },
                None => Action::StartStreamWork {
                    approval_level,
                    stream_id,
                    provider,
                    model,
                    effort,
                    rows: 30,
                    cols: 100,
                },
            };
            let outcome = core.dispatch(actor, action)?;
            let ActionOutcome::SessionStarted {
                session,
                environment_created,
                ..
            } = outcome
            else {
                return Err(CoreError::invalid("Unexpected start session result."));
            };
            Ok(json!({
                "sessionId": session.id,
                "streamId": session.stream_id,
                "provider": session.provider,
                "state": session.state,
                "environmentCreated": environment_created,
            }))
        }
        Request::SendFollowUp {
            session_id: target_id,
            text,
            model,
            effort,
            approval_level,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::SendFollowUp {
                    approval_level,
                    session_id: target_id,
                    text,
                    spoken: false,
                    files: Vec::new(),
                    model,
                    effort,
                },
            )?;
            let ActionOutcome::SessionUpdated { session, .. } = outcome else {
                return Err(CoreError::invalid("Unexpected send follow-up result."));
            };
            Ok(json!({
                "sessionId": session.id,
                "streamId": session.stream_id,
                "state": session.state,
                "currentTurnId": session.current_turn_id,
            }))
        }
        Request::QueueSessionMessage {
            session_id: target_id,
            text,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::QueueSessionMessage {
                    session_id: target_id,
                    text,
                    files: Vec::new(),
                },
            )?;
            let ActionOutcome::SessionMessageQueued {
                session,
                message_id,
                ..
            } = outcome
            else {
                return Err(CoreError::invalid("Unexpected queue message result."));
            };
            let queued = store::queued_messages(&*core.lock()?, target_id)?;
            Ok(json!({
                "sessionId": session.id,
                "streamId": session.stream_id,
                "messageId": message_id,
                "queuedMessages": queued,
            }))
        }
        Request::SteerSession {
            session_id: target_id,
            text,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::SteerSession {
                    session_id: target_id,
                    text,
                    spoken: false,
                    files: Vec::new(),
                },
            )?;
            let ActionOutcome::SessionUpdated { session, .. } = outcome else {
                return Err(CoreError::invalid("Unexpected steer session result."));
            };
            Ok(json!({
                "sessionId": session.id,
                "streamId": session.stream_id,
                "state": session.state,
                "steered": true,
            }))
        }
        Request::CancelQueuedMessage {
            session_id: target_id,
            message_id,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::CancelQueuedMessage {
                    session_id: target_id,
                    message_id: message_id.clone(),
                },
            )?;
            let ActionOutcome::SessionUpdated { session, .. } = outcome else {
                return Err(CoreError::invalid(
                    "Unexpected cancel queued message result.",
                ));
            };
            Ok(json!({
                "cancelled": true,
                "sessionId": session.id,
                "messageId": message_id,
            }))
        }
        Request::RetrySession {
            session_id: target_id,
            model,
            effort,
            approval_level,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::RetrySession {
                    approval_level,
                    session_id: target_id,
                    model,
                    effort,
                },
            )?;
            let ActionOutcome::SessionUpdated { session, .. } = outcome else {
                return Err(CoreError::invalid("Unexpected retry session result."));
            };
            Ok(json!({
                "sessionId": session.id,
                "streamId": session.stream_id,
                "state": session.state,
                "currentTurnId": session.current_turn_id,
            }))
        }
        Request::InterruptSession {
            session_id: target_id,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::InterruptSession {
                    session_id: target_id,
                },
            )?;
            let ActionOutcome::SessionUpdated { session, .. } = outcome else {
                return Err(CoreError::invalid("Unexpected interrupt session result."));
            };
            Ok(json!({
                "interrupted": true,
                "sessionId": session.id,
                "streamId": session.stream_id,
                "state": session.state,
            }))
        }
        Request::EndSession {
            session_id: target_id,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::EndSession {
                    session_id: target_id,
                },
            )?;
            let ActionOutcome::SessionUpdated { session, .. } = outcome else {
                return Err(CoreError::invalid("Unexpected end session result."));
            };
            Ok(json!({
                "ended": true,
                "sessionId": session.id,
                "streamId": session.stream_id,
                "endedAt": session.ended_at,
            }))
        }
        Request::ListRepositories {} => {
            let repositories: Vec<Value> = core
                .list_repositories()?
                .into_iter()
                .map(|view| {
                    json!({
                        "id": view.repository.id,
                        "repo": view.repository.repo,
                        "clonePath": view.repository.clone_path,
                        "defaultBranch": view.repository.default_branch,
                        "health": view.health,
                    })
                })
                .collect();
            Ok(json!({ "repositories": repositories }))
        }
        Request::CreateStream(request) => create_top_level_stream(core, session_id, request),
        Request::SetStreamNote { stream_id, text } => {
            let stream_id = stream_id.unwrap_or(root_id);
            let outcome = core.dispatch(actor, Action::SetNote { stream_id, text })?;
            let ActionOutcome::NoteSet { stream } = outcome else {
                return Err(CoreError::invalid("Unexpected set note result."));
            };
            Ok(json!({
                "id": stream.id,
                "note": stream.note,
            }))
        }
        Request::SetStreamWorkType {
            stream_id,
            work_type,
        } => {
            let stream_id = stream_id.unwrap_or(root_id);
            let outcome = core.dispatch(
                actor,
                Action::SetWorkType {
                    stream_id,
                    work_type,
                },
            )?;
            let ActionOutcome::WorkTypeSet { stream } = outcome else {
                return Err(CoreError::invalid("Unexpected set work type result."));
            };
            Ok(json!({
                "id": stream.id,
                "workType": stream.work_type,
            }))
        }
        Request::SetStreamKind { stream_id, kind } => {
            let stream_id = stream_id.unwrap_or(root_id);
            let outcome = core.dispatch(actor, Action::SetStreamKind { stream_id, kind })?;
            let ActionOutcome::StreamKindSet { stream } = outcome else {
                return Err(CoreError::invalid("Unexpected set stream kind result."));
            };
            Ok(json!({
                "id": stream.id,
                "kind": stream.kind,
            }))
        }
        Request::SetStreamInvolvement {
            stream_id,
            involvement,
        } => {
            let stream_id = stream_id.unwrap_or(root_id);
            let outcome = core.dispatch(
                actor,
                Action::SetInvolvement {
                    stream_id,
                    involvement,
                },
            )?;
            let ActionOutcome::InvolvementSet {
                stream,
                involvement,
            } = outcome
            else {
                return Err(CoreError::invalid("Unexpected set involvement result."));
            };
            Ok(json!({
                "id": stream.id,
                "involvement": involvement,
            }))
        }
        Request::UnlinkIssue { stream_id, link_id } => {
            let stream_id = stream_id.unwrap_or(root_id);
            let outcome = core.dispatch(actor, Action::UnlinkSource { stream_id, link_id })?;
            let ActionOutcome::SourceUnlinked { link, .. } = outcome else {
                return Err(CoreError::invalid("Unexpected unlink source result."));
            };
            Ok(json!({
                "unlinked": true,
                "streamId": stream_id,
                "linkId": link.id,
                "reference": link.source.reference(),
            }))
        }
        Request::MoveStream {
            stream_id,
            repository_id,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::MoveStream {
                    stream_id,
                    repository_id,
                },
            )?;
            let ActionOutcome::StreamMoved { stream } = outcome else {
                return Err(CoreError::invalid("Unexpected move stream result."));
            };
            Ok(json!({
                "id": stream.id,
                "repositoryId": stream.repository_id,
            }))
        }
        Request::SetStreamParent {
            stream_ids,
            parent_stream_id,
        } => {
            let outcome = core.dispatch(
                actor,
                Action::SetParent {
                    stream_ids,
                    parent_id: parent_stream_id,
                },
            )?;
            let ActionOutcome::ParentSet { streams } = outcome else {
                return Err(CoreError::invalid("Unexpected set parent result."));
            };
            let ids: Vec<StreamId> = streams.into_iter().map(|stream| stream.id).collect();
            Ok(json!({
                "streamIds": ids,
                "parentStreamId": parent_stream_id,
            }))
        }
        Request::SetStreamAttention {
            stream_id,
            state,
            until,
            scope,
        } => {
            let stream_id = stream_id.unwrap_or(root_id);
            let change = match state {
                AttentionState::Snoozed => AttentionChange::Snoozed {
                    until: until.map(Timestamp::from_millis),
                    scope,
                },
                AttentionState::Active => {
                    reject_snooze_options(until, scope)?;
                    AttentionChange::Active
                }
                AttentionState::Done => {
                    reject_snooze_options(until, scope)?;
                    AttentionChange::Done
                }
                AttentionState::Cancelled => {
                    reject_snooze_options(until, scope)?;
                    AttentionChange::Cancelled
                }
            };
            let outcome = core.dispatch(actor, Action::SetAttention { stream_id, change })?;
            let ActionOutcome::AttentionSet { stream } = outcome else {
                return Err(CoreError::invalid("Unexpected set attention result."));
            };
            Ok(json!({
                "id": stream.id,
                "attention": stream.attention,
                "closure": stream.closure,
                "snoozedUntil": stream.snoozed_until,
                "snoozeScope": stream.snooze_scope,
            }))
        }
        Request::MarkStreamRead { stream_id, read } => {
            let target_id = stream_id.unwrap_or(root_id);
            core.agent_stream_in_scope(root_id, target_id)?;
            let sources = crate::reading::sources(&*core.lock()?, target_id, read)?;
            let outcome = core.dispatch(
                actor,
                Action::SetSourcesRead {
                    stream_id: target_id,
                    sources,
                    read,
                },
            )?;
            let ActionOutcome::SourcesReadChanged { stream, updated } = outcome else {
                return Err(CoreError::invalid("Unexpected mark stream read result."));
            };
            Ok(json!({
                "streamId": stream.id,
                "read": read,
                "updatedSources": updated,
            }))
        }
        Request::DiscardStream { stream_id } => {
            let outcome = core.dispatch(actor, Action::DiscardStream { stream_id })?;
            let ActionOutcome::StreamDiscarded { stream_id } = outcome else {
                return Err(CoreError::invalid("Unexpected discard stream result."));
            };
            Ok(json!({
                "discarded": true,
                "streamId": stream_id,
            }))
        }
    }
}

const fn default_true() -> bool {
    true
}

fn reject_snooze_options(until: Option<i64>, scope: Option<SnoozeScope>) -> Result<(), CoreError> {
    if until.is_some() || scope.is_some() {
        return Err(CoreError::invalid(
            "until and scope only apply when state is snoozed.",
        ));
    }
    Ok(())
}

fn create_top_level_stream(
    core: &Core,
    session_id: SessionId,
    request: CreateStreamRequest,
) -> Result<Value, CoreError> {
    let CreateStreamRequest {
        title,
        intent,
        repository_id,
        start_work,
        kind,
        provider,
        model,
        effort,
        approval_level,
    } = request;
    let kind = super::agent_stream_kind(kind, start_work)?;
    let provider = match provider {
        Some(provider) => provider,
        None => store::require_session(&*core.lock()?, session_id)?.provider,
    };
    if start_work {
        crate::sessions::approval_level::validate(
            approval_level,
            provider,
            &ExecutionPolicy::Ordinary,
        )?;
    }
    let outcome = core.dispatch(
        Actor::Agent { session_id },
        Action::CreateStream {
            title,
            intent,
            repository_id,
            parent_id: None,
            source: None,
            local_checkout: false,
            kind: Some(kind),
        },
    )?;
    let ActionOutcome::StreamCreated { stream } = outcome else {
        return Err(CoreError::invalid("Unexpected create stream result."));
    };
    let (started_session_id, start_error) = if start_work {
        match core.dispatch(
            Actor::Agent { session_id },
            Action::StartStreamWork {
                approval_level,
                stream_id: stream.id,
                provider,
                model,
                effort,
                rows: 30,
                cols: 100,
            },
        ) {
            Ok(ActionOutcome::SessionStarted { session, .. }) => (Some(session.id), None),
            Ok(_) => return Err(CoreError::invalid("Unexpected start session result.")),
            Err(error) => (None, Some(error.to_string())),
        }
    } else {
        (None, None)
    };
    Ok(json!({
        "id": stream.id,
        "title": stream.title,
        "kind": stream.kind,
        "repositoryId": stream.repository_id,
        "sessionId": started_session_id,
        "startError": start_error,
    }))
}
