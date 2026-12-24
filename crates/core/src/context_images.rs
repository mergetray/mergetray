//! Images a person or the stream's own agent adds to its context. The
//! interface picks a file, or an agent names one with `add_context_image`;
//! the core keeps a copy in `context-images/<stream>/`, beside the chats
//! folder and outside any worktree, so nothing lands in the repository. The
//! context links to the copy by absolute path, which agents can open, and the
//! interface reads it back as a data URL.

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{ActionOutcome, Actor};
use crate::db;
use crate::domain::EnvironmentState;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::fs_security;
use crate::ids::{ActionId, ApprovalId, SessionId, StreamId};
use crate::service::Core;
use crate::sessions::store::{self as sessions, NewApproval, StoredApproval};
use crate::sessions::{ApprovalDecision, ApprovalKind, ApprovalStatus};

/// The largest image a stream's context takes.
const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContextImageProposal {
    stream_id: StreamId,
    path: String,
}

pub(crate) enum WorktreeImage {
    Inside(File),
    Outside,
}

fn validate_image_extension(source: &Path) -> Result<String, CoreError> {
    image_mime(source)
        .and_then(|_| source.extension())
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| CoreError::invalid("Choose a PNG, JPEG, GIF, or WebP image."))
}

pub(crate) fn open_source_nofollow(source: &Path) -> Result<File, CoreError> {
    fs_security::open_nofollow_ancestors_read(source).map_err(|error| {
        if fs_security::is_symlink_error(&error) {
            CoreError::invalid("Images cannot be symbolic links.")
        } else if error.kind() == std::io::ErrorKind::InvalidInput {
            CoreError::invalid(error.to_string())
        } else {
            error.into()
        }
    })
}

/// Checks whether `source` is a symlink-free regular file inside `worktree`.
/// Paths outside `worktree` (including `..` traversals) return `Outside`.
/// Any symbolic link component inside `worktree` is refused as invalid.
pub(crate) fn open_worktree_image(
    worktree: &Path,
    source: &Path,
    allow_relative: bool,
) -> Result<WorktreeImage, CoreError> {
    let canonical_worktree = worktree.canonicalize()?;
    let normalized_source;
    let relative = if source.is_absolute() {
        normalized_source = fs_security::normalize_system_prefix(source);
        let Ok(relative) = source
            .strip_prefix(worktree)
            .or_else(|_| source.strip_prefix(&canonical_worktree))
            .or_else(|_| normalized_source.strip_prefix(&canonical_worktree))
        else {
            return Ok(WorktreeImage::Outside);
        };
        relative
    } else if allow_relative {
        source
    } else {
        return Ok(WorktreeImage::Outside);
    };
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir if allow_relative => {}
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => return Ok(WorktreeImage::Outside),
        }
    }
    let Some((file_name, dirs)) = parts.split_last() else {
        return Ok(WorktreeImage::Outside);
    };
    let mut cursor = canonical_worktree.clone();
    for dir in dirs {
        cursor.push(dir);
        let metadata = std::fs::symlink_metadata(&cursor)?;
        if metadata.file_type().is_symlink() {
            return Err(CoreError::invalid("Images cannot be symbolic links."));
        }
        if !metadata.file_type().is_dir() {
            return Err(CoreError::invalid("Image path is not inside a directory."));
        }
    }
    let expected_parent = cursor.clone();
    cursor.push(file_name);
    let file = open_source_nofollow(&cursor)?;
    if expected_parent.canonicalize()? != expected_parent
        || !expected_parent.starts_with(&canonical_worktree)
    {
        return Err(CoreError::invalid("Images cannot be symbolic links."));
    }
    Ok(WorktreeImage::Inside(file))
}

