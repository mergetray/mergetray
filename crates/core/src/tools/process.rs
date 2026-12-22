//! Running external programs with a timeout and captured output.

use std::ffi::OsStr;
use std::fmt;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process, kill_process_group};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use wait_timeout::ChildExt;

use crate::time::{Clock, SystemClock};

#[expect(
    clippy::disallowed_methods,
    reason = "Start subprocesses in a dedicated group"
)]
pub(crate) fn spawn_group(command: &mut Command) -> std::io::Result<Child> {
    let command = command.process_group(0);
    // Linux won't run a file that's open for writing, as a program is for a
    // moment while it's installed, or while another one starting holds a copy
    // of the descriptor that wrote it.
    for _ in 0..20 {
        match command.spawn() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                thread::sleep(Duration::from_millis(10));
            }
            started => return started,
        }
    }
    command.spawn()
}

pub(crate) fn kill_group(child: &Child) {
    let pid = Pid::from_child(child);
    if kill_process_group(pid, Signal::KILL).is_err() {
        let _killed = kill_process(pid, Signal::KILL);
    }
}

static ACTIVITY: Mutex<Vec<ToolActivity>> = Mutex::new(Vec::new());

/// Recent external programs run by the core, including background sync.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ToolActivity {
    pub tool: String,
    #[ts(type = "number")]
    pub started_at: u64,
    #[ts(type = "number")]
    pub duration_ms: u64,
    pub success: bool,
}

pub fn recent_activity() -> Vec<ToolActivity> {
    ACTIVITY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Permanent cancellation shared by an adapter and its in-flight calls.
#[derive(Debug, Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A failure to run an external tool.
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("`{program}` was cancelled")]
    Cancelled { program: String },
    #[error("`{tool}` was not found. Install it or make sure it is on your login shell's PATH.")]
    Missing { tool: &'static str },
    #[error("could not start `{program}`: {source}")]
    Spawn {
        program: String,
        source: std::io::Error,
    },
    #[error("`{program}` did not finish within {seconds} seconds")]
    Timeout { program: String, seconds: u64 },
    #[error("`{command}` failed: {stderr}")]
    Failed {
        command: String,
        code: Option<i32>,
        stderr: String,
    },
    #[error("could not read output of `{program}`: {detail}")]
    Output { program: String, detail: String },
}

/// Captured result of a finished process.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Describes one invocation of an external program.
#[derive(Debug, Clone)]
pub struct Invocation {
    program: PathBuf,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    path_env: String,
    timeout: Duration,
    stdin: Option<StdinData>,
    env: Vec<(String, Option<String>)>,
    cancellation: Option<Cancellation>,
    max_stdout: Option<usize>,
}

/// Text written to a program's standard input. It may carry a secret (such
/// as an API key kept off the command line), so it's never shown in logs.
#[derive(Clone)]
struct StdinData(String);

impl fmt::Debug for StdinData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes>", self.0.len())
    }
}

impl Invocation {
    pub fn new(program: &Path, path_env: &str) -> Self {
        Self {
            program: program.to_path_buf(),
            args: Vec::new(),
            cwd: None,
            path_env: path_env.to_owned(),
            timeout: Duration::from_secs(30),
            stdin: None,
            env: Vec::new(),
            cancellation: None,
            max_stdout: None,
        }
    }

    #[must_use]
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    #[must_use]
    pub fn cwd(mut self, cwd: &Path) -> Self {
        self.cwd = Some(cwd.to_path_buf());
        self
    }

