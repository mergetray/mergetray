//! Images a person or the stream's own agent adds to its context. The
//! interface picks a file, or an agent names one with `add_context_image`;
//! the core keeps a copy in `context-images/<stream>/`, beside the chats
//! folder and outside any worktree, so nothing lands in the repository. The
//! context links to the copy by absolute path, which agents can open, and the
//! interface reads it back as a data URL.

use std::fs::File;
use std::io::{Read, Write};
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

/// The largest image a stream's context takes from local disk.
const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

/// The largest byte-uploaded image or file attachment (10 MB raw ≈ 13.3 MB base64,
/// fitting cleanly within the 16 MiB remote WebSocket frame limit on both upload and read-back).
pub const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024;

/// Maximum sanitized filename length stored under `stream-files/<stream>/<action>/`.
const MAX_UPLOAD_FILE_NAME_CHARS: usize = 120;

const UPLOAD_IMAGE_TOO_LARGE: &str = "Uploaded images can be at most 10 MB.";
const UPLOAD_FILE_TOO_LARGE: &str = "Uploaded files can be at most 10 MB.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContextImageProposal {
    stream_id: StreamId,
    /// The path the agent passed, which a retry matches on.
    path: String,
    /// The file actually found, which differs from `path` when the agent's
    /// path differed only in Unicode spaces. Requests made before this field
    /// existed don't have it.
    #[serde(default)]
    resolved_path: Option<String>,
}

impl ContextImageProposal {
    /// The file to copy. Requests made before `resolvedPath` existed resolve
    /// the agent's path now, so one with a plain space where the file name
    /// has a look-alike space still copies the right file.
    fn source(&self) -> Result<PathBuf, CoreError> {
        match &self.resolved_path {
            Some(resolved) => Ok(PathBuf::from(resolved)),
            None => resolve_agent_image_path(&self.path),
        }
    }
}

/// What became of an agent's latest request to copy an outside image.
pub(crate) enum ContextImageAnswer {
    /// Still waiting for a person.
    Pending(ApprovalId),
    /// Approved and copied; the stored copy's path.
    Copied(String),
    /// Approved, but the copy failed with this error.
    Failed(String),
    /// A person declined it.
    Declined(ApprovalId),
}

/// Spaces macOS and other tools put in file names that look like a plain
/// space (screenshots use U+202F before "AM"/"PM").
fn plain_spaces(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '\u{202f}' | '\u{a0}' | '\u{2007}' => ' ',
            other => other,
        })
        .collect()
}

/// The file an agent means by `path`: the exact path when it exists, or else
/// the one entry in its folder whose name matches after turning look-alike
/// Unicode spaces into plain ones.
fn resolve_agent_image_path(path: &str) -> Result<PathBuf, CoreError> {
    let requested = Path::new(path);
    match std::fs::symlink_metadata(requested) {
        Ok(_) => return Ok(requested.to_path_buf()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let missing = || CoreError::invalid(format!("No image at {path}."));
    let (Some(parent), Some(name)) = (
        requested.parent(),
        requested.file_name().and_then(|name| name.to_str()),
    ) else {
        return Err(missing());
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Err(missing());
    };
    let wanted = plain_spaces(name);
    let mut matches: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|candidate| plain_spaces(candidate) == wanted)
        .collect();
    matches.sort();
    match matches.as_slice() {
        [only] => Ok(parent.join(only)),
        [] => Err(missing()),
        several => Err(CoreError::invalid(format!(
            "No image at {path}. Several files match: {}.",
            several.join(", ")
        ))),
    }
}

/// Opens an outside image an agent asks for, so a missing or oversized file
/// is refused before anyone is asked to approve it.
fn check_outside_image(source: &Path, path: &str) -> Result<(), CoreError> {
    let file = open_source_nofollow(source).map_err(|error| {
        if let CoreError::Io(ref io) = error
            && io.kind() == std::io::ErrorKind::NotFound
        {
            CoreError::invalid(format!("No image at {path}."))
        } else {
            error
        }
    })?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(CoreError::invalid(format!("No image at {path}.")));
    }
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err(CoreError::invalid("Images can be at most 20 MB."));
    }
    Ok(())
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

