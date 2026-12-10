//! Trusted desktop view models; no browser starts or native secrets read here.
mod diagnostics;
pub use diagnostics::app_events;
pub use diagnostics::crash_note;
#[cfg(feature = "shell")]
pub use diagnostics::developer;
pub use diagnostics::diagnostic_capture;
#[cfg(feature = "shell")]
pub use diagnostics::learning_recorder;
#[cfg(feature = "shell")]
use diagnostics::search_diagnostics;
pub use diagnostics::session_report;
pub use diagnostics::session_timeline;
pub use diagnostics::startup_report;

mod notifications;
#[cfg(feature = "shell")]
pub use notifications::notification_actions;
pub use notifications::notification_editor;
pub use notifications::notification_pairing;
pub use notifications::notification_worker;
pub use notifications::sound;

mod window;
pub use window::presentation;
pub use window::session_presentation;
#[cfg(all(feature = "shell", not(target_os = "macos")))]
use window::window_activation;
pub use window::window_theme;

mod runtime;
use runtime::file_output;
pub use runtime::instance_lock;
pub use runtime::keep_awake;
pub mod achievement_exports;
pub mod appointment;
pub mod coalesce;
pub mod history;
pub mod journal_log;
mod log_segments;
pub mod update_job;
use ceh_core::profiles::ProfileCatalog;
use ceh_core::{time::Timestamp, wire::parse_rfc3339};
use ceh_store::profiles::{DesktopPreferences, read_profiles};
use serde::Serialize;
use serde_json::Value;
use std::{path::Path, sync::LazyLock};
#[derive(Serialize)]
pub struct ProfileSummary {
    pub id: String,
    pub label: String,
    pub procedure: String,
    pub province: String,
    /// The office of a Recogida de TIE profile (a public office name); empty for the other services.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub office: String,
    pub valid: bool,
}
#[derive(Serialize)]
pub struct Bootstrap {
    pub version: &'static str,
    pub preview_source: &'static str,
    pub profiles: Vec<ProfileSummary>,
    pub preferences: DesktopPreferences,
    pub selected_profile: Option<String>,
    pub browser_connected: bool,
    pub import_incomplete: bool,
}
static CATALOG: LazyLock<ProfileCatalog> = LazyLock::new(|| {
    let source: Value =
        serde_json::from_str(include_str!("../../../catalogs/snapshot-2026-08-12.json"))
            .expect("shipped public catalog");
    let options = |key: &str| {
        source["selectors"][key]["options"]
            .as_array()
            .expect("catalog options")
            .iter()
            .filter_map(|v| v["label"].as_str().map(str::to_owned))
            .collect()
    };
    ProfileCatalog {
        provinces: options("provinces"),
        nationalities: options("nationalities"),
        barcelona_offices: options("barcelona_offices"),
        recoger_offices: serde_json::from_value(
            serde_json::from_str::<Value>(include_str!("../../../catalogs/recogida-offices-2026-12-09.json"))
                .expect("shipped Recogida catalog")["provinces"]
                .clone(),
        )
        .expect("Recogida catalog provinces"),
        timezones: ceh_core::time::TimeZone::available_names(),
    }
});
pub mod restart;
/// Where the Python application kept its data folders on this system.
pub fn legacy_support_dirs() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support")).into_iter().collect()
    } else if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).into_iter().collect()
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home.map(|h| h.join(".local/share")))
            .into_iter()
            .collect()
    }
}
/// The installed application's own data folder, next to where the Python version kept its folder.
pub fn application_data_root(support: &std::path::Path) -> std::path::PathBuf {
    support.join("SantaCita")
}
/// `None` only when the system has no per-user data location at all.
pub fn installed_data_root() -> Option<std::path::PathBuf> {
    legacy_support_dirs().first().map(|support| application_data_root(support))
}
/// Portable use (Windows ZIP): a plain `portable.flag` file beside the program keeps all data in `data/` next
/// to it instead of the per-user folder.
pub fn portable_data_root(program_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let flag = program_dir.join("portable.flag");
    std::fs::symlink_metadata(flag)
        .is_ok_and(|meta| meta.file_type().is_file())
        .then(|| program_dir.join("data"))
}
/// `--apply-update <zip>` on the command line (a way to exercise the whole update cycle without a release, used by the
/// Windows checks): honoured only in a portable install and only when the environment allows it.
pub fn local_update_request(args: &[String], allowed: bool, portable: bool) -> Option<std::path::PathBuf> {
    if !allowed || !portable {
        return None;
    }
    let index = args.iter().position(|a| a == "--apply-update")?;
    args.get(index + 1).filter(|path| !path.is_empty()).map(std::path::PathBuf::from)
}
/// Update a portable install in place: unpack the verified ZIP beside the program, swap the program file (the running
/// one is renamed aside), refresh the licence, and remove the unpacked copy and the download. Nothing changes when
/// the package is not a portable release. The caller starts the new program and exits.
pub fn apply_portable_update(zip: &std::path::Path, exe: &std::path::Path) -> Result<(), &'static str> {
    use ceh_services::portable_update::{extract_program, swap_program};
    let directory = exe.parent().ok_or("update_install_failed")?;
    let name = exe.file_name().and_then(|n| n.to_str()).ok_or("update_install_failed")?;
    // Beside the program, so the file swap stays on one volume.
    let staging = directory.join("update-staging");
    let _ = std::fs::remove_dir_all(&staging);
    let result = (|| {
        let new_exe = extract_program(zip, &staging, name).map_err(|_| "update_install_failed")?;
        swap_program(exe, &new_exe).map_err(|_| "update_install_failed")?;
        let _ = std::fs::copy(staging.join("LICENSE.txt"), directory.join("LICENSE.txt"));
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    if result.is_ok()
        && let Some(downloads) = zip.parent() {
            let sum = zip.with_file_name(format!("{}.sha256", zip.file_name().and_then(|n| n.to_str()).unwrap_or("")));
            let _ = std::fs::remove_file(zip);
            let _ = std::fs::remove_file(sum);
            let _ = std::fs::remove_dir(downloads);
        }
    result
}
/// Replace the AppImage the program runs from (`$APPIMAGE`) with the verified download: the new file is written
/// beside it and renamed over it (atomic; the running file keeps working until it exits), made executable, and the
/// download is removed. Nothing changes when the folder cannot be written. The caller starts it and exits.
/// Creates the first of `names` that does not exist yet in `directory`, exclusively, and returns it with the open
/// file. A name that is taken belongs to someone else: it is skipped and never touched.
pub fn create_staging_file(directory: &std::path::Path, names: impl Iterator<Item = String>) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    for name in names {
        let path = directory.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free staging name"))
}
#[cfg(unix)]
pub fn replace_appimage(package: &std::path::Path, installed: &std::path::Path) -> Result<(), &'static str> {
    use std::os::unix::fs::PermissionsExt;
    let directory = installed.parent().ok_or("update_install_failed")?;
    let name = installed.file_name().and_then(|n| n.to_str()).ok_or("update_install_failed")?;
    // A file of its own, created exclusively beside the installation: two replacements started together never
    // write to, rename or delete each other's copy. Only a file this call created is ever removed.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let names = (0..8).map(|_| format!(".{name}.update-{}-{unique}-{}", std::process::id(), COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let (staged, mut target) = create_staging_file(directory, names).map_err(|_| "update_install_failed")?;
    let result = (|| {
        let mut source = std::fs::File::open(package).map_err(|_| "update_install_failed")?;
        std::io::copy(&mut source, &mut target).map_err(|_| "update_install_failed")?;
        drop(target);
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).map_err(|_| "update_install_failed")?;
        std::fs::rename(&staged, installed).map_err(|_| "update_install_failed")
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
        return result;
    }
    if let Some(downloads) = package.parent() {
        let sum = package.with_file_name(format!("{}.sha256", package.file_name().and_then(|n| n.to_str()).unwrap_or("")));
        let _ = std::fs::remove_file(package);
        let _ = std::fs::remove_file(sum);
        let _ = std::fs::remove_dir(downloads);
    }
    result
}
/// The command that starts a downloaded AppImage as the successor of this copy: `CEH_AFTER_UPDATE` makes it wait
/// for this copy to release the data folder (the caller exits right after starting it).
pub fn appimage_command(path: &std::path::Path) -> std::process::Command {
    use std::process::Stdio;
    let mut command = std::process::Command::new(path);
    command.env("CEH_AFTER_UPDATE", "1").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}
