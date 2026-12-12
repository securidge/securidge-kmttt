//! 창별 계정 프로필. Claude Code는 `CLAUDE_CONFIG_DIR`, Codex는 `CODEX_HOME`으로 설정 폴더(로그인 포함)를
//! 나눌 수 있다. 계정 프로필은 그 폴더에 이름을 붙인 것이다.
//!
//! - 프로필 폴더: Claude는 `~/.claude/kmttt-accounts/<이름>`, Codex는 `~/.codex/kmttt-accounts/<이름>`.
//!   격리 창에서도 쓸 수 있게 이미 쓰기 허용인 폴더 아래에 둔다.
//! - 프로필을 만들 때 그 폴더에도 KMttt 훅을 등록한다(기본 폴더의 훅은 다른 폴더에 적용되지 않는다).
//! - 계정 전환은 사람이 창마다 직접 한다. 사용량이 바닥나도 자동으로 다른 계정으로 바꾸지 않는다.
//! - 로그인 정보(토큰)는 읽지 않는다. Claude는 `.claude.json`의 계정 이메일만, Codex는 로그인 파일이
//!   있는지만 본다.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::Server;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub name: String,
    /// claude, codex
    pub agent: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct File {
    #[serde(default)]
    account: Vec<Account>,
}

fn file() -> PathBuf {
    kmttt_core::paths::config_dir().join("accounts.toml")
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 32
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn list() -> Vec<Account> {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|s| toml::from_str::<File>(&s).ok())
        .map(|f| f.account)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| name_ok(&a.name) && (a.agent == "claude" || a.agent == "codex"))
        .collect()
}

fn save(v: &[Account]) -> Result<(), String> {
    let f = file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let text = toml::to_string_pretty(&File {
        account: v.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(f, text).map_err(|e| e.to_string())
}

/// 프로필의 설정 폴더.
pub fn dir_of(a: &Account) -> Option<PathBuf> {
    let base = match a.agent.as_str() {
        "claude" => std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".claude")))?,
        "codex" => std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".codex")))?,
        _ => return None,
    };
    Some(base.join("kmttt-accounts").join(&a.name))
}

/// 작업 보드·설정 점검에 쓸 Claude 프로필 폴더들.
pub fn claude_dirs() -> Vec<PathBuf> {
    list()
        .iter()
        .filter(|a| a.agent == "claude")
        .filter_map(dir_of)
        .collect()
}

pub fn env_var(agent: &str) -> &'static str {
    if agent == "codex" {
        "CODEX_HOME"
    } else {
        "CLAUDE_CONFIG_DIR"
    }
}

/// 로그인 상태(비밀 값은 읽지 않는다).
pub fn status(agent: &str, dir: Option<&Path>) -> Value {
    match agent {
        "claude" => {
            // 기본 계정은 ~/.claude.json, 프로필은 <폴더>/.claude.json
            let p = match dir {
                Some(d) => d.join(".claude.json"),
                None => match home() {
                    Some(h) => h.join(".claude.json"),
                    None => return json!({"logged_in": false}),
                },
            };
            let v: Value = std::fs::read(&p)
                .ok()
                .filter(|b| b.len() < 8 * 1024 * 1024)
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or(Value::Null);
            let acct = v.get("oauthAccount");
            json!({
                "logged_in": acct.is_some_and(|a| a.is_object()),
                "email": acct.and_then(|a| a.get("emailAddress")).and_then(|x| x.as_str()),
                "org": acct.and_then(|a| a.get("organizationName")).and_then(|x| x.as_str()),
            })
        }
        "codex" => {
            let d = match dir {
                Some(d) => d.to_path_buf(),
                None => match std::env::var_os("CODEX_HOME")
                    .map(PathBuf::from)
                    .or_else(|| home().map(|h| h.join(".codex")))
                {
                    Some(d) => d,
                    None => return json!({"logged_in": false}),
                },
            };
            json!({"logged_in": d.join("auth.json").exists()})
        }
        _ => json!({}),
    }
}

