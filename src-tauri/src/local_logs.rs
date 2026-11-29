//! Optional reader for local Codex, Claude Code, and Antigravity session logs.
//! It extracts only per-request accounting fields and Codex allowance snapshots; message,
//! tool and file content is never retained. Files are read incrementally from a saved byte
//! offset. Codex recovers its session identifier from the log when resuming.
use crate::usage::Request;
use serde_json::{json, Value};
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Bytes read per pass across all files; a large backlog continues on later passes.
const BUDGET: u64 = 32 * 1024 * 1024;
/// Lines longer than this hold content, never accounting data, and are skipped unparsed.
const LINE_LIMIT: usize = 4 * 1024 * 1024;
/// Files untouched for longer than this are not back-filled.
const HORIZON: u64 = 90 * 86_400;
const CODEX_COUNTERS: [&str; 4] = [
    "input_tokens",
    "cached_input_tokens",
    "output_tokens",
    "reasoning_output_tokens",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Codex,
    Claude,
    AntigravityCli,
    Antigravity,
    AntigravityIde,
}

impl Kind {
    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Codex => "codex_rollout",
            Self::Claude => "claude_transcript",
            Self::AntigravityCli => "antigravity_cli_transcript",
            Self::Antigravity => "antigravity_desktop_transcript",
            Self::AntigravityIde => "antigravity_ide_transcript",
        }
    }

    pub(crate) fn is_antigravity_source(source: &str) -> bool {
        [
            Self::Antigravity,
            Self::AntigravityCli,
            Self::AntigravityIde,
        ]
        .into_iter()
        .any(|kind| kind.source() == source)
    }
}

/// Where a file was left and the running state needed to continue it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cursor {
    pub offset: u64,
    pub state: Value,
}

#[derive(Debug, Default)]
pub struct Scan {
    /// (dedupe key, time, request)
    pub requests: Vec<(String, i64, Request)>,
    /// (window id, time, used percent, reset time)
    pub readings: Vec<(String, i64, f64, Option<i64>)>,
    /// (opaque file key, cursor) for every file read in this pass.
    pub cursors: Vec<(String, Cursor)>,
}

pub(crate) fn cursor_key(path: &str) -> String {
    use sha2::{Digest, Sha256};
    if path.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }) {
        return path.to_owned();
    }
    let normalized = if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_owned()
    };
    format!("sha256:{:x}", Sha256::digest(normalized.as_bytes()))
}

fn project_from_cwd(cwd: &str, home: Option<&str>) -> Option<String> {
    let normalized = cwd.replace('\\', "/");
    let path = normalized.strip_prefix("//?/").unwrap_or(&normalized);
    let unc = path.starts_with("//") || path.starts_with("UNC/");
    let drive = path.as_bytes().get(1..3) == Some(b":/");
    if !(unc || drive || path.starts_with('/') || path.starts_with("~/")) {
        return None;
    }
    let parts: Vec<_> = path
        .trim_start_matches("UNC/")
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let name = crate::usage::project_label(parts.last()?)?;
    if (unc && parts.len() <= 2) || parts.iter().any(|part| matches!(*part, "." | "..")) {
        return None;
    }
    // Never use the login directory itself, including other users' common home layouts.
    let is_login = |part: &str| {
        crate::usage::project_label(part).is_some_and(|login| login.eq_ignore_ascii_case(&name))
    };
    let local_login = home.and_then(|h| h.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next());
    if local_login.is_some_and(is_login)
        || parts.windows(2).any(|pair| {
            ["home", "homes", "users", "documents and settings"]
                .iter()
                .any(|root| pair[0].eq_ignore_ascii_case(root))
                && is_login(pair[1])
        })
    {
        return None;
    }
    Some(name)
}

// Claude flattens both separators and punctuation to hyphens. Confirm a directory
// beneath this home before using its name; never list directories or follow symlinks.
fn project_from_slug(slug: &str, home: Option<&str>) -> Option<String> {
    let home = home?.trim_end_matches(['/', '\\']);
    if home.is_empty() {
        return None;
    }
    let prefix: String = home
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let suffix = slug.strip_prefix(&prefix)?.strip_prefix('-')?;
    if suffix.is_empty()
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let mut pending = vec![(PathBuf::from(home), suffix)];
    let mut found = None;
    let mut probes = 0;
    while let Some((parent, rest)) = pending.pop() {
        for end in rest
            .match_indices('-')
            .map(|(i, _)| i)
            .chain(std::iter::once(rest.len()))
        {
            if end == 0 {
                continue;
            }
            probes += 1;
            if probes > 32 {
                return None;
            }
            let dir = parent.join(&rest[..end]);
            if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            if end == rest.len() {
                let leaf = project_from_cwd(dir.to_str()?, Some(home))?;
                if found.replace(leaf).is_some() {
                    return None;
                }
            } else {
                pending.push((dir, &rest[end + 1..]));
            }
        }
    }
    found
}

fn home() -> Option<std::ffi::OsString> {
    let variables = if cfg!(windows) {
        ["USERPROFILE", "HOME"]
    } else {
        ["HOME", "USERPROFILE"]
    };
    variables
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty())
}

