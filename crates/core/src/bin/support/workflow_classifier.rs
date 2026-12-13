//! One-shot Workflow classifier fixtures shared by the two CLI fakes.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

pub(super) fn run(args: &[String], required: &[&[&str]]) {
    if !required.iter().all(|sequence| {
        args.windows(sequence.len())
            .any(|window| window == *sequence)
    }) {
        fail("unexpected Workflow classifier arguments");
    }
    let Ok(input) = serde_json::from_reader::<_, Value>(std::io::stdin().lock()) else {
        fail("expected Workflow classifier JSON on stdin");
    };
    let script = input
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| entry.get(0).and_then(Value::as_str) == Some("agent_message"))
        .filter_map(|entry| entry.get(1).and_then(Value::as_str))
        .filter_map(|text| text.strip_prefix("classifier "))
        .next_back();
    let answer = match script.map(|text| text.split_once(' ').unwrap_or((text, ""))) {
        Some(("implementing", "")) => "implementing",
        Some(("fail", "")) => fail("classifier fixture failed"),
        Some(("block", path)) => {
            let marker = Path::new(path);
            if std::fs::write(marker, "").is_err() {
                fail("could not signal classifier startup");
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            while marker.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(25));
            }
            "implementing"
        }
        _ => "unknown",
    };
    let _written = writeln!(std::io::stdout().lock(), "{answer}");
}

fn fail(message: &str) -> ! {
    let _written = writeln!(std::io::stderr().lock(), "{message}");
    std::process::exit(2);
}
