//! Offline structure reconnaissance of the ICP site for the `recoger` (TIE pickup) flow, development only.
//!
//! Purpose: walk one province with the app's own session driver in a fresh temporary Firefox profile,
//! record the structure of every page (`ceh_browser::learning::read_page`) up to the applicant form, and
//! for a `same_form` province repeat the walk once per office, noting whether the office offers the
//! service (`lot` stays null). With `--lots` each office is walked in full up to `acInfo` for its last
//! announced lot too, at several loads per office instead of one. The pacing, 429 backoff, block escalation and retry rules are the
//! pure ones in `ceh_cli::recon`; this file is only the browser, driver-loop and file-writing glue.
//!
//! Hard limits:
//! - An office pass ends on `acInfo` (the page after the service, which shows the last lot): "Entrar" is never
//!   pressed, so the applicant form is never reached. As a second guard, before every page effect the page must
//!   pass `recon::may_execute`, which refuses the applicant form and everything after it.
//! - No headless mode is supported.
//! - Without `--i-am-the-owner-run` nothing is opened: the plan is printed and the process exits.
//!
//! Usage:
//!   cargo run -p ceh-cli --example recon_probe -- --province Madrid
//!   cargo run -p ceh-cli --example recon_probe -- --province Madrid --i-am-the-owner-run
//!   cargo run -p ceh-cli --example recon_probe -- --province Madrid --offices "A;B" --browser firefox \
//!     --out .local/recon/2026-12-08 --resume
use ceh_browser::{
    DispatchGate,
    firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease},
    learning::{LearningPage, read_page},
    session_driver::{DriverUpdate, SessionDriver, SessionSamples},
};
use ceh_cli::recon::{
    self, BlockNext, BlockPolicy, Browser, OfficeResult, Pace, Progress,
    RetryNext, RetryPolicy, may_execute, office_targets, parse_offices, recorded_prefilter_options,
    service_signature,
};
use ceh_core::{
    lot::last_lot,
    model::{PageKind, SessionId},
    profiles::ProfileDraft,
    timings::AssistTimings,
};
use serde::Serialize;
#[cfg(unix)]
use std::{
    fs::Permissions,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const START_URL: &str = "https://icp.administracionelectronica.gob.es/icpplus/index.html";
const RUNTIME_DIR: &str = ".local/builds/work/recon-probe";
const PASS_TIMEOUT_SECS: u64 = 240;
/// The start of the error a pass returns when the page stopped moving for its whole budget.
const PASS_TIMEOUT_PREFIX: &str = "pass timeout";
/// The structural pass met a 429: wait and start it again (never the end of the run).
const RATE_LIMITED: &str = "rate_limited";

struct Args {
    province: String,
    offices: Option<Vec<String>>,
    browser: Browser,
    out: PathBuf,
    resume: bool,
    /// Walk every office in full to read its last lot instead of the quick answer on the service page.
    lots: bool,
    owner: bool,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut province = None;
    let mut offices = "all".to_owned();
    let mut browser = "firefox";
    let mut out = None;
    let mut resume = false;
    let mut lots = false;
    let mut owner = false;
    let mut i = 1;
    while i < argv.len() {
        match argv[i].as_str() {
            "--province" => {
                i += 1;
                province = Some(argv.get(i).filter(|v| !v.trim().is_empty()).ok_or("--province needs a value")?.clone());
            }
            "--offices" => {
                i += 1;
                offices = argv.get(i).ok_or("--offices needs a value")?.clone();
            }
            "--browser" => {
                i += 1;
                browser = argv.get(i).ok_or("--browser needs a value")?.as_str();
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(argv.get(i).ok_or("--out needs a value")?));
            }
            "--resume" => resume = true,
            "--lots" => lots = true,
            "--i-am-the-owner-run" => owner = true,
            other => return Err(format!("unknown argument {other}")),
        }
        i += 1;
    }
    let browser = match browser {
        "firefox" => Browser::Firefox,
        "camoufox" => Browser::Camoufox,
        other => return Err(format!("--browser must be firefox or camoufox, got {other}")),
    };
    let out = out.unwrap_or_else(|| PathBuf::from(".local/recon").join(recon::date_folder(wall_ms())));
    Ok(Args {
        province: province.ok_or("--province is required")?,
        offices: parse_offices(&offices),
        browser,
        out,
        resume,
        lots,
        owner,
    })
}

