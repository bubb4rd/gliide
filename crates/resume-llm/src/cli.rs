//! What the agent CLI providers share: finding a binary, and running it once with a deadline.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::{AgentKind, LlmError};

/// Windows `CreateProcessW` flag that suppresses a flashing console window when spawning a CLI from a GUI app.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows `CreateProcessW` command-line limit in UTF-16 code units (including the terminating NUL).
#[cfg_attr(not(windows), allow(dead_code))]
const WINDOWS_CMDLINE_LIMIT: usize = 32_767;

/// Windows `cmd.exe` command-line limit in UTF-16 code units when invoking an unresolved `.cmd`/`.bat` shim.
#[cfg_attr(not(windows), allow(dead_code))]
const WINDOWS_CMD_SHIM_LIMIT: usize = 8_191;

/// Makes `cwd`, the empty folder a call runs in: nothing there for the agent to pick up as context.
pub(crate) fn working_dir(agent: AgentKind, cwd: &Path) -> Result<(), LlmError> {
    std::fs::create_dir_all(cwd).map_err(|source| LlmError::Spawn {
        agent,
        bin: cwd.to_owned(),
        source,
    })
}

/// Builds a [`Command`] for `bin`: on Windows, unwraps an npm `.cmd` shim directly to `node <script.js>` (avoiding
/// `cmd.exe`'s 8 KB limit and multiline-argument rejection) and sets `CREATE_NO_WINDOW`.
pub(crate) fn command(bin: &Path) -> Command {
    #[cfg(windows)]
    {
        let mut cmd = match resolve_npm_shim(bin) {
            Some((node, script)) => {
                let mut c = Command::new(node);
                c.arg(script);
                c
            }
            None => Command::new(bin),
        };
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(bin)
    }
}

/// Runs `cmd` (its arguments and folder set) once: `input` on stdin (none: stdin closed), stdout and stderr captured,
/// the process killed once `timeout` passes. The output, and the wall time from spawn to exit in milliseconds.
pub(crate) async fn run(
    agent: AgentKind,
    bin: &Path,
    mut cmd: Command,
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<(Output, u64), LlmError> {
    #[cfg(windows)]
    {
        cmd = prepare_windows_command(agent, bin, cmd)?;
    }

    cmd.env("PATH", path_with(bin))
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            LlmError::NotFound(agent)
        } else {
            LlmError::Spawn {
                agent,
                bin: bin.to_owned(),
                source,
            }
        }
    })?;
    let stdin = child.stdin.take();
    let run = async {
        let write = async move {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                // A child that exits without reading closes the pipe; its output says why, so the error is moot.
                let _ = stdin.write_all(input).await;
            }
        };
        tokio::join!(write, child.wait_with_output()).1
    };
    // On timeout, dropping `run` drops the child, which kills it.
    let out = tokio::time::timeout(timeout, run)
        .await
        .map_err(|_| LlmError::Timeout {
            agent,
            after: timeout,
        })?
        .map_err(|source| LlmError::Spawn {
            agent,
            bin: bin.to_owned(),
            source,
        })?;
    Ok((out, started.elapsed().as_millis() as u64))
}

