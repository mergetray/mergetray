//! Hardened local Unix socket binding, peer authentication, and concurrency limiting.

use std::fs::{DirBuilder, Permissions};
use std::io::{self, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{Incoming, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Maximum `sun_path` length with room for the trailing NUL on macOS (104 bytes).
const MAX_STAGED_SOCKET_BYTES: usize = 102;

/// Bounds how many worker threads a local server can run at once.
#[derive(Debug, Clone)]
pub struct ConnectionLimiter {
    active: Arc<AtomicUsize>,
    max: usize,
}

impl ConnectionLimiter {
    pub fn new(max: usize) -> Self {
        Self {
            active: Arc::new(AtomicUsize::new(0)),
            max,
        }
    }

    /// Acquires one concurrency slot, or returns `None` when already at the cap.
    pub fn try_acquire(&self) -> Option<ConnectionPermit> {
        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < self.max).then_some(current + 1)
            })
            .ok()
            .map(|_| ConnectionPermit {
                active: Arc::clone(&self.active),
            })
    }
}

/// RAII token holding one slot in a [`ConnectionLimiter`].
#[derive(Debug)]
pub struct ConnectionPermit {
    active: Arc<AtomicUsize>,
}

impl Drop for ConnectionPermit {
    fn drop(&mut self) {
        let _previous = self.active.fetch_sub(1, Ordering::Release);
    }
}

/// Verifies that the peer on a connected Unix stream has the same effective UID
/// as this process.
pub fn verify_same_user(stream: &UnixStream) -> io::Result<()> {
    let peer = peer_uid(stream)?;
    let expected = nix::unistd::geteuid().as_raw();
    check_uid_match(peer, expected)
}

fn check_uid_match(peer_uid: u32, expected_uid: u32) -> io::Result<()> {
    if peer_uid == expected_uid {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Rejecting Unix socket peer UID {peer_uid}; expected UID {expected_uid}."),
        ))
    }
}

fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    #[cfg(target_os = "macos")]
    {
        let (uid, _gid) = nix::unistd::getpeereid(stream).map_err(io::Error::from)?;
        Ok(uid.as_raw())
    }
    #[cfg(target_os = "linux")]
    {
        let creds =
            nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::PeerCredentials)
                .map_err(io::Error::from)?;
        Ok(creds.uid())
    }
}

/// Identity of a bound socket file so teardown only unlinks what this instance created.
#[derive(Debug, Clone)]
pub struct SocketGuard {
    path: PathBuf,
    dev: u64,
    ino: u64,
}

impl SocketGuard {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the socket path only if it is still the same socket inode this
    /// instance bound.
    pub fn remove_if_owned(&self) {
        if let Ok(meta) = std::fs::symlink_metadata(&self.path)
            && meta.file_type().is_socket()
            && meta.dev() == self.dev
            && meta.ino() == self.ino
        {
            let _removed = std::fs::remove_file(&self.path);
        }
    }
}

/// A Unix domain socket listener bound without a bind-order permission race and
/// without clobbering a live instance or non-socket file.
#[derive(Debug)]
pub struct BoundUnixListener {
    listener: UnixListener,
    guard: SocketGuard,
}

impl BoundUnixListener {
    /// Binds a `0600` Unix domain socket at `path`.
    ///
    /// Refuses to unlink non-sockets (including symlinks) or live sockets,
    /// cleans up stale (`ConnectionRefused`) sockets, and publishes the new
    /// socket with `0600` permissions already applied.
    pub fn bind(path: PathBuf) -> io::Result<Self> {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Socket path has no parent directory: {}", path.display()),
            )
        })?;
        ensure_parent_exists(parent)?;
        reclaim_stale_socket(&path)?;

        let stage = tempfile::Builder::new()
            .prefix(".s")
            .rand_bytes(4)
            .tempdir_in(parent)?;
        let staged = stage.path().join("s");
        let (listener, meta) = if staged.as_os_str().as_encoded_bytes().len()
            <= MAX_STAGED_SOCKET_BYTES
        {
            let listener = UnixListener::bind(&staged)?;
            std::fs::set_permissions(&staged, Permissions::from_mode(0o600))?;
            let meta = std::fs::symlink_metadata(&staged)?;
            match std::fs::hard_link(&staged, &path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!(
                            "Socket {} is already in use by another instance.",
                            path.display()
                        ),
                    ));
                }
                Err(error) => return Err(error),
            }
            drop(stage);
            (listener, meta)
        } else {
            drop(stage);
            // Fall back to direct bind only when the parent directory itself
            // prevents any other user from traversing into it during bind.
            let parent_meta = std::fs::metadata(parent)?;
            let my_uid = nix::unistd::geteuid().as_raw();
            if parent_meta.uid() != my_uid || parent_meta.permissions().mode() & 0o077 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "Parent directory {} must be owned by the current user with 0700 permissions.",
                        parent.display()
                    ),
                ));
            }
            let listener = UnixListener::bind(&path)?;
            if let Err(error) = std::fs::set_permissions(&path, Permissions::from_mode(0o600)) {
                let _removed = std::fs::remove_file(&path);
                return Err(error);
            }
            let meta = std::fs::symlink_metadata(&path)?;
            (listener, meta)
        };

        let guard = SocketGuard {
            path,
            dev: meta.dev(),
            ino: meta.ino(),
        };
        Ok(Self { listener, guard })
    }

    pub fn incoming(&self) -> Incoming<'_> {
        self.listener.incoming()
    }

    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.listener.set_nonblocking(nonblocking)
    }

    pub fn accept(&self) -> io::Result<UnixStream> {
        self.listener.accept().map(|(stream, _addr)| stream)
    }

    pub fn socket_guard(&self) -> SocketGuard {
        self.guard.clone()
    }
}