/// First start imports the installed Python data without changing the source. A bounded
/// preflight rejects known invalid input before mutation. A late I/O failure leaves a private
/// incomplete marker so the next startup safely resumes, even when tasks.yml already copied.
pub fn auto_import(
    root: &std::path::Path,
    support_dirs: &[std::path::PathBuf],
    catalog: &ProfileCatalog,
) -> Option<String> {
    let marker=root.join(".legacy-import-incomplete");
    if marker.symlink_metadata().is_ok_and(|m|!m.file_type().is_file() || m.len()>128) {return None;}
    let pending=std::fs::read_to_string(&marker).ok().filter(|name|ceh_store::legacy_import::SOURCE_NAMES.contains(&name.as_str()));
    if root.join("tasks.yml").symlink_metadata().is_ok() && pending.is_none() {return None;}
    let own=root.canonicalize().ok();
    let found=ceh_store::legacy_import::candidates(support_dirs).into_iter().find(|c|
        (own.is_none() || c.path().canonicalize().ok()!=own) && pending.as_ref().is_none_or(|name|name==&c.name)
    )?;
    ceh_store::legacy_import::preflight(found.path()).ok()?;
    std::fs::create_dir_all(root).ok()?;
    // A valid retry marker already identifies this source. Never truncate it: an
    // interrupted retry must still be discoverable after tasks.yml has been copied.
    if pending.is_none() {
        use std::io::Write;
        let mut file=tempfile::NamedTempFile::new_in(root).ok()?;
        file.write_all(found.name.as_bytes()).ok()?;
        file.as_file().sync_all().ok()?;
        ceh_core::file_replace::replace(file, |file| file.persist(&marker)
            .map(|_| ()).map_err(|error|(error.file,error.error))).ok()?;
    }
    match ceh_store::legacy_import::import(found.path(),root,catalog) {
        Ok(_)=>{std::fs::remove_file(marker).ok()?;Some(found.name)},
        Err(_)=>None,
    }
}
/// An interrupted import is visible even if its profile list was already copied.
pub fn import_incomplete(root: &Path) -> bool {
    let path = root.join(".legacy-import-incomplete");
    path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_file() && meta.len() <= 128)
        && std::fs::read_to_string(path).is_ok_and(|name| ceh_store::legacy_import::SOURCE_NAMES.contains(&name.as_str()))
}
pub fn finish_legacy_import(root: &Path, name: &str) -> std::io::Result<()> {
    let path = root.join(".legacy-import-incomplete");
    if import_incomplete(root) && std::fs::read_to_string(&path)? == name { std::fs::remove_file(path)?; }
    Ok(())
}
/// What a rejected first navigation means: `None` when the person closed the window while the page loaded
/// (a stop, nothing to report), otherwise the error to show. Without the prepared certificate chain the
/// strict HTTPS check rejects the site, which is told apart from other failures.
pub fn navigation_failure(page_open: bool, certificate_cache_deferred: bool) -> Option<&'static str> {
    match (page_open, certificate_cache_deferred) {
        (false, _) => None,
        (true, true) => Some("browser_certificate_cache_failed"),
        (true, false) => Some("browser_navigation_failed"),
    }
}
/// A rejected navigation to the site in a window that is still there means the browser could not reach it and shows its
/// own error page: that is not the end of the search, the flow recognizes the page and tries again after its wait.
/// A missing certificate chain is a setting, not something to wait for.
pub fn site_did_not_open(failure: Option<&'static str>) -> bool {
    failure == Some("browser_navigation_failed")
}
/// A browser error after the person pressed Stop is their stop, not a failure: the wait for a closing window
/// can end on the last look, with a Stop pressed while it slept, so the request is read again once the wait is
/// over, before the statistics and the journal record how the search ended.
pub fn requested_stop_is_a_stop<T>(result: Result<T, &'static str>, finished: T, stop_requested: bool) -> Result<T, &'static str> {
    match result {
        Err(code) if stop_requested && code.starts_with("browser_") => Ok(finished),
        other => other,
    }
}
/// The same as [`navigation_failure`] for a window that may be closing right now: the person who closes the
/// browser while the first page loads leaves a window that is still listed for a moment, so the window is
/// looked at again (see [`closed_window_stop_settled`]) before the failure counts. `None` is a stop.
pub fn navigation_failure_settled(
    certificate_cache_deferred: bool,
    looks: u32,
    page_open: impl FnMut() -> bool,
    pause: impl FnMut() -> bool,
) -> Option<&'static str> {
    match closed_window_stop_settled(Err("browser_navigation_failed"), (), looks, page_open, pause) {
        Ok(()) => None,
        Err(_) => navigation_failure(true, certificate_cache_deferred),
    }
}
/// A browser error after the person closed the window is a stop (`finished`), not an error: nothing to report,
/// Start returns. `page_open` is asked only for browser errors.
pub fn closed_window_stop<T>(
    result: Result<T, &'static str>,
    finished: T,
    page_open: impl FnOnce() -> bool,
) -> Result<T, &'static str> {
    match result {
        Err(code) if code.starts_with("browser_") && !page_open() => Ok(finished),
        other => other,
    }
}
/// A window the person has just closed is still listed for a moment while the browser shuts down, so the
/// read that failed looks like a hiccup of a window that is there. Ask again (`looks` times, `pause` between
/// the looks) before the error stays: a window that is really open stays open, one that closes is a stop.
/// `pause` returns `false` when the wait must end because the person pressed Stop: the search is then their
/// stop, not a failure, and is recorded as such.
pub fn closed_window_stop_settled<T>(
    result: Result<T, &'static str>,
    finished: T,
    looks: u32,
    mut page_open: impl FnMut() -> bool,
    mut pause: impl FnMut() -> bool,
) -> Result<T, &'static str> {
    let Err(code) = result else { return result };
    if !code.starts_with("browser_") {
        return Err(code);
    }
    for look in 0..looks.max(1) {
        if !page_open() {
            return Ok(finished);
        }
        if look + 1 < looks && !pause() {
            return Ok(finished);
        }
    }
    Err(code)
}
/// How long the app waits for a window that is closing: 80 looks, 250 ms apart (about twenty seconds). Firefox
/// takes from three to over ten seconds to quit after its window closed, and an error recorded before it
/// is gone would stay in the journal as a failed step.
pub const CLOSING_WINDOW_LOOKS: u32 = 80;
/// One pause between two looks; `false` once a stop was requested, so Stop ends the wait.
pub fn closing_window_pause(stop_requested: &std::sync::atomic::AtomicBool) -> bool {
    if stop_requested.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    std::thread::sleep(std::time::Duration::from_millis(250));
    true
}
/// The certificate window of the browser (a native dialog) blocks reading the page, so the core cannot tell
/// the person in time: two seconds after the click the worker rings the reminder itself, once.
pub fn certificate_reminder_due(clicked_at_ms: Option<u64>, already_rung: bool, now_ms: u64) -> bool {
    !already_rung && clicked_at_ms.is_some_and(|at| now_ms >= at.saturating_add(2_000))
}
/// Python counts a check when the availability request (`Solicitar cita`, POST `acCitar`) is sent; waiting on
/// the applicant form and reloading it is not a check.
pub fn counts_as_check(action: ceh_core::model::ActionKind) -> bool {
    action == ceh_core::model::ActionKind::Request
}
pub fn catalog() -> &'static ProfileCatalog {
    &CATALOG
}
/// Interface languages the app is translated into.
pub const LANGUAGES: [&str; 4] = ["ru", "en", "es", "zh"];