/// 셸에 따라 환경 변수를 붙여 명령을 실행하는 줄.
pub fn with_env(shell: &str, var: &str, val: &str, cmd: &str) -> String {
    let prog = kmttt_policy::normalize::program_name(shell);
    if prog.contains("pwsh") || prog.contains("powershell") {
        format!("$env:{var}='{}'; {cmd}", val.replace('\'', "''"))
    } else if prog == "cmd" {
        format!("set \"{var}={val}\" && {cmd}")
    } else {
        format!("env {var}='{}' {cmd}", val.replace('\'', "'\\''"))
    }
}

impl Server {
    pub fn accounts_list(&self) -> Value {
        let mut rows = vec![
            json!({"name": "", "agent": "claude", "status": status("claude", None)}),
            json!({"name": "", "agent": "codex", "status": status("codex", None)}),
        ];
        for a in list() {
            let d = dir_of(&a);
            rows.push(
                json!({"name": a.name, "agent": a.agent, "status": status(&a.agent, d.as_deref())}),
            );
        }
        json!(rows)
    }

    /// 프로필을 만들고 그 폴더에 KMttt 훅을 등록한다.
    pub fn account_add(self: &Arc<Self>, name: &str, agent: &str) -> Result<Value, String> {
        if !name_ok(name) {
            return Err("account name must be 1-32 letters, digits, '-' or '_'".into());
        }
        if agent != "claude" && agent != "codex" {
            return Err("agent must be claude or codex".into());
        }
        let mut v = list();
        if v.iter().any(|a| a.name == name && a.agent == agent) {
            return Err(format!("account {name} already exists"));
        }
        let a = Account {
            name: name.into(),
            agent: agent.into(),
        };
        let dir = dir_of(&a).ok_or("no home folder")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // 훅 등록(설치 명령을 그 폴더로 돌린다)
        let (var, path) = if agent == "claude" {
            ("KMTTT_CLAUDE_SETTINGS", dir.join("settings.json"))
        } else {
            ("KMTTT_CODEX_CONFIG", dir.join("config.toml"))
        };
        let out = kmttt_core::spawn::background_command(&self.opts.kmttt_exe)
            .args(["integration", "install", agent])
            .env(var, &path)
            .output();
        let hooks_ok = out.as_ref().is_ok_and(|o| o.status.success());
        v.push(a);
        save(&v)?;
        self.emit(
            "account.added",
            "user",
            json!({"name": name, "agent": agent, "hooks": hooks_ok}),
        );
        Ok(json!({"name": name, "agent": agent, "dir": dir, "hooks": hooks_ok}))
    }

    /// 목록에서만 뺀다(로그인 정보가 든 폴더는 지우지 않는다).
    pub fn account_remove(self: &Arc<Self>, name: &str, agent: &str) -> Result<Value, String> {
        let mut v = list();
        let n = v.len();
        v.retain(|a| !(a.name == name && a.agent == agent));
        if v.len() == n {
            return Err(format!("no account {name}"));
        }
        save(&v)?;
        self.emit(
            "account.removed",
            "user",
            json!({"name": name, "agent": agent}),
        );
        Ok(json!({"removed": name}))
    }

    /// 에이전트 시작 줄에 계정 폴더를 붙인다. 이름이 비면 기본 계정.
    pub fn account_launch(
        &self,
        agent: &str,
        account: &str,
        launch: &str,
    ) -> Result<String, String> {
        if account.is_empty() {
            return Ok(launch.to_string());
        }
        let a = list()
            .into_iter()
            .find(|a| a.name == account && a.agent == agent)
            .ok_or_else(|| format!("no {agent} account named {account}"))?;
        let dir = dir_of(&a).ok_or("no home folder")?;
        let (shell, _) = self.shell();
        Ok(with_env(
            &shell,
            env_var(agent),
            &dir.to_string_lossy(),
            launch,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_prefix_per_shell() {
        assert_eq!(
            with_env("/bin/bash", "CODEX_HOME", "/h/x", "codex"),
            "env CODEX_HOME='/h/x' codex"
        );
        assert_eq!(
            with_env("pwsh.exe", "CODEX_HOME", "C:\\h", "codex"),
            "$env:CODEX_HOME='C:\\h'; codex"
        );
        assert_eq!(
            with_env("cmd.exe", "CODEX_HOME", "C:\\h", "codex"),
            "set \"CODEX_HOME=C:\\h\" && codex"
        );
        assert!(name_ok("work-1"));
        assert!(!name_ok("../x"));
        assert!(!name_ok(""));
    }
}
