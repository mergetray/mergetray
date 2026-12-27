use super::*;
use mergetray_core::settings::{Settings, UpdateChannel};
use mergetray_core::updates::{AppUpdater, UpdateInfo, UpdatePhase};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug, Default)]
pub(super) struct FakeUpdater {
    pub(super) checks: AtomicUsize,
    check_fail: AtomicBool,
    pub(super) check_blocked: AtomicBool,
    newer: AtomicBool,
    fail: AtomicBool,
    missing: AtomicBool,
    installed: AtomicBool,
    restarted: AtomicBool,
    downloading: AtomicBool,
    release: AtomicBool,
}

impl AppUpdater for FakeUpdater {
    fn cancel_pending(&self) {
        self.check_blocked.store(false, Ordering::SeqCst);
    }

    fn current_version(&self) -> String {
        "0.1.0".to_owned()
    }
    fn check(&self, channel: UpdateChannel) -> Result<Option<UpdateInfo>, CoreError> {
        let _previous = self.checks.fetch_add(1, Ordering::SeqCst);
        while self.check_blocked.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        if self.check_fail.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("Feed unavailable".to_owned()));
        }
        if channel == UpdateChannel::Preview {
            return Ok(Some(UpdateInfo {
                version: "0.2.1-preview.4".to_owned(),
                notes: None,
            }));
        }
        Ok(Some(UpdateInfo {
            version: if self.newer.load(Ordering::SeqCst) {
                "0.3.0"
            } else {
                "0.2.0"
            }
            .to_owned(),
            notes: Some("Local experiment".to_owned()),
        }))
    }
    fn download(&self, progress: &dyn Fn(usize, Option<u64>)) -> Result<Vec<u8>, CoreError> {
        self.downloading.store(true, Ordering::SeqCst);
        progress(7, Some(10));
        while !self.release.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        if self.missing.load(Ordering::SeqCst) {
            return Err(CoreError::UpdateDownloadNotFound);
        }
        if self.fail.load(Ordering::SeqCst) {
            return Err(CoreError::Invalid("invalid signature".to_owned()));
        }
        Ok(vec![1])
    }
    fn install(&self, _bytes: &[u8]) -> Result<(), CoreError> {
        self.installed.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn restart(&self) {
        self.restarted.store(true, Ordering::SeqCst);
    }
}

fn with_updater() -> (Harness, Arc<FakeUpdater>) {
    let mut h = harness();
    let updater = Arc::new(FakeUpdater::default());
    h.core = Arc::new(
        Core::open_in_memory(CoreDeps {
            updater: Some(updater.clone()),
            ..deps(h.github.clone(), h.clock.clone(), h.worktrees.path())
        })
        .unwrap(),
    );
    (h, updater)
}