/// The language a profile without its own choice opens in: the first system locale the app is translated into, else English.
pub fn system_language() -> &'static str {
    static LANGUAGE: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    LANGUAGE.get_or_init(|| pick_language(sys_locale::get_locales()))
}

/// The first of `locales` (BCP 47 tags, most preferred first) whose language is translated, else English.
pub fn pick_language(locales: impl IntoIterator<Item = String>) -> &'static str {
    locales
        .into_iter()
        .find_map(|tag| {
            let primary = tag.split(['-', '_']).next()?.to_ascii_lowercase();
            LANGUAGES.into_iter().find(|language| *language == primary)
        })
        .unwrap_or("en")
}

pub fn bootstrap(root: &Path, language: &str) -> Result<Bootstrap, &'static str> {
    let bundle = read_profiles(&root.join("tasks.yml"), catalog(), language)
        .map_err(|_| "profiles_unavailable")?;
    let profiles: Vec<_> = bundle
        .profiles
        .iter()
        .map(|profile| {
            let draft = &profile.validation.normalized;
            ProfileSummary {
                id: draft.id.clone(),
                label: draft.label.clone(),
                procedure: draft.procedure.clone(),
                province: draft.province.clone(),
                office: if draft.procedure == "recoger" { draft.office.clone() } else { String::new() },
                valid: profile.validation.errors.is_empty(),
            }
        })
        .collect();
    let selected_profile = bundle
        .last_profile_id
        .filter(|id| profiles.iter().any(|p| &p.id == id))
        .or_else(|| profiles.first().map(|p| p.id.clone()));
    Ok(Bootstrap {
        version: env!("CARGO_PKG_VERSION"),
        preview_source: "isolated",
        profiles,
        preferences: bundle.preferences,
        selected_profile,
        browser_connected: false,
        import_incomplete: import_incomplete(root),
    })
}
/// Both navigation and every command enforce this; no remote capability or caller paths.
pub fn trusted_origin(label: &str, value: &str) -> bool {
    if label != "main" {
        return false;
    }
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    matches!(
        (url.scheme(), url.host_str(), url.port()),
        ("tauri", Some("localhost"), None) | ("http" | "https", Some("tauri.localhost"), None)
    ) || (cfg!(debug_assertions)
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(1420))
}

