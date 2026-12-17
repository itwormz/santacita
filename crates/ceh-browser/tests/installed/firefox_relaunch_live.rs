//! Real Firefox behind a launcher that acts as Firefox finishing an update: the first start quits at once without an
//! error and Firefox runs again on its own, on the same profile, out of the app's reach. The app ends that one and
//! starts its own. Unix only (the launcher is a shell script). Run with `-- --ignored --nocapture`.
#![cfg(unix)]
use ceh_browser::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
use std::{os::unix::fs::PermissionsExt, sync::atomic::AtomicBool};

#[test]
#[ignore = "launches the installed Firefox twice"]
fn a_firefox_that_relaunched_itself_to_update_is_replaced_by_the_apps_own() {
    let Ok(real) = FirefoxInstallation::discover() else { return ceh_browser::skip_missing_browser("Firefox") };
    let dir = tempfile::tempdir().unwrap();
    let launcher = dir.path().join("firefox");
    let marker = dir.path().join("relaunched");
    std::fs::write(&launcher, format!(
        "#!/bin/sh\nif [ -e '{marker}' ]; then exec '{real}' \"$@\"; fi\ntouch '{marker}'\n'{real}' \"$@\" >/dev/null 2>&1 &\nexit 0\n",
        marker = marker.display(), real = real.executable().display(),
    )).unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.path().join("application.ini"), format!("[App]\nName=Firefox\nVersion={}\n", real.version())).unwrap();
    let installation = FirefoxInstallation::from_executable(&launcher).unwrap();
    let runtime = tempfile::tempdir().unwrap();
    let lease = ProfileLease::persistent(runtime.path(), "relaunch").unwrap();
    let profile = lease.path().to_owned();
    let started = OwnedFirefox::start(&installation, lease, false, &AtomicBool::new(false));
    let listing = std::process::Command::new("ps").args(["-axo", "pid=,command="]).output().unwrap();
    let on_profile = String::from_utf8_lossy(&listing.stdout).lines()
        .filter(|line| line.contains(&format!("--profile {}", profile.display())) && !line.contains("/bin/sh")).count();
    println!("started: {:?}, processes on the profile: {on_profile}", started.as_ref().map(|_| ()).map_err(|e| *e));
    let mut browser = started.expect("the app's own Firefox runs after the relaunched one was ended");
    assert!(marker.exists(), "the launcher quit once as Firefox finishing an update does");
    assert_eq!(on_profile, 1, "only the app's own Firefox runs on the profile");
    assert!(browser.connection().call("browsingContext.getTree", serde_json::json!({})).is_ok());
    let _ = browser.stop();
}