/// Rewrites an npm `.cmd` shim onto `node <script>` directly, checks the `CreateProcessW` command-line limit, and
/// sets `CREATE_NO_WINDOW`.
#[cfg(windows)]
fn prepare_windows_command(
    agent: AgentKind,
    bin: &Path,
    mut cmd: Command,
) -> Result<Command, LlmError> {
    if let Some((node, script)) = resolve_npm_shim(bin) {
        let std_cmd = cmd.as_std();
        let mut rebuilt = Command::new(&node);
        rebuilt.arg(&script);
        rebuilt.args(std_cmd.get_args());
        if let Some(dir) = std_cmd.get_current_dir() {
            rebuilt.current_dir(dir);
        }
        for (k, v) in std_cmd.get_envs() {
            match v {
                Some(v) => rebuilt.env(k, v),
                None => rebuilt.env_remove(k),
            };
        }
        cmd = rebuilt;
    }

    let std_cmd = cmd.as_std();
    let program = std_cmd.get_program();
    let limit = if is_batch_script(Path::new(program)) {
        WINDOWS_CMD_SHIM_LIMIT
    } else {
        WINDOWS_CMDLINE_LIMIT
    };
    let len = windows_cmdline_utf16_len(program, std_cmd.get_args());
    if len > limit {
        return Err(LlmError::Agent {
            agent,
            message: format!(
                "prompt too long for {} on Windows ({len} UTF-16 chars; limit is {limit})",
                agent.name()
            ),
        });
    }

    cmd.creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

/// True when `path` is a Windows `.cmd` or `.bat` batch script (invoked via `cmd.exe` with an 8,191-char limit).
#[cfg_attr(not(windows), allow(dead_code))]
fn is_batch_script(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

/// Conservative UTF-16 command-line length for `CreateProcessW` (`program` + quoted `args` + NUL).
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_cmdline_utf16_len<'a>(
    program: &OsStr,
    args: impl IntoIterator<Item = &'a OsStr>,
) -> usize {
    let mut len = quoted_utf16_len(program) + 1; // +1 for terminating NUL
    for arg in args {
        len += 1 + quoted_utf16_len(arg); // space + argument
    }
    len
}

#[cfg_attr(not(windows), allow(dead_code))]
fn quoted_utf16_len(s: &OsStr) -> usize {
    // Each embedded quote and preceding backslashes may be escaped; count quotes + surrounding quotes.
    let text = s.to_string_lossy();
    let quotes = text.chars().filter(|&c| c == '"').count();
    text.encode_utf16().count() + quotes + 2
}

/// If `bin` is an npm/pnpm `.cmd`/`.bat` shim that invokes `node` on a local JS entrypoint (`"%dp0%\...\cli.js"`),
/// returns `(node_binary, script_path)` so callers can spawn `node` directly via `CreateProcessW`.
#[cfg_attr(not(windows), allow(dead_code))]
fn resolve_npm_shim(bin: &Path) -> Option<(PathBuf, PathBuf)> {
    if !is_batch_script(bin) {
        return None;
    }
    let meta = std::fs::metadata(bin).ok()?;
    if meta.len() > 16 * 1024 {
        return None;
    }
    let body = std::fs::read_to_string(bin).ok()?;
    let dir = bin.parent()?;
    let rel = extract_npm_shim_script(&body)?;
    let mut script = dir.to_path_buf();
    for part in rel.split(['\\', '/']).filter(|p| !p.is_empty()) {
        script.push(part);
    }
    if !script.is_file() {
        return None;
    }
    let bundled_node = dir.join("node.exe");
    let node = if bundled_node.is_file() {
        bundled_node
    } else {
        PathBuf::from("node")
    };
    Some((node, script))
}

/// Extracts the relative JS script path from a `%dp0%` / `%~dp0` reference inside an npm `.cmd` shim.
#[cfg_attr(not(windows), allow(dead_code))]
fn extract_npm_shim_script(body: &str) -> Option<&str> {
    for token in body.split('"') {
        let Some(rest) = token
            .strip_prefix("%dp0%")
            .or_else(|| token.strip_prefix("%~dp0"))
            .or_else(|| token.strip_prefix("%DP0%"))
        else {
            continue;
        };
        let trimmed = rest.trim_start_matches(['\\', '/']);
        let lower = trimmed.to_ascii_lowercase();
        if (lower.ends_with(".js") || lower.ends_with(".cjs") || lower.ends_with(".mjs"))
            && !trimmed.contains('%')
        {
            return Some(trimmed);
        }
    }
    None
}

/// `PATH` with the binary's own folder first, so an nvm install's `node` shebang resolves.
pub(crate) fn path_with(bin: &Path) -> OsString {
    let mut dirs: Vec<PathBuf> = bin.parent().map(Path::to_path_buf).into_iter().collect();
    match std::env::var_os("PATH") {
        Some(path) => dirs.extend(std::env::split_paths(&path)),
        None => {
            #[cfg(unix)]
            dirs.extend(["/usr/bin", "/bin"].map(PathBuf::from));
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// The binary `name`: the usual install locations on this OS, else whatever the login shell (`zsh` on macOS/Unix) or
/// `where.exe` (on Windows) finds.
#[cfg(unix)]
pub(crate) async fn find(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut candidates = Vec::new();
    if let Some(home) = &home {
        candidates.push(home.join(".local/bin").join(name));
        candidates.push(home.join(".claude/local").join(name));
    }
    candidates.push(Path::new("/opt/homebrew/bin").join(name));
    candidates.push(Path::new("/usr/local/bin").join(name));
    if let Some(home) = &home {
        candidates.extend(nvm_bins(&home.join(".nvm/versions/node"), name));
    }
    if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
        return Some(found);
    }

    let mut shell = Command::new("/bin/zsh");
    shell
        .args(["-lic", &format!("command -v {name}")])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(10), shell.output())
        .await
        .ok()?
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last = stdout.trim_end().lines().last()?.trim();
    (last.starts_with('/') && last.ends_with(&format!("/{name}"))).then(|| PathBuf::from(last))
}

#[cfg(windows)]
pub(crate) async fn find(name: &str) -> Option<PathBuf> {
    let env_path = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let userprofile = env_path("USERPROFILE");
    let localappdata = env_path("LOCALAPPDATA");
    let appdata = env_path("APPDATA");
    let nvm_home = env_path("NVM_HOME");
    let nvm_symlink = env_path("NVM_SYMLINK");
    let path_var = std::env::var_os("PATH");

    let candidates = windows_candidates(
        name,
        userprofile.as_deref(),
        localappdata.as_deref(),
        appdata.as_deref(),
        nvm_home.as_deref(),
        nvm_symlink.as_deref(),
        path_var.as_deref(),
    );
    if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
        return Some(found);
    }

    let mut where_cmd = Command::new("where.exe");
    where_cmd
        .arg(name)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .creation_flags(CREATE_NO_WINDOW);
    let out = tokio::time::timeout(Duration::from_secs(10), where_cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_where_output(&stdout)
        .into_iter()
        .find(|p| p.is_file())
}

/// Candidate paths for `name` on Windows, ordered by common install locations and preferring `.exe` over `.cmd`/`.bat`
/// across all directories so a native binary beats a batch shim.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_candidates(
    name: &str,
    userprofile: Option<&Path>,
    localappdata: Option<&Path>,
    appdata: Option<&Path>,
    nvm_home: Option<&Path>,
    nvm_symlink: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = userprofile {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
        dirs.push(home.join("scoop").join("shims"));
    }
    if let Some(local) = localappdata {
        dirs.push(local.join(name).join("bin"));
        dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
        dirs.push(local.join("Programs").join(name));
        dirs.push(local.join("Programs"));
    }
    if let Some(roaming) = appdata {
        dirs.push(roaming.join("npm"));
    }
    if let Some(symlink) = nvm_symlink {
        dirs.push(symlink.to_path_buf());
    }
    if let Some(nvm) = nvm_home {
        dirs.extend(nvm_windows_dirs(nvm));
    }
    if let Some(path) = path_var {
        dirs.extend(std::env::split_paths(path));
    }

    let mut candidates = Vec::with_capacity(dirs.len() * 3);
    for ext in ["exe", "cmd", "bat"] {
        for dir in &dirs {
            candidates.push(dir.join(format!("{name}.{ext}")));
        }
    }
    candidates
}

/// Picks runnable paths from `where.exe` output, preferring `.exe`, then `.cmd`, then `.bat`, skipping extensionless
/// Unix shims (like npm's POSIX script beside `.cmd`).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_where_output(stdout: &str) -> Vec<PathBuf> {
    let mut paths: Vec<(u8, PathBuf)> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter_map(|line| {
            let p = PathBuf::from(line);
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            let rank = match ext.as_str() {
                "exe" => 0,
                "cmd" => 1,
                "bat" => 2,
                _ => return None,
            };
            Some((rank, p))
        })
        .collect();
    paths.sort_by_key(|(rank, _)| *rank);
    paths.into_iter().map(|(_, p)| p).collect()
}

