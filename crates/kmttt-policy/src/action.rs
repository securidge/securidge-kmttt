//! 에이전트 훅 입력을 업체와 무관한 한 가지 모양(`ActionEvent`)으로 바꾼다.
//!
//! Claude Code와 Codex는 훅 입력 필드가 비슷하지만 같지 않고, 사양이 계속 바뀐다.
//! 판정 코드가 업체별 필드를 직접 꺼내지 않게 여기서 한 번만 흡수한다.
//! 어댑터가 실패해도 판정은 막히지 않는다: 호출자는 원본 JSON으로 기존 정규식 판정을 계속한다.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
    Other(String),
}

impl AgentKind {
    pub fn from_name(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Self::Claude,
            "codex" => Self::Codex,
            other => Self::Other(other.to_string()),
        }
    }
    pub fn as_str(&self) -> &str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Other(s) => s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Pre,
    Post,
    ConfigChange,
    Other,
}

impl Phase {
    pub fn from_event(event: &str) -> Self {
        match event {
            "PreToolUse" | "pre" => Self::Pre,
            "PostToolUse" | "post" => Self::Post,
            "ConfigChange" => Self::ConfigChange,
            _ => Self::Other,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pre => "pre",
            Self::Post => "post",
            Self::ConfigChange => "config_change",
            Self::Other => "other",
        }
    }
}

/// 도구의 종류. 판정은 도구 이름이 아니라 이 분류와 입력을 본다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// bash 계열 셸 명령
    Shell,
    /// PowerShell 명령
    PowerShell,
    FileWrite,
    FileRead,
    Web,
    Mcp {
        server: String,
        tool: String,
    },
    Other(String),
}

impl ToolKind {
    /// 기록에 쓰는 짧은 이름.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::PowerShell => "powershell",
            Self::FileWrite => "file_write",
            Self::FileRead => "file_read",
            Self::Web => "web",
            Self::Mcp { .. } => "mcp",
            Self::Other(_) => "other",
        }
    }

    /// 도구 이름으로 분류한다. 확인하지 못한 이름은 `Other`로 둔다.
    ///
    /// Claude Code 도구 이름: https://code.claude.com/docs/en/hooks (PreToolUse matcher 예시와 도구 목록)
    /// Codex 훅의 도구 이름(Bash, apply_patch, mcp__서버__도구): https://learn.chatgpt.com/docs/hooks.md
    pub fn classify(name: &str) -> Self {
        if let Some(rest) = name.strip_prefix("mcp__") {
            let mut it = rest.splitn(2, "__");
            let server = it.next().unwrap_or("").to_string();
            let tool = it.next().unwrap_or("").to_string();
            return Self::Mcp { server, tool };
        }
        match name {
            "Bash" | "bash" | "shell" | "exec_command" | "local_shell" | "container.exec" => {
                Self::Shell
            }
            "PowerShell" | "powershell" | "pwsh" => Self::PowerShell,
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "apply_patch" => Self::FileWrite,
            "Read" | "Glob" | "Grep" | "LS" | "NotebookRead" => Self::FileRead,
            "WebFetch" | "WebSearch" | "web_search" => Self::Web,
            other => Self::Other(other.to_string()),
        }
    }
}

/// 업체와 무관한 도구 호출 하나.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionEvent {
    pub agent: AgentKind,
    pub phase: Phase,
    pub session_id: Option<String>,
    /// Codex만 보낸다.
    pub turn_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub cwd: Option<PathBuf>,
    pub permission_mode: Option<String>,
    pub tool: ToolKind,
    pub tool_name_raw: String,
    /// 원본 tool_input
    pub input: Value,
    /// 도구 결과(PostToolUse). 기록에는 남기지 않는다.
    #[serde(skip)]
    pub response: Option<Value>,
    /// 업체 고유 필드(model, agent_id 등)
    pub extra: Value,
}

impl ActionEvent {
    /// 셸 명령 문자열(셸 도구일 때).
    pub fn command(&self) -> Option<&str> {
        match self.tool {
            ToolKind::Shell | ToolKind::PowerShell => {
                self.input.get("command").and_then(|c| c.as_str())
            }
            _ => None,
        }
    }

    /// argv 배열로 온 명령(예: ["bash", "-lc", "..."])을 한 줄 문자열로.
    pub fn command_argv(&self) -> Option<Vec<String>> {
        let arr = self
            .input
            .get("command")
            .or_else(|| self.input.get("cmd"))?
            .as_array()?;
        let v: Vec<String> = arr
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect();
        (!v.is_empty()).then_some(v)
    }

