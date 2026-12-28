//! Pulling the feed while gliide is closed (ARCHITECTURE.md §7, Job feed). launchd runs gliide's own executable as
//! `gliide --pull-feed` every 3 hours ([`headless`]: no Tauri, no window; one pull and its checks, then a line on
//! stderr), from the LaunchAgent the bundle carries (`launchd/dev.bubb4rd.gliide.feed.plist` here, copied to
//! `Contents/Library/LaunchAgents/` by tauri.conf.json's `bundle.macOS.files`). It's registered with SMAppService
//! (macOS 13+) while Settings → Feed's "Pull while gliide is closed" is on ([`set`]); macOS lists it in System
//! Settings → General → Login Items, where it can be held back ([`status`]).

use std::sync::Arc;

use crate::state::{App, STORE_FILE, data_dir};

/// The argument launchd starts gliide with (the agent's `ProgramArguments`): `main` runs [`headless`] instead of the app.
pub const FLAG: &str = "--pull-feed";

/// `gliide --pull-feed`: opens the data folder ([`data_dir`], `$GLIIDE_DATA_DIR` to run against a copy) and runs the
/// app's pull ([`crate::feed::pull_closed`]), saying what it did on stderr. The exit code: 0 when it pulled or had
/// nothing to do (the feed off, not due, another gliide pulling, no data yet), 1 when it couldn't open the data or the
/// pull failed.
pub fn headless() -> i32 {
    let say = |line: &str| eprintln!("gliide {FLAG}: {line}");
    let Some(dir) = data_dir() else {
        say("no app data folder available");
        return 1;
    };
    if !dir.join(STORE_FILE).is_file() {
        say(&format!("no data in {} yet; nothing pulled", dir.display()));
        return 0;
    }
    let app = match App::open(&dir, Box::new(|_| {})) {
        Ok(app) => Arc::new(app),
        Err(problem) => {
            say(&format!(
                "couldn't open {}: {}",
                problem.path, problem.detail
            ));
            return 1;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            say(&format!("couldn't start: {e}"));
            return 1;
        }
    };
    match runtime.block_on(crate::feed::pull_closed(&app)) {
        Ok(line) => {
            say(&line);
            0
        }
        Err(e) => {
            say(&e.message);
            1
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::{open_login_items, set, status};

#[cfg(target_os = "macos")]
mod mac {
    use objc2::available;
    use objc2::rc::Retained;
    use objc2_foundation::NSString;
    use objc2_service_management::{SMAppService, SMAppServiceStatus};

    use crate::dto::BackgroundStatus;
    use crate::error::{AppError, Result};

    /// The agent's plist in the bundle's `Contents/Library/LaunchAgents`; its `Label` is the name without `.plist`.
    const PLIST: &str = "dev.bubb4rd.gliide.feed.plist";

    /// The agent's service; else why there can't be one here.
    fn service() -> std::result::Result<Retained<SMAppService>, BackgroundStatus> {
        if !available!(macos = 13.0) {
            return Err(BackgroundStatus::Unsupported);
        }
        if !crate::notify::bundled() {
            return Err(BackgroundStatus::Unbundled);
        }
        // SAFETY: SMAppService exists from macOS 13 (checked above); the name is a valid string.
        Ok(unsafe { SMAppService::agentServiceWithPlistName(&NSString::from_str(PLIST)) })
    }

    fn read(service: &SMAppService) -> BackgroundStatus {
        // SAFETY: a valid service object; `status` has no preconditions.
        match unsafe { service.status() } {
            SMAppServiceStatus::Enabled => BackgroundStatus::Enabled,
            SMAppServiceStatus::RequiresApproval => BackgroundStatus::RequiresApproval,
            SMAppServiceStatus::NotRegistered => BackgroundStatus::NotRegistered,
            _ => BackgroundStatus::NotFound,
        }
    }

    /// Where the agent stands, as macOS says.
    pub fn status() -> BackgroundStatus {
        service().map_or_else(|why| why, |s| read(&s))
    }

    /// Registers the agent (`on`) or unregisters it; nothing when it already stands so, when it's held back in Login
    /// Items (registering again can't change that), or where there can't be one. Errs with macOS's reason.
    pub fn set(on: bool, _every_hours: u32) -> Result<()> {
        let Ok(service) = service() else {
            return Ok(());
        };
        // SAFETY (both calls): a valid service object, on any thread.
        let done = match (on, read(&service)) {
            (true, BackgroundStatus::NotRegistered) => unsafe { service.registerAndReturnError() },
            (false, BackgroundStatus::Enabled | BackgroundStatus::RequiresApproval) => unsafe {
                service.unregisterAndReturnError()
            },
            _ => return Ok(()),
        };
        done.map_err(|e| {
            AppError::other(format!(
                "macOS didn’t {} pulling while gliide is closed: {}",
                if on { "allow" } else { "stop" },
                e.localizedDescription()
            ))
        })
    }

    /// System Settings → General → Login Items, where macOS holds the agent back or lets it run.
    pub fn open_login_items() -> Result<()> {
        if !available!(macos = 13.0) {
            return Err(AppError::other("Login Items needs macOS 13 or later"));
        }
        // SAFETY: SMAppService exists from macOS 13 (checked above).
        unsafe { SMAppService::openSystemSettingsLoginItems() };
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub use win::{open_login_items, set, status};

/// Builds a per-user Windows Task Scheduler 1.2 XML definition that runs `exe --pull-feed` every `every_hours` hours
/// with `LeastPrivilege` (no admin rights), hidden window, and battery-friendly settings.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn windows_task_xml(exe: &str, every_hours: u32) -> String {
    let hours = every_hours.clamp(1, 24);
    let escaped = crate::notify::xml_escape(exe);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Pulls new job postings for gliide while the app is closed.</Description>
  </RegistrationInfo>
  <Triggers>
    <TimeTrigger>
      <Repetition>
        <Interval>PT{hours}H</Interval>
        <StopAtDurationEnd>false</StopAtDurationEnd>
      </Repetition>
      <StartBoundary>2026-01-01T00:00:00</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>true</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>true</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT30M</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{escaped}</Command>
      <Arguments>{FLAG}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Parses `schtasks.exe /Query /FO LIST` output into [`BackgroundStatus`].
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn parse_schtasks_status(ok: bool, stdout: &str) -> crate::dto::BackgroundStatus {
    if !ok {
        return crate::dto::BackgroundStatus::NotRegistered;
    }
    for line in stdout.lines() {
        let lower = line.trim().to_ascii_lowercase();
        if let Some((key, val)) = lower.split_once(':')
            && key.trim() == "status"
            && val.trim() == "disabled"
        {
            return crate::dto::BackgroundStatus::RequiresApproval;
        }
    }
    crate::dto::BackgroundStatus::Enabled
}

#[cfg(target_os = "windows")]
mod win {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use crate::dto::BackgroundStatus;
    use crate::error::{AppError, Result};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const TASK_NAME: &str = "gliide-feed-pull";

    fn schtasks() -> Command {
        let mut cmd = Command::new("schtasks.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }

    pub fn status() -> BackgroundStatus {
        match schtasks()
            .args(["/Query", "/TN", TASK_NAME, "/FO", "LIST"])
            .output()
        {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                super::parse_schtasks_status(out.status.success(), &stdout)
            }
            Err(_) => BackgroundStatus::Unsupported,
        }
    }

    pub fn set(on: bool, every_hours: u32) -> Result<()> {
        if on {
            let exe = std::env::current_exe().map_err(|e| {
                AppError::other(format!("Couldn’t locate gliide’s executable: {e}"))
            })?;
            let xml = super::windows_task_xml(&exe.to_string_lossy(), every_hours);
            let tmp = std::env::temp_dir().join("gliide-feed-task.xml");
            std::fs::write(&tmp, xml.as_bytes()).map_err(|e| {
                AppError::other(format!("Couldn’t write Task Scheduler definition: {e}"))
            })?;
            let out = schtasks()
                .args(["/Create", "/TN", TASK_NAME, "/XML"])
                .arg(&tmp)
                .arg("/F")
                .output();
            let _ = std::fs::remove_file(&tmp);
            let out = out.map_err(|e| {
                AppError::other(format!("Couldn’t run Windows Task Scheduler: {e}"))
            })?;
            if !out.status.success() {
                let detail = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                let detail = if detail.is_empty() {
                    String::from_utf8_lossy(&out.stdout).trim().to_owned()
                } else {
                    detail
                };
                return Err(AppError::other(format!(
                    "Windows Task Scheduler didn’t allow pulling while gliide is closed: {detail}"
                )));
            }
            Ok(())
        } else {
            if matches!(status(), BackgroundStatus::NotRegistered) {
                return Ok(());
            }
            let out = schtasks()
                .args(["/Delete", "/TN", TASK_NAME, "/F"])
                .output()
                .map_err(|e| {
                    AppError::other(format!("Couldn’t run Windows Task Scheduler: {e}"))
                })?;
            if !out.status.success() && !matches!(status(), BackgroundStatus::NotRegistered) {
                let detail = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err(AppError::other(format!(
                    "Windows Task Scheduler didn’t remove the background task: {detail}"
                )));
            }
            Ok(())
        }
    }

    /// Opens Windows Task Scheduler (`taskschd.msc`) so the user can inspect or re-enable the task.
    pub fn open_login_items() -> Result<()> {
        let mut cmd = Command::new("cmd.exe");
        cmd.creation_flags(CREATE_NO_WINDOW)
            .args(["/C", "start", "", "taskschd.msc"]);
        cmd.spawn()
            .map_err(|e| AppError::other(format!("Couldn’t open Task Scheduler: {e}")))?;
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn status() -> crate::dto::BackgroundStatus {
    crate::dto::BackgroundStatus::Unsupported
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn set(_on: bool, _every_hours: u32) -> crate::error::Result<()> {
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn open_login_items() -> crate::error::Result<()> {
    Err(crate::error::AppError::other(
        "Background scheduling isn’t available on this platform.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::BackgroundStatus;

    #[test]
    fn windows_task_xml_escapes_exe_and_clamps_interval() {
        let xml = windows_task_xml(r#"C:\Users\A & B\gliide.exe"#, 3);
        assert!(xml.contains("<Interval>PT3H</Interval>"));
        assert!(xml.contains("<Command>C:\\Users\\A &amp; B\\gliide.exe</Command>"));
        assert!(xml.contains("<Arguments>--pull-feed</Arguments>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<Hidden>true</Hidden>"));
        assert!(windows_task_xml("gliide.exe", 0).contains("<Interval>PT1H</Interval>"));
        assert!(windows_task_xml("gliide.exe", 48).contains("<Interval>PT24H</Interval>"));
    }

    #[test]
    fn parses_schtasks_query_output() {
        assert_eq!(parse_schtasks_status(false, ""), BackgroundStatus::NotRegistered);
        assert_eq!(
            parse_schtasks_status(true, "TaskName: \\gliide-feed-pull\nStatus: Ready\n"),
            BackgroundStatus::Enabled
        );
        assert_eq!(
            parse_schtasks_status(true, "TaskName: \\gliide-feed-pull\nStatus: Disabled\n"),
            BackgroundStatus::RequiresApproval
        );
    }
}
