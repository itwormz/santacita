//! While a search runs, the computer does not go to sleep on its own (a setting, on by default). The screen still
//! turns off and locks as usual: only the idle sleep that would stop the browser and the search is held off. Closing
//! a laptop's lid still puts it to sleep, and so does choosing Sleep on macOS and Windows; Linux's block
//! inhibitor holds a chosen Sleep off until the hold ends. Holding the sleep off never fails the search: where the
//! system refuses it, the search simply runs as before.

/// Holds the computer awake until dropped. Dropped on the thread that made it (Windows ties it to that thread).
pub struct KeepAwake {
    #[cfg(target_os = "macos")]
    assertion: u32,
    #[cfg(target_os = "linux")]
    inhibitor: std::process::Child,
    _thread_bound: std::marker::PhantomData<*const ()>,
}

const REASON: &str = "SantaCita: appointment search is running";

#[cfg(target_os = "macos")]
mod platform {
    use core_foundation::{base::TCFType, string::{CFString, CFStringRef}};
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }
    const ASSERTION_LEVEL_ON: u32 = 255;
    pub(super) fn hold() -> Option<u32> {
        let kind = CFString::new("PreventUserIdleSystemSleep");
        let name = CFString::new(super::REASON);
        let mut id = 0u32;
        // SAFETY: both strings live through the call and `id` is a valid out pointer.
        let status = unsafe {
            IOPMAssertionCreateWithName(kind.as_concrete_TypeRef(), ASSERTION_LEVEL_ON, name.as_concrete_TypeRef(), &mut id)
        };
        (status == 0).then_some(id)
    }
    pub(super) fn release(id: u32) {
        // SAFETY: `id` came from a successful IOPMAssertionCreateWithName and is released once.
        unsafe { IOPMAssertionRelease(id) };
    }
}

#[cfg(target_os = "windows")]
mod platform {
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    pub(super) fn hold() -> bool {
        // SAFETY: a plain flag call; the state belongs to the calling thread.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) != 0 }
    }
    pub(super) fn release() {
        // SAFETY: as above; clears this thread's requirement.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[cfg(target_os = "linux")]
mod platform {
    /// A logind sleep inhibitor held by a child that ends with this process, so a crash never leaves it behind.
    /// The waiting shell also ends when `systemd-inhibit` itself is killed (its parent is gone), so releasing the
    /// hold leaves nothing running.
    const WAIT: &str = "while kill -0 \"$1\" 2>/dev/null && kill -0 \"$PPID\" 2>/dev/null; do sleep 5; done";
    pub(super) fn hold() -> Option<std::process::Child> {
        let pid = std::process::id().to_string();
        std::process::Command::new("systemd-inhibit")
            .args(["--what=sleep", "--who=SantaCita", &format!("--why={}", super::REASON), "--mode=block"])
            .args(["sh", "-c", WAIT, "sh", &pid])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()
    }
}

impl KeepAwake {
    /// `None` where the system refuses (or has no way) to hold off sleep. On Linux a refusal comes later, from the
    /// inhibitor ending; `follow` then drops the hold and asks again.
    pub fn start() -> Option<Self> {
        #[cfg(target_os = "macos")]
        return platform::hold().map(|assertion| Self { assertion, _thread_bound: std::marker::PhantomData });
        #[cfg(target_os = "windows")]
        return platform::hold().then(|| Self { _thread_bound: std::marker::PhantomData });
        #[cfg(target_os = "linux")]
        return platform::hold().map(|inhibitor| Self { inhibitor, _thread_bound: std::marker::PhantomData });
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        None
    }

    /// Whether the hold is still in force. On Linux the inhibitor ends when logind refuses it or goes away.
    fn held(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        return matches!(self.inhibitor.try_wait(), Ok(None));
        #[cfg(not(target_os = "linux"))]
        true
    }

    /// Hold or release to follow the setting; a hold that has ended is asked for again.
    pub fn follow(current: &mut Option<Self>, wanted: bool) {
        if !wanted || current.as_mut().is_some_and(|hold| !hold.held()) {
            *current = None;
        }
        if wanted && current.is_none() {
            *current = Self::start();
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        platform::release(self.assertion);
        #[cfg(target_os = "windows")]
        platform::release();
        #[cfg(target_os = "linux")]
        {
            let _ = self.inhibitor.kill();
            let _ = self.inhibitor.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::KeepAwake;
    #[test]
    fn the_hold_follows_the_setting_and_ends_when_dropped() {
        let mut hold = None;
        KeepAwake::follow(&mut hold, false);
        assert!(hold.is_none());
        KeepAwake::follow(&mut hold, true);
        #[cfg(target_os = "macos")]
        assert!(hold.is_some(), "macOS grants an idle-sleep assertion to any process");
        KeepAwake::follow(&mut hold, false);
        assert!(hold.is_none());
    }
}