impl AsFd for BoundUnixListener {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.listener.as_fd()
    }
}

/// Sends a best-effort busy reply without blocking the accept loop, then closes.
pub fn reject_busy(mut stream: UnixStream, reply: &[u8]) {
    let _nonblocking = stream.set_nonblocking(true);
    let _written = stream.write_all(reply);
    let _closed = stream.shutdown(Shutdown::Both);
}

fn ensure_parent_exists(parent: &Path) -> io::Result<()> {
    match std::fs::metadata(parent) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a directory.", parent.display()),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirBuilder::new()
            .recursive(true)
            .mode(crate::fs_security::DIR_MODE)
            .create(parent),
        Err(error) => Err(error),
    }
}

fn reclaim_stale_socket(path: &Path) -> io::Result<()> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("Refusing to replace non-socket at {}.", path.display()),
        ));
    }
    match UnixStream::connect(path) {
        Ok(_live) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!(
                "Socket {} is already in use by another instance.",
                path.display()
            ),
        )),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!(
                "Socket {} is already in use by another instance.",
                path.display()
            ),
        )),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(remove_err) if remove_err.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(remove_err) => Err(remove_err),
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_uid_verification_accepts_same_user_and_rejects_mismatch() {
        let (a, b) = UnixStream::pair().unwrap();
        verify_same_user(&a).unwrap();
        verify_same_user(&b).unwrap();

        let my_uid = nix::unistd::geteuid().as_raw();
        let other_uid = my_uid.wrapping_add(1);
        let err = check_uid_match(other_uid, my_uid).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn connection_limiter_caps_and_releases_slots() {
        let limiter = ConnectionLimiter::new(2);
        let p1 = limiter.try_acquire().unwrap();
        let p2 = limiter.try_acquire().unwrap();
        assert!(limiter.try_acquire().is_none());
        drop(p1);
        let p3 = limiter.try_acquire().unwrap();
        assert!(limiter.try_acquire().is_none());
        drop(p2);
        drop(p3);
        assert!(limiter.try_acquire().is_some());
    }

    #[test]
    fn socket_guard_only_removes_its_own_inode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("owned.sock");
        let first = BoundUnixListener::bind(path.clone()).unwrap();
        let guard = first.socket_guard();
        assert_eq!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        drop(first);

        // Simulate a replacement socket at the same path. Keep the old socket
        // entry allocated (via rename) so Linux filesystems cannot immediately
        // recycle its freed inode number for the replacement socket.
        std::fs::rename(&path, dir.path().join("replaced.sock")).unwrap();
        let second = BoundUnixListener::bind(path.clone()).unwrap();
        let second_guard = second.socket_guard();
        assert_ne!((guard.dev, guard.ino), (second_guard.dev, second_guard.ino));

        // The first guard must not remove the second listener's socket.
        guard.remove_if_owned();
        assert!(path.exists());

        drop(second);
        second_guard.remove_if_owned();
        assert!(!path.exists());
    }

    #[test]
    fn long_path_fallback_requires_private_parent_and_binds_0600_socket() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let target_parent_len = MAX_STAGED_SOCKET_BYTES - 6;
        let mut parent = dir.path().to_path_buf();
        while parent.as_os_str().as_encoded_bytes().len() + 1 < target_parent_len {
            let remaining = target_parent_len - parent.as_os_str().as_encoded_bytes().len() - 1;
            let seg_len = remaining.min(16);
            parent.push("a".repeat(seg_len));
        }
        std::fs::create_dir_all(&parent).unwrap();
        let socket = parent.join("s");
        assert!(
            parent.join(".s1234/s").as_os_str().as_encoded_bytes().len() > MAX_STAGED_SOCKET_BYTES
        );
        assert!(socket.as_os_str().as_encoded_bytes().len() <= MAX_STAGED_SOCKET_BYTES);

        std::fs::set_permissions(&parent, Permissions::from_mode(0o755)).unwrap();
        let err = BoundUnixListener::bind(socket.clone()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        std::fs::set_permissions(&parent, Permissions::from_mode(0o700)).unwrap();
        let listener = BoundUnixListener::bind(socket.clone()).unwrap();
        let guard = listener.socket_guard();
        assert_eq!(
            std::fs::symlink_metadata(&socket)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        drop(listener);
        guard.remove_if_owned();
        assert!(!socket.exists());
    }
}
