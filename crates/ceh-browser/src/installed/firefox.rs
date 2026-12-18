//! Installed Firefox only. Profile paths and processes belong exclusively to CEH.
pub use crate::profile::{ProfileKind, ProfileLease};
#[cfg(unix)]
pub use crate::profile::take_busy_holder;
/// No process names are read off Unix: nothing is noted.
#[cfg(not(unix))]
pub fn take_busy_holder() -> Option<String> {
    None
}
pub use crate::start_error::BrowserStartError as FirefoxError;
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};
/// What is known about a start that failed, beyond the step it stopped at: numbers and a version, never page or user data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartDetail {
    pub browser_version: String,
    pub elapsed_ms: u64,
    /// The exit status of a browser that ended on its own, as the system reported it.
    pub exit_code: Option<i32>,
    /// The last lines the browser wrote to its error output, shortened (the report removes folder and account names).
    pub stderr_tail: Vec<String>,
}
type Tail = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>;
const TAIL_LINES: usize = 3;
const TAIL_LINE_CHARS: usize = 160;
thread_local! {
    static START_DETAIL: std::cell::RefCell<Option<StartDetail>> = const { std::cell::RefCell::new(None) };
    static START_TAIL: std::cell::RefCell<Option<Tail>> = const { std::cell::RefCell::new(None) };
}
/// A line of the browser's error output as the report may hold it: printable characters and short. The report
/// itself removes names of folders and accounts when it is saved, read and copied.
pub(crate) fn tail_line(raw: &str) -> String {
    let line: String = raw.chars().filter(|c| !c.is_control()).collect();
    line.trim().chars().take(TAIL_LINE_CHARS).collect()
}
/// Reads what a browser writes on its error output until it ends: the last lines go to `tail` (for the report of a
/// failed start), and, when `endpoint` is given, the line that announces the WebDriver address is passed on once.
fn pump_stderr(stderr: impl Read + Send + 'static, tail: Tail, endpoint: Option<mpsc::SyncSender<SocketAddr>>) {
    std::thread::spawn(move || {
        let mut stderr = stderr;
        let mut buf = [0u8; 4096];
        let mut pending = Vec::new();
        let mut reported = false;
        while let Ok(count) = stderr.read(&mut buf) {
            if count == 0 {
                break;
            }
            for byte in &buf[..count] {
                if *byte == b'\n' {
                    push_tail(&tail, &String::from_utf8_lossy(&pending));
                    if !reported
                        && let Some(sender) = &endpoint
                        && let Ok(line) = std::str::from_utf8(&pending)
                        && let Some(address) = parse_endpoint(line)
                    {
                        let _ = sender.try_send(address);
                        reported = true;
                    }
                    pending.clear();
                } else if pending.len() < 8192 {
                    pending.push(*byte);
                }
            }
        }
        // A browser that ends in the middle of a line leaves its last words without a line break.
        if !pending.is_empty() {
            push_tail(&tail, &String::from_utf8_lossy(&pending));
        }
    });
}
fn push_tail(tail: &Tail, raw: &str) {
    let line = tail_line(raw);
    if line.is_empty() {
        return;
    }
    let mut lines = tail.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if lines.len() == TAIL_LINES {
        lines.pop_front();
    }
    lines.push_back(line);
}
fn note_exit(status: std::process::ExitStatus) {
    START_DETAIL.with(|cell| cell.borrow_mut().get_or_insert_with(StartDetail::default).exit_code = status.code());
}
/// The detail the last start on this thread left behind, once; `None` when it succeeded or nothing was noted.
pub fn take_start_detail() -> Option<StartDetail> {
    START_DETAIL.with(|cell| cell.borrow_mut().take())
}
/// Runs a start and keeps its detail only when it failed.
fn traced<T>(version: &str, start: impl FnOnce() -> Result<T, FirefoxError>) -> Result<T, FirefoxError> {
    START_DETAIL.with(|cell| cell.borrow_mut().take());
    START_TAIL.with(|cell| cell.borrow_mut().take());
    let began = std::time::Instant::now();
    let result = start();
    if let Err(error) = &result {
        // A browser that just ended may have its last words still on the way through the pipe.
        if matches!(error, FirefoxError::ExitedEarly | FirefoxError::NoEndpoint) {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let tail = START_TAIL.with(|cell| cell.borrow_mut().take());
        START_DETAIL.with(|cell| {
            let mut cell = cell.borrow_mut();
            let detail = cell.get_or_insert_with(StartDetail::default);
            detail.browser_version = version.to_owned();
            detail.elapsed_ms = began.elapsed().as_millis() as u64;
            detail.stderr_tail = tail
                .map(|tail| tail.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().cloned().collect())
                .unwrap_or_default();
        });
    } else {
        START_DETAIL.with(|cell| cell.borrow_mut().take());
    }
    result
}
/// Preferences written to the app-owned Firefox profile. Windows occlusion tracking suspends a window that
/// another window covers, and the search would then wait on input the browser no longer processes.
pub fn startup_preferences(os: crate::launch::TargetOs) -> serde_json::Value {
    let mut prefs = json!({
     "security.enterprise_roots.enabled":true,"security.osclientcerts.autoload":true,
     "dom.disable_window_flip":true,"browser.tabs.loadDivertedInBackground":true,
     "intl.locale.requested":"es-ES","intl.accept_languages":"es-ES, es",
     "browser.shell.checkDefaultBrowser":false,"browser.startup.homepage":"about:blank",
     "browser.startup.homepage_override.mstone":"ignore","startup.homepage_welcome_url":"",
     "datareporting.policy.dataSubmissionEnabled":false,"toolkit.telemetry.enabled":false,
     "remote.experimental.dynamicstart.enabled":true,"remote.experimental.dynamicstart.prompt.enabled":false,
     "remote.prefs.recommended":false,
     // Firefox's terms-of-use dialog covers the page of a new profile and takes the clicks meant for it.
     "termsofuse.bypassNotification":true,
     // "Repeat the request" reloads the answer to a form; Firefox would hold that reload on its resend question,
     // which automation cannot answer. Chromium resends without asking when the app reloads.
     "dom.confirm_repost.testing.always_accept":true
    });
    if os == crate::launch::TargetOs::Windows {
        prefs["widget.windows.window_occlusion_tracking.enabled"] = json!(false);
        prefs["widget.windows.window_occlusion_tracking_peek.enabled"] = json!(false);
    }
    prefs
}
/// Whether the page this app opened is still there, and whether it has been seen gone for good.
/// A tree that no longer lists the page is the answer: it stays the answer, because Firefox needs a few
/// seconds to quit after its window closed, and the tree call fails during that time while the process still
/// runs. A call that failed before that is a hiccup, not a closed page: a connection that broke while the
/// browser process still runs (a native dialog held a command past its timeout) is not a closed window
/// either, the person may be typing in that browser right now and it must never be taken down.
pub(crate) fn judge_page(already_gone: bool, tree: Result<bool, ()>, connection_available: bool, process_alive: bool) -> (bool, bool) {
    if already_gone {
        return (false, true);
    }
    match tree {
        Ok(listed) => (listed, !listed),
        Err(()) => (connection_available || process_alive, false),
    }
}
/// Whether `context` (or any child frame of a listed context) is in a `browsingContext.getTree` result.
pub fn context_is_listed(tree: &serde_json::Value, context: &str) -> bool {
    fn walk(contexts: &serde_json::Value, wanted: &str) -> bool {
        contexts.as_array().is_some_and(|list| {
            list.iter().any(|node| node["context"] == wanted || walk(&node["children"], wanted))
        })
    }
    walk(&tree["contexts"], context)
}
/// Outcome of preparing the TLS intermediate cache: optional, so a failure defers it instead of
/// stopping the browser. Certificate validation stays strict either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateCache {
    Ready(usize),
    Deferred,
}
impl CertificateCache {
    pub fn from_result(result: Result<usize, FirefoxError>) -> Self {
        result.map_or(Self::Deferred, Self::Ready)
    }
}
/// No Debug: paths can contain account names and must not enter user reports verbatim.
pub struct FirefoxInstallation {
    executable: PathBuf,
    version: String,
}
impl FirefoxInstallation {
    pub fn from_executable(path: &Path) -> Result<Self, FirefoxError> {
        // A snap cannot read the app's profile folder (confinement), so it is never started.
        if crate::installation::is_snap_install(path) {
            return Err(FirefoxError::InvalidInstallation);
        }
        let executable = path
            .canonicalize()
            .map_err(|_| FirefoxError::NotInstalled)?;
        if !executable.is_file() {
            return Err(FirefoxError::InvalidInstallation);
        }
        let parent = executable
            .parent()
            .ok_or(FirefoxError::InvalidInstallation)?;
        let candidates = [
            parent.join("application.ini"),
            parent.join("../Resources/application.ini"),
        ];
        for candidate in candidates {
            let Ok(metadata) = candidate.metadata() else {
                continue;
            };
            if metadata.len() > 65536 {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&candidate) else {
                continue;
            };
            let mut app = false;
            let mut name = None;
            let mut version = None;
            for line in raw.lines().map(str::trim) {
                if line.starts_with('[') {
                    app = line == "[App]";
                    continue;
                }
                if !app {
                    continue;
                }
                if let Some(v) = line.strip_prefix("Name=") {
                    name = Some(v);
                }
                if let Some(v) = line.strip_prefix("Version=") {
                    version = Some(v);
                }
            }
            if name == Some("Firefox")
                && let Some(version) = version.filter(|v| {
                    !v.is_empty()
                        && v.len() <= 32
                        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
                })
            {
                return Ok(Self {
                    executable,
                    version: version.into(),
                });
            }
        }
        Err(FirefoxError::InvalidInstallation)
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn executable(&self) -> &Path {
        &self.executable
    }
    /// Fixed known install locations first; never inspect the user's Firefox profiles.
    pub fn discover() -> Result<Self, FirefoxError> {
        let mut candidates = Vec::new();
        #[cfg(target_os = "macos")]
        {
            candidates.push(PathBuf::from(
                "/Applications/Firefox.app/Contents/MacOS/firefox",
            ));
            if let Some(home) = std::env::var_os("HOME") {
                candidates.push(
                    PathBuf::from(home).join("Applications/Firefox.app/Contents/MacOS/firefox"),
                );
            }
        }
        #[cfg(target_os = "windows")]
        {
            for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
                if let Some(root) = std::env::var_os(key) {
                    candidates.push(PathBuf::from(root).join("Mozilla Firefox/firefox.exe"));
                }
            }
            // Wherever the installer put it (another drive, a custom folder): Windows keeps the path in the registry.
            candidates.extend(
                crate::chromium::registry_app_paths("firefox.exe")
                    .into_iter()
                    .filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("firefox.exe"))),
            );
        }
        #[cfg(target_os = "linux")]
        {
            candidates.extend(linux_firefox_locations());
        }
        candidates
            .iter()
            .find_map(|path| Self::from_executable(path).ok())
            .ok_or(FirefoxError::NotInstalled)
    }
}
/// The fixed places Linux distributions keep Firefox: Mozilla's tarball and apt repository, Fedora/Arch `lib64`, and
/// Debian's Firefox ESR (whose program is `firefox-esr`). Never a search of the user's `PATH`.
pub fn linux_firefox_locations() -> Vec<PathBuf> {
    [
        "/usr/lib/firefox/firefox",
        "/usr/lib64/firefox/firefox",
        "/opt/firefox/firefox",
        "/usr/lib/firefox-esr/firefox-esr",
        "/usr/lib/firefox-esr/firefox",
        "/usr/lib64/firefox-esr/firefox-esr",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}
use crate::bidi::BidiConnection;
use serde_json::json;
use std::{
    io::{Read, Write},
    net::SocketAddr,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
/// Only used by the owned browser worker, not by UI code. No attach to personal sessions.
pub struct OwnedFirefox {
    child: Option<crate::spawn::BrowserChild>,
    profile: Option<ProfileLease>,
    connection: Option<BidiConnection>,
    context: String,
    endpoint: SocketAddr,
    manual: bool,
    certificate_cache: CertificateCache,
    webdriver_mode: crate::firefox_control::WebdriverMode,
    fallback: Option<crate::firefox_control::Fallback>,
    restart_ms: Option<u64>,
    /// The page this app opened was seen missing from the tree: it never comes back.
    page_gone: bool,
}
impl OwnedFirefox {
    /// Starts Firefox in its remote control mode (`navigator.webdriver` natively `false`). When this Firefox
    /// cannot switch, it runs with the preload mask instead; the mode and the reason are kept for diagnostics.
    pub fn start(
        installation: &FirefoxInstallation,
        profile: ProfileLease,
        headless: bool,
        cancelled: &AtomicBool,
    ) -> Result<Self, FirefoxError> {
        traced(installation.version(), || Self::start_attempts(installation, profile, headless, cancelled))
    }
    fn start_attempts(
        installation: &FirefoxInstallation,
        profile: ProfileLease,
        headless: bool,
        cancelled: &AtomicBool,
    ) -> Result<Self, FirefoxError> {
        let first = match Self::start_with(installation, profile, headless, cancelled, None) {
            // Firefox finished an update and runs again outside the app's control: end that one and start once more.
            Err(StartFailure::Relaunched(profile)) => {
                profile.end_relaunched_firefox(RELAUNCH_WAIT, cancelled);
                Self::start_with(installation, profile, headless, cancelled, None)
            }
            other => other,
        };
        match first {
            Ok(browser) => Ok(browser),
            Err(StartFailure::Fail(error)) => Err(error),
            Err(StartFailure::Relaunched(_)) => Err(FirefoxError::ExitedEarly),
            // The first agent is gone and the restart did not complete: start this Firefox again, masked.
            Err(StartFailure::Retry(profile, reason)) => {
                Self::start_with(installation, profile, headless, cancelled, Some(reason)).map_err(|failure| match failure {
                    StartFailure::Fail(error) => error,
                    StartFailure::Relaunched(_) => FirefoxError::ExitedEarly,
                    StartFailure::Retry(..) => FirefoxError::Unavailable,
                })
            }
        }
    }
    /// A browser that ended while it started: quitting at once without an error is Firefox finishing an update,
    /// which runs again on its own; anything else is an early exit.
    fn exited_early(&mut self, status: std::process::ExitStatus) -> StartFailure {
        match self.profile.take() {
            Some(profile) if status.success() => StartFailure::Relaunched(profile),
            profile => {
                self.profile = profile;
                StartFailure::Fail(FirefoxError::ExitedEarly)
            }
        }
    }
    /// Skips the remote control switch and masks `navigator.webdriver` instead (tests, and an explicit fallback).
    pub fn start_masked(
        installation: &FirefoxInstallation,
        profile: ProfileLease,
        headless: bool,
        cancelled: &AtomicBool,
    ) -> Result<Self, FirefoxError> {
        traced(installation.version(), || {
            Self::start_with(installation, profile, headless, cancelled, Some(crate::firefox_control::Fallback::NoSystemAccess)).map_err(|failure| match failure {
                StartFailure::Fail(error) => error,
                StartFailure::Relaunched(_) => FirefoxError::ExitedEarly,
                StartFailure::Retry(..) => FirefoxError::Unavailable,
            })
        })
    }
    fn start_with(
        installation: &FirefoxInstallation,
        profile: ProfileLease,
        headless: bool,
        cancelled: &AtomicBool,
        forced_mask: Option<crate::firefox_control::Fallback>,
    ) -> Result<Self, StartFailure> {
        if cancelled.load(Ordering::Acquire) {
            return Err(StartFailure::Fail(FirefoxError::Cancelled));
        }
        let prefs = startup_preferences(crate::launch::TargetOs::current());
        let user_js = profile.path().join("user.js");
        if fs::symlink_metadata(&user_js).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(StartFailure::Fail(FirefoxError::InvalidProfile));
        }
        let certificate_cache = CertificateCache::from_result(crate::firefox_certificates::prepare(&profile, installation.executable()));
        let mut file = File::create(user_js).map_err(|_| FirefoxError::InvalidProfile)?;
        for (name, value) in prefs.as_object().ok_or(FirefoxError::Unavailable)? {
            writeln!(file, "user_pref({}, {});", json!(name), value)
                .map_err(|_| FirefoxError::InvalidProfile)?;
        }
        drop(file);
        let mut command = Command::new(installation.executable());
        command
            .args(["--no-remote", "--new-instance", "--profile"])
            .arg(profile.path())
            .args(["--remote-debugging-port", "0"]);
        if forced_mask.is_none() {
            // Lets the BiDi client reach the browser's chrome context, to restart the agent in remote control mode.
            command.env("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS", "1");
        }
        if headless {
            command.arg("--headless");
        } else {
            command.env_remove("MOZ_HEADLESS");
        }
        // Camoufox-specific identity settings must not leak into stock Firefox.
        for (name, _) in std::env::vars_os() {
            if name
                .to_str()
                .is_some_and(|s| s.starts_with("CAMOU_CONFIG_") || s.starts_with("CAMOU_PREFS_"))
            {
                command.env_remove(name);
            }
        }
        command.arg("about:blank");
        let mut child = crate::spawn::spawn(command, crate::spawn::Stderr::Piped).map_err(|_| FirefoxError::LaunchFailed)?;
        let stderr = child.take_stderr().ok_or(FirefoxError::Unavailable)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let tail = Tail::default();
        START_TAIL.with(|cell| *cell.borrow_mut() = Some(tail.clone()));
        pump_stderr(stderr, tail, Some(sender));
        let mut owned = Self {
            child: Some(child),
            profile: Some(profile),
            connection: None,
            context: String::new(),
            endpoint: SocketAddr::from(([127, 0, 0, 1], 0)),
            manual: false,
            certificate_cache,
            webdriver_mode: crate::firefox_control::WebdriverMode::Mask,
            fallback: forced_mask,
            restart_ms: None,
            page_gone: false,
        };
        let mut deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(StartFailure::Fail(FirefoxError::Cancelled));
            }
            if let Some(status) = owned
                .child
                .as_mut()
                .ok_or(FirefoxError::Unavailable)?
                .try_wait()
                .map_err(|_| FirefoxError::Unavailable)?
            {
                note_exit(status);
                return Err(owned.exited_early(status));
            }
            if Instant::now() >= deadline {
                return Err(StartFailure::Fail(FirefoxError::StartupTimeout));
            }
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(address) => {
                    owned.endpoint = address;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // The output ended: a browser that ended with it is an early exit, only one that still runs is not.
                Err(_) => {
                    for _ in 0..5 {
                        if let Some(status) = owned.child.as_mut().and_then(|child| child.try_wait().ok()).flatten() {
                            note_exit(status);
                            return Err(owned.exited_early(status));
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    return Err(StartFailure::Fail(FirefoxError::NoEndpoint));
                }
            }
        }
        let mut first = Some(BidiConnection::connect(owned.endpoint, Duration::from_secs(5))
            .map_err(|_| FirefoxError::ConnectFailed)?);
        let session = first.as_mut().ok_or(FirefoxError::Unavailable)?
            .call_before(
                "session.new",
                json!({"capabilities":{"alwaysMatch":{"acceptInsecureCerts":false}}}),
                deadline,
            )
            .map_err(|_| FirefoxError::SessionFailed)?;
        if session["capabilities"]["browserName"] != "firefox"
            || session["capabilities"]["acceptInsecureCerts"] != false
        {
            return Err(StartFailure::Fail(FirefoxError::InvalidInstallation));
        }
        if forced_mask.is_none() {
            let started = Instant::now();
            match switch_to_remote_control(&mut first, owned.profile.as_ref().ok_or(FirefoxError::Unavailable)?.path(), cancelled) {
                Ok(Some(next)) => {
                    first = Some(next.0);
                    owned.endpoint = next.1;
                    owned.webdriver_mode = crate::firefox_control::WebdriverMode::RemoteControl;
                    owned.restart_ms = Some(started.elapsed().as_millis() as u64);
                    // The switch had its own 15 s: the rest of the setup gets a fresh budget instead of what
                    // is left of the startup one (a slow launch would otherwise fail right after switching).
                    deadline = Instant::now() + Duration::from_secs(20);
                }
                // The first agent still answers: continue on it, masked.
                Ok(None) => {}
                Err(reason @ (crate::firefox_control::Fallback::NoSystemAccess | crate::firefox_control::Fallback::Unsupported)) => {
                    owned.fallback = Some(reason);
                }
                // The first agent is gone: no connection left. Quit this Firefox and start it again, masked.
                Err(reason) => {
                    owned.connection.take();
                    if let Some(mut child) = owned.child.take() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    let profile = owned.profile.take().ok_or(FirefoxError::Unavailable)?;
                    return Err(StartFailure::Retry(profile, reason));
                }
            }
            let connection = first.as_mut().ok_or(FirefoxError::Unavailable)?;
            if owned.webdriver_mode == crate::firefox_control::WebdriverMode::RemoteControl {
                // After the switch the agent is new: authenticate again before anything else.
                connection
                    .call_before("session.new", json!({"capabilities":{"alwaysMatch":{"acceptInsecureCerts":false}}}), deadline)
                    .map_err(|_| FirefoxError::SessionFailed)?;
            }
        }
        let mut connection = first.take().ok_or(FirefoxError::Unavailable)?;
        connection.call_before("session.subscribe",json!({"events":["network.beforeRequestSent","network.responseCompleted","network.fetchError","browsingContext.load","browsingContext.navigationStarted"]}),deadline).map_err(|_|FirefoxError::SessionFailed)?;
        if owned.webdriver_mode == crate::firefox_control::WebdriverMode::Mask {
            connection.call_before("script.addPreloadScript", json!({"functionDeclaration":crate::firefox_control::WEBDRIVER_MASK_V2}), deadline).map_err(|_| FirefoxError::SessionFailed)?;
        }
        let tree = connection
            .call_before("browsingContext.getTree", json!({}), deadline)
            .map_err(|_| FirefoxError::SessionFailed)?;
        owned.context = tree["contexts"]
            .as_array()
            .filter(|v| v.len() == 1)
            .and_then(|v| v[0]["context"].as_str())
            .filter(|s| !s.is_empty() && s.len() <= 512)
            .ok_or(FirefoxError::SessionFailed)?
            .into();
        if cancelled.load(Ordering::Acquire) {
            return Err(StartFailure::Fail(FirefoxError::Cancelled));
        }
        // A window opened behind others reads as hidden to the page and cannot complete a click: bring it forward.
        // Best effort: when the system keeps the window behind (a launch from a background process), the
        // answer may never come; the connection must survive that.
        let _ = connection.call_or_abandon("browsingContext.activate", json!({"context":owned.context}), deadline.min(Instant::now() + Duration::from_secs(5)));
        owned.connection = Some(connection);
        Ok(owned)
    }
    /// Chrome or Brave as the owned browser: the same handle as Firefox, over the CDP wire (see `cdp.rs`).
    /// The system certificate store serves HTTPS, so there is no chain to prepare.
    pub fn start_chromium(
        installation: &crate::chromium::ChromiumInstallation,
        profile: ProfileLease,
        cancelled: &AtomicBool,
    ) -> Result<Self, FirefoxError> {
        traced(installation.version(), || Self::start_chromium_attempt(installation, profile, cancelled))
    }
    fn start_chromium_attempt(
        installation: &crate::chromium::ChromiumInstallation,
        profile: ProfileLease,
        cancelled: &AtomicBool,
    ) -> Result<Self, FirefoxError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(FirefoxError::Cancelled);
        }
        let port_file = profile.path().join("DevToolsActivePort");
        if fs::symlink_metadata(&port_file).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(FirefoxError::InvalidProfile);
        }
        let _ = fs::remove_file(&port_file);
        crate::chromium::seed_preferences(profile.path()).map_err(|_| FirefoxError::InvalidProfile)?;
        let mut command = Command::new(installation.executable());
        command
            .args(crate::chromium::launch_arguments(profile.path(), crate::launch::TargetOs::current()));
        let mut child = crate::spawn::spawn(command, crate::spawn::Stderr::Piped).map_err(|_| FirefoxError::LaunchFailed)?;
        // Chromium announces its port in a file, not on this output; the output is read for the report of a failure.
        let tail = Tail::default();
        START_TAIL.with(|cell| *cell.borrow_mut() = Some(tail.clone()));
        pump_stderr(child.take_stderr().ok_or(FirefoxError::Unavailable)?, tail, None);
        let mut owned = Self {
            child: Some(child),
            profile: Some(profile),
            connection: None,
            context: String::new(),
            endpoint: SocketAddr::from(([127, 0, 0, 1], 0)),
            manual: false,
            certificate_cache: CertificateCache::Ready(0),
            webdriver_mode: crate::firefox_control::WebdriverMode::NotNeeded,
            fallback: None,
            restart_ms: None,
            page_gone: false,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        let (port, path) = loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(FirefoxError::Cancelled);
            }
            if let Some(status) = owned.child.as_mut().ok_or(FirefoxError::Unavailable)?.try_wait().map_err(|_| FirefoxError::Unavailable)? {
                note_exit(status);
                return Err(FirefoxError::ExitedEarly);
            }
            if Instant::now() >= deadline {
                return Err(FirefoxError::StartupTimeout);
            }
            if let Some(found) = fs::read_to_string(&port_file).ok().and_then(|t| crate::chromium::parse_devtools_active_port(&t)) {
                break found;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        owned.endpoint = SocketAddr::from(([127, 0, 0, 1], port));
        // The first window may still be opening when the port is announced: attach once its page exists.
        let mut connection = loop {
            match BidiConnection::connect_cdp(owned.endpoint, &path, Duration::from_secs(5)) {
                Ok(connection) => break connection,
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
                Err(_) => return Err(FirefoxError::ConnectFailed),
            }
        };
        connection.call_before("session.new", json!({"capabilities":{}}), deadline).map_err(|_| FirefoxError::Unavailable)?;
        connection.call_before("session.subscribe", json!({"events":[]}), deadline).map_err(|_| FirefoxError::Unavailable)?;
        owned.context = connection.cdp_target().ok_or(FirefoxError::Unavailable)?.to_owned();
        owned.connection = Some(connection);
        Ok(owned)
    }
    /// Whether the optional TLS intermediate cache is ready or was deferred (strict HTTPS either way).
    pub fn certificate_cache(&self) -> CertificateCache {
        self.certificate_cache
    }
    /// Whether the browser process runs and the page this app opened is still there. A page the person
    /// closed ends the search (Python: the worker finishes when its page is closed).
    pub fn page_open(&mut self) -> bool {
        if let Some(child) = self.child.as_mut()
            && !matches!(child.try_wait(), Ok(None))
        {
            self.page_gone = true;
            return false;
        }
        if self.page_gone {
            return false;
        }
        let context = self.context.clone();
        let process_alive = self.child.is_some();
        let Some(connection) = self.connection.as_mut() else { return false };
        let tree = connection.call("browsingContext.getTree", json!({})).map(|tree| context_is_listed(&tree, &context)).map_err(|_| ());
        let (open, gone) = judge_page(self.page_gone, tree, connection.available(), process_alive);
        self.page_gone = gone;
        open
    }
    /// When the page this app opened is gone (the person closed it) there is nothing to preserve: quit the
    /// browser even after a handoff, so its profile is free for the next search. `true` when it was quit.
    pub fn quit_if_page_gone(&mut self) -> bool {
        if self.page_open() {
            return false;
        }
        self.connection.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.profile.take();
        true
    }
    /// Chrome saves its cookies on a clean quit: ask for one and give it a moment before the process is killed.
    fn quit_gracefully(&mut self) {
        let Some(connection) = self.connection.as_mut() else { return };
        if connection.cdp_target().is_none() {
            return;
        }
        connection.close_cdp_browser();
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if self.child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    /// How `navigator.webdriver` is kept `false`, and why the preferred mode was not used (diagnostics only).
    pub fn webdriver_mode(&self) -> crate::firefox_control::WebdriverMode {
        self.webdriver_mode
    }
    pub fn webdriver_fallback(&self) -> Option<crate::firefox_control::Fallback> {
        self.fallback
    }
    pub fn remote_control_restart_ms(&self) -> Option<u64> {
        self.restart_ms
    }
    /// Moves the freshly opened window to a size and place that differs from session to session (see
    /// `ceh_core::window_plan`). Not essential: the caller carries on with the window as it opened when this fails.
    pub fn arrange_window(&mut self, samples: [f64; 4]) -> Result<ceh_core::window_plan::WindowRect, FirefoxError> {
        use ceh_core::window_plan::{Screen, plan_window};
        let context = self.context.clone();
        let connection = self.connection.as_mut().ok_or(FirefoxError::Unavailable)?;
        let facts = connection
            .call(
                "script.evaluate",
                json!({"expression": "JSON.stringify([screen.availLeft||0,screen.availTop||0,screen.availWidth,screen.availHeight])",
                       "target": {"context": context}, "awaitPromise": false}),
            )
            .map_err(|_| FirefoxError::Unavailable)?;
        let numbers: Vec<i64> = serde_json::from_str(facts["result"]["value"].as_str().unwrap_or("[]")).map_err(|_| FirefoxError::Unavailable)?;
        let [left, top, width, height] = numbers[..] else { return Err(FirefoxError::Unavailable) };
        if width <= 0 || height <= 0 {
            return Err(FirefoxError::Unavailable);
        }
        let (left, top) = (i32::try_from(left).map_err(|_| FirefoxError::Unavailable)?, i32::try_from(top).map_err(|_| FirefoxError::Unavailable)?);
        let (width, height) = (u32::try_from(width).map_err(|_| FirefoxError::Unavailable)?, u32::try_from(height).map_err(|_| FirefoxError::Unavailable)?);
        let plan = plan_window(Screen { left, top, width, height }, samples).ok_or(FirefoxError::Unavailable)?;
        let windows = connection.call("browser.getClientWindows", json!({})).map_err(|_| FirefoxError::Unavailable)?;
        let window = windows["clientWindows"][0]["clientWindow"].as_str().ok_or(FirefoxError::Unavailable)?.to_owned();
        connection
            .call(
                "browser.setClientWindowState",
                json!({"clientWindow": window, "state": "normal", "x": plan.x, "y": plan.y, "width": plan.width, "height": plan.height}),
            )
            .map_err(|_| FirefoxError::Unavailable)?;
        Ok(plan)
    }
    pub fn process_id(&self) -> Option<u32> {
        self.child.as_ref().map(crate::spawn::BrowserChild::id)
    }
    pub fn context(&self) -> &str {
        &self.context
    }
    pub fn endpoint(&self) -> SocketAddr {
        self.endpoint
    }
    pub fn profile_path(&self) -> &Path {
        self.profile.as_ref().expect("running profile").path()
    }
    pub fn connection(&mut self) -> &mut BidiConnection {
        self.connection.as_mut().expect("running connection")
    }
    /// Run a probe against the app-owned connection while automation owns the browser.
    pub fn with_automation<T>(
        &mut self,
        run: impl FnOnce(&mut BidiConnection) -> T,
    ) -> Result<T, FirefoxError> {
        if self.manual {
            return Err(FirefoxError::ManualOwnership);
        }
        let connection = self.connection.as_mut().ok_or(FirefoxError::Unavailable)?;
        Ok(run(connection))
    }
    /// Irreversible for this instance. The core's dispatch gate must also hand off.
    pub fn handoff(&mut self) {
        self.manual = true;
        if let Some(connection) = &mut self.connection {
            connection.preserve_dialogs(true);
        }
    }
    /// Take the browser back after a handoff, only on the person's explicit command ("continue searching").
    /// The browser keeps its session; it must still be running and reachable.
    pub fn resume_automation(&mut self) -> Result<(), FirefoxError> {
        let reachable = self.connection.as_ref().is_some_and(BidiConnection::available);
        if !self.manual || !reachable || self.child.is_none() {
            return Err(FirefoxError::Unavailable);
        }
        self.manual = false;
        Ok(())
    }
    pub fn stop(&mut self) -> Result<(), FirefoxError> {
        if self.manual {
            return Err(FirefoxError::ManualOwnership);
        }
        self.quit_gracefully();
        self.connection.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.profile.take();
        Ok(())
    }
}
impl Drop for OwnedFirefox {
    fn drop(&mut self) {
        self.connection.take();
        if self.manual {
            if let Some(mut child) = self.child.take() {
                let profile = self.profile.take();
                std::thread::spawn(move || {
                    let _ = child.wait();
                    drop(profile);
                });
            }
        } else {
            let _ = self.stop();
        }
    }
}