    #[must_use]
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), Some(value.into())));
        self
    }

    #[must_use]
    pub fn env_remove(mut self, key: impl Into<String>) -> Self {
        self.env.push((key.into(), None));
        self
    }

    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[must_use]
    pub fn cancelled_by(mut self, cancellation: Cancellation) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    /// Stops the program, and fails, as soon as its standard output passes
    /// `bytes`, so output from a source that isn't trusted (an image address
    /// anyone can put in a comment) can't fill memory.
    #[must_use]
    pub const fn max_stdout(mut self, bytes: usize) -> Self {
        self.max_stdout = Some(bytes);
        self
    }

    fn check_cancelled(&self, program: &str) -> Result<(), ToolError> {
        if self
            .cancellation
            .as_ref()
            .is_some_and(Cancellation::is_cancelled)
        {
            return Err(ToolError::Cancelled {
                program: program.to_owned(),
            });
        }
        Ok(())
    }

    /// Fails once the run was cancelled or its output passed `max_stdout`.
    fn check_stopped(&self, program: &str, overflow: &AtomicBool) -> Result<(), ToolError> {
        self.check_cancelled(program)?;
        if overflow.load(Ordering::SeqCst) {
            return Err(ToolError::Output {
                program: program.to_owned(),
                detail: format!(
                    "output was larger than {} bytes",
                    self.max_stdout.unwrap_or_default()
                ),
            });
        }
        Ok(())
    }

    /// Writes `text` to the program's standard input, then closes it.
    #[must_use]
    pub fn stdin(mut self, text: impl Into<String>) -> Self {
        self.stdin = Some(StdinData(text.into()));
        self
    }

    pub(crate) fn display(&self) -> String {
        let name = self
            .program
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("program");
        std::iter::once(name.to_owned())
            .chain(self.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Runs the program and returns its output, whether or not it succeeded.
    pub fn output(&self) -> Result<CommandOutput, ToolError> {
        self.output_bytes().map(|(output, stdout)| CommandOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            ..output
        })
    }

    /// Runs the program and fails unless it exits successfully, returning
    /// its standard output as bytes, for output that isn't text (an image).
    pub fn run_bytes(&self) -> Result<Vec<u8>, ToolError> {
        let (output, stdout) = self.output_bytes()?;
        if output.success {
            Ok(stdout)
        } else {
            Err(self.failure(&output))
        }
    }

    /// The program's output, with standard output as bytes beside it rather than in it.
    fn output_bytes(&self) -> Result<(CommandOutput, Vec<u8>), ToolError> {
        let started_at = SystemClock.now().as_millis();
        let start = Instant::now();
        let result = self.output_inner();
        let activity = ToolActivity {
            tool: self
                .program
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or("program")
                .to_owned(),
            started_at: u64::try_from(started_at).unwrap_or_default(),
            duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            success: result
                .as_ref()
                .is_ok_and(|(output, _stdout)| output.success),
        };
        let mut recent = ACTIVITY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        recent.insert(0, activity);
        recent.truncate(80);
        result
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        for key in super::env::child_env_removals() {
            let _command = command.env_remove(key);
        }
        for (key, value) in &self.env {
            let _command = match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        let _command = command
            .args(&self.args)
            .env("PATH", &self.path_env)
            // Never block on an interactive prompt: the app has no terminal to answer it.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = &self.cwd {
            let _command = command.current_dir(cwd);
        }
        command
    }

    fn output_inner(&self) -> Result<(CommandOutput, Vec<u8>), ToolError> {
        let start = Instant::now();
        let program = self.display();
        self.check_cancelled(&program)?;
        let mut child = spawn_group(&mut self.command()).map_err(|source| ToolError::Spawn {
            program: program.clone(),
            source,
        })?;

        // Drain both pipes on their own threads so a large output cannot fill a
        // pipe buffer and deadlock the child while we wait on it.
        let overflow = Arc::new(AtomicBool::new(false));
        let stdout_limit = self.max_stdout.map(|limit| (limit, Arc::clone(&overflow)));
        let stdout_reader = child
            .stdout
            .take()
            .map(|pipe| spawn_reader(pipe, stdout_limit));
        let stderr_reader = child.stderr.take().map(|pipe| spawn_reader(pipe, None));
        let stdin_writer = child
            .stdin
            .take()
            .zip(self.stdin.clone())
            .map(|(mut pipe, data)| thread::spawn(move || pipe.write_all(data.0.as_bytes())));

        let status = loop {
            if let Err(error) = self.check_stopped(&program, &overflow) {
                kill_group(&child);
                let _wait = child.wait();
                return Err(error);
            }
            let remaining = self.timeout.saturating_sub(start.elapsed());
            let wait = if self.cancellation.is_some() || self.max_stdout.is_some() {
                remaining.min(Duration::from_millis(25))
            } else {
                remaining
            };
            match child.wait_timeout(wait) {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() < self.timeout => {}
                Ok(None) => {
                    kill_group(&child);
                    let _wait = child.wait();
                    return Err(ToolError::Timeout {
                        program,
                        seconds: self.timeout.as_secs(),
                    });
                }
                Err(error) => {
                    kill_group(&child);
                    let _wait = child.wait();
                    return Err(ToolError::Output {
                        program,
                        detail: error.to_string(),
                    });
                }
            }
        };

        // Descendants can keep these pipes open after the direct child exits.
        // The same deadline covers their I/O, not just the child's exit.
        while stdout_reader
            .as_ref()
            .is_some_and(|reader| !reader.is_finished())
            || stderr_reader
                .as_ref()
                .is_some_and(|reader| !reader.is_finished())
            || stdin_writer
                .as_ref()
                .is_some_and(|writer| !writer.is_finished())
        {
            if let Err(error) = self.check_stopped(&program, &overflow) {
                kill_group(&child);
                return Err(error);
            }
            if start.elapsed() >= self.timeout {
                kill_group(&child);
                return Err(ToolError::Timeout {
                    program,
                    seconds: self.timeout.as_secs(),
                });
            }
            thread::sleep(Duration::from_millis(5));
        }

        if let Some(writer) = stdin_writer {
            // A program may exit without reading all its input; that shows in its
            // output and exit status, so a broken pipe here isn't reported.
            let _written = writer.join();
        }
        let stdout = join_reader(stdout_reader, &program)?;
        // The program may have exited on its own once the reader stopped.
        self.check_stopped(&program, &overflow)?;
        let stderr = String::from_utf8_lossy(&join_reader(stderr_reader, &program)?).into_owned();
        // Text output, for failure messages, is filled in by `output`.
        Ok((
            CommandOutput {
                success: status.success(),
                code: status.code(),
                stdout: String::new(),
                stderr,
            },
            stdout,
        ))
    }

    /// Formats a non-zero [`CommandOutput`] as [`ToolError::Failed`].
    pub(crate) fn failure(&self, output: &CommandOutput) -> ToolError {
        let stderr = output.stderr.trim();
        let detail = if stderr.is_empty() {
            let stdout = output.stdout.trim();
            if stdout.is_empty() {
                output.code.map_or_else(
                    || "terminated by a signal".to_owned(),
                    |code| format!("exit status: {code}"),
                )
            } else {
                stdout.to_owned()
            }
        } else {
            stderr.to_owned()
        };
        ToolError::Failed {
            command: self.display(),
            code: output.code,
            stderr: detail,
        }
    }

    /// Runs the program and fails unless it exits successfully.
    pub fn run(&self) -> Result<CommandOutput, ToolError> {
        let output = self.output()?;
        if output.success {
            Ok(output)
        } else {
            Err(self.failure(&output))
        }
    }
}

