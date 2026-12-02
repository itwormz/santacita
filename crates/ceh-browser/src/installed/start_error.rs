//! Startup and profile failures shared by the installed browser backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserStartError {
    NotInstalled,
    InvalidInstallation,
    InvalidProfile,
    ProfileBusy,
    Unavailable,
    /// The operating system would not run the browser's program.
    LaunchFailed,
    /// The browser ended on its own before it announced its control address.
    ExitedEarly,
    /// The browser output ended without a control address while the browser still ran.
    NoEndpoint,
    /// The browser announced its control address, but the app could not connect to it.
    ConnectFailed,
    /// Connected, but the browser did not set up the control session.
    SessionFailed,
    StartupTimeout,
    CertificateCache,
    Cancelled,
    ManualOwnership,
}
impl BrowserStartError {
    /// A fixed name for the reason a browser start failed, for the diagnostic report: never page or user data.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::InvalidInstallation => "invalid_installation",
            Self::InvalidProfile => "invalid_profile",
            Self::ProfileBusy => "profile_busy",
            Self::Unavailable => "unavailable",
            Self::LaunchFailed => "launch_failed",
            Self::ExitedEarly => "exited_early",
            Self::NoEndpoint => "no_endpoint",
            Self::ConnectFailed => "connect_failed",
            Self::SessionFailed => "session_failed",
            Self::StartupTimeout => "startup_timeout",
            Self::CertificateCache => "certificate_cache",
            Self::Cancelled => "cancelled",
            Self::ManualOwnership => "manual_ownership",
        }
    }
}