#[derive(Serialize)]
pub struct ProfileEditor {
    pub draft: ceh_core::profiles::ProfileDraft,
    pub revision: String,
    pub timings: ceh_core::timings::AssistTimings,
    /// Appointment protection of the profile (defaults for a new one).
    pub protection: ceh_core::appointment_budget::AppointmentPolicy,
    pub provinces: Vec<String>,
    pub nationalities: Vec<String>,
    /// Offices that offer Recogida de TIE, by province.
    pub recoger_offices: std::collections::BTreeMap<String, Vec<String>>,
}
pub fn profile_editor(root: &Path, id: Option<&str>) -> Result<ProfileEditor, &'static str> {
    use ceh_core::profiles::ProfileDraft;
    let bundle = read_profiles(&root.join("tasks.yml"), catalog(), crate::system_language())
        .map_err(|_| "profiles_unavailable")?;
    let draft = if let Some(id) = id {
        bundle
            .profiles
            .iter()
            .find(|p| p.validation.normalized.id == id)
            .map(|p| p.validation.normalized.clone())
            .ok_or("profile_missing")?
    } else {
        ProfileDraft {
            id: String::new(),
            label: String::new(),
            enabled: true,
            procedure: "huellas".into(),
            province: String::new(),
            office: String::new(),
            document_type: "NIE".into(),
            document_number: String::new(),
            full_name: String::new(),
            nationality: String::new(),
            phone: String::new(),
            email: String::new(),
            access_mode: "certificate".into(),
            clave_method: "movil".into(),
            fill_mode: "manual".into(),
            no_slots_mode: "salir".into(),
            applicant_no_slots_mode: "wait".into(),
            subprocedure: None,
            timezone: bundle
                .raw()
                .root()
                .get("settings")
                .and_then(|v| v.get("timezone"))
                .and_then(|v| v.scalar_text())
                .unwrap_or_else(|| "Europe/Madrid".into()),
            browser_session: "persistent".into(),
            browser: "firefox".into(),
        }
    };
    let timings = if let Some(id) = id {
        bundle
            .profiles
            .iter()
            .find(|p| p.validation.normalized.id == id)
            .and_then(|p| p.timings.clone())
            .ok_or("timings_unavailable")?
    } else {
        Default::default()
    };
    let protection = id
        .and_then(|id| bundle.profiles.iter().find(|p| p.validation.normalized.id == id))
        .and_then(|p| p.appointment_policy.clone())
        .unwrap_or_default()
        .without_minimum_pause();
    Ok(ProfileEditor {
        timings,
        protection,
        draft,
        revision: bundle.revision().to_owned(),
        provinces: catalog().provinces.clone(),
        nationalities: catalog().nationalities.clone(),
        recoger_offices: catalog().recoger_offices.clone(),
    })
}