fn wall_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn uuid_like() -> [u8; 8] {
    let n = wall_ms();
    (n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)).to_le_bytes()
}

fn unit() -> f64 {
    u64::from_le_bytes(uuid_like()) as f64 / u64::MAX as f64
}

/// The fake applicant: only the province comes from the argument, the office is set per pass.
fn profile(province: &str, office: &str) -> ProfileDraft {
    ProfileDraft {
        id: "recoger".into(), label: "recoger".into(), enabled: true,
        procedure: "recoger".into(),
        province: province.into(), office: office.into(), document_type: "NIE".into(),
        document_number: "X0000000T".into(), full_name: "FICTITIOUS PERSON".into(), nationality: "RUSIA".into(),
        phone: "600000000".into(), email: "fixture@example.test".into(), access_mode: "certificate".into(),
        clave_method: "movil".into(), fill_mode: "manual".into(), no_slots_mode: "salir".into(),
        applicant_no_slots_mode: "wait".into(), subprocedure: None, timezone: "Europe/Madrid".into(),
        browser_session: "persistent".into(), browser: "firefox".into(),
    }
}

fn ensure_dir(path: &Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder.recursive(true).create(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    let file = open_private(&mut options, path)?;
    (&file).write_all(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Opens `path` readable by the owner only; Windows keeps the folder's inherited access.
fn open_private(options: &mut OpenOptions, path: &Path) -> Result<std::fs::File, String> {
    #[cfg(unix)]
    options.mode(0o600);
    let file = options.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    file.set_permissions(Permissions::from_mode(0o600)).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file)
}

fn save_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_private(path, &bytes)
}

fn append_jsonl(path: &Path, row: &serde_json::Value) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    let mut file = open_private(&mut options, path)?;
    let line = serde_json::to_string(row).map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| format!("{}: {e}", path.display()))
}