/// The log directory for a provider, honouring the supported overrides.
pub fn root(kind: Kind) -> Option<PathBuf> {
    let home = || home().map(PathBuf::from);
    match kind {
        Kind::Codex => std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|home| home.join(".codex")))
            .map(|base| base.join("sessions")),
        Kind::Claude => std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| home().map(|home| home.join(".claude")))
            .map(|base| base.join("projects")),
        Kind::AntigravityCli => home().map(|home| home.join(".gemini/antigravity-cli/brain")),
        Kind::Antigravity => std::env::var_os("ANTIGRAVITY_BRAIN_DIR")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| home().map(|home| home.join(".gemini/antigravity/brain"))),
        Kind::AntigravityIde => home().map(|home| home.join(".gemini/antigravity-ide/brain")),
    }
}

fn recent_file(metadata: &std::fs::Metadata, now: u64) -> bool {
    metadata.is_file()
        && metadata
            .modified()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .is_some_and(|at| at.as_secs() >= now.saturating_sub(HORIZON))
}

fn antigravity_files(root: &Path, now: u64, found: &mut Vec<PathBuf>) {
    let is_directory = |path: &Path| path.symlink_metadata().is_ok_and(|meta| meta.is_dir());
    if !is_directory(root) {
        return;
    }
    let Ok(entries) = root.read_dir() else { return };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let generated = entry.path().join(".system_generated");
        let logs = generated.join("logs");
        if !is_directory(&generated) || !is_directory(&logs) {
            continue;
        }
        let path = logs.join("transcript.jsonl");
        if path
            .symlink_metadata()
            .is_ok_and(|meta| recent_file(&meta, now))
        {
            found.push(path);
        }
    }
}

fn files(directory: &Path, depth: u8, now: u64, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth > 0 {
            files(&path, depth - 1, now, found);
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "jsonl")
            && entry.metadata().is_ok_and(|meta| recent_file(&meta, now))
        {
            found.push(path);
        }
    }
}

/// Reads what was appended to each log since its saved cursor, within the pass budget.
pub fn scan(
    kind: Kind,
    root: &Path,
    cursors: &std::collections::HashMap<String, Cursor>,
    now: u64,
) -> Scan {
    let mut paths = Vec::new();
    match kind {
        Kind::Codex | Kind::Claude => files(root, 6, now, &mut paths),
        Kind::Antigravity | Kind::AntigravityCli | Kind::AntigravityIde => {
            antigravity_files(root, now, &mut paths)
        }
    }
    paths.sort();
    let home = home().and_then(|path| path.into_string().ok());
    let home = home.as_deref();
    let mut result = Scan::default();
    let mut budget = BUDGET;
    for path in paths {
        if budget == 0 {
            break;
        }
        let name = cursor_key(&path.to_string_lossy());
        let saved = cursors.get(&name);
        let mut cursor = saved.cloned().unwrap_or_default();
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        let Ok(metadata) = file.metadata() else {
            continue;
        };
        if !recent_file(&metadata, now) {
            continue;
        }
        let length = metadata.len();
        let partial_end = cursor.state["partial_end"].as_u64();
        if length < cursor.offset || partial_end.is_some_and(|end| length < end) {
            // Rewritten or truncated: start over; request keys keep replays from counting twice.
            cursor = Cursor::default();
        } else if length == cursor.offset || Some(length) == partial_end {
            continue;
        }
        let mut session = None;
        if kind == Kind::Codex {
            let Ok(resumed) = resume_codex_session(&mut file, &mut cursor, home) else {
                continue;
            };
            session = resumed;
        }
        let slug_project = std::cell::LazyCell::new(|| {
            let relative = path.strip_prefix(root).ok()?;
            let slug = relative
                .parent()?
                .components()
                .next()?
                .as_os_str()
                .to_str()?;
            project_from_slug(slug, home)
        });
        if file.seek(SeekFrom::Start(cursor.offset)).is_err() {
            continue;
        }
        let available = budget.min(length - cursor.offset);
        let mut reader = std::io::BufReader::new(file.take(available));
        let mut line = Vec::with_capacity(available.min(LINE_LIMIT as u64) as usize);
        let mut position = cursor.offset;
        let mut skipping = cursor.state["skip"] == true;
        while let Ok(buffer) = reader.fill_buf() {
            let Some(chunk) = buffer.split_inclusive(|&byte| byte == b'\n').next() else {
                break;
            };
            let size = chunk.len();
            let complete = chunk.ends_with(b"\n");
            position += size as u64;
            budget -= size as u64;
            skipping |= line.len() + size > LINE_LIMIT;
            if !skipping {
                line.extend_from_slice(chunk);
            }
            if complete || skipping {
                cursor.offset = position;
            }
            if !skipping && complete {
                match kind {
                    Kind::Codex => codex_line(&line, &mut cursor, &mut session, home, &mut result),
                    Kind::Claude => claude_line(&line, home, || slug_project.clone(), &mut result),
                    Kind::Antigravity | Kind::AntigravityCli | Kind::AntigravityIde => {
                        antigravity_line(&line, kind, &path, &name, position, home, &mut result)
                    }
                }
            }
            if complete || skipping {
                line.clear();
            }
            if complete {
                skipping = false;
            }
            reader.consume(size);
        }
        if skipping != (cursor.state["skip"] == true) {
            cursor.state["skip"] = json!(skipping);
        }
        // Retry a budget-split record next pass, but revisit a real EOF fragment only on growth.
        if !line.is_empty() && position == length {
            cursor.state["partial_end"] = json!(length);
        } else if let Some(state) = cursor.state.as_object_mut() {
            state.remove("partial_end");
        }
        result.cursors.push((name, cursor));
    }
    result
}