#[test]
fn background_update_checks_are_scheduled_without_human_action_logs() {
    let unconfigured = harness();
    unconfigured.core.poll_app_updates().unwrap();
    assert!(unconfigured.core.action_log(10).unwrap().is_empty());

    let (h, updater) = with_updater();
    h.core.poll_app_updates().unwrap();
    assert_eq!(
        h.core.update_status().unwrap().phase,
        UpdatePhase::Available
    );
    assert_eq!(updater.checks.load(Ordering::SeqCst), 1);
    h.core.poll_app_updates().unwrap();
    h.clock.advance_millis(30 * 60_000 - 1);
    h.core.poll_app_updates().unwrap();
    assert_eq!(updater.checks.load(Ordering::SeqCst), 1);
    h.clock.advance_millis(1);
    h.core.poll_app_updates().unwrap();
    assert_eq!(updater.checks.load(Ordering::SeqCst), 2);
    assert!(h.core.action_log(10).unwrap().is_empty());

    h.clock.advance_millis(60_000);
    let _checked = h.dispatch(Action::CheckForUpdates).unwrap();
    h.clock.advance_millis(29 * 60_000);
    h.core.poll_app_updates().unwrap();
    assert_eq!(updater.checks.load(Ordering::SeqCst), 3);
    updater.check_fail.store(true, Ordering::SeqCst);
    h.clock.advance_millis(60_000);
    updater.check_blocked.store(true, Ordering::SeqCst);
    let core = h.core.clone();
    let check = std::thread::spawn(move || core.poll_app_updates());
    wait_until("feed check", || updater.checks.load(Ordering::SeqCst) == 4);
    let checking = h.core.update_status().unwrap();
    updater.check_blocked.store(false, Ordering::SeqCst);
    assert!(check.join().unwrap().is_err());
    assert_eq!(checking.phase, UpdatePhase::Checking);
    assert_eq!(checking.update.unwrap().version, "0.2.0");
    let status = h.core.update_status().unwrap();
    assert_eq!(status.phase, UpdatePhase::Failed);
    assert_eq!(status.error.as_deref(), Some("Feed unavailable"));
    assert_eq!(status.update.unwrap().version, "0.2.0");
    h.core.poll_app_updates().unwrap();
    assert_eq!(updater.checks.load(Ordering::SeqCst), 4);
    updater.check_fail.store(false, Ordering::SeqCst);
    h.clock.advance_millis(30 * 60_000);
    h.core.poll_app_updates().unwrap();
    assert_eq!(
        h.core.update_status().unwrap().phase,
        UpdatePhase::Available
    );
    let log = h.core.action_log(10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].kind, "check_for_updates");
    assert_eq!(log[0].actor, ActorKind::Human);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

fn choose_channel(h: &Harness, update_channel: UpdateChannel) {
    let settings = h.core.settings().unwrap();
    let _saved = h
        .dispatch(Action::SetSettings {
            settings: Settings {
                update_channel,
                ..settings
            },
        })
        .unwrap();
}

#[test]
fn changing_the_channel_drops_the_old_update_and_checks_the_new_feed() {
    let (h, updater) = with_updater();
    assert_eq!(
        h.core.settings().unwrap().update_channel,
        UpdateChannel::Stable
    );
    h.core.poll_app_updates().unwrap();
    let status = h.core.update_status().unwrap();
    assert_eq!(status.update.unwrap().version, "0.2.0");

    choose_channel(&h, UpdateChannel::Preview);
    let status = h.core.update_status().unwrap();
    assert_eq!(status.update, None);
    assert_eq!(status.phase, UpdatePhase::Idle);
    let refused = h
        .dispatch(Action::UpdateAndRestart {
            version: "0.2.0".to_owned(),
        })
        .unwrap_err();
    assert!(refused.to_string().contains("Check for updates"));

    // Due at once, not 30 minutes after the other channel's check.
    h.core.poll_app_updates().unwrap();
    assert_eq!(updater.checks.load(Ordering::SeqCst), 2);
    let status = h.core.update_status().unwrap();
    assert_eq!(status.update.unwrap().version, "0.2.1-preview.4");

    // Saving other settings keeps what the check found.
    choose_channel(&h, UpdateChannel::Preview);
    assert!(h.core.update_status().unwrap().update.is_some());
}

#[test]
fn a_check_that_outlives_its_channel_is_discarded() {
    let (h, updater) = with_updater();
    updater.check_blocked.store(true, Ordering::SeqCst);
    let core = h.core.clone();
    let check = std::thread::spawn(move || core.poll_app_updates());
    wait_until("feed check", || updater.checks.load(Ordering::SeqCst) == 1);
    choose_channel(&h, UpdateChannel::Preview);
    updater.check_blocked.store(false, Ordering::SeqCst);
    check.join().unwrap().unwrap();
    let status = h.core.update_status().unwrap();
    assert_eq!(status.update, None);
    assert_eq!(status.phase, UpdatePhase::Idle);

    h.core.poll_app_updates().unwrap();
    let status = h.core.update_status().unwrap();
    assert_eq!(status.update.unwrap().version, "0.2.1-preview.4");
}

