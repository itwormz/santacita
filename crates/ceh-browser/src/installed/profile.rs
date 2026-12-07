//! Ownership markers and exclusive leases for application-managed browser profiles.
use crate::start_error::BrowserStartError;
use std::{fs::{self, File, OpenOptions}, path::{Path, PathBuf}};
#[cfg(unix)]
use std::process::Stdio;

/// The program running as `pid`, lowercased; `None` when it cannot be read (no such process, or `ps` failed).
#[cfg(unix)]
fn process_name(pid: u32) -> Option<String> {
    let output = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&output.stdout).trim().to_lowercase();
    (output.status.success() && !name.is_empty()).then_some(name)
}
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
enum Liveness {
    Dead,
    Alive,
    Unknown,
}
/// Whether process `pid` exists, asked of the system itself (signal 0 delivers nothing): a process of another user
/// is alive too; anything the system does not answer plainly is unknown.
#[cfg(unix)]
fn process_liveness(pid: u32) -> Liveness {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return Liveness::Unknown };
    if pid <= 0 {
        // 0 and negative numbers name process groups, not one process.
        return Liveness::Unknown;
    }
    // SAFETY: signal 0 only checks that the process exists and may be signalled; nothing is sent.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return Liveness::Alive;
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::ESRCH) => Liveness::Dead,
        Some(libc::EPERM) => Liveness::Alive,
        _ => Liveness::Unknown,
    }
}
/// Whether `pid` is a live browser of one of `names`. A lock left by a browser that is gone, whose number now belongs
/// to another program, does not make the profile busy. A process that cannot be identified does: a profile it may
/// use is never reset.
#[cfg(unix)]
fn browser_process(pid: u32, names: &[&str]) -> bool {
    if process_liveness(pid) == Liveness::Dead {
        return false;
    }
    let Some(name) = process_name(pid) else { return true };
    let browser = browser_name_matches(&name, names);
    if browser {
        // The report of the refused start names the program that held the profile (its file name only).
        BUSY_HOLDER.with(|holder| *holder.borrow_mut() = Some(name.rsplit('/').next().unwrap_or(&name).to_owned()));
    }
    browser
}
thread_local! {
    static BUSY_HOLDER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
/// The program that held the profile of the last start refused on this thread as busy, once.
pub fn take_busy_holder() -> Option<String> {
    BUSY_HOLDER.with(|holder| holder.borrow_mut().take())
}
#[cfg(any(unix, test))]
fn browser_name_matches(name: &str, names: &[&str]) -> bool {
    let program = name.rsplit('/').next().unwrap_or(name);
    names.iter().any(|browser| program.contains(browser))
}
/// Which browser an owned profile directory belongs to; the directory name and marker differ so a profile of one
/// browser is never opened by another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileKind {
    Firefox,
    Chrome,
    Brave,
    Edge,
    Chromium,
}
impl ProfileKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Firefox => "firefox",
            Self::Chrome => "chrome",
            Self::Brave => "brave",
            Self::Edge => "edge",
            Self::Chromium => "chromium",
        }
    }
    fn marker(self) -> &'static [u8] {
        match self {
            Self::Firefox => b"CEH Firefox profile v1\n",
            Self::Chrome => b"CEH Chrome profile v1\n",
            Self::Brave => b"CEH Brave profile v1\n",
            Self::Edge => b"CEH Edge profile v1\n",
            Self::Chromium => b"CEH Chromium profile v1\n",
        }
    }
}
pub struct ProfileLease {
    path: PathBuf,
    lock: Option<File>,
    temporary: Option<tempfile::TempDir>,
}
impl ProfileLease {
    fn root(runtime: &Path) -> Result<PathBuf, BrowserStartError> {
        if !runtime.is_absolute() {
            return Err(BrowserStartError::InvalidProfile);
        }
        let runtime = runtime
            .canonicalize()
            .map_err(|_| BrowserStartError::InvalidProfile)?;
        let root = runtime.join("browser-profiles");
        if let Ok(meta) = fs::symlink_metadata(&root) {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(BrowserStartError::InvalidProfile);
            }
        } else {
            fs::create_dir(&root).map_err(|_| BrowserStartError::InvalidProfile)?;
        }
        Ok(root)
    }
    pub fn temporary(runtime: &Path) -> Result<Self, BrowserStartError> {
        Self::temporary_kind(runtime, ProfileKind::Firefox)
    }
    pub fn temporary_kind(runtime: &Path, kind: ProfileKind) -> Result<Self, BrowserStartError> {
        let temporary = tempfile::Builder::new()
            .prefix(&format!("{}-session-", kind.prefix()))
            .tempdir_in(Self::root(runtime)?)
            .map_err(|_| BrowserStartError::InvalidProfile)?;
        let path = temporary.path().to_owned();
        Self::lease(path, Some(temporary), kind)
    }
    pub fn persistent(runtime: &Path, key: &str) -> Result<Self, BrowserStartError> {
        Self::persistent_kind(runtime, key, ProfileKind::Firefox)
    }
    pub fn persistent_kind(runtime: &Path, key: &str, kind: ProfileKind) -> Result<Self, BrowserStartError> {
        ceh_core::model::ProfileId::new(key).map_err(|_| BrowserStartError::InvalidProfile)?;
        let path = Self::root(runtime)?.join(format!("{}-{key}", kind.prefix()));
        match fs::create_dir(&path) {
            Ok(()) => {
                fs::write(path.join("ceh-owned-profile"), kind.marker())
                    .map_err(|_| BrowserStartError::InvalidProfile)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(&path).map_err(|_| BrowserStartError::InvalidProfile)?;
                if meta.file_type().is_symlink()
                    || !meta.is_dir()
                    || fs::read(path.join("ceh-owned-profile")).ok().as_deref() != Some(kind.marker())
                {
                    return Err(BrowserStartError::InvalidProfile);
                }
            }
            Err(_) => return Err(BrowserStartError::InvalidProfile),
        }
        Self::lease(path, None, kind)
    }
    /// Delete the app-owned persistent browser profile `key` (Python `reset_browser_profile`). Refuses a
    /// profile in use, a foreign or symlinked directory, and an invalid key; a missing profile is fine.
    pub fn reset_persistent(runtime: &Path, key: &str) -> Result<(), BrowserStartError> {
        Self::reset_persistent_kind(runtime, key, ProfileKind::Firefox)
    }
    pub fn reset_persistent_kind(runtime: &Path, key: &str, kind: ProfileKind) -> Result<(), BrowserStartError> {
        ceh_core::model::ProfileId::new(key).map_err(|_| BrowserStartError::InvalidProfile)?;
        let path = Self::root(runtime)?.join(format!("{}-{key}", kind.prefix()));
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(BrowserStartError::InvalidProfile),
        };
        if meta.file_type().is_symlink()
            || !meta.is_dir()
            || fs::read(path.join("ceh-owned-profile")).ok().as_deref() != Some(kind.marker())
        {
            return Err(BrowserStartError::InvalidProfile);
        }
        // Holding the lease proves no browser of this app uses the profile while it is removed.
        let lease = Self::lease(path.clone(), None, kind)?;
        drop(lease);
        // Move the profile aside first: the key is free at once, and a deletion that fails midway (files
        // still held by a dying browser) can never leave an unmarked half profile under the key.
        let parent = path.parent().ok_or(BrowserStartError::InvalidProfile)?.to_owned();
        let prefix = format!("{}-{key}.deleting-", kind.prefix());
        if let Ok(entries) = fs::read_dir(&parent) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with(&prefix) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
        let tombstone = parent.join(format!("{prefix}{}", std::process::id()));
        fs::rename(&path, &tombstone).map_err(|_| BrowserStartError::InvalidProfile)?;
        let _ = fs::remove_dir_all(&tombstone);
        Ok(())
    }
    /// Firefox's own profile lock (`lock` symlink naming `ip:+pid`) belongs to a live browser: a browser
    /// that outlived this app still holds the profile although this app's flock is gone.
    fn firefox_running_in(path: &Path) -> bool {
        #[cfg(unix)]
        {
            let Ok(target) = fs::read_link(path.join("lock")) else { return false };
            let Some(pid) = target.to_str().and_then(|t| t.rsplit_once(":+")).and_then(|(_, pid)| pid.parse::<u32>().ok()) else {
                return false;
            };
            browser_process(pid, &["firefox", "camoufox"])
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            false
        }
    }
    /// Chromium's own `SingletonLock` symlink (`host-pid`) belongs to a live browser, like Firefox's `lock`.
    fn chromium_running_in(path: &Path) -> bool {
        #[cfg(unix)]
        {
            let Ok(target) = fs::read_link(path.join("SingletonLock")) else { return false };
            let Some(pid) = target.to_str().and_then(|t| t.rsplit_once('-')).and_then(|(_, pid)| pid.parse::<u32>().ok()) else {
                return false;
            };
            browser_process(pid, &["chrome", "chromium", "brave", "edge"])
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            false
        }
    }
    fn lease(path: PathBuf, temporary: Option<tempfile::TempDir>, kind: ProfileKind) -> Result<Self, BrowserStartError> {
        let lock_path = path.join("ceh-owner.lock");
        if fs::symlink_metadata(&lock_path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(BrowserStartError::InvalidProfile);
        }
        let running = if kind == ProfileKind::Firefox { Self::firefox_running_in(&path) } else { Self::chromium_running_in(&path) };
        if running {
            return Err(BrowserStartError::ProfileBusy);
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|_| BrowserStartError::InvalidProfile)?;
        lock.try_lock().map_err(|_| BrowserStartError::ProfileBusy)?;
        Ok(Self {
            path,
            lock: Some(lock),
            temporary,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
}
impl Drop for ProfileLease {
    fn drop(&mut self) {
        if let Some(lock) = self.lock.take() {
            let _ = lock.unlock();
            drop(lock);
        }
        if let Some(directory) = self.temporary.take() {
            let _ = directory.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::browser_name_matches;
    #[test]
    fn only_a_browser_holds_a_profile() {
        assert!(browser_name_matches("/applications/firefox.app/contents/macos/firefox", &["firefox"]));
        assert!(browser_name_matches("google chrome helper", &["chrome", "chromium", "brave", "edge"]));
        assert!(browser_name_matches("/usr/lib/firefox-esr/firefox-esr", &["firefox"]));
        assert!(browser_name_matches("/applications/camoufox.app/contents/macos/camoufox", &["firefox", "camoufox"]));
        assert!(!browser_name_matches("/usr/libexec/trustd", &["firefox"]), "a reused number of another program");
        assert!(!browser_name_matches("/applications/firefox.app/contents/macos/plugin-container", &["chrome"]));
    }
    #[cfg(unix)]
    #[test]
    fn a_live_process_that_is_not_a_browser_is_not_busy() {
        assert!(!super::browser_process(std::process::id(), &["firefox"]));
        assert!(super::process_name(std::process::id()).is_some());
        assert_eq!(super::process_liveness(std::process::id()), super::Liveness::Alive);
        assert_eq!(super::process_liveness(0), super::Liveness::Unknown, "0 is a process group");
        assert!(super::browser_process(0, &["firefox"]), "a holder that cannot be identified keeps the profile busy");
    }
    #[cfg(unix)]
    #[test]
    fn a_process_that_is_gone_frees_the_profile() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(super::process_liveness(pid), super::Liveness::Dead);
        assert!(!super::browser_process(pid, &["firefox"]));
    }
}