fn timestamp(value: &Value) -> Option<i64> {
    value
        .as_str()
        .and_then(|text| {
            time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()
        })
        .map(|at| at.unix_timestamp())
        .filter(|at| *at >= 0)
}

fn label(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= 128)
        .filter(|text| {
            !text.starts_with(['/', '\\', '~'])
                && !text.contains(":\\")
                && !text.contains(":/")
                && !text.chars().any(char::is_control)
        })
        .map(str::to_owned)
}

fn amount(value: &Value) -> i64 {
    value
        .as_i64()
        .filter(|amount| *amount >= 0)
        .unwrap_or_default()
}

fn contains(line: &[u8], needle: &[u8]) -> bool {
    line.windows(needle.len()).any(|window| window == needle)
}

fn codex_totals(total: &Value) -> [i64; 4] {
    CODEX_COUNTERS.map(|field| amount(&total[field]))
}

fn codex_total_state(totals: [i64; 4]) -> Value {
    Value::Object(
        CODEX_COUNTERS
            .into_iter()
            .zip(totals)
            .map(|(field, total)| (field.into(), json!(total)))
            .collect(),
    )
}

fn codex_session_bytes(state: &Value, offset: u64) -> Option<[u64; 2]> {
    let [start, end] = state["session_bytes"].as_array()?.as_slice() else {
        return None;
    };
    let (start, end) = (start.as_u64()?, end.as_u64()?);
    (start < end && end <= offset).then_some([start, end])
}

pub fn codex_cursor_state(state: &Value, offset: u64) -> Value {
    cursor_state(Kind::Codex.source(), state, offset)
}

pub(crate) fn cursor_state(provider: &str, state: &Value, offset: u64) -> Value {
    let mut clean = json!({});
    if let Some(skip) = state["skip"].as_bool() {
        clean["skip"] = json!(skip);
    }
    if let Some(end) = state["partial_end"].as_u64().filter(|end| *end > offset) {
        clean["partial_end"] = json!(end);
    }
    if provider != Kind::Codex.source() {
        return clean;
    }
    for field in ["model", "effort"] {
        if let Some(text) = label(&state[field]) {
            clean[field] = json!(text);
        }
    }
    if let Some(project) = state.get("project") {
        clean["project"] = json!(project.as_str().and_then(crate::usage::project_label));
    }
    if state["total"].is_object() {
        clean["total"] = codex_total_state(codex_totals(&state["total"]));
    }
    // Legacy cursors have a session ID but no record of its byte location.
    let bytes = codex_session_bytes(state, offset)
        .or_else(|| (offset > 0 && label(&state["session"]).is_some()).then_some([0, offset]));
    if let Some(bytes) = bytes {
        clean["session_bytes"] = json!(bytes);
    }
    clean
}

fn resume_codex_session(
    file: &mut std::fs::File,
    cursor: &mut Cursor,
    home: Option<&str>,
) -> std::io::Result<Option<String>> {
    let Some([mut start, end]) = codex_session_bytes(&cursor.state, cursor.offset) else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(start))?;
    let mut reader = std::io::BufReader::new(file.take(end - start));
    let mut line = Vec::new();
    let mut session = None;
    let recover_project = cursor.state.get("project").is_none();
    cursor.state["session_bytes"] = Value::Null;
    loop {
        line.clear();
        let size = reader
            .by_ref()
            .take(LINE_LIMIT as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        let at = start;
        start += size as u64;
        if !line.ends_with(b"\n") {
            start += reader.skip_until(b'\n')? as u64;
            continue;
        }
        if size > LINE_LIMIT || !contains(&line, b"session_meta") {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if let Some(id) = label(&value["payload"]["id"]).filter(|_| value["type"] == "session_meta")
        {
            session = Some(id);
            cursor.state["session_bytes"] = json!([at, start]);
            if recover_project {
                cursor.state["project"] = json!(value["payload"]["cwd"]
                    .as_str()
                    .and_then(|cwd| project_from_cwd(cwd, home)));
            }
        }
    }
    Ok(session)
}

fn codex_line(
    line: &[u8],
    cursor: &mut Cursor,
    session: &mut Option<String>,
    home: Option<&str>,
    result: &mut Scan,
) {
    if !(contains(line, b"token_count")
        || contains(line, b"turn_context")
        || contains(line, b"session_meta"))
    {
        return;
    }
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return;
    };
    let payload = &value["payload"];
    let state = &mut cursor.state;
    match value["type"].as_str() {
        Some("session_meta") => {
            state["project"] = json!(payload["cwd"]
                .as_str()
                .and_then(|cwd| project_from_cwd(cwd, home)));
            if let Some(id) = label(&payload["id"]) {
                *session = Some(id);
                state["session_bytes"] = json!([cursor.offset - line.len() as u64, cursor.offset]);
            }
        }
        Some("turn_context") => {
            if let Some(cwd) = payload.get("cwd") {
                state["project"] = json!(cwd.as_str().and_then(|cwd| project_from_cwd(cwd, home)));
            }
            state["model"] = json!(label(&payload["model"]));
            state["effort"] = json!(label(&payload["effort"]));
        }
        Some("event_msg") if payload["type"] == "token_count" => {
            let Some(at) = timestamp(&value["timestamp"]) else {
                return;
            };
            let total = &payload["info"]["total_token_usage"];
            if total.is_object() {
                let now = codex_totals(total);
                let before = codex_totals(&state["total"]);
                let delta: [i64; 4] = std::array::from_fn(|i| (now[i] - before[i]).max(0));
                if delta.iter().any(|amount| *amount > 0) {
                    // Codex counts cached input inside input, and reasoning inside output.
                    let cached = delta[1].min(delta[0]);
                    let session = session.as_deref().unwrap_or("unknown");
                    let key = format!(
                        "codex:{session}:{}",
                        now.into_iter().map(i128::from).sum::<i128>()
                    );
                    result.requests.push((
                        key,
                        at,
                        Request {
                            surface: "codex".into(),
                            model: label(&state["model"]),
                            project: state["project"]
                                .as_str()
                                .and_then(crate::usage::project_label),
                            effort: label(&state["effort"]),
                            input: delta[0] - cached,
                            cache_read: cached,
                            output: delta[2],
                            reasoning: Some(delta[3]),
                            ..Default::default()
                        },
                    ));
                }
                state["total"] = codex_total_state(now);
            }
            let limits = &payload["rate_limits"];
            let id = label(&limits["limit_id"]).unwrap_or_else(|| "codex".into());
            for kind in ["primary", "secondary"] {
                let window = &limits[kind];
                let Some(used) = window["used_percent"]
                    .as_f64()
                    .filter(|used| used.is_finite() && *used >= 0.0)
                else {
                    continue;
                };
                let reset = window["resets_at"].as_i64().or_else(|| {
                    window["resets_in_seconds"]
                        .as_i64()
                        .map(|seconds| at + seconds)
                });
                result
                    .readings
                    .push((format!("{id}/{kind}"), at, used, reset));
            }
        }
        _ => {}
    }
}