#[test]
fn replacement_interrupts_terminals_and_active_agents() {
    let (h, updater) = with_updater();
    let _checked = h.dispatch(Action::CheckForUpdates).unwrap();
    let fixture = h.register_clone("updater");
    let stream = h.create("Keep my work", Some(fixture.repository), None);
    let _terminal = match h
        .dispatch(Action::OpenTerminal {
            stream_id: stream,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    {
        ActionOutcome::TerminalOpened { terminal, .. } => terminal.id,
        other => panic!("{other:?}"),
    };
    let session = match h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            provider: mergetray_core::sessions::SessionProvider::ClaudeCode,
            stream_id: stream,
            prompt: "hang".to_owned(),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => session,
        other => panic!("{other:?}"),
    };
    let status = h.core.update_status().unwrap();
    assert_eq!(status.running_terminals, 1);
    assert_eq!(status.running_streams, 1);
    updater.release.store(true, Ordering::SeqCst);
    let _updated = h
        .dispatch(Action::UpdateAndRestart {
            version: "0.2.0".to_owned(),
        })
        .unwrap();
    assert!(
        !h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .state
            .is_active()
    );
    assert!(h.core.running_terminals().unwrap().is_empty());
    assert!(updater.installed.load(Ordering::SeqCst));
    assert!(updater.restarted.load(Ordering::SeqCst));
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Succeeded
    );
}

#[test]
fn failed_download_blocks_new_actions_then_restores_admission_and_can_retry() {
    let (h, updater) = with_updater();
    let _checked = h.dispatch(Action::CheckForUpdates).unwrap();
    let fixture = h.register_clone("update-admission");
    let workflow_id = workflows::scheduled(&h, fixture.repository, vec![]);
    updater.fail.store(true, Ordering::SeqCst);
    let core = h.core.clone();
    let worker = std::thread::spawn(move || {
        core.dispatch(
            Actor::Human,
            Action::UpdateAndRestart {
                version: "0.2.0".to_owned(),
            },
        )
    });
    wait_until("download", || updater.downloading.load(Ordering::SeqCst));
    h.clock.advance_millis(30 * 60_000);
    h.core.poll_app_updates().unwrap();
    assert_eq!(updater.checks.load(Ordering::SeqCst), 1);
    let status = h.core.update_status().unwrap();
    assert_eq!(status.phase, UpdatePhase::Downloading);
    assert_eq!(status.downloaded_bytes, 7);
    assert!(
        h.dispatch(Action::CreateStream {
            title: "Race".to_owned(),
            intent: String::new(),
            repository_id: None,
            parent_id: None,
            source: None,
            local_checkout: false,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .is_err()
    );
    assert!(
        h.core
            .dispatch(Actor::Automation, Action::AdmitWorkflowRun { workflow_id })
            .unwrap_err()
            .to_string()
            .contains("update")
    );
    assert!(h.core.workflow(workflow_id).unwrap().runs.is_empty());
    updater.release.store(true, Ordering::SeqCst);
    assert!(
        worker
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("invalid signature")
    );
    assert!(!updater.installed.load(Ordering::SeqCst));
    assert!(!updater.restarted.load(Ordering::SeqCst));
    let status = h.core.update_status().unwrap();
    assert_eq!(status.phase, UpdatePhase::Failed);
    assert_eq!(status.error.as_deref(), Some("invalid signature"));
    let _stream = h.create("Recovered", None, None);
    updater.fail.store(false, Ordering::SeqCst);
    let _updated = h
        .dispatch(Action::UpdateAndRestart {
            version: "0.2.0".to_owned(),
        })
        .unwrap();
    assert!(updater.installed.load(Ordering::SeqCst));
    assert!(updater.restarted.load(Ordering::SeqCst));
    assert!(h.core.is_stopping());
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "update_and_restart");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}
