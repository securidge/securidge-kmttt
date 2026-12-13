//! 바통 터치: 사용량이 바닥난 에이전트의 작업을 다른 회사 에이전트 창으로 넘기는 요약.
//!
//! 원칙
//! - 넘기는 일은 언제나 사람이 고르고 확인한다. 자동으로 넘기지 않는다.
//! - 같은 회사의 다른 계정 창으로는 넘기지 않는다(사용 한도를 계정 돌려쓰기로 피하는 용도로 쓰이지 않게).
//! - 요약의 모든 문장은 마스킹을 거친다.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::Server;

const SCREEN_LINES: usize = 40;
const MAX_FILES: usize = 40;
const MAX_TOOLS: usize = 12;

fn git_line(root: &Path, args: &[&str]) -> Option<String> {
    let out = kmttt_core::spawn::background_command("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// 화면 마지막 줄들에서 빈 줄과 테두리만 있는 줄을 덜어낸다.
fn tidy(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.trim_end().to_string())
        .filter(|l| l.chars().any(|c| c.is_alphanumeric()))
        .collect()
}

pub struct Facts {
    pub agent: String,
    pub cwd: String,
    pub branch: Option<String>,
    pub files: Vec<String>,
    pub tools: Vec<String>,
    pub tasks: Vec<String>,
    pub screen: Vec<String>,
}

/// 사람이 고쳐 쓸 수 있는 인계 문서(마크다운). 받는 에이전트가 읽는 글이라 영어 지시문 + 사실 목록으로 쓴다.
pub fn compose(f: &Facts) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "Handoff from another coding agent ({}) that reached its usage limit. Continue its work in this folder.\n\n",
        f.agent
    ));
    s.push_str(&format!("Folder: {}\n", f.cwd));
    if let Some(b) = &f.branch {
        s.push_str(&format!("Branch: {b}\n"));
    }
    if !f.files.is_empty() {
        s.push_str("\nChanged files (uncommitted or on this branch):\n");
        for x in &f.files {
            s.push_str(&format!("- {x}\n"));
        }
    }
    if !f.tasks.is_empty() {
        s.push_str("\nOpen team tasks:\n");
        for x in &f.tasks {
            s.push_str(&format!("- {x}\n"));
        }
    }
    if !f.tools.is_empty() {
        s.push_str("\nRecent tool calls (oldest first):\n");
        for x in &f.tools {
            s.push_str(&format!("- {x}\n"));
        }
    }
    if !f.screen.is_empty() {
        s.push_str("\nLast lines of its terminal:\n```\n");
        for x in &f.screen {
            s.push_str(x);
            s.push('\n');
        }
        s.push_str("```\n");
    }
    s.push_str(
        "\nFirst check `git status` and `git diff` yourself; the list above may be incomplete. \
         Then say in one line what you will do next and continue.\n",
    );
    s
}

impl Server {
    /// 창 하나의 인계 요약을 만든다. 결과는 마스킹을 거친 글이다.
    pub fn baton_summary(self: &Arc<Self>, pane: &str) -> Result<Value, String> {
        let (agent, cwd, screen, tools) = {
            let st = self.st.lock().map_err(|_| "lock")?;
            let p = st.panes.get(pane).ok_or("no pane")?;
            let a = p.agent.as_ref().ok_or("this pane has no agent")?;
            let mut lines = p.log.recent(SCREEN_LINES * 2);
            if lines.is_empty() {
                lines = p.screen.visible_lines();
            }
            let lines = tidy(&lines);
            let screen: Vec<String> = lines[lines.len().saturating_sub(SCREEN_LINES)..].to_vec();
            let tools: Vec<String> = st
                .tools
                .iter()
                .filter(|t| t.pane == pane)
                .rev()
                .take(MAX_TOOLS)
                .map(|t| format!("{}: {}", t.tool, t.summary))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            (a.kind.clone(), p.cwd.clone(), screen, tools)
        };
        let root = Path::new(&cwd);
        let branch = git_line(root, &["rev-parse", "--abbrev-ref", "HEAD"]);
        let top = git_line(root, &["rev-parse", "--show-toplevel"]);
        let files: Vec<String> = match &top {
            Some(t) => crate::radar::changed_files(Path::new(t))
                .into_iter()
                .take(MAX_FILES)
                .collect(),
            None => Vec::new(),
        };
        let board = self.task_board();
        let mut tasks = Vec::new();
        for team in board.as_array().into_iter().flatten().take(2) {
            for t in team["tasks"].as_array().into_iter().flatten() {
                let st = t["status"].as_str().unwrap_or("");
                if st == "completed" {
                    continue;
                }
                tasks.push(format!(
                    "[{}] {} ({})",
                    team["team"].as_str().unwrap_or(""),
                    t["subject"].as_str().unwrap_or(""),
                    st
                ));
            }
        }
        tasks.truncate(15);
        let r = |s: &str| self.redact(s);
        let facts = Facts {
            agent: agent.clone(),
            cwd: r(&cwd),
            branch: branch.map(|b| r(&b)),
            files: files.iter().map(|f| r(f)).collect(),
            tools: tools
                .iter()
                .map(|t| r(t).chars().take(200).collect())
                .collect(),
            tasks,
            screen: screen
                .iter()
                .map(|l| r(l).chars().take(300).collect())
                .collect(),
        };
        Ok(json!({
            "pane": pane,
            "agent": agent,
            "cwd": cwd,
            "text": compose(&facts),
        }))
    }