/// Fixed preview-owned directory; never takes a caller-provided path or follows its symlink.
pub fn diagnostics_directory(root: &Path) -> Result<std::path::PathBuf, &'static str> {
    // Where the search writes its session folders (`sessions/<id>/timeline.jsonl`, snapshots, screenshots).
    let path = root.join("data").join("diagnostics");
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&path)
        .map_err(|_| "diagnostics_unavailable")?;
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| "diagnostics_unavailable")?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("diagnostics_unavailable");
    }
    Ok(path)
}

/// Fixed storage and an existing profile only; no caller-controlled paths or migration.
pub fn profile_statistics(
    root: &Path,
    id: &str,
) -> Result<Option<ceh_store::statistics::Dashboard>, &'static str> {
    let now = current_time()?;
    profile_statistics_at(root, id, now)
}
/// Injected clock for deterministic local-day boundaries; the IPC supplies its own clock.
pub fn profile_statistics_at(
    root: &Path,
    id: &str,
    now: Timestamp,
) -> Result<Option<ceh_store::statistics::Dashboard>, &'static str> {
    let profiles = bootstrap(root, crate::system_language())?;
    if !profiles.profiles.iter().any(|profile| profile.id == id) {
        return Err("profile_not_found");
    }
    // Notices seen before the database knew their session are matched now. Journals live in the Python
    // debug folder (`<runtime>/debug`) or in this app's diagnostics folder. Best effort: only an existing,
    // migrated database is written, and a failure never blocks the dashboard.
    for journals in [root.join("debug"), root.join("data/diagnostics")] {
        let _ = ceh_store::notices::restore_applicant_notices_file(
            &root.join("data/profile-statistics.sqlite3"),
            id,
            &journals,
        );
    }
    let mut data = ceh_store::statistics::dashboard_file(
        &root.join("data/profile-statistics.sqlite3"),
        id,
        now,
    )
    .map_err(|_| "statistics_unavailable")?;
    let path = root.join("data/achievements.json");
    let records = match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return Err("statistics_unavailable"),
        Ok(metadata) if !metadata.file_type().is_file() => return Err("statistics_unavailable"),
        Ok(_) => ceh_services::exports::AchievementStore::new(&path)
            .list(id)
            .map_err(|_| "statistics_unavailable")?,
    };
    let appointment_budget = ceh_store::appointment_budget::BudgetStore::load_profile(&root.join("data"), id)
        .ok().flatten().and_then(|mut budget| {
            let loaded = ceh_store::profiles::read_profiles(&root.join("tasks.yml"), catalog(), crate::system_language()).ok()?;
            let policy = loaded.profiles.into_iter().find(|p| p.validation.normalized.id == id)?.appointment_policy?;
            serde_json::to_value(budget.summary(now, &policy, false)).ok()
        });
    if data.is_none() && records.is_empty() && appointment_budget.is_none() {
        return Ok(None);
    }
    let bounds = ceh_store::periods::bounds(ceh_store::periods::Period::Today, now)
        .map_err(|_| "statistics_unavailable")?;
    let mut today = 0_u64;
    for record in &records {
        let date = record
            .get("recorded_at")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339)
            .ok_or("statistics_unavailable")?;
        if bounds.start.is_some_and(|start| date >= start)
            && bounds.end.is_some_and(|end| date < end)
        {
            today += 1;
        }
    }
    let data = data.get_or_insert_with(|| ceh_store::statistics::Dashboard {
        all: serde_json::json!({}),
        today: serde_json::json!({}),
        offices: Vec::new(),
    });
    data.all["successes"] = serde_json::json!(records.len());
    data.today["successes"] = serde_json::json!(today);
    if let Some(budget) = appointment_budget {
        data.today["appointment_budget"] = budget;
    }
    Ok(Some(data.clone()))
}