/// An image's media type, from its extension, for the formats the interface shows.
pub(crate) fn image_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// A file's contents as a `data:` URL, opened without following a final symlink.
pub(crate) fn data_url(path: &Path, mime: &str) -> Result<String, CoreError> {
    let file = fs_security::open_nofollow_read(path).map_err(|error| {
        if fs_security::is_symlink_error(&error) {
            CoreError::invalid("Images cannot be symbolic links.")
        } else {
            error.into()
        }
    })?;
    data_url_from_file(file, mime)
}

/// Encodes an already-validated open image file as a `data:` URL.
pub(crate) fn data_url_from_file(file: File, mime: &str) -> Result<String, CoreError> {
    use base64::Engine;
    if file.metadata()?.len() > MAX_IMAGE_BYTES {
        return Err(CoreError::invalid("Images can be at most 20 MB."));
    }
    let mut bytes = Vec::new();
    let _read = file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).is_ok_and(|len| len > MAX_IMAGE_BYTES) {
        return Err(CoreError::invalid("Images can be at most 20 MB."));
    }
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

impl Core {
    /// An image the person attached to a message they haven't sent, as a `data:`
    /// URL. It can be anywhere on disk, like the files a message can name.
    pub fn attached_image(&self, path: &str) -> Result<String, CoreError> {
        let source = Path::new(path);
        let mime = image_mime(source)
            .ok_or_else(|| CoreError::invalid("Choose a PNG, JPEG, GIF, or WebP image."))?;
        data_url_from_file(open_source_nofollow(source)?, mime)
    }

    fn context_images_root(&self) -> PathBuf {
        self.deps.chats_root.with_file_name("context-images")
    }

    fn context_images_dir(&self, stream_id: StreamId) -> PathBuf {
        self.context_images_root().join(stream_id.to_string())
    }

    fn copy_image_file(
        &self,
        id: ActionId,
        stream_id: StreamId,
        source_file: File,
        extension: &str,
    ) -> Result<(PathBuf, String), CoreError> {
        if source_file.metadata()?.len() > MAX_IMAGE_BYTES {
            return Err(CoreError::invalid("Images can be at most 20 MB."));
        }
        let images_root = self.context_images_root();
        fs_security::ensure_private_dir(&images_root)?;
        let dir = self.context_images_dir(stream_id);
        fs_security::ensure_private_dir(&dir)?;
        let target = dir.canonicalize()?.join(format!("{id}.{extension}"));
        let mut dest = fs_security::create_private_file_nofollow(&target)?;
        let copied = std::io::copy(&mut source_file.take(MAX_IMAGE_BYTES + 1), &mut dest);
        drop(dest);
        match copied {
            Ok(bytes) if bytes <= MAX_IMAGE_BYTES => {}
            Ok(_) => {
                let _removed = std::fs::remove_file(&target);
                return Err(CoreError::invalid("Images can be at most 20 MB."));
            }
            Err(error) => {
                let _removed = std::fs::remove_file(&target);
                return Err(error.into());
            }
        }
        let stored = target
            .to_str()
            .ok_or_else(|| {
                let _removed = std::fs::remove_file(&target);
                CoreError::invalid("The image folder's path isn't valid UTF-8.")
            })?
            .to_owned();
        Ok((target, stored))
    }