/// How long a Firefox that quit to finish an update may take to run again before the app starts it itself.
const RELAUNCH_WAIT: Duration = Duration::from_secs(15);
enum StartFailure {
    Fail(FirefoxError),
    Retry(ProfileLease, crate::firefox_control::Fallback),
    /// Firefox quit at once without an error: it finishes an update and runs again on its own.
    Relaunched(ProfileLease),
}
impl From<FirefoxError> for StartFailure {
    fn from(error: FirefoxError) -> Self {
        Self::Fail(error)
    }
}
/// Restarts the Remote Agent of the running Firefox in remote control mode and connects to the new one.
/// `Ok(None)` is never returned today (kept so a caller can tell "unchanged" apart); `Err(NoSystemAccess |
/// Unsupported)` leaves the first agent running; any other error means that agent is gone.
fn switch_to_remote_control(
    slot: &mut Option<BidiConnection>,
    profile: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<(BidiConnection, SocketAddr)>, crate::firefox_control::Fallback> {
    use crate::firefox_control::{Fallback, fallback_for_command_error, parse_port_report, restart_script};
    let deadline = Instant::now() + Duration::from_secs(15);
    let connection = slot.as_mut().ok_or(Fallback::NoSystemAccess)?;
    let tree = connection
        .call_before("browsingContext.getTree", json!({"moz:scope":"chrome"}), deadline)
        .map_err(fallback_for_command_error)?;
    let chrome = tree["contexts"][0]["context"].as_str().filter(|c| !c.is_empty() && c.len() <= 512).ok_or(Fallback::NoSystemAccess)?.to_owned();
    let report = profile.join("ceh-remote-port");
    if fs::symlink_metadata(&report).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Fallback::NoSystemAccess);
    }
    let _ = fs::remove_file(&report);
    let answer = connection
        .call_before(
            "script.evaluate",
            json!({"expression":restart_script(report.to_str().ok_or(Fallback::NoSystemAccess)?),"target":{"context":chrome},"awaitPromise":true}),
            deadline,
        )
        .map_err(fallback_for_command_error)?;
    match answer["result"]["value"].as_str() {
        // The agent waits for open connections before it stops: the old one must be closed now.
        Some("scheduled") => drop(slot.take()),
        Some("unsupported") => return Err(Fallback::Unsupported),
        _ => return Err(Fallback::NoSystemAccess),
    }
    let text = loop {
        if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Err(Fallback::Timeout);
        }
        if let Ok(text) = fs::read_to_string(&report) {
            break text;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = fs::remove_file(&report);
    let port = parse_port_report(&text)?;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let next = BidiConnection::connect(address, Duration::from_secs(5)).map_err(|_| Fallback::RestartFailed)?;
    Ok(Some((next, address)))
}

