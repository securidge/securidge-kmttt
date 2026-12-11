//! 에이전트 팀 작업 보드(읽기 전용). Claude Code 에이전트 팀의 공유 작업 목록
//! (`<Claude 설정 폴더>/tasks/<팀>/<번호>.json`)을 읽어 관제 화면의 칸반으로 보여 준다.
//! 파일을 고치지 않는다. 작업 제목·설명은 마스킹을 거친다.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::Server;

const MAX_TEAMS: usize = 12;
const MAX_TASKS: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Task {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "activeForm")]
    pub active_form: Option<String>,
    /// pending, in_progress, completed
    #[serde(default = "pending")]
    pub status: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default, rename = "blockedBy")]
    pub blocked_by: Vec<String>,
}

fn pending() -> String {
    "pending".into()
}

/// 작업 목록 폴더들(기본 Claude 설정 폴더와 CLAUDE_CONFIG_DIR).
pub fn task_roots(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(c) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        v.push(PathBuf::from(c).join("tasks"));
    }
    if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        v.push(PathBuf::from(h).join(".claude").join("tasks"));
    }
    for e in extra {
        v.push(e.join("tasks"));
    }
    v.sort();
    v.dedup();
    v
}

/// 폴더 하나(팀 하나)의 작업.
pub fn read_team(dir: &Path) -> Vec<Task> {
    let mut out: Vec<Task> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    let stem = p.file_stem()?.to_string_lossy().to_string();
                    if p.extension()? != "json" || !stem.chars().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    let m = e.metadata().ok()?;
                    if m.len() > 256 * 1024 {
                        return None;
                    }
                    let mut t: Task = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
                    if t.id.is_empty() {
                        t.id = stem;
                    }
                    Some(t)
                })
                .take(MAX_TASKS)
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|t| t.id.parse::<u64>().unwrap_or(u64::MAX));
    out
}

/// 최근에 바뀐 팀부터.
pub fn board(roots: &[PathBuf], redact: &dyn Fn(&str) -> String) -> Value {
    let mut teams: Vec<(std::time::SystemTime, String, PathBuf)> = Vec::new();
    for r in roots {
        let Ok(d) = std::fs::read_dir(r) else {
            continue;
        };
        for e in d.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let mt = std::fs::read_dir(&p)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|f| f.metadata().ok()?.modified().ok())
                .max()
                .or_else(|| e.metadata().ok()?.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            teams.push((mt, e.file_name().to_string_lossy().into_owned(), p));
        }
    }
    teams.sort_by_key(|t| std::cmp::Reverse(t.0));
    let list: Vec<Value> = teams
        .into_iter()
        .take(MAX_TEAMS)
        .map(|(mt, name, p)| {
            let tasks: Vec<Value> = read_team(&p)
                .into_iter()
                .map(|t| {
                    json!({
                        "id": t.id,
                        "subject": redact(&t.subject).chars().take(200).collect::<String>(),
                        "description": redact(&t.description).chars().take(600).collect::<String>(),
                        "active_form": t.active_form.map(|a| redact(&a).chars().take(200).collect::<String>()),
                        "status": t.status,
                        "owner": t.owner,
                        "blocked_by": t.blocked_by,
                    })
                })
                .collect();
            let ms = mt
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            json!({"team": name, "updated_ms": ms, "tasks": tasks})
        })
        .filter(|t| t["tasks"].as_array().is_some_and(|a| !a.is_empty()))
        .collect();
    json!(list)
}

impl Server {
    pub fn task_board(self: &Arc<Self>) -> Value {
        let extra = crate::accounts::claude_dirs();
        let roots = task_roots(&extra);
        board(&roots, &|s: &str| self.redact(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbered_task_files_only() {
        let d = tempfile::tempdir().unwrap();
        let team = d.path().join("tasks").join("alpha");
        std::fs::create_dir_all(&team).unwrap();
        std::fs::write(
            team.join("2.json"),
            r#"{"subject":"b","status":"in_progress","owner":"tester","blockedBy":["1"]}"#,
        )
        .unwrap();
        std::fs::write(team.join("1.json"), r#"{"id":"1","subject":"a"}"#).unwrap();
        std::fs::write(team.join("notes.json"), "{}").unwrap();
        std::fs::write(team.join("3.json"), "not json").unwrap();
        let b = board(&[d.path().join("tasks")], &|s| s.to_string());
        let tasks = b[0]["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0]["id"], "1");
        assert_eq!(tasks[0]["status"], "pending");
        assert_eq!(tasks[1]["owner"], "tester");
        assert_eq!(tasks[1]["blocked_by"][0], "1");
    }
}