/// Why the fixed page or hold reason has not settled an office yet: the terminal page kind
/// (`Blocked`/`RateLimited`/stop page) the caller must escalate, and the lot of the last
/// `acInfo` page the pass saw.
type PassOutcome = (Option<&'static str>, Option<String>, Option<PageKind>);

/// What the structural pass settled on: the layout name, the office targets of a `same_form`
/// province (empty otherwise) and the service label exactly as the site shows it, if visible.
struct Structure {
    layout: String,
    targets: Vec<String>,
    service_label: Option<String>,
    /// The browser still standing on the service page of a `same_form` province.
    session: Option<Session>,
}

/// The shared pacing state of a run: load window, 429 backoff, block escalation, per-office
/// retry policy and the monotonic load counter written into `path.jsonl`.
struct Pacing {
    pace: Pace,
    block: BlockPolicy,
    retry: RetryPolicy,
    load_no: u64,
}

fn hold_reason(update: &DriverUpdate) -> Option<&str> {
    update.report["flow"]["hold_reason"].as_str()
}

/// How long one pass may take: the fixed budget plus one burst pause (a pass may straddle one).
fn pass_budget(_pacing: &Pacing) -> Duration {
    Duration::from_secs(PASS_TIMEOUT_SECS) + Duration::from_millis(recon::PAUSE_MS)
}

/// Where the learned pace is kept between runs (one IP: the next province starts from it).
const PACE_FILE: &str = ".local/recon/pace.json";

fn load_pace() -> Pace {
    std::fs::read(PACE_FILE).ok()
        .and_then(|raw| serde_json::from_slice::<Pace>(&raw).ok())
        .unwrap_or_default()
}

fn save_pace(pace: &Pace) -> Result<(), String> {
    ensure_dir(Path::new(PACE_FILE).parent().unwrap_or(Path::new(".")))?;
    save_json(Path::new(PACE_FILE), pace)
}

/// Wait until the learned pace allows one more page load (the spacing, or the pause after a burst).
fn pace(pacing: &mut Pacing) {
    loop {
        let wait = pacing.pace.wait_needed(wall_ms(), unit());
        if wait == 0 {
            return;
        }
        if wait > 60_000 {
            println!("pause: {} s after a burst of {} loads", wait / 1000, pacing.pace.budget);
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
}

/// One line per change of what the driver sees and plans (page kind, hold reason, effects): the
/// trail that explains where a pass waited or stopped. Names only, never page text or values.
fn trace(dir: &Path, last: &mut String, update: &DriverUpdate) -> Result<(), String> {
    let effects: Vec<String> = update.effects.iter().map(|effect| format!("{effect:?}").split(['{', '(', ' ']).next().unwrap_or_default().to_owned()).collect();
    let row = serde_json::json!({
        "kind": format!("{:?}", update.observation.kind),
        "hold": hold_reason(update),
        "phase": update.report["flow"]["phase"],
        "effects": effects,
    });
    let key = row.to_string();
    if *last != key {
        ensure_dir(dir)?;
        append_jsonl(&dir.join("trace.jsonl"), &serde_json::json!({"unix_ms": wall_ms(), "step": row}))?;
        *last = key;
    }
    Ok(())
}

/// The last path segment of a recorded page (`acInfo`, `acEntrada`, ...).
fn endpoint_of(page: &LearningPage) -> &str {
    page.path.rsplit('/').next().unwrap_or_default()
}

/// One browser session with its driver; a fresh temporary profile every time it is opened.
struct Session {
    browser: OwnedFirefox,
    context: String,
    driver: SessionDriver,
    clock: Instant,
}

impl Session {
    fn open(province: &str, office: &str, pacing: &mut Pacing) -> Result<Self, String> {
        let installation = FirefoxInstallation::discover().map_err(|e| format!("{e:?}"))?;
        ensure_dir(Path::new(RUNTIME_DIR))?;
        let runtime = Path::new(RUNTIME_DIR).canonicalize().map_err(|e| e.to_string())?;
        let lease = ProfileLease::temporary(&runtime).map_err(|e| format!("{e:?}"))?;
        let mut browser = OwnedFirefox::start(&installation, lease, false, &AtomicBool::new(false))
            .map_err(|e| format!("{e:?} {:?}", ceh_browser::firefox::take_start_detail()))?;
        let context = browser.context().to_owned();
        let session = SessionId::new(format!("recon-{}", uuid_like()[0])).map_err(|e| format!("{e:?}"))?;
        let gate = DispatchGate::new(session.clone());
        let samples = SessionSamples {
            first_bootstrap: unit(), second_bootstrap: unit(), reload: unit(),
            contact_typing: unit(), typing: unit(),
        };
        let driver = SessionDriver::with_samples(
            &context, session, profile(province, office), AssistTimings::default(), gate, samples,
        )
        .map_err(|e| format!("{e:?}"))?;
        // The start page is a load like any other.
        pace(pacing);
        // A fresh browser may refuse the first navigation; the app tries again too. No request
        // reaches the site while the browser refuses.
        let mut attempt = 0;
        while let Err(error) = browser.connection().call(
            "browsingContext.navigate",
            serde_json::json!({"context": context, "url": START_URL, "wait": "none"}),
        ) {
            attempt += 1;
            eprintln!("navigate attempt {attempt}: {error:?}");
            if attempt >= 10 {
                return Err(format!("navigate {error:?}"));
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        Ok(Self { browser, context, driver, clock: Instant::now() })
    }

    fn mono(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// Close the browser; the temporary profile lease is dropped with it.
    fn close(&mut self) {
        let _ = self.browser.stop();
    }

    /// Read the observed document's structure and record it as `<dir>/NNNN.json`, appending one
    /// `path.jsonl` row (unix-ms, endpoint, PageKind, load number). Read only.
    fn record(&mut self, dir: &Path, index: u32, load_no: u64, kind: PageKind) -> Result<LearningPage, String> {
        // The same target the app's learning recorder reads through.
        let page = read_page(self.browser.connection(), &serde_json::json!({"context": &self.context, "sandbox": "ceh"}))
            .map_err(|e| format!("read_page {kind:?}: {e:?}"))?;
        let endpoint = endpoint_of(&page);
        ensure_dir(dir)?;
        save_json(&dir.join(recon::page_file_name(index)), &page)?;
        append_jsonl(
            &dir.join("path.jsonl"),
            &serde_json::json!({"unix_ms": wall_ms(), "endpoint": endpoint, "kind": format!("{kind:?}"), "load": load_no}),
        )?;
        Ok(page)
    }
    /// One driver pass from the start page until the flow stops on a page the recon may not act on.
    fn pass(&mut self, dir: &Path, pacing: &mut Pacing, index: &mut u32) -> Result<PassOutcome, String> {
        let deadline = Instant::now() + pass_budget(pacing);
        let mut seen: Option<String> = None;
        let mut recorded: Option<String> = None;
        let mut last_trace = String::new();
        let outcome = loop {
            if Instant::now() > deadline {
                return Err(format!("{PASS_TIMEOUT_PREFIX} after {}s at {}", pass_budget(pacing).as_secs(), dir.display()));
            }
            let mono = self.mono();
            let driver = &mut self.driver;
            let connection = self.browser.connection();
            let step = match driver.plan(connection, mono) {
                Ok(step) => step,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }
            };
            let kind = step.update().observation.kind;
            let document = step.update().observation.document.as_str().to_owned();
            trace(dir, &mut last_trace, step.update())?;
            if seen.as_deref() != Some(document.as_str()) {
                seen = Some(document.clone());
                pacing.load_no += 1;
            }
            // Recorded once the page has loaded: a page read while loading is empty.
            if kind != PageKind::Loading && recorded.as_deref() != Some(document.as_str()) {
                recorded = Some(document);
                if kind != PageKind::RateLimited {
                    pacing.pace.on_load(wall_ms());
                }
                let page = self.record(dir, *index, pacing.load_no, kind)?;
                *index += 1;
                // `acInfo` follows a service the office offers and shows its last lot: the office is
                // settled here, and "Entrar" (the way to the applicant form) is never pressed.
                if endpoint_of(&page) == "acInfo" {
                    break (Some("yes"), last_lot(&page.text.join(" ")), None);
                }
            }
            if let Some(outcome) = recon::office_outcome(kind, hold_reason(step.update())) {
                break (Some(outcome), None, None);
            }
            if matches!(kind, PageKind::Blocked | PageKind::RateLimited) {
                break (None, None, Some(kind));
            }
            // The stop boundary: never act on the applicant form or anything after it.
            if !may_execute(kind) {
                break (None, None, Some(kind));
            }
            pace(pacing);
            let update = self.driver.execute(self.browser.connection(), step).map_err(|e| format!("execute {kind:?}: {e:?}"))?;
            if let Some(outcome) = recon::office_outcome(update.observation.kind, hold_reason(&update)) {
                break (Some(outcome), None, None);
            }
            if matches!(update.observation.kind, PageKind::Blocked | PageKind::RateLimited) {
                break (None, None, Some(update.observation.kind));
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        Ok(outcome)
    }

    /// Walk with an empty office until the service page. A `prefilter` select there means the
    /// `same_form` layout and gives the office targets; otherwise follow the driver to the first
    /// page it may not act on (the separate office page) and record the layout without offices.
    fn structural(province: &str, dir: &Path, pacing: &mut Pacing) -> Result<Structure, String> {
        let mut session = Self::open(province, "", pacing)?;
        let mut index = 0u32;
        let deadline = Instant::now() + pass_budget(pacing);
        let mut seen: Option<String> = None;
        let mut recorded: Option<String> = None;
        let mut last_trace = String::new();
        let mut result = loop {
            if Instant::now() > deadline {
                return Err(format!("structural pass timeout after {}s", pass_budget(pacing).as_secs()));
            }
            let mono = session.mono();
            let driver = &mut session.driver;
            let connection = session.browser.connection();
            let step = match driver.plan(connection, mono) {
                Ok(step) => step,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }
            };
            let kind = step.update().observation.kind;
            let document = step.update().observation.document.as_str().to_owned();
            trace(dir, &mut last_trace, step.update())?;
            if seen.as_deref() != Some(document.as_str()) {
                seen = Some(document.clone());
                pacing.load_no += 1;
            }
            if kind != PageKind::Loading && recorded.as_deref() != Some(document.as_str()) {
                recorded = Some(document);
                if kind != PageKind::RateLimited {
                    pacing.pace.on_load(wall_ms());
                }
                let page = session.record(dir, index, pacing.load_no, kind)?;
                index += 1;
                if kind == PageKind::Procedure
                    && let Some((offices, services)) = recorded_prefilter_options(&page.controls)
                {
                    break Ok(Structure {
                        layout: "same_form".into(),
                        targets: office_targets(&offices),
                        service_label: service_signature(&services),
                        session: None,
                    });
                }
                // Past the service page without an office select in its form: the office comes later.
                if endpoint_of(&page) == "acInfo" {
                    break Ok(Structure { layout: "office_page_separate".into(), targets: Vec::new(), service_label: None, session: None });
                }
            }
            // A rate limit before the service page: the caller waits and starts again, slower.
            if kind == PageKind::RateLimited {
                break Err(RATE_LIMITED.to_owned());
            }
            if kind == PageKind::Blocked {
                break Err("structural pass stopped: the site answered Blocked".to_owned());
            }
            if !may_execute(kind) {
                break Ok(Structure { layout: "office_page_separate".into(), targets: Vec::new(), service_label: None, session: None });
            }
            pace(pacing);
            session.driver.execute(session.browser.connection(), step).map_err(|e| format!("execute {kind:?}: {e:?}"))?;
            std::thread::sleep(Duration::from_millis(200));
        };
        match &mut result {
            Ok(structure) if structure.layout == "same_form" => structure.session = Some(session),
            _ => session.close(),
        }
        result
    }

    /// Settle one office on the service page the session already stands on: choose it the way the app does
    /// (value, `input`, `change`), which redraws the page with that office's services. One load, nothing is
    /// submitted. `None` when the page did not answer for the office: the caller walks it in full.
    fn switch_office(&mut self, office: &str, dir: &Path, pacing: &mut Pacing) -> Result<Option<bool>, String> {
        let target = serde_json::json!({"context": &self.context, "sandbox": "ceh"});
        let evaluate = |browser: &mut OwnedFirefox, expression: &str| {
            browser.connection().call("script.evaluate", serde_json::json!({
                "expression": expression, "target": target, "awaitPromise": false
            })).ok().map(|answer| answer["result"]["value"].clone())
        };
        pace(pacing);
        let choose = format!(r#"(() => {{
            const select = document.querySelector('select#sede, select#idSede, select[name=sede], select[name=idSede]');
            const option = [...(select?.options ?? [])].filter(o => !o.disabled && o.label.replace(/\s+/g, ' ').trim() === {});
            if (option.length !== 1) return null;
            if (option[0].selected) return 'chosen';
            const before = String(performance.timeOrigin);
            select.value = option[0].value;
            select.dispatchEvent(new Event('input', {{bubbles: true}}));
            select.dispatchEvent(new Event('change', {{bubbles: true}}));
            return before;
        }})()"#, serde_json::json!(office.split_whitespace().collect::<Vec<_>>().join(" ")));
        let Some(before) = evaluate(&mut self.browser, &choose).and_then(|v| v.as_str().map(str::to_owned)) else {
            return Ok(None);
        };
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            if before == "chosen" {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
            let now = evaluate(&mut self.browser, "document.readyState === 'complete' ? String(performance.timeOrigin) : ''");
            if now.as_ref().and_then(|v| v.as_str()).is_some_and(|v| !v.is_empty() && v != before) {
                break;
            }
            if Instant::now() > deadline {
                return Ok(None);
            }
        }
        pacing.load_no += 1;
        let status = evaluate(&mut self.browser, "performance.getEntriesByType('navigation')[0]?.responseStatus ?? 0");
        if status.and_then(|v| v.as_u64()) == Some(429) {
            self.record(dir, 0, pacing.load_no, PageKind::RateLimited)?;
            return Err(RATE_LIMITED.to_owned());
        }
        pacing.pace.on_load(wall_ms());
        let page = self.record(dir, 0, pacing.load_no, PageKind::Procedure)?;
        Ok(recon::redrawn_office_service(&page.controls, office))
    }
}

/// One office: walk to the applicant form and settle the result, honouring the 429 backoff,
/// the block escalation and the per-office retry policy. `Ok(false)` means the run must stop
/// with the progress already saved.
fn office_pass(
    args: &Args,
    office: &str,
    office_dir: &Path,
    progress: &mut Progress,
    pacing: &mut Pacing,
) -> Result<bool, String> {
    let mut session = Session::open(&args.province, office, pacing)?;
    let mut index = 0u32;
    let (service, lot) = loop {
        match session.pass(office_dir, pacing, &mut index) {
            Ok((Some(service), lot, _)) => break (service.to_owned(), lot),
            Ok((None, _lot, Some(PageKind::RateLimited))) => {
                // A 429 never stops the run: wait, go on slower, and keep the slower pace for later runs.
                let secs = pacing.pace.on_rate_limited(wall_ms());
                save_pace(&pacing.pace)?;
                println!("{office}: rate limited (429), waiting {secs}s, then bursts of {} loads", pacing.pace.budget);
                session.close();
                std::thread::sleep(Duration::from_secs(secs));
                // The 429 page stays in the old window: start again from the start page.
                session = Session::open(&args.province, office, pacing)?;
                continue;
            }
            Ok((None, _lot, Some(PageKind::Blocked))) => match pacing.block.on_blocked(office) {
                BlockNext::StopRun => {
                    save_progress(&args.out, progress)?;
                    return Ok(false);
                }
                BlockNext::SwitchToCamoufox | BlockNext::ResetCamoufoxProfile => {
                    session.close();
                    if pacing.block.browser() == Browser::Camoufox {
                        save_progress(&args.out, progress)?;
                        return Ok(false);
                    }
                    session = Session::open(&args.province, office, pacing)?;
                    continue;
                }
            },
            // A CAPTCHA, a server error, an expired session or a page that stopped moving: the office
            // is tried once more in a fresh session, then recorded as an error and the run goes on.
            Ok((None, _lot, Some(kind))) => {
                if !retry_office(pacing, &format!("{kind:?}").to_lowercase(), &mut session, args, office)? {
                    break (format!("error:{}", format!("{kind:?}").to_lowercase()), None);
                }
            }
            Ok((None, _lot, None)) => return Err("pass ended without an outcome".into()),
            Err(error) if error.starts_with(PASS_TIMEOUT_PREFIX) => {
                println!("{office}: {error}");
                if !retry_office(pacing, "timeout", &mut session, args, office)? {
                    break ("error:timeout".to_owned(), None);
                }
            }
            Err(error) => return Err(error),
        }
    };
    session.close();
    progress.offices.push(OfficeResult { office: office.to_owned(), service, lot });
    pacing.block.on_office_done();
    pacing.retry.reset();
    save_pace(&pacing.pace)?;
    save_progress(&args.out, progress)?;
    Ok(true)
}

/// `true` when the office gets one more try (in a fresh session), `false` when it is to be recorded as an error.
fn retry_office(pacing: &mut Pacing, kind: &str, session: &mut Session, args: &Args, office: &str) -> Result<bool, String> {
    match pacing.retry.on_error(kind) {
        RetryNext::Retry => {
            session.close();
            *session = Session::open(&args.province, office, pacing)?;
            Ok(true)
        }
        RetryNext::Fail(_) => Ok(false),
    }
}

fn save_progress(out: &Path, progress: &Progress) -> Result<(), String> {
    ensure_dir(out)?;
    save_json(&out.join("progress.json"), progress)
}

/// `summary.json`: the progress document plus the service label exactly as the site shows it.
#[derive(Serialize)]
struct Summary<'a> {
    #[serde(flatten)]
    progress: &'a Progress,
    service_label: Option<&'a str>,
}

fn save_summary(province_dir: &Path, progress: &Progress, service_label: Option<&str>) -> Result<(), String> {
    ensure_dir(province_dir)?;
    save_json(&province_dir.join("summary.json"), &Summary { progress, service_label })
}

/// Walk to the service page, waiting out a 429 or a burst with no room for the walk and one office after it.
fn open_service_page(args: &Args, dir: &Path, pacing: &mut Pacing) -> Result<Structure, String> {
    loop {
        pacing.pace.end_burst_unless_room_for(3);
        pace(pacing);
        match Session::structural(&args.province, dir, pacing) {
            Err(reason) if reason == RATE_LIMITED => {
                wait_out_rate_limit("structure", pacing)?;
            }
            other => return other,
        }
    }
}

/// A 429 never stops the run: lower the budget, keep it for later runs and wait.
fn wait_out_rate_limit(place: &str, pacing: &mut Pacing) -> Result<(), String> {
    let secs = pacing.pace.on_rate_limited(wall_ms());
    save_pace(&pacing.pace)?;
    println!("{place}: rate limited (429), waiting {secs}s, then bursts of {} loads", pacing.pace.budget);
    std::thread::sleep(Duration::from_secs(secs));
    Ok(())
}

/// The quick answer for one office on the open service page, opened again when it is gone, the burst is over or
/// it did not answer. `None` after two tries: the office gets the full walk.
fn quick_office(args: &Args, office: &str, office_dir: &Path, session: &mut Option<Session>, pacing: &mut Pacing) -> Result<Option<bool>, String> {
    for _ in 0..2 {
        if !pacing.pace.end_burst_unless_room_for(1) && let Some(mut expired) = session.take() {
            expired.close();
        }
        if session.is_none() {
            *session = open_service_page(args, &office_dir.join("reopened"), pacing)?.session;
        }
        let Some(open) = session.as_mut() else { return Ok(None) };
        let answer = open.switch_office(office, office_dir, pacing);
        if let Ok(Some(offered)) = answer {
            return Ok(Some(offered));
        }
        open.close();
        *session = None;
        match answer {
            Err(reason) if reason == RATE_LIMITED => wait_out_rate_limit(office, pacing)?,
            Err(reason) => return Err(reason),
            Ok(_) => println!("{office}: no answer on the open page"),
        }
    }
    pacing.pace.end_burst_unless_room_for(4);
    Ok(None)
}

fn run(args: &Args) -> Result<(), String> {
    let province_dir = args.out.join(&args.province);
    let structure_dir = province_dir.join("structure");
    let mut progress = if args.resume {
        let raw = std::fs::read(args.out.join("progress.json")).map_err(|e| format!("--resume: {e}"))?;
        serde_json::from_slice::<Progress>(&raw).map_err(|e| format!("--resume: {e}"))?
    } else {
        Progress { province: args.province.clone(), layout: None, offices: Vec::new() }
    };
    let mut pacing = Pacing {
        pace: load_pace(),
        block: BlockPolicy::new(args.browser),
        retry: RetryPolicy::new(),
        load_no: 0,
    };

    let mut structure = open_service_page(args, &structure_dir, &mut pacing)?;
    progress.layout = Some(structure.layout.clone());
    save_progress(&args.out, &progress)?;
    println!("{}: layout {} ({} offices)", args.province, structure.layout, structure.targets.len());

    if structure.layout != "same_form" {
        save_summary(&province_dir, &progress, structure.service_label.as_deref())?;
        println!("office walks are not attempted for layout {}", structure.layout);
        return Ok(());
    }

    let targets: Vec<String> = match &args.offices {
        Some(list) => structure.targets.iter().filter(|t| list.iter().any(|w| w == *t)).cloned().collect(),
        None => structure.targets.clone(),
    };
    for (number, office) in targets.iter().enumerate() {
        if args.resume && progress.next_office(&targets) != Some(office) {
            continue;
        }
        let office_dir = province_dir.join("offices").join(number.to_string());
        println!("office {}/{number}: {office}", targets.len());
        if args.lots {
            if let Some(mut open) = structure.session.take() {
                open.close();
            }
        } else if let Some(offered) = quick_office(args, office, &office_dir, &mut structure.session, &mut pacing)? {
            progress.offices.push(OfficeResult {
                office: office.clone(), service: if offered { "yes" } else { "no" }.into(), lot: None,
            });
            save_pace(&pacing.pace)?;
            save_progress(&args.out, &progress)?;
            continue;
        }
        if !office_pass(args, office, &office_dir, &mut progress, &mut pacing)? {
            if pacing.block.browser() == Browser::Camoufox {
                eprintln!("the site blocked Firefox: Camoufox is not started from recon_probe; progress saved to {}", args.out.join("progress.json").display());
            } else {
                println!("run stopped; progress saved to {}", args.out.join("progress.json").display());
            }
            return Ok(());
        }
    }
    if let Some(session) = &mut structure.session {
        session.close();
    }
    save_summary(&province_dir, &progress, structure.service_label.as_deref())?;
    println!("done: {} offices recorded under {}", progress.offices.len(), province_dir.display());
    Ok(())
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let args = match parse_args(&argv) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("recon_probe: {error}");
            std::process::exit(2);
        }
    };
    let offices = args.offices.as_ref().map_or_else(|| "all".to_owned(), |list| list.join(";"));
    let browser = match args.browser {
        Browser::Firefox => "firefox",
        Browser::Camoufox => "camoufox",
    };
    if !args.owner {
        println!("recon_probe plan (nothing opened; pass --i-am-the-owner-run to run it)");
        println!("  province: {}", args.province);
        println!("  offices:  {offices}");
        println!("  browser:  {browser}");
        println!("  out:      {}", args.out.display());
        println!("  resume:   {}", args.resume);
        println!("  lots:     {}", if args.lots { "read (full walk per office)" } else { "not read (pass --lots)" });
        println!("  pacing:   a load every 12 s (±20 %); a 10 min pause after each burst of {} loads (learned in {PACE_FILE}); a 429 lowers the burst, three clean bursts try one more; a 429 never stops the run", load_pace().budget);
        println!("  blocks:   a block stops the run (Camoufox is not started from recon_probe yet); captcha/server/expired: one retry per office");
        println!("  stops:    never acts on the applicant form or later (recon::may_execute); no headless");
        return;
    }
    if args.browser == Browser::Camoufox {
        eprintln!("recon_probe: --browser camoufox is not supported in recon_probe (the app bundles Camoufox inside its .app; this dev tool starts only installed Firefox)");
        std::process::exit(2);
    }
    if let Err(error) = run(&args) {
        eprintln!("recon_probe: {error}");
        std::process::exit(1);
    }
}