fn parse_endpoint(line: &str) -> Option<SocketAddr> {
    let raw = line.strip_prefix("WebDriver BiDi listening on ")?;
    let url = url::Url::parse(raw.trim()).ok()?;
    if url.scheme() != "ws"
        || url.host_str() != Some("127.0.0.1")
        || !matches!(url.path(), "" | "/" | "/session")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    Some(SocketAddr::from((
        [127, 0, 0, 1],
        url.port().filter(|p| *p != 0)?,
    )))
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    #[test]
    fn firefox_endpoint_accepts_actual_root_advertisement_and_rejects_foreign_addresses() {
        assert_eq!(
            parse_endpoint("WebDriver BiDi listening on ws://127.0.0.1:52525")
                .unwrap()
                .port(),
            52525
        );
        assert_eq!(
            parse_endpoint("WebDriver BiDi listening on ws://127.0.0.1:52525/session")
                .unwrap()
                .port(),
            52525
        );
        for url in [
            "ws://0.0.0.0:52525",
            "ws://example.com:52525",
            "ws://127.0.0.1:52525/other",
            "ws://user:pass@127.0.0.1:52525",
            "ws://127.0.0.1:52525?x=1",
        ] {
            assert!(parse_endpoint(&format!("WebDriver BiDi listening on {url}")).is_none());
        }
    }
}

