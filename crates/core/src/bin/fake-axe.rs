//! A stand-in for `AXe`, the simulator input tool. It appends each call's
//! arguments as one line to `<state dir>/mergetray-fake-axe/<udid>.log` and
//! succeeds. A device whose id ends in `FAIL` refuses every call.
//!
//! `type` is slow, as the real tool's start-up is: it creates
//! `<udid>.typing` as it starts, then waits a moment before logging, so a
//! test can send something else while it runs and see which lands first.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

fn state_dir() -> PathBuf {
    std::env::var_os("MERGETRAY_FAKE_STATE_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("mergetray-fake-axe")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let udid = args
        .iter()
        .position(|arg| arg == "--udid")
        .and_then(|at| args.get(at + 1))
        .ok_or("Every command needs an explicit --udid")?;
    if udid.ends_with("FAIL") {
        writeln!(std::io::stderr(), "Error: simulator {udid} is not booted")?;
        std::process::exit(1);
    }
    let dir = state_dir();
    std::fs::create_dir_all(&dir)?;
    if args.first().map(String::as_str) == Some("type") {
        std::fs::write(dir.join(format!("{udid}.typing")), b"")?;
        std::thread::sleep(Duration::from_millis(300));
    }
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{udid}.log")))?;
    writeln!(log, "{}", args.join(" "))?;
    Ok(())
}