    /// 넘길 수 있는 창인지: 보내는 창과 받는 창 모두 에이전트가 있고, "에이전트 + 백엔드"가 달라야 한다.
    /// 같은 회사의 클라우드 창끼리는 넘기지 않는다(계정 돌려쓰기 방지). 클라우드 → 같은 에이전트의
    /// 로컬 백엔드 창은 허용한다(사용 한도와 무관한 사용자 PC의 모델).
    pub fn baton_check(&self, from: &str, to: &str) -> Result<(String, String), String> {
        let st = self.st.lock().map_err(|_| "lock")?;
        let side = |id: &str| {
            st.panes.get(id).and_then(|p| {
                p.agent
                    .as_ref()
                    .map(|a| (a.kind.clone(), p.backend.as_ref().map(|b| b.model.clone())))
            })
        };
        let a = side(from).ok_or("the source pane has no agent")?;
        let b = side(to).ok_or("the target pane has no agent")?;
        if !baton_allowed(&a, &b) {
            return Err(
                "hand off to an agent from a different vendor or to a local-backend pane; same-vendor cloud panes are not offered"
                    .into(),
            );
        }
        Ok((label(&a), label(&b)))
    }
}

/// (에이전트 종류, 로컬 모델) 쌍.
type Side = (String, Option<String>);

fn label(s: &Side) -> String {
    match &s.1 {
        Some(m) => format!("{} (local {m})", s.0),
        None => s.0.clone(),
    }
}

/// 넘기기 허용 규칙: 종류가 다르거나, 받는 쪽이 로컬 백엔드이고 보내는 쪽과 백엔드가 다를 때.
pub fn baton_allowed(from: &Side, to: &Side) -> bool {
    if from.0 != to.0 {
        return true;
    }
    to.1.is_some() && from.1 != to.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_lists_facts_and_tells_agent_to_verify() {
        let f = Facts {
            agent: "claude".into(),
            cwd: "/w/app".into(),
            branch: Some("feat/x".into()),
            files: vec!["src/a.rs".into()],
            tools: vec!["Bash: cargo test".into()],
            tasks: vec![],
            screen: vec!["error[E0308]: mismatched types".into()],
        };
        let s = compose(&f);
        assert!(s.contains("Branch: feat/x"));
        assert!(s.contains("- src/a.rs"));
        assert!(s.contains("git status"));
        assert!(!s.contains("Open team tasks"));
    }

    #[test]
    fn baton_rule_compares_agent_and_backend() {
        let cloud = |k: &str| (k.to_string(), None);
        let local = |k: &str, m: &str| (k.to_string(), Some(m.to_string()));
        assert!(baton_allowed(&cloud("claude"), &cloud("codex")));
        // 같은 회사 클라우드 창끼리는 안 됨(계정 돌려쓰기 방지)
        assert!(!baton_allowed(&cloud("claude"), &cloud("claude")));
        // 클라우드 → 같은 에이전트의 로컬 창은 됨
        assert!(baton_allowed(
            &cloud("claude"),
            &local("claude", "qwen3:8b")
        ));
        // 로컬 → 같은 모델 로컬은 의미 없음, 로컬 → 클라우드 같은 회사도 안 됨
        assert!(!baton_allowed(&local("claude", "q"), &local("claude", "q")));
        assert!(!baton_allowed(&local("claude", "q"), &cloud("claude")));
    }

    #[test]
    fn tidy_drops_border_lines() {
        let v = tidy(&["╭────╮".into(), "  ".into(), "ok 1".into()]);
        assert_eq!(v, vec!["ok 1".to_string()]);
    }
}