#[cfg(test)]
mod page_verdict_tests {
    use super::judge_page;

    #[test]
    fn a_tree_without_the_page_is_closed_even_while_the_process_still_runs() {
        assert_eq!(judge_page(false, Ok(false), true, true), (false, true));
    }
    #[test]
    fn a_closed_page_stays_closed_when_the_dying_connection_cannot_answer() {
        // Firefox needs a few seconds to quit after its window closed: the tree call fails then, and the
        // process still runs. That is no reason to call the page open again.
        let (open, gone) = judge_page(false, Ok(false), true, true);
        assert!(!open && gone);
        assert_eq!(judge_page(gone, Err(()), false, true), (false, true));
        assert_eq!(judge_page(gone, Ok(true), true, true), (false, true), "a context that is gone does not return");
    }
    #[test]
    fn a_hiccup_before_the_page_was_seen_gone_keeps_it_open() {
        assert_eq!(judge_page(false, Err(()), true, false), (true, false), "connection fine, one call failed");
        assert_eq!(judge_page(false, Err(()), false, true), (true, false), "a held-up command while the browser runs");
        assert_eq!(judge_page(false, Err(()), false, false), (false, false), "no connection and no process");
        assert_eq!(judge_page(false, Ok(true), true, true), (true, false));
    }
}

#[cfg(test)]
mod error_code_tests {
    use super::FirefoxError::{self, *};

    #[test]
    fn every_start_error_has_a_fixed_code_that_names_the_reason() {
        let all = [
            (NotInstalled, "not_installed"),
            (InvalidInstallation, "invalid_installation"),
            (InvalidProfile, "invalid_profile"),
            (ProfileBusy, "profile_busy"),
            (Unavailable, "unavailable"),
            (StartupTimeout, "startup_timeout"),
            (CertificateCache, "certificate_cache"),
            (Cancelled, "cancelled"),
            (ManualOwnership, "manual_ownership"),
        ];
        for (error, code) in all {
            assert_eq!(FirefoxError::code(&error), code);
            assert!(code.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{code} is a plain name, never page or user data");
        }
    }
}
