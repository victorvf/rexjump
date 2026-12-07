//! Everything rexjump asks the Rex server, through the `rex` CLI.

use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// The `rex` command. When rexjump runs from a shortcut, PATH is the Rex
/// server's, which may not include `rex`; then use the one bundled with the app.
pub fn rex() -> Command {
    if let Some(bin) = std::env::var_os("REX_BIN") {
        return Command::new(bin);
    }
    let in_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("rex").is_file()));
    if !in_path {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let bundled = home.join(
            "Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex",
        );
        if bundled.is_file() {
            return Command::new(bundled);
        }
    }
    Command::new("rex")
}

fn json(args: &[&str]) -> Option<Value> {
    let out = rex().args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Claude,
    Neovim,
    OpenCode,
    Shell,
}

#[derive(Clone)]
pub struct Pane {
    pub window_id: String,
    pub block_id: String,
    pub title: String,
    pub kind: Kind,
    /// "Done 4m", "Idle 1h", "Working", or empty.
    pub status: String,
}

#[derive(Clone)]
pub struct Session {
    pub id: String,
    pub label: String,
    pub panes: Vec<Pane>,
}

/// Every session and its panes, in Rex's order (tiled panes before floating
/// ones). `skip` is the switcher's own pane.
pub fn load(skip: &str) -> Vec<Session> {
    let Some(list) = json(&["ls", "--json"]) else { return Vec::new() };
    let mut sessions = Vec::new();
    let mut found: Vec<(usize, String, Value)> = Vec::new();
    for s in list["sessions"].as_array().into_iter().flatten() {
        let Some(id) = s["session_id"].as_str() else { continue };
        let label = s["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(&id[id.len().saturating_sub(6)..]);
        let windows = json(&["window", "ls", "-s", id, "--json"]).unwrap_or_default();
        let index = sessions.len();
        sessions.push(Session { id: id.to_string(), label: label.to_string(), panes: Vec::new() });
        for w in windows["windows"].as_array().into_iter().flatten() {
            let mut layers: Vec<&Value> = w["layers"].as_array().into_iter().flatten().collect();
            layers.sort_by_key(|l| l["kind"].as_str() != Some("tiled"));
            for block in layers.iter().flat_map(|l| l["blocks"].as_array().into_iter().flatten()) {
                if block["block_id"].as_str().is_some_and(|b| b != skip) {
                    found.push((index, w["window_id"].as_str().unwrap_or_default().to_string(), block.clone()));
                }
            }
        }
    }

    // Three calls per pane: run them all at once.
    let panes: Vec<(usize, Pane)> = std::thread::scope(|scope| {
        let handles: Vec<_> = found
            .iter()
            .map(|(index, window, block)| {
                let session = &sessions[*index].id;
                scope.spawn(move || (*index, describe(session, window, block)))
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    for (index, pane) in panes {
        sessions[index].panes.push(pane);
    }
    sessions.retain(|s| !s.panes.is_empty());
    sessions
}

fn describe(session: &str, window: &str, block: &Value) -> Pane {
    let id = block["block_id"].as_str().unwrap_or_default();
    let call = |method: &str| json(&["block", "call", "-s", session, "-b", id, method]).unwrap_or_default();
    let title_json = call("title");
    let status_json = call("program_status");
    let process = call("process");

    let mut title = title_json["title"].as_str().unwrap_or_default().to_string();
    let record = &status_json["records"][0];
    let app = record["effective_app"].as_str().unwrap_or_default();
    let foreground = &process["foreground"];
    let program = foreground["argv0"].as_str().or(foreground["name"].as_str()).unwrap_or_default();
    let program = program.trim_start_matches('-');

    let kind = match (app, program) {
        ("claude-code", _) | (_, "claude") => Kind::Claude,
        (_, "nvim" | "vim") => Kind::Neovim,
        ("opencode", _) | (_, "opencode") => Kind::OpenCode,
        _ => Kind::Shell,
    };

    if kind == Kind::Neovim && (title.is_empty() || title == "nvim") {
        title = "Neovim".into();
    } else if let Some(path) = local_shell_path(&title)
        && matches!(program, "zsh" | "bash" | "fish" | "sh" | "login")
    {
        // A shell's default title, user@host:path, reads like Rex's "zsh ~/path".
        title = format!("{program} {path}");
    }
    if title.is_empty() {
        title = block["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(program).to_string();
    }

    let state = record["state"].as_str().unwrap_or_default();
    let status = match state {
        "" => String::new(),
        "working" => "Working".into(),
        s => {
            let mut word = s.to_string();
            word[..1].make_ascii_uppercase();
            match record["updated_at"].as_str().and_then(age) {
                Some(age) => format!("{word} {age}"),
                None => word,
            }
        }
    };

    Pane {
        window_id: window.to_string(),
        block_id: id.to_string(),
        title: title.replace(['\t', '\n'], " "),
        kind,
        status,
    }
}

/// The path of a `user@host:path` title.
fn local_shell_path(title: &str) -> Option<&str> {
    let (who, path) = title.split_once(':')?;
    (who.contains('@') && !who.contains(' ') && !path.is_empty()).then_some(path)
}

/// "now", "4m", "1h", "3d" since an RFC 3339 time.
fn age(at: &str) -> Option<String> {
    let then = unix_seconds(at)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let s = (now - then).max(0);
    Some(match s {
        0..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    })
}

/// Seconds since the epoch of `2026-12-07T11:44:50.650674-03:00`.
fn unix_seconds(at: &str) -> Option<i64> {
    let (date, rest) = at.split_once('T')?;
    let mut d = date.split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let tz_at = rest.find(['+', '-', 'Z']).unwrap_or(rest.len());
    let (time, tz) = rest.split_at(tz_at);
    let mut t = time.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.split('.').next()?.parse().ok()?;
    let offset = match tz.chars().next() {
        Some(sign @ ('+' | '-')) => {
            let (oh, om) = tz[1..].split_once(':')?;
            let secs = oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60;
            if sign == '-' { -secs } else { secs }
        }
        _ => 0,
    };
    // Days from 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + min * 60 + sec - offset)
}

/// The pane's screen, with its colors.
pub fn capture(session: &str, block: &str) -> String {
    rex()
        .args(["capture", "-s", session, "-b", block, "--format=vt", "--trim"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// A pane no Rex window shows has no owner to give it a size, so it keeps the
/// one it started with (80×24 for a tab opened in the background) and a
/// full-screen program such as OpenCode draws only in that corner. Gives it
/// the preview's size instead; a window that shows it later sets its own.
/// Returns whether the size changed.
pub fn size_unshown(session: &str, block: &str, columns: u16, rows: u16) -> bool {
    let Some(size) = json(&["block", "call", "-s", session, "-b", block, "size"]) else { return false };
    if !size["owner"].is_null() || (size["columns"] == columns && size["rows"] == rows) {
        return false;
    }
    let args = format!(r#"{{"columns":{columns},"rows":{rows}}}"#);
    rex()
        .args(["block", "call", "-s", session, "-b", block, "resize", &args])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Focuses the pane inside its tab and shows that tab in the Rex app. The
/// second step needs Remote Control on in Rex.app (Settings > General).
pub fn select(client: Option<&str>, session: &str, window: &str, block: &str) -> Result<(), String> {
    let _ = rex().args(["focus", "-s", session, block]).output();
    let mut cmd = rex();
    if let Some(client) = client {
        cmd.args(["-C", client]);
    }
    let out = cmd
        .args(["do", "session.select", &format!("session_id={session}"), &format!("window_id={window}")])
        .output()
        .map_err(|e| format!("could not run `rex`: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("Error: ").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc3339_with_offset() {
        assert_eq!(unix_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_seconds("1970-01-01T00:00:00.5-03:00"), Some(3 * 3600));
        assert_eq!(unix_seconds("2026-12-07T11:44:50.650674-03:00"), Some(1_796_654_690));
    }

    #[test]
    fn shell_title_path() {
        assert_eq!(local_shell_path("me@laptop:~/code"), Some("~/code"));
        assert_eq!(local_shell_path("PR #42: review"), None);
    }
}