    /// Copy an image file into the stream's context images without following symlinks.
    /// People may upload from any host path; agents may copy symlink-free files from
    /// inside the stream's own worktree directly, and must request human approval for
    /// paths outside it.
    pub(crate) fn add_context_image(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        path: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let _stream = db::require_stream(&*self.lock()?, stream_id)?;
        let source = Path::new(path);
        let extension = validate_image_extension(source)?;
        let source_file = match actor {
            Actor::Agent { session_id } => {
                if !source.is_absolute() {
                    return Err(CoreError::invalid("Pass the image's absolute path."));
                }
                let (execution_policy, worktree) = {
                    let conn = self.lock()?;
                    let session = sessions::require_session(&conn, session_id)?;
                    let env = db::environment_for_stream(&conn, session.stream_id)?
                        .filter(|env| {
                            env.id == session.environment_id
                                && env.state == EnvironmentState::Active
                        })
                        .map(|env| PathBuf::from(env.path));
                    (session.execution_policy, env)
                };
                let located = match worktree {
                    Some(worktree) => open_worktree_image(&worktree, source, false)?,
                    None => WorktreeImage::Outside,
                };
                match located {
                    WorktreeImage::Inside(file) => file,
                    WorktreeImage::Outside if execution_policy.is_ordinary() => {
                        return Err(CoreError::ContextImageApprovalRequired);
                    }
                    WorktreeImage::Outside => {
                        return Err(CoreError::invalid(
                            "Automatic steps can only attach context images from their own worktree.",
                        ));
                    }
                }
            }
            Actor::Human
            | Actor::Automation
            | Actor::Sync
            | Actor::Hook
            | Actor::External { .. }
            | Actor::Source { .. } => open_source_nofollow(source)?,
        };
        let (target, stored) = self.copy_image_file(id, stream_id, source_file, &extension)?;
        let committed = self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            Ok(ActionOutcome::ContextImageAdded {
                stream,
                path: stored,
            })
        });
        if committed.is_err() {
            let _removed = std::fs::remove_file(&target);
        }
        committed
    }

    /// Requests explicit human approval before copying a host image outside the worktree.
    pub(crate) fn request_context_image_approval(
        &self,
        session_id: SessionId,
        stream_id: StreamId,
        path: &str,
    ) -> Result<ApprovalId, CoreError> {
        let source = Path::new(path);
        if !source.is_absolute() {
            return Err(CoreError::invalid("Pass the image's absolute path."));
        }
        let _extension = validate_image_extension(source)?;
        let (turn_id, reason) = {
            let (session_stream_id, turn_id, target_title) = {
                let conn = self.lock()?;
                let session = sessions::require_session(&conn, session_id)?;
                if !session.execution_policy.is_ordinary() {
                    return Err(CoreError::invalid(
                        "Automatic steps can only attach context images from their own worktree.",
                    ));
                }
                let turn_id = session.current_turn_id.ok_or_else(|| {
                    CoreError::invalid("Ask again in an active session to request approval.")
                })?;
                let target = db::require_stream(&conn, stream_id)?;
                (session.stream_id, turn_id, target.title)
            };
            let reason = if session_stream_id == stream_id {
                "Copy an image outside the worktree into this stream's context?".to_owned()
            } else {
                self.agent_stream_in_scope(session_stream_id, stream_id)?;
                format!("Copy an image outside the worktree into \"{target_title}\"'s context?")
            };
            (turn_id, reason)
        };
        let request_id = json!({ "streamId": stream_id, "path": path });
        let request = json!({
            "async": true,
            "reason": reason,
            "path": path,
        });
        self.sessions
            .admit_approval(&NewApproval {
                id: ApprovalId::generate(),
                session_id,
                turn_id: &turn_id,
                kind: ApprovalKind::ContextImage,
                rpc_request_id: &request_id,
                connection_generation: 0,
                request: &request,
                created_at: self.now(),
            })?
            .ok_or_else(|| {
                CoreError::invalid("This turn ended before approval could be requested.")
            })
    }

    /// Returns and claims the already-copied context image path from an accepted
    /// `ContextImage` approval for `(session_id, stream_id, path)` without re-reading
    /// the original host path.
    pub(crate) fn claim_approved_context_image(
        &self,
        session_id: SessionId,
        stream_id: StreamId,
        path: &str,
    ) -> Result<Option<String>, CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut statement = tx.prepare(
            "SELECT id, rpc_request_id, request_json
             FROM approvals
             WHERE session_id = ?1 AND kind = 'context_image' AND status = 'accepted'
             ORDER BY resolved_at DESC, id DESC",
        )?;
        let rows = statement
            .query_map(params![session_id], |row| {
                Ok((
                    row.get::<_, ApprovalId>(0)?,
                    db::json_column::<Value>(row, 1)?,
                    db::json_column::<Value>(row, 2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        for (approval_id, rpc_request_id, mut request) in rows {
            let Ok(proposal) = serde_json::from_value::<ContextImageProposal>(rpc_request_id)
            else {
                continue;
            };
            if proposal.stream_id != stream_id || proposal.path != path {
                continue;
            }
            if request.get("claimed").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(copied) = request
                .get("copiedPath")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
            else {
                continue;
            };
            if !Path::new(&copied).is_file() {
                continue;
            }
            if let Value::Object(map) = &mut request {
                let _previous = map.insert("claimed".to_owned(), json!(true));
            }
            let _updated = tx.execute(
                "UPDATE approvals SET request_json = ?2 WHERE id = ?1",
                params![approval_id, serde_json::to_string(&request)?],
            )?;
            tx.commit()?;
            return Ok(Some(copied));
        }
        Ok(None)
    }

    pub(crate) fn resolve_context_image_approval(
        &self,
        id: ActionId,
        stored: &StoredApproval,
        decision: ApprovalDecision,
    ) -> Result<ActionOutcome, CoreError> {
        let status = match decision {
            ApprovalDecision::Accept => ApprovalStatus::Accepted,
            ApprovalDecision::Decline => ApprovalStatus::Declined,
            ApprovalDecision::AcceptForSession => {
                return Err(CoreError::invalid(
                    "Approve each external image individually.",
                ));
            }
        };
        let approval = &stored.approval;
        if approval.status != ApprovalStatus::Pending {
            return Err(CoreError::invalid(
                "This request was already answered or has expired.",
            ));
        }
        let copied = if status == ApprovalStatus::Accepted {
            let proposal: ContextImageProposal =
                serde_json::from_value(stored.rpc_request_id.clone())?;
            let session_stream =
                sessions::require_session(&*self.lock()?, approval.session_id)?.stream_id;
            if proposal.stream_id != session_stream {
                self.agent_stream_in_scope(session_stream, proposal.stream_id)?;
            }
            let source = Path::new(&proposal.path);
            let extension = validate_image_extension(source)?;
            let source_file = open_source_nofollow(source)?;
            Some(self.copy_image_file(id, proposal.stream_id, source_file, &extension)?)
        } else {
            None
        };
        let copied_target = copied.as_ref().map(|(target, _)| target.clone());
        let copied_path = copied.map(|(_, stored_path)| stored_path);
        let outcome = self.commit(id, |tx| {
            if !sessions::resolve_approval(tx, approval.id, status, Some(decision), self.now())? {
                return Err(CoreError::invalid(
                    "This request was already answered or has expired.",
                ));
            }
            if let Some(ref stored_path) = copied_path {
                let mut updated_request = stored.request.clone();
                if let Value::Object(map) = &mut updated_request {
                    let _previous = map.insert("copiedPath".to_owned(), json!(stored_path));
                    let _previous = map.insert("claimed".to_owned(), json!(false));
                }
                let _updated = tx.execute(
                    "UPDATE approvals SET request_json = ?2 WHERE id = ?1",
                    params![approval.id, serde_json::to_string(&updated_request)?],
                )?;
            }
            let mut session = sessions::require_session(tx, approval.session_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(session.stream_id),
                    None,
                    EventPayload::ApprovalResolved {
                        session_id: session.id,
                        approval_id: approval.id,
                        status,
                        kind: Some(ApprovalKind::ContextImage),
                    },
                ),
            )?;
            session.updated_at = self.now();
            sessions::settle_state(tx, &mut session)?;
            sessions::save_session_state(tx, &session)?;
            Ok(ActionOutcome::SessionUpdated {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
            })
        });
        if outcome.is_err()
            && let Some(target) = copied_target
        {
            let _removed = std::fs::remove_file(target);
        }
        let outcome = outcome?;
        self.sessions.changed(approval.session_id);
        Ok(outcome)
    }

    /// Read one of the stream's context images for display without following symlinks.
    pub fn context_image(&self, stream_id: StreamId, path: &str) -> Result<String, CoreError> {
        // Before anything is added, the stream has no image folder: any
        // linked path is outside its context, not a missing file.
        let folder = |dir: &Path| {
            std::fs::symlink_metadata(dir).map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    CoreError::invalid("That image isn't in this stream's context.")
                } else {
                    error.into()
                }
            })
        };
        let images_root = self.context_images_root();
        if !folder(&images_root)?.file_type().is_dir() {
            return Err(CoreError::invalid(
                "Context image storage cannot be a symbolic link.",
            ));
        }
        let dir = self.context_images_dir(stream_id);
        if !folder(&dir)?.file_type().is_dir() {
            return Err(CoreError::invalid(
                "Context image storage cannot be a symbolic link.",
            ));
        }
        let root = dir.canonicalize()?;
        let candidate = Path::new(path);
        let candidate_meta = std::fs::symlink_metadata(candidate)?;
        if !candidate_meta.file_type().is_file() {
            return Err(CoreError::invalid(
                "Context images cannot be symbolic links.",
            ));
        }
        let Some(parent) = candidate.parent() else {
            return Err(CoreError::invalid(
                "That image isn't in this stream's context.",
            ));
        };
        let Some(file_name) = candidate.file_name() else {
            return Err(CoreError::invalid(
                "That image isn't in this stream's context.",
            ));
        };
        if parent.canonicalize()? != root {
            return Err(CoreError::invalid(
                "That image isn't in this stream's context.",
            ));
        }
        let image = root.join(file_name);
        let mime =
            image_mime(&image).ok_or_else(|| CoreError::invalid("Unsupported image format"))?;
        data_url(&image, mime)
    }

    /// Remove a stream's context-images folder without following symlinks,
    /// returning an error if the entry exists and cannot be removed.
    pub(crate) fn try_remove_context_images_dir(
        &self,
        stream_id: StreamId,
    ) -> Result<(), CoreError> {
        let images_root = self.context_images_root();
        let root_meta = match std::fs::symlink_metadata(&images_root) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        if !root_meta.file_type().is_dir() {
            return Err(CoreError::invalid(
                "Context image storage cannot be a symbolic link.",
            ));
        }
        let dir = self.context_images_dir(stream_id);
        match std::fs::symlink_metadata(&dir) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
            Ok(meta) if meta.file_type().is_symlink() => {
                std::fs::remove_file(&dir)?;
                Ok(())
            }
            Ok(meta) if meta.file_type().is_dir() => {
                std::fs::remove_dir_all(&dir)?;
                Ok(())
            }
            Ok(_) => Err(CoreError::invalid(format!(
                "Could not remove unexpected non-directory at {}.",
                dir.display()
            ))),
        }
    }

    /// Remove a discarded stream's context-images folder without following symlinks.
    pub(crate) fn remove_context_images_dir(&self, stream_id: StreamId) {
        let images_root = self.context_images_root();
        let Ok(root_meta) = std::fs::symlink_metadata(&images_root) else {
            return;
        };
        if !root_meta.file_type().is_dir() {
            tracing::warn!(
                path = %images_root.display(),
                "skipping context-images cleanup because root is not a regular directory"
            );
            return;
        }
        let dir = self.context_images_dir(stream_id);
        match std::fs::symlink_metadata(&dir) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(path = %dir.display(), %error, "could not inspect context images folder for cleanup");
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                tracing::warn!(
                    path = %dir.display(),
                    "removing symlinked context-images entry without following its target"
                );
                let _removed = std::fs::remove_file(&dir);
            }
            Ok(meta) if meta.file_type().is_dir() => {
                if let Err(error) = std::fs::remove_dir_all(&dir) {
                    tracing::warn!(path = %dir.display(), %error, "could not remove discarded stream context images");
                }
            }
            Ok(_) => {
                tracing::warn!(path = %dir.display(), "skipping unexpected non-directory in context-images");
            }
        }
    }
}