type Reader = thread::JoinHandle<std::io::Result<Vec<u8>>>;

/// Reads a pipe to its end on its own thread. With a limit, it stops reading
/// once more than `limit` bytes arrive, drops what it read, and raises the
/// flag so the caller stops the program.
fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    limit: Option<(usize, Arc<AtomicBool>)>,
) -> Reader {
    thread::spawn(move || {
        let mut buffer = Vec::new();
        match limit {
            None => {
                let _bytes = pipe.read_to_end(&mut buffer)?;
            }
            Some((limit, overflow)) => {
                let most = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
                let _bytes = pipe.by_ref().take(most).read_to_end(&mut buffer)?;
                if buffer.len() > limit {
                    buffer = Vec::new();
                    overflow.store(true, Ordering::SeqCst);
                }
            }
        }
        Ok(buffer)
    })
}

fn join_reader(reader: Option<Reader>, program: &str) -> Result<Vec<u8>, ToolError> {
    let Some(reader) = reader else {
        return Ok(Vec::new());
    };
    let bytes = reader
        .join()
        .map_err(|_panic| ToolError::Output {
            program: program.to_owned(),
            detail: "output reader thread panicked".to_owned(),
        })?
        .map_err(|error| ToolError::Output {
            program: program.to_owned(),
            detail: error.to_string(),
        })?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::Invocation;

    #[test]
    fn a_program_that_was_just_written_starts() {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("tool");
        let mut file = std::fs::File::create(&program).unwrap();
        file.write_all(b"#!/bin/sh\necho started\n").unwrap();
        file.set_permissions(std::fs::Permissions::from_mode(0o755))
            .unwrap();
        // Still open for writing for a moment. Linux refuses to run it until it's closed.
        let closing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(file);
        });
        let output = Invocation::new(&program, "/usr/bin:/bin").run().unwrap();
        assert_eq!(output.stdout.trim(), "started");
        closing.join().unwrap();
    }

    #[test]
    fn timeout_includes_pipes_inherited_by_background_children() {
        for script in [
            "sleep 2 2>/dev/null &",
            "sleep 2 >/dev/null &",
            // Save stdin on fd 3 before `&`: POSIX sh (dash on Linux) redirects
            // fd 0 of background jobs to /dev/null before per-command redirects.
            "exec 3<&0; sleep 2 <&3 >/dev/null 2>&1 &",
        ] {
            let started = std::time::Instant::now();
            let result = Invocation::new(std::path::Path::new("/bin/sh"), "/usr/bin:/bin")
                .args(["-c", script])
                .stdin("input".repeat(100_000))
                .timeout(std::time::Duration::from_millis(50))
                .run();
            assert!(
                matches!(result, Err(super::ToolError::Timeout { .. })),
                "{result:?}"
            );
            assert!(started.elapsed() < std::time::Duration::from_secs(1));
        }
    }

    #[test]
    fn timeout_stops_a_background_child_that_kept_the_pipes_open() {
        let dir = tempfile::tempdir().unwrap();
        let result = Invocation::new(std::path::Path::new("/bin/sh"), "/usr/bin:/bin")
            .cwd(dir.path())
            .args(["-c", "(touch started; sleep 1; touch finished) &"])
            .timeout(std::time::Duration::from_millis(200))
            .run();
        assert!(matches!(result, Err(super::ToolError::Timeout { .. })));
        assert!(dir.path().join("started").exists());
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(!dir.path().join("finished").exists());
    }

    #[test]
    fn max_stdout_stops_a_program_whose_output_runs_past_it() {
        let started = std::time::Instant::now();
        let result = Invocation::new(std::path::Path::new("/bin/sh"), "/usr/bin:/bin")
            .args(["-c", "yes"])
            .max_stdout(1024)
            .timeout(std::time::Duration::from_secs(10))
            .run_bytes();
        assert!(
            matches!(result, Err(super::ToolError::Output { .. })),
            "{result:?}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(5));

        let within = Invocation::new(std::path::Path::new("/bin/sh"), "/usr/bin:/bin")
            .args(["-c", "printf 12345"])
            .max_stdout(5)
            .run_bytes()
            .unwrap();
        assert_eq!(within, b"12345");
    }

    #[test]
    fn env_and_env_remove_apply_in_call_order() {
        let removed_after_set = Invocation::new(std::path::Path::new("/bin/sh"), "/usr/bin:/bin")
            .args(["-c", "printf '%s' \"${MERGETRAY_TEST_VAR-unset}\""])
            .env("MERGETRAY_TEST_VAR", "set")
            .env_remove("MERGETRAY_TEST_VAR")
            .run()
            .unwrap();
        assert_eq!(removed_after_set.stdout, "unset");

        let set_after_remove = Invocation::new(std::path::Path::new("/bin/sh"), "/usr/bin:/bin")
            .args(["-c", "printf '%s' \"${MERGETRAY_TEST_VAR-unset}\""])
            .env_remove("MERGETRAY_TEST_VAR")
            .env("MERGETRAY_TEST_VAR", "set")
            .run()
            .unwrap();
        assert_eq!(set_after_remove.stdout, "set");
    }
}
