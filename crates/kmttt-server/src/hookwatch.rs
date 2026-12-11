//! 에이전트 훅 등록 점검(P5). 1분마다 Claude Code·Codex 설정에서 KMttt 훅이 그대로 있는지 본다.
//! 등록돼 있던 훅이 사라지거나 약해지면 보안 이벤트를 남긴다(에이전트나 다른 프로그램이 지웠을 수 있다).

use kmttt_proto::AgentHookStatus;
use serde_json::Value;
use std::path::PathBuf;

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn claude_settings() -> Option<PathBuf> {
    std::env::var_os("KMTTT_CLAUDE_SETTINGS")
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".claude").join("settings.json")))
}

fn codex_hooks() -> Option<PathBuf> {
    if let Some(c) = std::env::var_os("KMTTT_CODEX_CONFIG") {
        return Some(PathBuf::from(c).with_file_name("hooks.json"));
    }
    if let Some(c) = std::env::var_os("CODEX_HOME") {
        return Some(PathBuf::from(c).join("hooks.json"));
    }
    home().map(|h| h.join(".codex").join("hooks.json"))
}

fn handlers<'a>(v: &'a Value, ev: &str, agent: &str) -> Vec<&'a Value> {
    let mut out = Vec::new();
    if let Some(groups) = v["hooks"][ev].as_array() {
        for g in groups {
            if let Some(hs) = g["hooks"].as_array() {
                for h in hs {
                    if h["command"].as_str().is_some_and(|c| {
                        c.contains("kmttt") && c.contains(&format!("hook {agent}"))
                    }) {
                        out.push(h);
                    }
                }
            }
        }
    }
    out
}

/// 설정 파일 하나의 상태: absent(에이전트 설정 없음), missing, partial, fail_open, ok, invalid
pub fn state_of(text: Option<&str>, agent: &str) -> &'static str {
    let Some(text) = text else {
        return "absent";
    };
    let Ok(v) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return "invalid";
    };
    let pre = handlers(&v, "PreToolUse", agent);
    let post = handlers(&v, "PostToolUse", agent);
    if pre.is_empty() && post.is_empty() {
        return "missing";
    }
    if pre.is_empty() || post.is_empty() {
        return "partial";
    }
    if agent == "claude" && !pre.iter().any(|h| h["onFailure"] == "block") {
        return "fail_open";
    }
    "ok"
}

/// 계정 프로필 폴더의 훅 상태(Claude: settings.json, Codex: hooks.json).
pub fn state_in_dir(agent: &str, dir: &std::path::Path) -> &'static str {
    let f = if agent == "codex" {
        dir.join("hooks.json")
    } else {
        dir.join("settings.json")
    };
    state_of(std::fs::read_to_string(f).ok().as_deref(), agent)
}

pub fn check() -> Vec<AgentHookStatus> {
    let read = |p: Option<PathBuf>| p.and_then(|p| std::fs::read_to_string(p).ok());
    vec![
        AgentHookStatus {
            agent: "claude".into(),
            state: state_of(read(claude_settings()).as_deref(), "claude").into(),
        },
        AgentHookStatus {
            agent: "codex".into(),
            state: state_of(read(codex_hooks()).as_deref(), "codex").into(),
        },
    ]
}

/// 이전 상태에서 나빠졌는지. 처음 보는 상태(이전 없음)는 알리지 않는다.
pub fn degraded(prev: &str, now: &str) -> bool {
    let rank = |s: &str| match s {
        "ok" => 3,
        "fail_open" => 2,
        "partial" => 1,
        _ => 0,
    };
    rank(now) < rank(prev) && prev != "absent"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        assert_eq!(state_of(None, "claude"), "absent");
        assert_eq!(state_of(Some("{"), "claude"), "invalid");
        assert_eq!(state_of(Some("{}"), "claude"), "missing");
        let pre = r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"\"/x/kmttt\" hook claude PreToolUse"}]}],"PostToolUse":[{"hooks":[{"command":"\"/x/kmttt\" hook claude PostToolUse"}]}]}}"#;
        assert_eq!(state_of(Some(pre), "claude"), "fail_open");
        assert_eq!(
            state_of(
                Some(&pre.replace("PreToolUse\"}", "PreToolUse\",\"onFailure\":\"block\"}")),
                "claude"
            ),
            "ok"
        );
        let codex = pre.replace("hook claude", "hook codex");
        assert_eq!(state_of(Some(&codex), "codex"), "ok");
        assert_eq!(
            state_of(
                Some(
                    r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"kmttt hook codex PreToolUse"}]}]}}"#
                ),
                "codex"
            ),
            "partial"
        );
        assert!(degraded("ok", "missing"));
        assert!(degraded("ok", "fail_open"));
        assert!(!degraded("missing", "ok"));
        assert!(!degraded("absent", "missing"));
    }
}
