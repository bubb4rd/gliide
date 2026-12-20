//! Cross-platform fake agent CLI binary used by `crates/resume-llm/tests/{claude,codex,antigravity}_cli.rs`.
//! Records each call's arguments, stdin, and files named by `--output-schema`, `--json-schema`, `--settings`, and
//! `model_instructions_file=...` in the directory holding this executable, then writes the queued reply/stderr and
//! exits with the queued status.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn main() {
    let exe = std::env::current_exe().expect("current_exe");
    let dir = exe.parent().expect("exe parent");

    let n: u32 = fs::read_to_string(dir.join("count"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
        + 1;
    fs::write(dir.join("count"), format!("{n}\n")).expect("write count");

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args_out = String::new();
    for a in &args {
        args_out.push_str(a);
        args_out.push('\n');
    }
    fs::write(dir.join(format!("args.{n}")), args_out).expect("write args");

    let mut prev = "";
    for a in &args {
        if prev == "--output-schema" || (prev == "--json-schema" && Path::new(a).is_file()) {
            fs::copy(a, dir.join(format!("schema.{n}"))).expect("copy schema");
        }
        if prev == "--settings" && Path::new(a).is_file() {
            fs::copy(a, dir.join(format!("settings.{n}"))).expect("copy settings");
        }
        if let Some(raw) = a.strip_prefix("model_instructions_file=") {
            let path: PathBuf = serde_json::from_str::<String>(raw)
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from(raw.trim_matches('"')));
            fs::copy(path, dir.join(format!("instructions.{n}"))).expect("copy instructions");
        }
        prev = a;
    }

    let mut stdin_bytes = Vec::new();
    let _ = io::stdin().read_to_end(&mut stdin_bytes);
    fs::write(dir.join(format!("stdin.{n}")), stdin_bytes).expect("write stdin");

    if let Ok(secs) = fs::read_to_string(dir.join("sleep"))
        && let Ok(secs) = secs.trim().parse::<u64>()
    {
        std::thread::sleep(Duration::from_secs(secs));
    }

    let reply_n = dir.join(format!("reply.{n}"));
    let reply_path = if reply_n.is_file() {
        reply_n
    } else {
        dir.join("reply")
    };
    if let Ok(body) = fs::read(reply_path) {
        let mut out = io::stdout().lock();
        let _ = out.write_all(&body);
        let _ = out.flush();
    }

    if let Ok(err) = fs::read(dir.join("stderr")) {
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(&err);
        let _ = stderr.flush();
    }

    let status_n = dir.join(format!("status.{n}"));
    let status_path = if status_n.is_file() {
        status_n
    } else {
        dir.join("status")
    };
    let code: i32 = fs::read_to_string(status_path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    std::process::exit(code);
}