fn budget_profile(
    root: &Path,
    id: &str,
) -> Result<(ceh_core::profiles::ProfileDraft, Option<ceh_core::appointment_budget::AppointmentPolicy>), &'static str> {
    let bundle = read_profiles(&root.join("tasks.yml"), catalog(), crate::system_language()).map_err(|_| "profiles_unavailable")?;
    let loaded = bundle
        .profiles
        .into_iter()
        .find(|p| p.validation.normalized.id == id)
        .ok_or("profile_not_found")?;
    Ok((loaded.validation.normalized, loaded.appointment_policy))
}
fn is_lock_contention(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::WouldBlock
}
/// Today's budget of a profile while no search runs (Python `current_daily_budget`). A profile that never
/// searched shows the base budget and nothing is written; a stored file whose day passed is saved reset.
pub fn appointment_budget_view(
    root: &Path,
    id: &str,
    now: Timestamp,
) -> Result<Option<ceh_core::appointment_budget::BudgetSummary>, &'static str> {
    let (draft, policy) = budget_profile(root, id)?;
    let Some(policy) = policy else { return Ok(None) };
    let data = root.join("data");
    let stored = ceh_store::appointment_budget::BudgetStore::load_profile(&data, id).map_err(|_| "appointment_budget_unavailable")?;
    let existed = stored.is_some();
    let mut budget = stored.unwrap_or_default();
    let day = |budget: &ceh_core::appointment_budget::AppointmentBudget| serde_json::to_value(budget).ok().map(|v| v["day"].clone());
    let before = day(&budget);
    let summary = budget.summary(now, &policy, false);
    if existed
        && day(&budget) != before
        && let Ok(store) = ceh_store::appointment_budget::BudgetStore::open_saved(&data, &draft)
    {
        let _ = store.save(&budget);
    }
    Ok(Some(summary))
}
/// Set (or clear with `None`) today's manual budget while no search runs.
pub fn set_idle_daily_target(
    root: &Path,
    id: &str,
    target: Option<u32>,
    now: Timestamp,
) -> Result<ceh_core::appointment_budget::BudgetSummary, &'static str> {
    if target.is_some_and(|value| value == 0 || value > i32::MAX as u32) {
        return Err("invalid_target");
    }
    let (draft, policy) = budget_profile(root, id)?;
    let policy = policy.ok_or("profile_invalid")?;
    let data = root.join("data");
    let store = ceh_store::appointment_budget::BudgetStore::open_saved(&data, &draft).map_err(|error| {
        if is_lock_contention(&error) { "budget_in_use" } else { "appointment_budget_unavailable" }
    })?;
    let mut budget = store.load().map_err(|_| "appointment_budget_unavailable")?;
    budget.set_daily_target(target, now, &policy).map_err(|_| "invalid_target")?;
    store.save(&budget).map_err(|_| "appointment_budget_unavailable")?;
    store.remember_profile(&data, id).map_err(|_| "appointment_budget_unavailable")?;
    Ok(budget.summary(now, &policy, false))
}