fn claude_line(
    line: &[u8],
    home: Option<&str>,
    slug_project: impl FnOnce() -> Option<String>,
    result: &mut Scan,
) {
    if !contains(line, b"\"usage\"") || !contains(line, b"\"assistant\"") {
        return;
    }
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return;
    };
    let message = &value["message"];
    let usage = &message["usage"];
    if value["type"] != "assistant" || !usage.is_object() {
        return;
    }
    let (Some(at), Some(request)) = (
        timestamp(&value["timestamp"]),
        label(&value["requestId"]).or_else(|| label(&message["id"])),
    ) else {
        return;
    };
    let model = label(&message["model"]).filter(|model| !model.starts_with('<'));
    if model.is_none() {
        return;
    }
    let sidechain = value["isSidechain"] == true;
    result.requests.push((
        format!("claude:{request}"),
        at,
        Request {
            surface: "cli".into(),
            model,
            project: match value.get("cwd").and_then(Value::as_str) {
                Some(cwd) => project_from_cwd(cwd, home),
                None => slug_project(),
            },
            query_source: Some(if sidechain { "subagent" } else { "main" }.into()),
            input: amount(&usage["input_tokens"]),
            output: amount(&usage["output_tokens"]),
            cache_read: amount(&usage["cache_read_input_tokens"]),
            cache_write: amount(&usage["cache_creation_input_tokens"]),
            ..Default::default()
        },
    ));
}

fn antigravity_timestamp(value: &Value) -> Option<i64> {
    timestamp(value).or_else(|| {
        let at = value.as_i64()?;
        let seconds = if at >= 100_000_000_000 {
            at / 1_000
        } else {
            at
        };
        (seconds >= 0 && time::OffsetDateTime::from_unix_timestamp(seconds).is_ok())
            .then_some(seconds)
    })
}

fn antigravity_effort(model: &str) -> Option<String> {
    for suffix in ["xhigh", "high", "medium", "low", "max"] {
        if model.ends_with(&format!("-{suffix}")) {
            return Some(suffix.to_owned());
        }
    }
    None
}

