use super::{DesktopRuntime, reset_session_blocking};
use ceh_core::appointment_budget::WaitReason;
use ceh_core::model::PageKind;
use ceh_desktop::search::{Control, SearchSnapshot};
use ceh_services::{
    notifications::{
        HttpDelivery,
        bot_control::{Action, ControlChannel, MenuProfile, Status, StatusDetails},
    },
    secrets::{Vault, native::NativeBackend},
};
use std::{
    path::Path,
    time::{Duration, SystemTime},
};
use tauri::{Manager, WebviewWindow};

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let path = path.join("tasks.yml");
    let metadata = path.metadata().ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

fn status(snapshot: Option<&SearchSnapshot>, profile: &str, valid: bool) -> Status {
    let Some(state) = snapshot else {
        return Status {
            label: "Статус недоступен.",
            actions: vec![],
            details: StatusDetails::default(),
        };
    };
    let (label, actions) = if !state.active {
        let actions = if valid {
            vec![Action::Start, Action::Reset]
        } else {
            vec![]
        };
        (
            if state.error.is_some() {
                "Поиск остановлен с ошибкой"
            } else {
                "Готов к запуску"
            },
            actions,
        )
    } else if state.profile.as_deref() != Some(profile) {
        ("Работает другой профиль.", vec![])
    } else if state.manual {
        ("Ручное управление", vec![])
    } else if state.paused {
        ("Пауза", vec![Action::Resume, Action::Stop, Action::Reset])
    } else {
        let mut actions = vec![Action::Pause, Action::Stop, Action::Reset];
        if matches!(
            state.page,
            Some(
                PageKind::Province
                    | PageKind::Procedure
                    | PageKind::ServiceInfo
                    | PageKind::Applicant
                    | PageKind::ApplicantNoSlots
                    | PageKind::RequestMenu
                    | PageKind::RequestNoSlots
                    | PageKind::RequestNoSlotsRestart
                    | PageKind::PostContactNoSlots
                    | PageKind::Office
                    | PageKind::Contact
            )
        ) {
            actions.push(Action::StartOver);
        }
        if matches!(
            state
                .appointment_budget
                .as_ref()
                .and_then(|b| b.wait_reason),
            Some(WaitReason::Window | WaitReason::CodOper)
        ) {
            actions.push(Action::TryNow);
        }
        ("В работе", actions)
    };
    let details = if state.profile.as_deref() == Some(profile) { details(state) } else { StatusDetails::default() };
    Status { label, actions, details }
}

/// Whole seconds between `now` and an earlier moment, never negative.
fn seconds_since(now: i64, at: i64) -> u64 {
    (now - at).max(0) as u64 / 1000
}

/// The numbers under the status: how long the search runs, its checks, where it is and today's attempts.
fn details(state: &SearchSnapshot) -> StatusDetails {
    let now = ceh_desktop::current_time().map(|now| now.as_millis()).ok();
    let last_action = state.rows.last().map(|row| row.ended_at.unwrap_or(row.time));
    let browser = state.browser.as_deref().map(ceh_desktop::notification_worker::browser_label);
    if !state.active {
        // A stopped search says why, in words that name its browser.
        return StatusDetails { browser: state.error.and(browser), stop_reason: state.error.map(str::to_owned), ..Default::default() };
    }
    StatusDetails {
        browser,
        running_seconds: state.started_at.zip(now).map(|(at, now)| seconds_since(now, at)),
        checks: Some(state.counters.checks),
        last_action_seconds: last_action.zip(now).map(|(at, now)| seconds_since(now, at)),
        page: state.page.and_then(|page| serde_json::to_value(page).ok()).and_then(|page| page.as_str().map(str::to_owned)),
        // A paused search runs no check: a deadline left from before the pause is not a countdown.
        next_check_seconds: state.deadline.zip(now).filter(|_| !state.paused).map(|(due, now)| (due - now).max(0) as u64 / 1000),
        attempts: state.appointment_budget.as_ref().filter(|budget| !budget.disabled).map(|budget| (budget.remaining, budget.target)),
        lot: state.lot.clone(),
        stop_reason: None,
    }
}

fn execute(runtime: &DesktopRuntime, window: &WebviewWindow, id: &str, action: Action) -> bool {
    let Ok(snapshot) = runtime.search.snapshot() else {
        return false;
    };
    if !status(Some(&snapshot), id, true).actions.contains(&action) {
        return false;
    }
    let result = match action {
        Action::Start => {
            let result = runtime
                .search
                .start(&runtime.root, id, window.clone(), runtime.sound.clone());
            // Like a start from the window: the copied report says when and how the search began.
            let event = match &result {
                Ok(()) => serde_json::json!({"result": "started", "source": "telegram"}),
                Err(code) => serde_json::json!({"result": code, "source": "telegram"}),
            };
            ceh_desktop::app_events::record(&runtime.root, "search_start", event);
            result
        }
        Action::Pause | Action::Resume | Action::Stop => {
            let command = match action {
                Action::Pause => Control::Pause,
                Action::Resume => Control::Resume,
                _ => Control::Stop,
            };
            let result = runtime.search.control_for_profile(command, Some(id));
            if result.is_ok()
                && let Ok(mut playback) = runtime.sound.lock()
            {
                let _ = playback.stop();
            }
            result
        }
        Action::Reset => reset_session_blocking(runtime, id).map(|_| ()),
        Action::TryNow => runtime.search.try_now_for_profile(id),
        Action::StartOver => runtime.search.start_over_for_profile(id),
        Action::Status | Action::Back => return false,
    };
    result.is_ok()
}

pub(super) fn start(window: WebviewWindow) {
    let _ = std::thread::Builder::new()
        .name("ceh-telegram-control".into())
        .spawn(move || {
            let Ok(http) = HttpDelivery::new() else {
                return;
            };
            let vault = Vault::new(NativeBackend::new());
            let app = window.app_handle().clone();
            let runtime = app.state::<DesktopRuntime>();
            let present = || app.get_webview_window("main").is_some();
            let mut previous = None;
            let announced = std::cell::Cell::new(None);
            while present() {
                if let Some(revision) = stamp(&runtime.root)
                    && previous != Some(revision)
                {
                    previous = Some(revision);
                    if let Ok(data) = ceh_desktop::bootstrap(&runtime.root, ceh_desktop::system_language())
                        && let Some(profile) = data
                            .profiles
                            .iter()
                            .find(|p| Some(&p.id) == data.selected_profile.as_ref())
                        && let Ok(config) = ceh_desktop::notification_editor::runtime_config(
                            &runtime.root,
                            &profile.id,
                        )
                        && let Some(channel) = ControlChannel::from_config(&config, &vault)
                    {
                        let current = || present() && stamp(&runtime.root) == Some(revision);
                        channel.run(
                            &http,
                            &MenuProfile {
                                label: &profile.label,
                                language: &data.preferences.language,
                            },
                            current,
                            || {
                                status(
                                    runtime.search.snapshot().ok().as_ref(),
                                    &profile.id,
                                    profile.valid,
                                )
                            },
                            || {
                                if config["telegram"]["menu_on_start"] != true {
                                    return false;
                                }
                                let Ok(snapshot) = runtime.search.snapshot() else { return false };
                                if !snapshot.active || snapshot.profile.as_deref() != Some(&profile.id)
                                    || announced.get() == Some(snapshot.start_revision)
                                {
                                    return false;
                                }
                                announced.set(Some(snapshot.start_revision));
                                true
                            },
                            |action| current() && execute(&runtime, &window, &profile.id, action),
                        );
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
}