/// The home folder the reports replace with `~`: `HOME`, or on Windows (which has none) `USERPROFILE`.
pub fn home_dir() -> String {
    home_from(std::env::var("HOME").ok(), std::env::var("USERPROFILE").ok())
}
/// The first of the two that is set and not empty.
pub fn home_from(home: Option<String>, user_profile: Option<String>) -> String {
    [home, user_profile].into_iter().flatten().find(|value| !value.is_empty()).unwrap_or_default()
}
pub fn current_time() -> Result<Timestamp, &'static str> {
    Timestamp::from_millis(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|duration| i64::try_from(duration.as_millis()).ok())
            .ok_or("statistics_unavailable")?,
    )
    .ok_or("statistics_unavailable")
}

/// Debug preview accepts named, previously prepared copies, never an arbitrary runtime path.
pub fn preview_runtime_root(
    base: &Path,
    source: Option<&str>,
) -> Result<(std::path::PathBuf, &'static str), &'static str> {
    let Some(source) = source else {
        return Ok((base.join("rust-preview"), "isolated"));
    };
    if !["stable", "historical", "json-only", "experimental"].contains(&source) {
        return Err("preview_copy_invalid");
    }
    let parent = base.canonicalize().map_err(|_| "preview_copy_missing")?;
    let root = parent
        .join("legacy-compat")
        .join(source)
        .join("rust")
        .canonicalize()
        .map_err(|_| "preview_copy_missing")?;
    if !root.starts_with(&parent)
        || !root
            .join("tasks.yml")
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_file())
    {
        return Err("preview_copy_invalid");
    }
    Ok((root, "legacy_copy"))
}

#[cfg(feature = "shell")]
pub mod search;