    /// 파일 도구가 가리키는 경로들(file_path, notebook_path, path, apply_patch 머리글).
    pub fn file_paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        for k in ["file_path", "notebook_path", "path"] {
            if let Some(p) = self.input.get(k).and_then(|v| v.as_str()) {
                out.push(p.to_string());
            }
        }
        if self.tool_name_raw == "apply_patch" {
            let body = self
                .input
                .get("command")
                .and_then(|v| v.as_str())
                .or_else(|| self.input.get("patch").and_then(|v| v.as_str()))
                .or_else(|| self.input.get("input").and_then(|v| v.as_str()))
                .unwrap_or("");
            out.extend(patch_paths(body));
        }
        out
    }

    /// 웹 도구나 MCP 인자에 든 URL.
    pub fn urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_urls(&self.input, &mut out, 0);
        out
    }
}

fn collect_urls(v: &Value, out: &mut Vec<String>, depth: u8) {
    if depth > 8 || out.len() > 32 {
        return;
    }
    match v {
        Value::String(s) => {
            for w in s.split(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
                if w.starts_with("http://") || w.starts_with("https://") {
                    out.push(w.to_string());
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect_urls(x, out, depth + 1)),
        Value::Object(o) => o.values().for_each(|x| collect_urls(x, out, depth + 1)),
        _ => {}
    }
}

/// apply_patch 본문의 대상 경로. 형식은 Codex의 패치 머리글
/// (`*** Add File: p`, `*** Update File: p`, `*** Delete File: p`, `*** Move to: p`)이다.
pub fn patch_paths(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in body.lines() {
        let l = line.trim_start();
        for pre in [
            "*** Add File:",
            "*** Update File:",
            "*** Delete File:",
            "*** Move to:",
        ] {
            if let Some(p) = l.strip_prefix(pre) {
                let p = p.trim();
                if !p.is_empty() {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum AdapterError {
    NotAnObject,
    MissingToolName,
    BadField(&'static str),
}

impl std::fmt::Display for AdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnObject => write!(f, "hook payload is not a JSON object"),
            Self::MissingToolName => write!(f, "hook payload has no tool_name"),
            Self::BadField(k) => write!(f, "hook payload field '{k}' has the wrong type"),
        }
    }
}

impl std::error::Error for AdapterError {}

pub trait AgentAdapter {
    fn parse(&self, event: &str, payload: &Value) -> Result<ActionEvent, AdapterError>;
}

fn opt_str(p: &Value, k: &'static str) -> Result<Option<String>, AdapterError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(AdapterError::BadField(k)),
    }
}

/// 두 업체가 공유하는 필드를 읽는다. 업체별 필드는 `vendor_keys`로 extra에 옮긴다.
fn parse_common(
    agent: AgentKind,
    event: &str,
    payload: &Value,
    vendor_keys: &[&str],
) -> Result<ActionEvent, AdapterError> {
    let obj = payload.as_object().ok_or(AdapterError::NotAnObject)?;
    let phase = Phase::from_event(event);
    let tool_name_raw = match obj.get("tool_name") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::String(_)) | None | Some(Value::Null) => {
            if matches!(phase, Phase::Pre | Phase::Post) {
                return Err(AdapterError::MissingToolName);
            }
            String::new()
        }
        Some(_) => return Err(AdapterError::BadField("tool_name")),
    };
    let mut extra = serde_json::Map::new();
    for k in vendor_keys {
        if let Some(v) = obj.get(*k) {
            extra.insert((*k).to_string(), v.clone());
        }
    }
    Ok(ActionEvent {
        tool: ToolKind::classify(&tool_name_raw),
        agent,
        phase,
        session_id: opt_str(payload, "session_id")?,
        turn_id: opt_str(payload, "turn_id")?,
        tool_use_id: opt_str(payload, "tool_use_id")?,
        cwd: opt_str(payload, "cwd")?.map(PathBuf::from),
        permission_mode: opt_str(payload, "permission_mode")?,
        tool_name_raw,
        input: obj.get("tool_input").cloned().unwrap_or(Value::Null),
        response: obj
            .get("tool_response")
            .or_else(|| obj.get("tool_output"))
            .cloned(),
        extra: Value::Object(extra),
    })
}

pub struct ClaudeAdapter;

impl AgentAdapter for ClaudeAdapter {
    fn parse(&self, event: &str, payload: &Value) -> Result<ActionEvent, AdapterError> {
        parse_common(
            AgentKind::Claude,
            event,
            payload,
            &["agent_id", "agent_type", "transcript_path"],
        )
    }
}

pub struct CodexAdapter;

impl AgentAdapter for CodexAdapter {
    fn parse(&self, event: &str, payload: &Value) -> Result<ActionEvent, AdapterError> {
        parse_common(
            AgentKind::Codex,
            event,
            payload,
            &["model", "transcript_path"],
        )
    }
}

/// 에이전트 이름으로 어댑터를 골라 바꾼다. 모르는 에이전트는 Claude 모양으로 읽어 본다
/// (OpenCode 등 Claude 호환 훅을 쓰는 도구가 있다).
pub fn parse_hook(agent: &str, event: &str, payload: &Value) -> Result<ActionEvent, AdapterError> {
    match AgentKind::from_name(agent) {
        AgentKind::Codex => CodexAdapter.parse(event, payload),
        AgentKind::Claude => ClaudeAdapter.parse(event, payload),
        AgentKind::Other(name) => {
            let mut ev = ClaudeAdapter.parse(event, payload)?;
            ev.agent = AgentKind::Other(name);
            Ok(ev)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_payloads_by_tool_kind() {
        let base = |tool: &str, input: Value| {
            json!({
                "session_id": "s1", "transcript_path": "/t.jsonl", "cwd": "/repo",
                "permission_mode": "default", "hook_event_name": "PreToolUse",
                "tool_name": tool, "tool_input": input, "tool_use_id": "toolu_1"
            })
        };
        let cases = [
            ("Bash", json!({"command": "ls"}), ToolKind::Shell),
            (
                "PowerShell",
                json!({"command": "gci"}),
                ToolKind::PowerShell,
            ),
            ("Edit", json!({"file_path": "/repo/a"}), ToolKind::FileWrite),
            (
                "Write",
                json!({"file_path": "/repo/a"}),
                ToolKind::FileWrite,
            ),
            ("Read", json!({"file_path": "/repo/a"}), ToolKind::FileRead),
            (
                "WebFetch",
                json!({"url": "https://x.example"}),
                ToolKind::Web,
            ),
            (
                "mcp__github__create_issue",
                json!({}),
                ToolKind::Mcp {
                    server: "github".into(),
                    tool: "create_issue".into(),
                },
            ),
            ("Task", json!({}), ToolKind::Other("Task".into())),
        ];
        for (tool, input, kind) in cases {
            let ev = parse_hook("claude", "PreToolUse", &base(tool, input)).unwrap();
            assert_eq!(ev.tool, kind, "{tool}");
            assert_eq!(ev.phase, Phase::Pre);
            assert_eq!(ev.session_id.as_deref(), Some("s1"));
            assert_eq!(ev.cwd, Some(PathBuf::from("/repo")));
            assert_eq!(ev.tool_use_id.as_deref(), Some("toolu_1"));
            assert_eq!(ev.extra["transcript_path"], "/t.jsonl");
        }
        let ev = parse_hook(
            "claude",
            "PreToolUse",
            &base("Bash", json!({"command": "ls -la"})),
        )
        .unwrap();
        assert_eq!(ev.command(), Some("ls -la"));
    }

    #[test]
    fn codex_payload_and_apply_patch_paths() {
        let p = json!({
            "session_id": "c1", "turn_id": "t-3", "cwd": "/w", "model": "gpt-x",
            "hook_event_name": "PreToolUse", "tool_name": "apply_patch",
            "tool_input": {"command": "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** Add File: b.txt\n+x\n*** End Patch"}
        });
        let ev = parse_hook("codex", "PreToolUse", &p).unwrap();
        assert_eq!(ev.agent, AgentKind::Codex);
        assert_eq!(ev.turn_id.as_deref(), Some("t-3"));
        assert_eq!(ev.extra["model"], "gpt-x");
        assert_eq!(ev.tool, ToolKind::FileWrite);
        assert_eq!(ev.file_paths(), vec!["src/a.rs", "b.txt"]);
    }

    #[test]
    fn bad_payloads_return_errors_without_panicking() {
        for (p, ev) in [
            (json!(null), "PreToolUse"),
            (json!([1, 2]), "PreToolUse"),
            (json!({}), "PreToolUse"),
            (json!({"tool_name": 5}), "PreToolUse"),
            (json!({"tool_name": "Bash", "cwd": 5}), "PreToolUse"),
            (json!({"tool_name": ""}), "PostToolUse"),
        ] {
            assert!(parse_hook("claude", ev, &p).is_err(), "{p}");
            assert!(parse_hook("codex", ev, &p).is_err(), "{p}");
        }
        // 도구가 없는 이벤트(Stop 등)는 도구 이름 없이도 읽힌다.
        assert!(parse_hook("claude", "Stop", &json!({"session_id": "s"})).is_ok());
    }

    #[test]
    fn urls_are_collected_from_nested_inputs() {
        let ev = parse_hook(
            "claude",
            "PreToolUse",
            &json!({"tool_name": "mcp__fetch__get", "tool_input": {"req": {"url": "https://a.example/x"}, "list": ["see http://b.example"]}}),
        )
        .unwrap();
        let mut urls = ev.urls();
        urls.sort();
        assert_eq!(urls, vec!["http://b.example", "https://a.example/x"]);
    }
}