fn open_upload_source_nofollow(
    source: &Path,
    symlink_message: &'static str,
) -> Result<File, CoreError> {
    fs_security::open_nofollow_ancestors_read(source).map_err(|error| {
        if fs_security::is_symlink_error(&error) {
            CoreError::invalid(symlink_message)
        } else if error.kind() == std::io::ErrorKind::InvalidInput {
            CoreError::invalid(error.to_string())
        } else {
            error.into()
        }
    })
}

pub(crate) fn open_source_nofollow(source: &Path) -> Result<File, CoreError> {
    open_upload_source_nofollow(source, "Images cannot be symbolic links.")
}

fn sanitize_upload_file_name(file_name: &str) -> Result<String, CoreError> {
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid("File name cannot be blank."));
    }
    let base = trimmed
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty())
        .unwrap_or(trimmed);
    let cleaned: String = base
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '\0')
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return Err(CoreError::invalid("Invalid file name."));
    }
    let safe = if cleaned.chars().count() <= MAX_UPLOAD_FILE_NAME_CHARS {
        cleaned.to_owned()
    } else {
        let path = Path::new(cleaned);
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty() && value.chars().count() <= 16);
        if let Some(ext) = ext {
            let keep = MAX_UPLOAD_FILE_NAME_CHARS.saturating_sub(ext.chars().count() + 1);
            let stem: String = path
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("file")
                .chars()
                .take(keep.max(1))
                .collect();
            format!("{stem}.{ext}")
        } else {
            cleaned.chars().take(MAX_UPLOAD_FILE_NAME_CHARS).collect()
        }
    };
    let mut components = Path::new(&safe).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return Err(CoreError::invalid("Invalid file name."));
    }
    Ok(safe)
}

fn decode_upload_base64(
    data_base64: &str,
    max_bytes: u64,
    too_large_message: &'static str,
) -> Result<Vec<u8>, CoreError> {
    use base64::Engine as _;

    let max_encoded = max_bytes.div_ceil(3).saturating_mul(4);
    if u64::try_from(data_base64.len()).is_ok_and(|len| len > max_encoded) {
        return Err(CoreError::invalid(too_large_message));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64)
        .map_err(|_error| CoreError::invalid("Uploaded file data is not valid base64."))?;
    if u64::try_from(bytes.len()).is_ok_and(|len| len > max_bytes) {
        return Err(CoreError::invalid(too_large_message));
    }
    Ok(bytes)
}

fn read_file_as_upload_base64(
    source: &Path,
    file: File,
    max_bytes: u64,
    too_large_message: &'static str,
) -> Result<(String, String), CoreError> {
    use base64::Engine as _;

    let file_name = source
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| CoreError::invalid("File name is not valid UTF-8."))?;
    let safe_name = sanitize_upload_file_name(file_name)?;
    if file.metadata()?.len() > max_bytes {
        return Err(CoreError::invalid(too_large_message));
    }
    let mut bytes = Vec::new();
    let _read = file.take(max_bytes + 1).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).is_ok_and(|len| len > max_bytes) {
        return Err(CoreError::invalid(too_large_message));
    }
    Ok((
        safe_name,
        base64::engine::general_purpose::STANDARD.encode(bytes),
    ))
}

/// Reads a local image file on this computer for uploading to a remote stream's
/// context, refusing symlinks, unsupported formats, empty files, and files over 10 MB.
pub fn read_local_image_upload(path: &str) -> Result<(String, String), CoreError> {
    let source = Path::new(path);
    let _extension = validate_image_extension(source)?;
    let file = open_source_nofollow(source)?;
    if file.metadata()?.len() == 0 {
        return Err(CoreError::invalid("Image file is empty."));
    }
    read_file_as_upload_base64(source, file, MAX_UPLOAD_BYTES, UPLOAD_IMAGE_TOO_LARGE)
}

