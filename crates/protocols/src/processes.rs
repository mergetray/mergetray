//! The running agent process of each headless session,
//! one per session at most. A newer process for a session replaces the older
//! one; each carries a generation so a late exit can't affect its replacement.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustix::io::{Errno, retry_on_intr};
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, kill_process, kill_process_group, waitid,
};
use serde_json::Value;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mergetray_tools::process::{kill_group, spawn_group};
use mergetray_types::ids::SessionId;

/// What the registry needs to know about a supervised process.
pub trait Supervised {
    fn session_id(&self) -> SessionId;
    /// Distinguishes this process from later ones for the same session.
    fn generation(&self) -> u64;
    fn is_alive(&self) -> bool;
    /// Whether MergeTray stopped the process (rather than it exiting).
    fn was_stopped(&self) -> bool;
    /// Stops the process on purpose.
    fn stop(&self);
}

#[derive(Debug)]
pub struct Processes<P> {
    running: Mutex<HashMap<SessionId, Arc<P>>>,
    generations: AtomicU64,
}

impl<P> Default for Processes<P> {
    fn default() -> Self {
        Self {
            running: Mutex::new(HashMap::new()),
            generations: AtomicU64::new(0),
        }
    }
}

impl<P: Supervised> Processes<P> {
    pub fn next_generation(&self) -> u64 {
        self.generations
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1)
    }

    /// The session's process, if it's still running and wasn't told to stop.
    pub fn running(&self, session_id: SessionId) -> Option<Arc<P>> {
        self.running.lock().ok().and_then(|running| {
            running
                .get(&session_id)
                .filter(|process| process.is_alive() && !process.was_stopped())
                .cloned()
        })
    }

    /// Currently alive, unstopped sessions and their process generation.
    pub fn running_entries(&self) -> Vec<(SessionId, u64)> {
        self.running.lock().map_or_default(|running| {
            running
                .values()
                .filter(|process| process.is_alive() && !process.was_stopped())
                .map(|process| (process.session_id(), process.generation()))
                .collect()
        })
    }

    /// The reader can still have output to deliver after the leader exits.
    pub fn accepts_output(&self, process: &P) -> bool {
        self.running.lock().is_ok_and(|running| {
            running.get(&process.session_id()).is_some_and(|current| {
                current.generation() == process.generation() && !current.was_stopped()
            })
        })
    }

    pub fn insert(&self, process: Arc<P>) {
        if let Ok(mut running) = self.running.lock() {
            let _previous = running.insert(process.session_id(), process);
        }
    }

    /// Forgets a process that exited, unless a newer one replaced it.
    /// Returns whether it was the session's current process.
    pub fn exited(&self, process: &P) -> bool {
        let Ok(mut running) = self.running.lock() else {
            return false;
        };
        let current = running
            .get(&process.session_id())
            .is_some_and(|known| known.generation() == process.generation());
        if current {
            let _removed = running.remove(&process.session_id());
        }
        current
    }

    /// Removes ownership before stopping, so its late exit cannot affect a replacement.
    pub fn remove(&self, session_id: SessionId) {
        let process = self
            .running
            .lock()
            .ok()
            .and_then(|mut running| running.remove(&session_id));
        if let Some(process) = process {
            process.stop();
        }
    }

    /// Removes ownership before stopping, only if `generation` is still the session's process.
    pub fn remove_if_generation(&self, session_id: SessionId, generation: u64) -> bool {
        let process = self.running.lock().ok().and_then(|mut running| {
            let matches = running
                .get(&session_id)
                .is_some_and(|process| process.generation() == generation);
            matches.then(|| running.remove(&session_id)).flatten()
        });
        if let Some(process) = process {
            process.stop();
            true
        } else {
            false
        }
    }

    /// Stops the session's process, if one runs; false if none was running.
    pub fn stop(&self, session_id: SessionId) -> bool {
        match self.running(session_id) {
            Some(process) => {
                process.stop();
                true
            }
            None => false,
        }
    }

    pub fn stop_all(&self) {
        let all: Vec<Arc<P>> = self
            .running
            .lock()
            .map_or_default(|running| running.values().cloned().collect());
        for process in all {
            process.stop();
        }
    }
}

