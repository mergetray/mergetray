//! The open-file limit, and how many files a process has open.
//!
//! macOS starts apps opened from Finder with a soft limit of 256 open files,
//! and every tool MergeTray runs inherits it. Codex holds dozens of files per
//! loaded thread; at the limit, every command it runs fails with "Too many
//! open files".

#[cfg(target_os = "macos")]
use libproc::bsd_info::BSDInfo;
#[cfg(target_os = "macos")]
use libproc::file_info::ListFDs;
#[cfg(target_os = "macos")]
use libproc::proc_pid::{listpidinfo, pidinfo};
use rlimit::Resource;

/// The soft limit MergeTray asks for: macOS's `OPEN_MAX`, which is also
/// what many tools assume as a ceiling.
const WANTED_OPEN_FILES: u64 = 10_240;

/// Raises this process's soft open-file limit, up to what the system allows.
/// Call it once at startup, before starting any tools, so they inherit it.
pub fn raise_open_file_limit() {
    match rlimit::increase_nofile_limit(WANTED_OPEN_FILES) {
        Ok(limit) => tracing::info!(limit, "open-file limit"),
        Err(error) => tracing::warn!(%error, "couldn't raise the open-file limit"),
    }
}

/// This process's soft open-file limit, which the tools it starts inherit.
/// An unlimited one reads as `u32::MAX`.
#[must_use]
pub fn open_file_limit() -> Option<u32> {
    let limit = Resource::NOFILE.get_soft().ok()?;
    Some(u32::try_from(limit).unwrap_or(u32::MAX))
}

/// How many files, pipes, and sockets a process has open, when the system says.
#[must_use]
pub fn open_files(pid: u32) -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        let pid = i32::try_from(pid).ok()?;
        let info = pidinfo::<BSDInfo>(pid, 0).ok()?;
        let table = usize::try_from(info.pbi_nfiles).ok()?;
        let files = listpidinfo::<ListFDs>(pid, table).ok()?;
        u32::try_from(files.len()).ok()
    }
    #[cfg(target_os = "linux")]
    {
        let entries = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
        let count = entries.filter_map(Result::ok).count();
        u32::try_from(count).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_file_limit_and_count_report_current_process() {
        let limit = open_file_limit().unwrap();
        assert!(limit > 0);
        let count = open_files(std::process::id()).unwrap();
        assert!(count > 0);
        assert_eq!(open_files(u32::MAX), None);
    }
}