/// Reads a local file on this computer for uploading as a remote stream
/// attachment, refusing symlinks, non-regular files, and files over 10 MB.
pub fn read_local_file_upload(path: &str) -> Result<(String, String), CoreError> {
    let source = Path::new(path);
    let file = open_upload_source_nofollow(source, "Attached files cannot be symbolic links.")?;
    read_file_as_upload_base64(source, file, MAX_UPLOAD_BYTES, UPLOAD_FILE_TOO_LARGE)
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

    fn stream_files_root(&self) -> PathBuf {
        self.deps.chats_root.with_file_name("stream-files")
    }

    fn stream_files_dir(&self, stream_id: StreamId) -> PathBuf {
        self.stream_files_root().join(stream_id.to_string())
    }

    fn write_image_bytes(
        &self,
        id: ActionId,
        stream_id: StreamId,
        bytes: &[u8],
        extension: &str,
    ) -> Result<(PathBuf, String), CoreError> {
        let images_root = self.context_images_root();
        fs_security::ensure_private_dir(&images_root)?;
        let dir = self.context_images_dir(stream_id);
        fs_security::ensure_private_dir(&dir)?;
        let target = dir.canonicalize()?.join(format!("{id}.{extension}"));
        let mut dest = fs_security::create_private_file_nofollow(&target)?;
        let written = dest.write_all(bytes).and_then(|()| dest.flush());
        drop(dest);
        if let Err(error) = written {
            let _removed = std::fs::remove_file(&target);
            return Err(error.into());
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

    /// Store uploaded image bytes in the stream's context images without following symlinks.
    pub(crate) fn upload_context_image(
        &self,
        id: ActionId,
        stream_id: StreamId,
        file_name: &str,
        data_base64: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let _stream = db::require_stream(&*self.lock()?, stream_id)?;
        let safe_name = sanitize_upload_file_name(file_name)?;
        let extension = validate_image_extension(Path::new(&safe_name))?;
        let bytes = decode_upload_base64(data_base64, MAX_UPLOAD_BYTES, UPLOAD_IMAGE_TOO_LARGE)?;
        if bytes.is_empty() {
            return Err(CoreError::invalid("Image file is empty."));
        }
        let (target, stored) = self.write_image_bytes(id, stream_id, &bytes, &extension)?;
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

    /// Store uploaded attachment bytes for a stream under
    /// `stream-files/<stream_id>/<action_id>/<sanitized_file_name>`.
    pub(crate) fn upload_stream_file(
        &self,
        id: ActionId,
        stream_id: StreamId,
        file_name: &str,
        data_base64: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let _stream = db::require_stream(&*self.lock()?, stream_id)?;
        let safe_name = sanitize_upload_file_name(file_name)?;
        let bytes = decode_upload_base64(data_base64, MAX_UPLOAD_BYTES, UPLOAD_FILE_TOO_LARGE)?;
        let files_root = self.stream_files_root();
        fs_security::ensure_private_dir(&files_root)?;
        let stream_dir = self.stream_files_dir(stream_id);
        fs_security::ensure_private_dir(&stream_dir)?;
        let entry_dir = stream_dir.canonicalize()?.join(id.to_string());
        fs_security::create_private_dir(&entry_dir)?;
        let target = entry_dir.join(&safe_name);
        let written = fs_security::create_private_file_nofollow(&target).and_then(|mut dest| {
            dest.write_all(&bytes)?;
            dest.flush()
        });
        if let Err(error) = written {
            let _removed = std::fs::remove_dir_all(&entry_dir);
            return Err(error.into());
        }
        let stored = target
            .to_str()
            .ok_or_else(|| {
                let _removed = std::fs::remove_dir_all(&entry_dir);
                CoreError::invalid("The stream files folder's path isn't valid UTF-8.")
            })?
            .to_owned();
        let committed = self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            Ok(ActionOutcome::StreamFileUploaded {
                stream,
                path: stored,
            })
        });
        if committed.is_err() {
            let _removed = std::fs::remove_dir_all(&entry_dir);
        }
        committed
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
                let resolved = resolve_agent_image_path(path)?;
                let located = match worktree {
                    Some(worktree) => open_worktree_image(&worktree, &resolved, false)?,
                    None => WorktreeImage::Outside,
                };
                match located {
                    WorktreeImage::Inside(file) => file,
                    WorktreeImage::Outside if execution_policy.is_ordinary() => {
                        check_outside_image(&resolved, path)?;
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
        let resolved = resolve_agent_image_path(path)?;
        check_outside_image(&resolved, path)?;
        let resolved = resolved
            .to_str()
            .ok_or_else(|| CoreError::invalid("The image's path isn't valid UTF-8."))?
            .to_owned();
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
        // Always record the file found, so a missing `resolvedPath` means a
        // request from before it existed.
        let request_id = json!({ "streamId": stream_id, "path": path, "resolvedPath": resolved });
        let request = json!({
            "async": true,
            "reason": reason,
            "path": resolved,
            "requestedPath": path,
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

    /// What became of this session's latest request to copy `path` into
    /// `stream_id`, matched on the path the agent passed. A copied image, a
    /// failed copy, or a decline is returned once and then claimed, so the
    /// next call starts over; a pending request is returned as is.
    pub(crate) fn claim_context_image_answer(
        &self,
        session_id: SessionId,
        stream_id: StreamId,
        path: &str,
    ) -> Result<Option<ContextImageAnswer>, CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut statement = tx.prepare(
            "SELECT id, status, rpc_request_id, request_json
             FROM approvals
             WHERE session_id = ?1 AND kind = 'context_image'
             ORDER BY rowid DESC",
        )?;
        let rows = statement
            .query_map(params![session_id], |row| {
                Ok((
                    row.get::<_, ApprovalId>(0)?,
                    row.get::<_, ApprovalStatus>(1)?,
                    db::json_column::<Value>(row, 2)?,
                    db::json_column::<Value>(row, 3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let latest = rows.into_iter().find(|(_, _, rpc_request_id, _)| {
            serde_json::from_value::<ContextImageProposal>(rpc_request_id.clone())
                .is_ok_and(|proposal| proposal.stream_id == stream_id && proposal.path == path)
        });
        let Some((approval_id, status, _, mut request)) = latest else {
            return Ok(None);
        };
        if request.get("claimed").and_then(Value::as_bool) == Some(true) {
            return Ok(None);
        }
        let text = |key: &str| {
            request
                .get(key)
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        };
        let answer = match status {
            ApprovalStatus::Pending => return Ok(Some(ContextImageAnswer::Pending(approval_id))),
            ApprovalStatus::Expired => return Ok(None),
            ApprovalStatus::Declined => ContextImageAnswer::Declined(approval_id),
            ApprovalStatus::Accepted => match (text("copiedPath"), text("error")) {
                (Some(copied), _) if Path::new(&copied).is_file() => {
                    ContextImageAnswer::Copied(copied)
                }
                (_, Some(error)) => ContextImageAnswer::Failed(error),
                _ => return Ok(None),
            },
        };
        if let Value::Object(map) = &mut request {
            let _previous = map.insert("claimed".to_owned(), json!(true));
        }
        let _updated = tx.execute(
            "UPDATE approvals SET request_json = ?2 WHERE id = ?1",
            params![approval_id, serde_json::to_string(&request)?],
        )?;
        tx.commit()?;
        Ok(Some(answer))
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
            // A failed copy still answers the request, so it isn't left
            // pending and the agent's retry hears about it.
            let copy = || {
                let source = proposal.source()?;
                let extension = validate_image_extension(&source)?;
                let source_file = open_source_nofollow(&source)?;
                self.copy_image_file(id, proposal.stream_id, source_file, &extension)
            };
            match copy() {
                Ok(copied) => (Some(copied), None),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        };
        let (copied, failure) = copied;
        let failure_message = failure.as_ref().map(ToString::to_string);
        let copied_target = copied.as_ref().map(|(target, _)| target.clone());
        let copied_path = copied.map(|(_, stored_path)| stored_path);
        let outcome = self.commit(id, |tx| {
            if !sessions::resolve_approval(tx, approval.id, status, Some(decision), self.now())? {
                return Err(CoreError::invalid(
                    "This request was already answered or has expired.",
                ));
            }
            if copied_path.is_some() || failure_message.is_some() {
                let mut updated_request = stored.request.clone();
                if let Value::Object(map) = &mut updated_request {
                    if let Some(ref stored_path) = copied_path {
                        let _previous = map.insert("copiedPath".to_owned(), json!(stored_path));
                    }
                    if let Some(ref message) = failure_message {
                        let _previous = map.insert("error".to_owned(), json!(message));
                    }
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
        match failure {
            Some(error) => Err(error),
            None => Ok(outcome),
        }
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
        try_remove_stream_storage_dir(
            &self.context_images_root(),
            &self.context_images_dir(stream_id),
            "Context image storage cannot be a symbolic link.",
        )
    }

    /// Whether the stream has any stored context images or uploaded stream files on disk.
    /// Fails closed on unexpected I/O errors so callers don't treat unreadable storage as empty.
    pub(crate) fn stream_has_stored_files(&self, stream_id: StreamId) -> bool {
        dir_has_entries(&self.context_images_dir(stream_id))
            || dir_has_entries(&self.stream_files_dir(stream_id))
    }

    /// Remove a stream's uploaded stream-files folder without following symlinks,
    /// returning an error if the entry exists and cannot be removed.
    pub(crate) fn try_remove_stream_files_dir(&self, stream_id: StreamId) -> Result<(), CoreError> {
        try_remove_stream_storage_dir(
            &self.stream_files_root(),
            &self.stream_files_dir(stream_id),
            "Stream file storage cannot be a symbolic link.",
        )
    }

    /// Remove a discarded stream's context-images folder without following symlinks.
    pub(crate) fn remove_context_images_dir(&self, stream_id: StreamId) {
        remove_stream_storage_dir(
            &self.context_images_root(),
            &self.context_images_dir(stream_id),
            "context-images",
        );
    }

    /// Remove a discarded stream's uploaded stream-files folder without following symlinks.
    pub(crate) fn remove_stream_files_dir(&self, stream_id: StreamId) {
        remove_stream_storage_dir(
            &self.stream_files_root(),
            &self.stream_files_dir(stream_id),
            "stream-files",
        );
    }
}

fn dir_has_entries(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_some(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

fn try_remove_stream_storage_dir(
    root: &Path,
    dir: &Path,
    symlink_root_message: &'static str,
) -> Result<(), CoreError> {
    let root_meta = match std::fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if !root_meta.file_type().is_dir() {
        return Err(CoreError::invalid(symlink_root_message));
    }
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(meta) if meta.file_type().is_symlink() => {
            std::fs::remove_file(dir)?;
            Ok(())
        }
        Ok(meta) if meta.file_type().is_dir() => {
            std::fs::remove_dir_all(dir)?;
            Ok(())
        }
        Ok(_) => Err(CoreError::invalid(format!(
            "Could not remove unexpected non-directory at {}.",
            dir.display()
        ))),
    }
}

fn remove_stream_storage_dir(root: &Path, dir: &Path, label: &'static str) {
    let Ok(root_meta) = std::fs::symlink_metadata(root) else {
        return;
    };
    if !root_meta.file_type().is_dir() {
        tracing::warn!(
            path = %root.display(),
            label,
            "skipping storage cleanup because root is not a regular directory"
        );
        return;
    }
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(path = %dir.display(), label, %error, "could not inspect stream folder for cleanup");
        }
        Ok(meta) if meta.file_type().is_symlink() => {
            tracing::warn!(
                path = %dir.display(),
                label,
                "removing symlinked stream storage entry without following its target"
            );
            let _removed = std::fs::remove_file(dir);
        }
        Ok(meta) if meta.file_type().is_dir() => {
            if let Err(error) = std::fs::remove_dir_all(dir) {
                tracing::warn!(path = %dir.display(), label, %error, "could not remove discarded stream storage");
            }
        }
        Ok(_) => {
            tracing::warn!(path = %dir.display(), label, "skipping unexpected non-directory in stream storage");
        }
    }
}