/// `<nvm>/<version>` directories for `nvm-windows`, newest version first.
#[cfg_attr(not(windows), allow(dead_code))]
fn nvm_windows_dirs(nvm: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(nvm) else {
        return Vec::new();
    };
    let mut versions: Vec<(Vec<u64>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let raw = e.file_name();
            let text = raw.to_string_lossy();
            let stripped = text.strip_prefix('v').unwrap_or(&text);
            let key: Option<Vec<u64>> = stripped.split('.').map(|p| p.parse::<u64>().ok()).collect();
            Some((key?, e.path()))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, p)| p).collect()
}

/// `<nvm>/<version>/bin/<name>` for every installed Node version, newest first.
#[cfg_attr(not(unix), allow(dead_code))]
fn nvm_bins(nvm: &Path, name: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(nvm) else {
        return Vec::new();
    };
    let mut versions: Vec<(Vec<u64>, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|e| {
            let key = e
                .file_name()
                .to_string_lossy()
                .trim_start_matches('v')
                .split('.')
                .map(|p| p.parse().unwrap_or(0))
                .collect();
            (key, e.path().join("bin").join(name))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvm_versions_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        for v in ["v9.11.2", "v20.19.0", "v18.2.0"] {
            std::fs::create_dir_all(dir.path().join(v).join("bin")).unwrap();
        }
        let found: Vec<String> = nvm_bins(dir.path(), "claude")
            .iter()
            .map(|p| {
                p.parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(found, ["v20.19.0", "v18.2.0", "v9.11.2"]);
    }

    #[test]
    fn resolves_npm_cmd_shim_to_node_and_script() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir
            .path()
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code")
            .join("cli.js");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "// cli\n").unwrap();
        let shim = dir.path().join("claude.cmd");
        std::fs::write(
            &shim,
            "@ECHO off\r\nendLocal & \"%_prog%\"  \"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js\" %*\r\n",
        )
        .unwrap();

        let (node, resolved) = resolve_npm_shim(&shim).expect("npm shim resolves");
        assert_eq!(node, PathBuf::from("node"));
        assert_eq!(resolved, script);

        // Bundled node.exe beside the shim takes priority.
        let bundled = dir.path().join("node.exe");
        std::fs::write(&bundled, b"").unwrap();
        let (node, _) = resolve_npm_shim(&shim).expect("npm shim resolves with bundled node");
        assert_eq!(node, bundled);
    }

    #[test]
    fn windows_candidates_prefer_exe_over_cmd_and_order_nvm_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let nvm = dir.path().join("nvm");
        for v in ["v18.19.0", "v22.5.1", "not-a-version"] {
            std::fs::create_dir_all(nvm.join(v)).unwrap();
        }
        let user = dir.path().join("user");
        let local = dir.path().join("local");
        let candidates = windows_candidates(
            "agy",
            Some(&user),
            Some(&local),
            Some(&dir.path().join("roaming")),
            Some(&nvm),
            None,
            None,
        );
        // Native %LOCALAPPDATA%\agy\bin\agy.exe ranks ahead of a .cmd shim in %USERPROFILE%\.local\bin.
        let native_exe = candidates
            .iter()
            .position(|p| p == &local.join("agy").join("bin").join("agy.exe"))
            .unwrap();
        let local_bin_cmd = candidates
            .iter()
            .position(|p| p == &user.join(".local").join("bin").join("agy.cmd"))
            .unwrap();
        assert!(native_exe < local_bin_cmd);

        let nvm_pos = |ver: &str| {
            candidates
                .iter()
                .position(|p| p == &nvm.join(ver).join("agy.exe"))
                .unwrap()
        };
        assert!(nvm_pos("v22.5.1") < nvm_pos("v18.19.0"));
        assert!(!candidates.iter().any(|p| p.starts_with(nvm.join("not-a-version"))));
    }

    #[test]
    fn where_output_prefers_exe_over_cmd_and_skips_extensionless() {
        let out = "C:\\Users\\a\\AppData\\Roaming\\npm\\claude\r\n\
                   C:\\Users\\a\\AppData\\Roaming\\npm\\claude.cmd\r\n\
                   C:\\Users\\a\\.local\\bin\\claude.exe\r\n";
        let picked = parse_where_output(out);
        assert_eq!(
            picked,
            vec![
                PathBuf::from("C:\\Users\\a\\.local\\bin\\claude.exe"),
                PathBuf::from("C:\\Users\\a\\AppData\\Roaming\\npm\\claude.cmd"),
            ]
        );
    }

    #[test]
    fn windows_cmdline_length_counts_utf16_and_quotes() {
        let args = [OsStr::new("-p"), OsStr::new("hello \"world\"")];
        let len = windows_cmdline_utf16_len(OsStr::new("agy.exe"), args);
        // "agy.exe" (9) + NUL (1) + " " + "-p" (5) + " " + "hello \"world\"" (18) = 33
        assert_eq!(len, 33);
        let huge = "a".repeat(WINDOWS_CMDLINE_LIMIT);
        assert!(
            windows_cmdline_utf16_len(OsStr::new("agy.exe"), [OsStr::new(&huge)])
                > WINDOWS_CMDLINE_LIMIT
        );
    }
}