/// Launch settings shared by the headless JSONL providers.
#[derive(Debug)]
pub struct Spawn<'a> {
    pub exe: &'a Path,
    pub args: Vec<String>,
    pub cwd: Option<&'a Path>,
    pub env: Vec<(&'static str, String)>,
}

#[derive(Debug)]
pub enum Incoming {
    Message(Value),
    Closed { reason: String },
}

pub struct JsonlChild {
    stdin: Mutex<ChildStdin>,
    pid: Pid,
    child: Mutex<Option<Child>>,
    alive: AtomicBool,
    reaped: AtomicBool,
    stopped: AtomicBool,
    stderr_tail: Arc<Mutex<String>>,
    stderr_done: Mutex<mpsc::Receiver<()>>,
    name: &'static str,
}

impl std::fmt::Debug for JsonlChild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsonlChild")
            .field("name", &self.name)
            .field("alive", &self.is_alive())
            .finish_non_exhaustive()
    }
}

impl JsonlChild {
    pub fn spawn(spawn: &Spawn<'_>, name: &'static str) -> Result<(Self, ChildStdout), String> {
        let mut command = Command::new(spawn.exe);
        let _command = command
            .args(&spawn.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = spawn.cwd {
            let _command = command.current_dir(cwd);
        }
        for key in mergetray_tools::env::child_env_removals() {
            let _command = command.env_remove(key);
        }
        let _command = command.envs(spawn.env.iter().map(|(key, value)| (key, value)));
        let mut child = spawn_group(&mut command)
            .map_err(|error| format!("couldn't start {}: {error}", spawn.exe.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let tail = Arc::clone(&stderr_tail);
        let (done, stderr_done) = mpsc::channel();
        let reader = thread::Builder::new()
            .name(format!("{name}-stderr"))
            .spawn(move || {
                drain_stderr(stderr, &tail, |line| {
                    tracing::debug!(provider = name, "{line}");
                });
                let _sent = done.send(());
            });
        if let Err(error) = reader {
            kill_group(&child);
            let _waited = child.wait();
            return Err(error.to_string());
        }
        let pid = Pid::from_child(&child);
        Ok((
            Self {
                stdin: Mutex::new(stdin),
                pid,
                child: Mutex::new(Some(child)),
                alive: AtomicBool::new(true),
                reaped: AtomicBool::new(false),
                stopped: AtomicBool::new(false),
                stderr_tail,
                stderr_done: Mutex::new(stderr_done),
                name,
            },
            stdout,
        ))
    }

    pub fn listen<P: Send + Sync + 'static>(
        process: &Arc<P>,
        stdout: ChildStdout,
        child: fn(&P) -> &Self,
        handler: impl Fn(&P, Incoming) + Send + 'static,
    ) -> Result<(), String> {
        let reader = Arc::clone(process);
        let transport = child(process);
        let watcher = Arc::clone(process);
        let watching = thread::Builder::new()
            .name(format!("{}-wait", transport.name))
            .spawn(move || child(&watcher).wait_for_exit());
        let watcher = match watching {
            Ok(watcher) => watcher,
            Err(error) => {
                transport.stop();
                let _status = transport.wait_for_exit();
                return Err(error.to_string());
            }
        };
        let spawned = thread::Builder::new()
            .name(format!("{}-reader", transport.name))
            .spawn(move || child(&reader).read(stdout, watcher, |event| handler(&reader, event)));
        if let Err(error) = spawned {
            transport.stop();
            return Err(error.to_string());
        }
        Ok(())
    }

    pub fn pid(&self) -> Option<u32> {
        (!self.reaped.load(Ordering::SeqCst)).then_some(self.pid.as_raw_pid().cast_unsigned())
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn was_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn stderr(&self) -> String {
        stderr_summary(&self.stderr_tail)
    }

    pub fn write<E>(
        &self,
        message: &Value,
        io: fn(String) -> E,
        closed: fn(String) -> E,
    ) -> Result<(), E> {
        if !self.is_alive() {
            return Err(closed(self.stderr()));
        }
        let mut line = message.to_string();
        line.push('\n');
        let mut stdin = lock(&self.stdin, io)?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|error| io(error.to_string()))
    }

    pub fn stop(&self) {
        if let Ok(mut child) = self.child.lock()
            && let Some(child) = child.as_mut()
            && !self.stopped.swap(true, Ordering::SeqCst)
        {
            if let Err(error) = stop_tree(child.id()) {
                tracing::error!(%error, provider = self.name, "couldn't stop subprocesses");
            }
            kill_group(child);
        }
    }

    fn wait_for_exit(&self) -> Option<ExitStatus> {
        // Observe exit without releasing the PID. Stop and group cleanup
        // both need the leader's PID to stay reserved until reaping.
        let observed = retry_on_intr(|| {
            waitid(
                WaitId::Pid(self.pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            )
        });
        // A descendant can keep stdout open after the leader exits.
        self.alive.store(false, Ordering::SeqCst);
        let mut child = self.child.lock().ok()?;
        let mut leader = child.take()?;
        self.reaped.store(true, Ordering::SeqCst);
        let status = observed.map_err(std::io::Error::from).and_then(|_| {
            if !self.was_stopped() {
                let _killed = kill_process_group(self.pid, Signal::KILL);
            }
            leader.wait()
        });
        match status {
            Ok(status) => Some(status),
            Err(error) => {
                tracing::error!(%error, provider = self.name, "couldn't check child process");
                None
            }
        }
    }

    fn read(
        &self,
        stdout: ChildStdout,
        watcher: thread::JoinHandle<Option<ExitStatus>>,
        handler: impl Fn(Incoming),
    ) {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        while reader
            .read_until(b'\n', &mut line)
            .is_ok_and(|len| len != 0)
        {
            let text = String::from_utf8_lossy(&line);
            if !text.trim().is_empty() {
                match serde_json::from_str(&text) {
                    Ok(message) => handler(Incoming::Message(message)),
                    Err(error) => {
                        tracing::warn!(%error, provider = self.name, "ignoring unparseable line");
                    }
                }
            }
            line.clear();
        }
        self.alive.store(false, Ordering::SeqCst);
        let status = watcher.join().ok().flatten();
        if let Ok(drained) = self.stderr_done.lock() {
            let _closed = drained.recv_timeout(Duration::from_millis(500));
        }
        let mut reason = self.stderr();
        if reason.is_empty()
            && let Some(code) = status.and_then(|status| status.code())
            && code != 0
        {
            reason = format!("exit code {code}");
        }
        handler(Incoming::Closed { reason });
    }
}

/// Freeze each parent before discovering its children, so no command can spawn
/// more work while we stop the tree. Agents' shells can have their own process
/// groups, so killing only Claude's group would leave those commands running.
pub fn stop_tree(pid: u32) -> std::io::Result<()> {
    let Some(target) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return Ok(());
    };
    match kill_process(target, Signal::STOP) {
        Ok(()) => {}
        Err(Errno::SRCH | Errno::PERM) => {
            // The process may have exited before it could be frozen.
            return Ok(());
        }
        Err(error) => return Err(std::io::Error::from(error)),
    }
    let descendants = child_pids(pid).and_then(|children| {
        let mut first_error = None;
        for child in children {
            if let Err(error) = stop_tree(child) {
                let _first = first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    });
    // Even a failed child lookup must not leave this process frozen.
    let killed = match kill_process(target, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(error) => Err(std::io::Error::from(error)),
    };
    descendants?;
    killed
}

#[cfg(target_os = "macos")]
fn child_pids(pid: u32) -> std::io::Result<Vec<u32>> {
    // Darwin can return zero children without changing the thread's errno.
    errno::set_errno(errno::Errno(0));
    libproc::processes::pids_by_type(libproc::processes::ProcFilter::ByParentProcess { ppid: pid })
}

#[cfg(target_os = "linux")]
fn child_pids(pid: u32) -> std::io::Result<Vec<u32>> {
    let mut children = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let Ok(entry) = entry else {
            continue;
        };
        let Some(candidate) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        if parse_proc_stat_ppid(&stat) == Some(pid) {
            children.push(candidate);
        }
    }
    Ok(children)
}

/// Extracts the parent PID (field 4) from Linux `/proc/<pid>/stat`.
#[cfg(any(target_os = "linux", test))]
fn parse_proc_stat_ppid(stat: &str) -> Option<u32> {
    let (_, rest) = stat.rsplit_once(')')?;
    let mut fields = rest.split_ascii_whitespace();
    let _state = fields.next()?;
    fields.next()?.parse().ok()
}

const STDERR_TAIL_BYTES: usize = 4096;

/// Locks a mutex, reporting a poisoned one as `poisoned("internal lock poisoned")`.
pub fn lock<T, E>(mutex: &Mutex<T>, poisoned: fn(String) -> E) -> Result<MutexGuard<'_, T>, E> {
    mutex
        .lock()
        .map_err(|_poisoned| poisoned("internal lock poisoned".to_owned()))
}

/// The last non-empty line of a kept stderr tail, which usually says why a process stopped.
fn stderr_summary(tail: &Mutex<String>) -> String {
    tail.lock().map_or_default(|tail| {
        tail.lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .trim()
            .to_owned()
    })
}

/// Reads stderr to its end, logging each line and keeping the last [`STDERR_TAIL_BYTES`].
fn drain_stderr(stderr: impl Read, tail: &Mutex<String>, log: impl Fn(&str)) {
    let mut reader = BufReader::new(stderr);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let Ok(read) = reader.read_until(b'\n', &mut bytes) else {
            break;
        };
        if read == 0 {
            break;
        }
        while matches!(bytes.last(), Some(b'\n' | b'\r')) {
            let _newline = bytes.pop();
        }
        let line = String::from_utf8_lossy(&bytes);
        log(&line);
        if let Ok(mut tail) = tail.lock() {
            tail.push_str(&line);
            tail.push('\n');
            if tail.len() > STDERR_TAIL_BYTES {
                let cut = tail.len() - STDERR_TAIL_BYTES;
                let cut = (cut..tail.len())
                    .find(|index| tail.is_char_boundary(*index))
                    .unwrap_or(tail.len());
                tail.replace_range(..cut, "");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestProcess(SessionId, u64, JsonlChild);

    impl Supervised for TestProcess {
        fn session_id(&self) -> SessionId {
            self.0
        }

        fn generation(&self) -> u64 {
            self.1
        }

        fn is_alive(&self) -> bool {
            self.2.is_alive()
        }

        fn was_stopped(&self) -> bool {
            self.2.was_stopped()
        }

        fn stop(&self) {
            self.2.stop();
        }
    }

    fn exiting_child() -> (JsonlChild, ChildStdout) {
        JsonlChild::spawn(
            &Spawn {
                exe: Path::new("/bin/sh"),
                args: vec!["-c".to_owned(), "exit 0".to_owned()],
                cwd: None,
                env: Vec::new(),
            },
            "test",
        )
        .unwrap()
    }

    fn sleeping_child() -> (JsonlChild, ChildStdout) {
        JsonlChild::spawn(
            &Spawn {
                exe: Path::new("/bin/sh"),
                args: vec!["-c".to_owned(), "sleep 30".to_owned()],
                cwd: None,
                env: Vec::new(),
            },
            "test",
        )
        .unwrap()
    }

    #[test]
    fn exited_leader_is_unavailable_before_the_reader_finishes() {
        let (child, _stdout) = exiting_child();
        let id = SessionId::generate();
        let process = Arc::new(TestProcess(id, 1, child));
        let registry = Processes::default();
        registry.insert(Arc::clone(&process));
        assert!(registry.running(id).is_some());
        assert!(process.2.wait_for_exit().unwrap().success());
        assert!(registry.running(id).is_none());
    }

    #[test]
    fn stopping_after_exit_preserves_natural_exit() {
        let (child, _stdout) = exiting_child();
        assert!(child.wait_for_exit().unwrap().success());
        child.stop();
        assert!(!child.was_stopped());
        assert!(child.pid().is_none());
    }

    #[test]
    fn remove_if_generation_only_stops_matching_generation_and_lists_running_entries() {
        let id = SessionId::generate();
        let registry = Processes::default();
        let (first_child, _first_out) = sleeping_child();
        let first = Arc::new(TestProcess(id, 1, first_child));
        registry.insert(Arc::clone(&first));
        assert_eq!(registry.running_entries(), vec![(id, 1)]);

        let (second_child, _second_out) = sleeping_child();
        let second = Arc::new(TestProcess(id, 2, second_child));
        registry.insert(Arc::clone(&second));
        assert_eq!(registry.running_entries(), vec![(id, 2)]);

        // A stale generation snapshot cannot remove or stop the newer replacement.
        assert!(!registry.remove_if_generation(id, 1));
        assert!(!second.was_stopped());
        assert!(registry.running(id).is_some());

        // Matching the current generation removes ownership and stops the process.
        assert!(registry.remove_if_generation(id, 2));
        assert!(second.was_stopped());
        assert!(registry.running(id).is_none());
        assert!(registry.running_entries().is_empty());

        first.stop();
        let _first_status = first.2.wait_for_exit();
        let _second_status = second.2.wait_for_exit();
    }

    #[test]
    fn parse_proc_stat_ppid_handles_spaces_and_parentheses_in_comm() {
        assert_eq!(
            parse_proc_stat_ppid("1234 (sleep) S 567 1234 567 0 -1\n"),
            Some(567)
        );
        assert_eq!(
            parse_proc_stat_ppid("1234 (my (weird) proc) S 890 1234 890 0 -1\n"),
            Some(890)
        );
        assert_eq!(parse_proc_stat_ppid("1234 (broken"), None);
        assert_eq!(parse_proc_stat_ppid("1234 (short) S"), None);
        assert_eq!(parse_proc_stat_ppid("1234 (bad) S not_a_pid"), None);
    }

    #[test]
    fn stop_tree_terminates_descendant_processes() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let tmp_file = dir.path().join("child.pid.tmp");
        let script = format!(
            "sleep 30 & echo $! > '{}' && mv '{}' '{}' && wait",
            tmp_file.display(),
            tmp_file.display(),
            pid_file.display(),
        );
        let mut command = Command::new("/bin/sh");
        let _command = command
            .args(["-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut parent = spawn_group(&mut command).unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let child_pid = loop {
            if let Ok(text) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = text.trim().parse::<i32>()
                && let Some(pid) = Pid::from_raw(pid)
            {
                break pid;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for child pid file"
            );
            thread::sleep(Duration::from_millis(20));
        };

        assert!(rustix::process::test_kill_process(child_pid).is_ok());
        stop_tree(parent.id()).unwrap();
        let _status = parent.wait().unwrap();

        let exit_deadline = std::time::Instant::now() + Duration::from_secs(5);
        while rustix::process::test_kill_process(child_pid).is_ok() {
            assert!(
                std::time::Instant::now() < exit_deadline,
                "descendant process {child_pid:?} survived stop_tree"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}
