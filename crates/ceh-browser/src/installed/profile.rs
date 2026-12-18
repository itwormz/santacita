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
/// The file name of a program path, without its directories.
#[cfg(any(unix, test))]
fn basename(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}
/// Whether process `pid` is gone, asked of the system itself (signal 0 delivers nothing): a process of another user
/// is alive too; anything the system does not answer plainly is not dead.
#[cfg(unix)]
fn process_dead(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    if pid <= 0 {
        // 0 and negative numbers name process groups, not one process.
        return false;
    }
    // SAFETY: signal 0 only checks that the process exists and may be signalled; nothing is sent.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return false;
    }
    matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH))
}
/// Whether `pid` is a live browser of one of `names`. A lock left by a browser that is gone, whose number now belongs
/// to another program, does not make the profile busy. A process that cannot be identified does: a profile it may
/// use is never reset.
#[cfg(unix)]
fn browser_process(pid: u32, names: &[&str]) -> bool {
    if process_dead(pid) {
        return false;
    }
    let Some(name) = process_name(pid) else { return true };
    let browser = browser_name_matches(&name, names);
    if browser {
        // The report of the refused start names the program that held the profile (its file name only).
        BUSY_HOLDER.with(|holder| *holder.borrow_mut() = Some(basename(&name).to_owned()));
    }
    browser
}
/// The processes of `listing` (`ps -axo pid=,command=`) whose command runs a browser on `profile` (`--profile <path>`).
#[cfg(any(unix, test))]
fn profile_users(listing: &str, profile: &str) -> Vec<u32> {
    let flag = format!("--profile {profile}");
    listing
        .lines()
        .filter_map(|line| {
            let (pid, command) = line.trim_start().split_once(char::is_whitespace)?;
            let rest = &command[command.find(&flag)? + flag.len()..];
            // `ps` joins the arguments with spaces: the path ends where the command does or the next flag starts, so
            // another profile whose path goes on after a space (`firefox-person_1 backup`) is not this one.
            (rest.is_empty() || rest.starts_with(" -")).then(|| pid.parse().ok()).flatten()
        })
        .collect()
}
/// The live Firefox processes running on `profile`, other than this app.
#[cfg(unix)]
fn firefox_users(profile: &Path) -> Vec<u32> {
    let Some(profile) = profile.to_str() else { return Vec::new() };
    let Ok(output) = std::process::Command::new("ps").args(["-axo", "pid=,command="]).stderr(Stdio::null()).output() else {
        return Vec::new();
    };
    profile_users(&String::from_utf8_lossy(&output.stdout), profile)
        .into_iter()
        .filter(|pid| *pid != std::process::id() && !process_dead(*pid) && process_name(*pid).is_some_and(|name| browser_name_matches(&name, &["firefox", "camoufox"])))
        .collect()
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
    let program = basename(name);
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
    /// A Firefox that finishes an update when it starts quits and runs again as a process this app did not start: on
    /// this profile, but out of the app's reach. Waits up to `wait` for such a process and ends it (asked to quit
    /// first), so the profile can be started again. Whether one was ended. A Stop ends the wait for one at once; a
    /// Firefox already found is still ended.
    pub(crate) fn end_relaunched_firefox(&self, wait: std::time::Duration, cancelled: &std::sync::atomic::AtomicBool) -> bool {
        #[cfg(unix)]
        {
            use std::time::{Duration, Instant};
            let until = Instant::now() + wait;
            loop {
                let users = firefox_users(&self.path);
                if !users.is_empty() {
                    for (signal, grace) in [(libc::SIGTERM, Duration::from_secs(5)), (libc::SIGKILL, Duration::from_secs(2))] {
                        for pid in &users {
                            if let Ok(pid) = libc::pid_t::try_from(*pid) {
                                // SAFETY: a positive pid of a live Firefox running on this app's own profile.
                                unsafe { libc::kill(pid, signal) };
                            }
                        }
                        let ended = Instant::now() + grace;
                        while Instant::now() < ended && !users.iter().all(|pid| process_dead(*pid)) {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        if users.iter().all(|pid| process_dead(*pid)) {
                            return true;
                        }
                    }
                    return false;
                }
                if Instant::now() >= until || cancelled.load(std::sync::atomic::Ordering::Acquire) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (wait, cancelled);
            false
        }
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
        assert!(!super::process_dead(std::process::id()));
        assert!(!super::process_dead(0), "0 is a process group");
        assert!(super::browser_process(0, &["firefox"]), "a holder that cannot be identified keeps the profile busy");
    }
    #[test]
    fn a_browser_on_the_profile_is_found_by_its_profile_argument() {
        let profile = "/Users/a/Library/Application Support/SantaCita/browser-profiles/firefox-person_1";
        let listing = format!(
            "  101 /Applications/Firefox.app/Contents/MacOS/firefox --no-remote --new-instance --profile {profile} --remote-debugging-port 0 about:blank\n\
             102 /Applications/Firefox.app/Contents/MacOS/firefox --profile {profile}2 about:blank\n\
             103 /Applications/Firefox.app/Contents/MacOS/firefox\n\
             104 /Applications/Firefox.app/Contents/MacOS/firefox --profile {profile}\n\
             105 /Applications/Firefox.app/Contents/MacOS/firefox --profile {profile} backup --remote-debugging-port 0\n"
        );
        assert_eq!(super::profile_users(&listing, profile), vec![101, 104], "another profile whose path starts the same is not this one");
    }
    #[cfg(unix)]
    #[test]
    fn a_process_that_is_gone_frees_the_profile() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(super::process_dead(pid));
        assert!(!super::browser_process(pid, &["firefox"]));
    }
    #[cfg(unix)]
    #[test]
    fn a_stop_ends_the_wait_for_a_relaunched_firefox() {
        let runtime = tempfile::tempdir().unwrap();
        let profile = super::ProfileLease::temporary(runtime.path()).unwrap();
        let stopped = std::sync::atomic::AtomicBool::new(true);
        let started = std::time::Instant::now();
        assert!(!profile.end_relaunched_firefox(std::time::Duration::from_secs(30), &stopped));
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "no wait after a Stop");
    }
}
