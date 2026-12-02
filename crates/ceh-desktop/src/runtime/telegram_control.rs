use super::{DesktopRuntime, reset_session_blocking};
use ceh_core::appointment_budget::WaitReason;
use ceh_core::model::PageKind;
use ceh_desktop::search::{Control, SearchSnapshot};
use ceh_services::{
    notifications::{
        HttpDelivery,
        bot_control::{Action, ControlChannel, MenuProfile, Status},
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
    Status { label, actions }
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
            runtime
                .search
                .start(&runtime.root, id, window.clone(), runtime.sound.clone())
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
                    if let Ok(data) = ceh_desktop::bootstrap(&runtime.root, "ru")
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
