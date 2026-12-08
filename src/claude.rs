//! Running the installed Claude Code CLI (`claude -p`) on a background thread for desktop scenes
//! and cast sheets. The CLI uses its own sign-in, which Caprice never sees.

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

const NO_CLI: &str = "Caprice could not find Claude Code. Install it and sign in by running `claude` once \
    in a terminal, then try again.";

/// How a run of `claude -p` ended.
pub enum Outcome {
    Finished,
    Refused,
    Cancelled,
}

/// The Claude Code CLI: on the PATH, or where installers put it (the app launcher's PATH is often short).
fn find_cli() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let on_path = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).map(|d| d.join("claude"));
    let usual = [".local/bin/claude", ".claude/local/claude", ".local/share/mise/shims/claude", ".local/share/mise/installs/claude/latest/claude"]
        .map(|p| home.join(p));
    on_path.chain(usual).find(|p| p.is_file())
}

// Tests never reach the real Claude, unless one says so with `allow_live` (the `live_*` tests).
#[cfg(test)]
thread_local! {
    static LIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub fn allow_live() {
    LIVE.with(|l| l.set(true));
}

/// Ask Claude (`model`) through `claude -p` (no tools, no project files, nothing saved) and pass
/// the answer to `on_text` as it is written, until it ends or `cancel` is set.
pub fn run_claude(model: &str, system: &str, prompt: &str, effort: &str, cancel: &AtomicBool, on_text: &mut dyn FnMut(&str)) -> Result<Outcome, String> {
    use std::io::Write;
    use std::process::{Command as Process, Stdio};
    #[cfg(test)]
    if !LIVE.with(|l| l.get()) {
        return Err("Tests do not call Claude".into());
    }
    let cli = find_cli().ok_or(NO_CLI)?;
    let mut child = Process::new(&cli)
        .args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"])
        // Keep user settings (API keys, custom providers like Bedrock/Vertex live there) but
        // drop project and local settings, which belong to whatever repo the writer has open.
        .args(["--tools", "", "--setting-sources", "user", "--strict-mcp-config", "--no-session-persistence"])
        .args(["--model", model, "--effort", effort, "--system-prompt", system])
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start Claude Code ({}): {e}", cli.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(prompt.as_bytes()).map_err(|e| format!("Could not talk to Claude Code: {e}"))?;
    }
    let stdout = child.stdout.take().ok_or("Claude Code gave no output")?;
    let (mut failure, mut refused) = (None, false);
    for line in BufReader::new(stdout).lines() {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(Outcome::Cancelled);
        }
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        match msg["type"].as_str() {
            // Events of the Messages API stream. After the message ends the CLI still sends its
            // closing summary, so keep reading.
            Some("stream_event") => {
                let event = &msg["event"];
                match event["type"].as_str() {
                    Some("content_block_delta") if event["delta"]["type"] == "text_delta" => on_text(event["delta"]["text"].as_str().unwrap_or_default()),
                    Some("message_delta") if event["delta"]["stop_reason"] == "refusal" => refused = true,
                    Some("error") => failure = Some(event["error"]["message"].as_str().unwrap_or("Unknown error").to_owned()),
                    _ => {}
                }
            }
            Some("result") if msg["is_error"] == true => {
                failure = Some(msg["result"].as_str().unwrap_or("Claude Code reported an error").to_owned());
            }
            _ => {}
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if refused {
        return Ok(Outcome::Refused);
    }
    if let Some(f) = failure {
        return Err(format!("Claude Code: {f}"));
    }
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut err);
        }
        let err = err.trim();
        return Err(if err.is_empty() { format!("Claude Code stopped ({status})") } else { format!("Claude Code: {err}") });
    }
    Ok(Outcome::Finished)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_do_not_call_claude() {
        let r = run_claude(crate::backdrop::MODEL, "", "hi", "low", &AtomicBool::new(false), &mut |_| panic!("Claude answered"));
        assert_eq!(r.err().as_deref(), Some("Tests do not call Claude"));
    }
}