fn antigravity_line(
    line: &[u8],
    kind: Kind,
    path: &Path,
    file_key: &str,
    position: u64,
    home: Option<&str>,
    result: &mut Scan,
) {
    if !contains(line, b"\"PLANNER_RESPONSE\"") {
        return;
    }
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return;
    };
    let planner = &value["PLANNER_RESPONSE"];
    if value["type"] != "PLANNER_RESPONSE"
        && !(value["type"].is_null() && planner.is_object() && value["USER_INPUT"].is_null())
    {
        return;
    }
    let records = [&value, planner];
    if records
        .iter()
        .any(|record| !record["status"].is_null() && record["status"] != "DONE")
    {
        return;
    }
    let Some(at) = records.iter().find_map(|record| {
        antigravity_timestamp(&record["created_at"])
            .or_else(|| antigravity_timestamp(&record["timestamp"]))
    }) else {
        return;
    };
    let model = records.iter().find_map(|record| {
        label(&record["model"]).filter(|model| {
            model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    });
    let project = records.iter().find_map(|record| {
        record["cwd"]
            .as_str()
            .and_then(|cwd| project_from_cwd(cwd, home))
            .or_else(|| {
                let project = record["project"].as_str()?;
                project_from_cwd(project, home).or_else(|| {
                    let leaf = crate::usage::project_label(project)?;
                    project_from_cwd(&format!("/{leaf}"), home)
                })
            })
    });
    let count = |field: &str, short: &str| {
        let token = |value: &Value| value.as_u64().and_then(|n| u32::try_from(n).ok());
        records
            .iter()
            .find_map(|record| {
                token(&record[field]).or_else(|| {
                    ["usage", "token_usage"].into_iter().find_map(|container| {
                        token(&record[container][field])
                            .or_else(|| token(&record[container][short]))
                    })
                })
            })
            .map(i64::from)
            .unwrap_or_default()
    };
    let step = records
        .iter()
        .find_map(|record| record["step_index"].as_u64());
    let key = if let Some(step) = step {
        // Keep existing keys for opaque conversation IDs so replaying a file cannot double count.
        let conversation = path
            .ancestors()
            .nth(3)
            .and_then(Path::file_name)
            .and_then(|id| id.to_str())
            .filter(|id| {
                id.len() <= 128
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            })
            .unwrap_or(file_key);
        format!("agy:{conversation}:{step}")
    } else {
        format!("agy:line:{file_key}:{position}:{at}")
    };
    let surface = match kind {
        Kind::Antigravity => "antigravity",
        Kind::AntigravityCli => "agy-cli",
        Kind::AntigravityIde => "agy-ide",
        _ => unreachable!(),
    };
    let effort = model.as_deref().and_then(antigravity_effort);
    result.requests.push((
        key,
        at,
        Request {
            surface: surface.into(),
            model,
            project,
            effort,
            query_source: Some("main".into()),
            input: count("input_tokens", "input"),
            output: count("output_tokens", "output"),
            cache_read: count("cache_read_tokens", "cache_read"),
            cache_write: count("cache_write_tokens", "cache_write"),
            ..Default::default()
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Write;

    fn write(path: &Path, lines: &[Value]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn project_attribution_keeps_only_a_bounded_leaf() {
        let home = Some("/custom/private-login");
        for (cwd, expected) in [
            ("/home/example/code/blackglass/", Some("blackglass")),
            (r"C:\Users\example\code\aureum", Some("aureum")),
            (r"\\server\share\.worktrees\m-dash", Some("m-dash")),
            (r"\\?\C:\Users\example\m-dash", Some("m-dash")),
            ("/home/example/proj\nect", Some("project")),
            ("/", None),
            ("", None),
            (r"C:\", None),
            (r"\\server\share", None),
            (r"\\?\UNC\server\share", None),
            ("/home/example", None),
            (r"C:\Users\private-login", None),
            ("/Users/example/", None),
            ("/custom/private-login", None),
            ("~", None),
            ("/root", None),
            ("/home/example/..", None),
            ("/data/.claude/projects/C--Users-private-repo", None),
            ("/code/.worktrees", None),
            ("/code/\n\t", None),
        ] {
            assert_eq!(project_from_cwd(cwd, home).as_deref(), expected);
        }
        let long = "é".repeat(80);
        assert_eq!(
            project_from_cwd(&format!("/code/{long}"), home).unwrap(),
            "é".repeat(64)
        );
        for slug in [
            "-custom-private-login",
            "-home-other-login",
            "C--Users-other-login",
        ] {
            assert!(project_from_slug(slug, home).is_none());
        }
    }

    #[test]
    fn a_claude_slug_can_confirm_a_hyphenated_leaf_but_never_guess_a_login_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("fixture-login");
        std::fs::create_dir_all(home.join("code/my-project")).unwrap();
        let home = home.to_str().unwrap();
        let prefix: String = home
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let project = |suffix: &str| project_from_slug(&format!("{prefix}-{suffix}"), Some(home));
        assert_eq!(project("code-my-project").as_deref(), Some("my-project"));
        assert!(project("another-login").is_none());
        std::fs::create_dir_all(Path::new(home).join("code/my/project")).unwrap();
        assert!(project("code-my-project").is_none());
    }

    #[test]
    #[cfg(windows)]
    fn claude_cursor_survives_config_dir_casing_changes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("ClaudeConfig").join("projects");
        let recased = directory.path().join("CLAUDECONFIG").join("projects");
        let file = root.join("project").join("session.jsonl");
        let record = |request| {
            json!({"type":"assistant","timestamp":"2026-10-30T00:00:10Z","requestId":request,
                "message":{"model":"claude-opus-5-5","usage":{"input_tokens":1,"output_tokens":1}}})
        };
        write(&file, &[record("first")]);
        let now = crate::collector::now();
        let first = scan(Kind::Claude, &root, &HashMap::new(), now);
        assert_eq!(first.requests[0].0, "claude:first");
        let (key, cursor) = &first.cursors[0];
        let mut saved = HashMap::from([(key.clone(), cursor.clone())]);

        write(&file, &[record("first"), record("appended")]);
        let more = scan(Kind::Claude, &recased, &saved, now);
        let keys: Vec<_> = more
            .requests
            .iter()
            .map(|request| request.0.as_str())
            .collect();
        assert_eq!(keys, ["claude:appended"]);
        assert_eq!(&more.cursors[0].0, key);

        saved.extend(more.cursors);
        let unchanged = scan(Kind::Claude, &root, &saved, now);
        assert!(unchanged.requests.is_empty());
        assert!(unchanged.cursors.is_empty());
    }

    #[test]
    fn unfinished_files_consume_the_pass_budget_and_leave_room_on_the_next_pass() {
        let directory = tempfile::tempdir().unwrap();
        for id in 0..8 {
            let file = std::fs::File::create(directory.path().join(format!("{id}.jsonl"))).unwrap();
            file.set_len(LINE_LIMIT as u64).unwrap();
        }
        let last = directory.path().join("later.jsonl");
        write(
            &last,
            &[json!({"type":"session_meta","payload":{"id":"later"}})],
        );
        let now = crate::collector::now();
        let first = scan(Kind::Codex, directory.path(), &HashMap::new(), now);
        assert_eq!(first.cursors.len(), 8);
        assert!(first.cursors.iter().all(|(_, cursor)| cursor.offset == 0));
        let saved = first.cursors.into_iter().collect();
        let next = scan(Kind::Codex, directory.path(), &saved, now);
        assert_eq!(next.cursors.len(), 1);
        assert!(next.cursors[0].1.state["session"].is_null());
        assert_eq!(
            next.cursors[0].1.state["session_bytes"],
            json!([0, next.cursors[0].1.offset])
        );
    }

    #[test]
    fn a_budget_split_retries_next_pass_and_an_eof_fragment_resumes_after_growth() {
        let directory = tempfile::tempdir().unwrap();
        let mut file = std::fs::File::create(directory.path().join("one.jsonl")).unwrap();
        file.set_len(BUDGET - 8).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        let record = |id| json!({"type":"session_meta","payload":{"id":id}});
        let first_end = BUDGET - 7 + record("budget").to_string().len() as u64 + 1;
        write!(file, "\n{}\n{}", record("budget"), record("unfinished")).unwrap();

        let now = crate::collector::now();
        let mut saved = HashMap::new();
        let first = scan(Kind::Codex, directory.path(), &saved, now);
        assert_eq!(first.cursors[0].1.offset, BUDGET - 7);
        assert!(first.cursors[0].1.state["session"].is_null());
        saved.extend(first.cursors);
        let next = scan(Kind::Codex, directory.path(), &saved, now);
        assert_eq!(next.cursors[0].1.offset, first_end);
        assert_eq!(
            next.cursors[0].1.state["session_bytes"],
            json!([BUDGET - 7, first_end])
        );
        assert!(!next.cursors[0].1.state.to_string().contains("unfinished"));
        saved.extend(next.cursors);
        assert!(scan(Kind::Codex, directory.path(), &saved, now)
            .cursors
            .is_empty());

        file.write_all(b"\n").unwrap();
        let grown = scan(Kind::Codex, directory.path(), &saved, now);
        assert_eq!(grown.cursors[0].1.offset, file.metadata().unwrap().len());
        assert_eq!(
            grown.cursors[0].1.state["session_bytes"],
            json!([first_end, grown.cursors[0].1.offset])
        );
    }

    #[test]
    fn the_line_limit_includes_the_newline() {
        let directory = tempfile::tempdir().unwrap();
        let mut file = std::fs::File::create(directory.path().join("one.jsonl")).unwrap();
        let mut padded = Vec::new();
        for (id, size) in [("at_limit", LINE_LIMIT), ("too_long", LINE_LIMIT + 1)] {
            padded.clear();
            write!(
                padded,
                "{}",
                json!({"type":"session_meta","payload":{"id":id}})
            )
            .unwrap();
            padded.resize(size - 1, b' ');
            padded.push(b'\n');
            file.write_all(&padded).unwrap();
        }
        let pass = scan(
            Kind::Codex,
            directory.path(),
            &HashMap::new(),
            crate::collector::now(),
        );
        assert!(pass.cursors[0].1.state["session"].is_null());
        assert_eq!(
            pass.cursors[0].1.state["session_bytes"],
            json!([0, LINE_LIMIT])
        );
        assert_eq!(pass.cursors[0].1.offset, file.metadata().unwrap().len());
    }

    #[test]
    fn codex_rollouts_yield_turn_deltas_and_allowance_snapshots() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("2026/10/30/rollout-a.jsonl");
        let usage = |input: i64, cached: i64, output: i64| {
            json!({"timestamp":"2026-10-30T00:00:10Z","type":"event_msg","payload":{"type":"token_count",
                "info":{"total_token_usage":{"input_tokens":input,"cached_input_tokens":cached,"output_tokens":output,"reasoning_output_tokens":5}},
                "rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_in_seconds":600},
                    "secondary":{"used_percent":40.0,"window_minutes":10080,"resets_at":1800000000}}}})
        };
        write(
            &file,
            &[
                json!({"type":"session_meta","payload":{"id":"s1","instructions":"private","cwd":"/home/private/accounting/blackglass"}}),
                json!({"type":"turn_context","payload":{"model":"gpt-5.6-sol","effort":"high"}}),
                json!({"type":"response_item","payload":{"content":"private token_count"}}),
                usage(1000, 800, 50),
                usage(1000, 800, 50),
                usage(1500, 1200, 80),
            ],
        );
        let now = crate::collector::now();
        let first = scan(Kind::Codex, directory.path(), &HashMap::new(), now);
        assert_eq!(first.requests.len(), 2);
        let (key, at, request) = &first.requests[1];
        assert_eq!(key, "codex:s1:2785");
        assert_eq!(*at, 1_793_318_410);
        assert_eq!(
            (request.input, request.cache_read, request.output),
            (100, 400, 30)
        );
        assert_eq!(request.model.as_deref(), Some("gpt-5.6-sol"));
        assert_eq!(request.project.as_deref(), Some("blackglass"));
        assert_eq!(
            first.readings[0],
            (
                "codex/primary".into(),
                1_793_318_410,
                12.0,
                Some(1_793_319_010)
            )
        );
        assert_eq!(first.readings.len(), 6);
        // Resuming from the saved cursor reads only appended lines.
        let cursors: HashMap<_, _> = first.cursors.into_iter().collect();
        let again = scan(Kind::Codex, directory.path(), &cursors, now);
        assert!(again.requests.is_empty() && again.readings.is_empty());
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push_str(&format!("{}\n{{\"partial", usage(1600, 1200, 90)));
        std::fs::write(&file, text).unwrap();
        let more = scan(Kind::Codex, directory.path(), &cursors, now);
        assert_eq!(more.requests.len(), 1);
        assert_eq!(more.requests[0].0, "codex:s1:2895");
        assert_eq!(more.requests[0].2.input, 100);
        assert_eq!(more.requests[0].2.project.as_deref(), Some("blackglass"));
        assert!(!format!("{:?}", more.requests).contains("private"));
        let cursors = more.cursors.into_iter().collect();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        writeln!(file).unwrap(); // Finish the deliberately incomplete line above.
        for (cwd, total) in [
            ("C:\\Users\\private\\.worktrees\\aureum", 1700),
            ("/home/private", 1800),
        ] {
            writeln!(
                file,
                "{}",
                json!({"type":"turn_context","payload":{"cwd":cwd}})
            )
            .unwrap();
            writeln!(file, "{}", usage(total, 1200, 90)).unwrap();
        }
        let changed = scan(Kind::Codex, directory.path(), &cursors, now);
        assert_eq!(changed.requests[0].2.project.as_deref(), Some("aureum"));
        assert_eq!(changed.requests[1].2.project, None);
        assert!(!format!("{changed:?}").contains("private"));
    }

    #[test]
    fn a_line_longer_than_a_pass_is_skipped_without_losing_later_records() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("p/s.jsonl");
        let record = |request: &str| {
            json!({"type":"assistant","timestamp":"2026-10-30T00:00:10Z","requestId":request,
                "message":{"model":"claude-opus-5-5","usage":{"input_tokens":1,"output_tokens":1}}})
        };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let huge = "x".repeat(BUDGET as usize + 1024);
        std::fs::write(
            &file,
            format!(
                "{}\n{huge} \"usage\" \"assistant\"\n{}\n",
                record("r1"),
                record("r2")
            ),
        )
        .unwrap();
        let now = crate::collector::now();
        let mut cursors = HashMap::new();
        let mut keys = Vec::new();
        for _ in 0..3 {
            let pass = scan(Kind::Claude, directory.path(), &cursors, now);
            keys.extend(pass.requests.into_iter().map(|request| request.0));
            cursors.extend(pass.cursors);
        }
        assert_eq!(keys, ["claude:r1", "claude:r2"]);
    }

    #[test]
    fn claude_transcripts_yield_one_request_per_api_call_without_content() {
        let directory = tempfile::tempdir().unwrap();
        let usage = json!({"input_tokens":3,"output_tokens":7,"cache_read_input_tokens":900,"cache_creation_input_tokens":60});
        let assistant = |request: &str, sidechain: bool, model: &str| {
            json!({"type":"assistant","timestamp":"2026-10-30T00:00:10.5Z","requestId":request,"isSidechain":sidechain,"cwd":"/Users/private-user/work/aureum",
                "message":{"model":model,"usage":usage,"content":[{"type":"text","text":"private answer"}]}})
        };
        write(
            &directory.path().join("project/session.jsonl"),
            &[
                json!({"type":"user","message":{"content":"private assistant usage"}}),
                assistant("r1", false, "claude-opus-5-5"),
                assistant("r1", false, "claude-opus-5-5"),
                assistant("r2", true, "claude-haiku-5-5"),
                assistant("r3", false, "<synthetic>"),
            ],
        );
        let found = scan(
            Kind::Claude,
            directory.path(),
            &HashMap::new(),
            crate::collector::now(),
        );
        let keys: Vec<&str> = found.requests.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(keys, ["claude:r1", "claude:r1", "claude:r2"]);
        let request = &found.requests[2].2;
        assert_eq!(request.query_source.as_deref(), Some("subagent"));
        assert_eq!(request.project.as_deref(), Some("aureum"));
        assert_eq!(
            (
                request.input,
                request.output,
                request.cache_read,
                request.cache_write
            ),
            (3, 7, 900, 60)
        );
        assert!(!format!("{:?}", found.requests).contains("private"));
    }

    #[test]
    fn antigravity_desktop_resumes_after_appends_and_keeps_only_request_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("conversation/.system_generated/logs/transcript.jsonl");
        let first = json!({"type":"PLANNER_RESPONSE","step_index":1,
            "timestamp":"2026-11-24T19:59:22Z","cwd":"C:/Users/local-user/work/engine",
            "PLANNER_RESPONSE":{"model":"gemini-3-pro","token_usage":{
                "input_tokens":100,"output_tokens":20,"cache_read_tokens":50,"cache_write_tokens":10},
                "response":"private response","thinking":"private thinking","tool_output":"private output"}});
        write(
            &path,
            &[
                json!({"type":"USER_INPUT","timestamp":"2026-11-24T19:59:21Z","content":"private prompt"}),
                json!({"type":"PLANNER_RESPONSE","status":"ACTIVE","step_index":1,"created_at":"2026-11-24T19:59:21Z"}),
                first.clone(),
            ],
        );
        write(&directory.path().join("stray/transcript.jsonl"), &[first]);
        std::fs::create_dir_all(
            directory
                .path()
                .join("non-file/.system_generated/logs/transcript.jsonl"),
        )
        .unwrap();
        #[cfg(unix)]
        {
            let linked = directory.path().join("linked/.system_generated");
            std::fs::create_dir(linked.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(path.ancestors().nth(2).unwrap(), linked).unwrap();
        }
        let modified = path
            .metadata()
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(scan(
            Kind::Antigravity,
            directory.path(),
            &HashMap::new(),
            modified + HORIZON + 1
        )
        .cursors
        .is_empty());
        let now = crate::collector::now();
        let inspect = |cursors: &HashMap<String, Cursor>| {
            scan(Kind::Antigravity, directory.path(), cursors, now)
        };
        let initial = inspect(&HashMap::new());
        assert_eq!(initial.requests.len(), 1);
        assert_eq!(
            initial.requests[0],
            (
                "agy:conversation:1".into(),
                1_795_550_362,
                Request {
                    surface: "antigravity".into(),
                    model: Some("gemini-3-pro".into()),
                    project: Some("engine".into()),
                    query_source: Some("main".into()),
                    input: 100,
                    output: 20,
                    cache_read: 50,
                    cache_write: 10,
                    ..Default::default()
                }
            )
        );
        assert_eq!(initial.cursors.len(), 1);
        assert_eq!(initial.cursors[0].1.offset, path.metadata().unwrap().len());
        assert!(!format!("{initial:?}").contains("private"));

        let saved = initial.cursors.into_iter().collect();
        let request_only = json!({"timestamp":1_795_550_370_000_i64,
            "PLANNER_RESPONSE":{"tool_output":{"cwd":"/private/wrong-project","input_tokens":60}}});
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(file, "{request_only}").unwrap();
        let fragment = inspect(&saved);
        assert!(fragment.requests.is_empty());
        assert_eq!(
            fragment.cursors[0].1.offset,
            saved.values().next().unwrap().offset
        );
        writeln!(file).unwrap();
        let resumed = inspect(&fragment.cursors.into_iter().collect());
        assert_eq!(resumed.requests.len(), 1);
        assert_eq!(resumed.requests[0].1, 1_795_550_370);
        assert_eq!(
            resumed.requests[0].2,
            Request {
                surface: "antigravity".into(),
                query_source: Some("main".into()),
                ..Default::default()
            }
        );
        assert!(inspect(&resumed.cursors.into_iter().collect())
            .requests
            .is_empty());
    }

    #[test]
    fn antigravity_transcripts_parse_done_planner_responses_and_effort() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("conv-abc-123/.system_generated/logs/transcript.jsonl");
        write(
            &path,
            &[
                json!({"step_index":0,"type":"USER_INPUT","status":"DONE","created_at":"2026-11-24T19:59:20Z","content":"private prompt"}),
                json!({"step_index":1,"type":"PLANNER_RESPONSE","status":"ACTIVE","created_at":"2026-11-24T19:59:21Z","model":"gemini-4-neon-high","input_tokens":500,"output_tokens":10,"cache_read_tokens":0}),
                json!({"step_index":1,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-11-24T19:59:22Z","model":"gemini-4-neon-high","input_tokens":2800,"output_tokens":900,"cache_read_tokens":9800,"thinking":"private thought"}),
                json!({"step_index":2,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-11-24T19:59:30Z","model":"claude-opus-5-5-medium","input_tokens":1000,"output_tokens":200,"cache_read_tokens":4000}),
            ],
        );
        let found = scan(
            Kind::AntigravityCli,
            directory.path(),
            &HashMap::new(),
            crate::collector::now(),
        );
        assert_eq!(found.requests.len(), 2);
        assert_eq!(found.requests[0].0, "agy:conv-abc-123:1");
        assert_eq!(found.requests[0].2.surface, "agy-cli");
        assert_eq!(
            found.requests[0].2.model.as_deref(),
            Some("gemini-4-neon-high")
        );
        assert_eq!(found.requests[0].2.effort.as_deref(), Some("high"));
        assert_eq!(
            (
                found.requests[0].2.input,
                found.requests[0].2.output,
                found.requests[0].2.cache_read
            ),
            (2800, 900, 9800)
        );
        assert_eq!(found.requests[1].0, "agy:conv-abc-123:2");
        assert_eq!(found.requests[1].2.effort.as_deref(), Some("medium"));
        assert!(!format!("{:?}", found.requests).contains("private"));
    }
}
