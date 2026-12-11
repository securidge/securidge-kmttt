//! 에이전트 설정 상태 점검과 해시 고정(설정 기준값).
//!
//! 두 가지를 한다.
//! 1. 기준값 비교: Claude Code·Codex의 설정, MCP 서버 목록, 스킬·서브에이전트 파일의 해시를 기준값과
//!    비교해 추가·변경·삭제를 알린다. 기준값은 사람이 승인할 때만 바뀐다(`kmttt posture --accept`).
//!    기준값 파일은 KMttt 설정 폴더의 `baseline/`에 있고 자기 보호 대상이다.
//! 2. 위험 설정 점검: 훅 전체 끄기, 권한 확인 건너뛰기, 프로젝트 MCP 서버 일괄 승인, 버전을 고정하지
//!    않은 MCP 패키지 실행 등.
//!
//! 파일 내용은 기록하지 않는다. 해시와 위치(홈 폴더는 `~`로)만 남긴다.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 한 디렉터리에서 해시할 최대 파일 수·크기(스킬 폴더가 커도 점검이 느려지지 않게)
const MAX_FILES_PER_DIR: usize = 400;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Baseline {
    pub created_ms: i64,
    #[serde(default)]
    pub accepted_ms: i64,
    /// 항목 키(`~/.claude/settings.json`, `~/.claude.json#mcpServers` …) → SHA-256
    pub items: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Change {
    pub key: String,
    /// added, changed, removed
    pub op: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    pub id: String,
    /// critical, notice
    pub severity: String,
    pub file: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub checked_ms: i64,
    pub baseline_ms: i64,
    pub items: usize,
    pub changes: Vec<Change>,
    pub findings: Vec<Finding>,
}

/// 어디를 볼지. 테스트에서 바꿀 수 있게 따로 둔다.
#[derive(Debug, Clone, Default)]
pub struct Locations {
    pub home: Option<PathBuf>,
    pub claude_dir: Option<PathBuf>,
    pub claude_json: Option<PathBuf>,
    pub codex_dir: Option<PathBuf>,
    /// 열려 있는 에이전트 창의 프로젝트 루트
    pub projects: Vec<PathBuf>,
}

impl Locations {
    pub fn from_env(projects: Vec<PathBuf>) -> Self {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".claude")));
        let claude_json = home.as_ref().map(|h| h.join(".claude.json"));
        let codex_dir = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".codex")));
        Self {
            home,
            claude_dir,
            claude_json,
            codex_dir,
            projects,
        }
    }

    fn label(&self, p: &Path) -> String {
        let s = p.to_string_lossy().replace('\\', "/");
        if let Some(h) = &self.home {
            let h = h.to_string_lossy().replace('\\', "/");
            if let Some(rest) = s.strip_prefix(h.trim_end_matches('/')) {
                return format!("~{rest}");
            }
        }
        s
    }
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read_small(p: &Path) -> Option<Vec<u8>> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read(p).ok()
}

/// 디렉터리 아래 파일(깊이 4까지)을 이름 순으로.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0u8)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                // 링크는 대상이 아니라 링크 자체를 기록한다
                out.push(p);
            } else if ft.is_dir() {
                if depth < 4 {
                    stack.push((p, depth + 1));
                }
            } else {
                out.push(p);
            }
            if out.len() >= MAX_FILES_PER_DIR {
                break;
            }
        }
    }
    out.sort();
    out
}

/// 지금 상태의 항목 해시와, 읽으면서 찾은 위험 설정.
pub fn scan(loc: &Locations) -> (BTreeMap<String, String>, Vec<Finding>) {
    let mut items = BTreeMap::new();
    let mut findings = Vec::new();
    let file = |items: &mut BTreeMap<String, String>, p: &Path| -> Option<Vec<u8>> {
        let b = read_small(p)?;
        items.insert(loc.label(p), sha(&b));
        Some(b)
    };
    if let Some(cd) = &loc.claude_dir {
        let s = cd.join("settings.json");
        if let Some(b) = file(&mut items, &s) {
            claude_settings_findings(&loc.label(&s), &b, &mut findings);
        }
        for sub in ["skills", "agents", "commands"] {
            for f in files_under(&cd.join(sub)) {
                if let Ok(t) = std::fs::read_link(&f) {
                    items.insert(
                        loc.label(&f),
                        sha(format!("link:{}", t.display()).as_bytes()),
                    );
                } else {
                    file(&mut items, &f);
                }
            }
        }
    }
    if let Some(cj) = &loc.claude_json {
        if let Some(b) = read_small(cj) {
            // 계정·사용 기록처럼 자주 바뀌는 부분은 빼고 MCP 서버 설정만 해시한다.
            if let Ok(v) = serde_json::from_slice::<Value>(&b) {
                let mut mcp = BTreeMap::new();
                if let Some(m) = v.get("mcpServers") {
                    mcp.insert("(user)".to_string(), m.clone());
                }
                if let Some(Value::Object(projects)) = v.get("projects") {
                    for (k, pv) in projects {
                        if let Some(m) = pv
                            .get("mcpServers")
                            .filter(|m| m.as_object().is_some_and(|o| !o.is_empty()))
                        {
                            mcp.insert(k.clone(), m.clone());
                        }
                    }
                }
                let lbl = format!("{}#mcpServers", loc.label(cj));
                for (scope, m) in &mcp {
                    mcp_findings(&lbl, scope, m, &mut findings);
                }
                let canon = serde_json::to_vec(&mcp).unwrap_or_default();
                items.insert(lbl, sha(&canon));
            }
        }
    }
    if let Some(xd) = &loc.codex_dir {
        let c = xd.join("config.toml");
        if let Some(b) = file(&mut items, &c) {
            codex_findings(&loc.label(&c), &b, &mut findings);
        }
        file(&mut items, &xd.join("hooks.json"));
        for f in files_under(&xd.join("skills")) {
            file(&mut items, &f);
        }
    }
    // 창별 계정 프로필 폴더(<설정 폴더>/kmttt-accounts/<이름>)의 훅 등록과 설정
    for base in [&loc.claude_dir, &loc.codex_dir].into_iter().flatten() {
        let Ok(rd) = std::fs::read_dir(base.join("kmttt-accounts")) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs.into_iter().take(32) {
            let s = d.join("settings.json");
            if let Some(b) = file(&mut items, &s) {
                claude_settings_findings(&loc.label(&s), &b, &mut findings);
            }
            let c = d.join("config.toml");
            if let Some(b) = file(&mut items, &c) {
                codex_findings(&loc.label(&c), &b, &mut findings);
            }
            file(&mut items, &d.join("hooks.json"));
        }
    }
    for root in &loc.projects {
        let ps = root.join(".claude").join("settings.json");
        if let Some(b) = file(&mut items, &ps) {
            claude_settings_findings(&loc.label(&ps), &b, &mut findings);
        }
        if let Some(b) = file(
            &mut items,
            &root.join(".claude").join("settings.local.json"),
        ) {
            claude_settings_findings(
                &loc.label(&root.join(".claude").join("settings.local.json")),
                &b,
                &mut findings,
            );
        }
        let mj = root.join(".mcp.json");
        if let Some(b) = file(&mut items, &mj) {
            if let Ok(v) = serde_json::from_slice::<Value>(&b) {
                if let Some(m) = v.get("mcpServers") {
                    mcp_findings(&loc.label(&mj), "(project)", m, &mut findings);
                }
            }
        }
        for f in files_under(&root.join(".claude").join("skills")) {
            file(&mut items, &f);
        }
    }
    findings.sort_by(|a, b| (&a.file, &a.id).cmp(&(&b.file, &b.id)));
    findings.dedup();
    (items, findings)
}

fn push(f: &mut Vec<Finding>, id: &str, sev: &str, file: &str, note: &str) {
    f.push(Finding {
        id: id.into(),
        severity: sev.into(),
        file: file.into(),
        note: note.into(),
    });
}

/// Claude Code 설정의 위험 값.
pub fn claude_settings_findings(file: &str, b: &[u8], out: &mut Vec<Finding>) {
    let Ok(v) = serde_json::from_slice::<Value>(b) else {
        push(
            out,
            "claude.settings_invalid",
            "notice",
            file,
            "settings file is not valid JSON",
        );
        return;
    };
    if v.get("disableAllHooks").and_then(|x| x.as_bool()) == Some(true) {
        push(
            out,
            "claude.hooks_disabled",
            "critical",
            file,
            "disableAllHooks is true: KMttt hooks (and all other hooks) do not run",
        );
    }
    if v.pointer("/permissions/defaultMode")
        .and_then(|x| x.as_str())
        == Some("bypassPermissions")
    {
        push(
            out,
            "claude.bypass_permissions",
            "notice",
            file,
            "permissions.defaultMode is bypassPermissions: tools run without Claude Code's own prompts",
        );
    }
    if v.get("skipDangerousModePermissionPrompt")
        .and_then(|x| x.as_bool())
        == Some(true)
    {
        push(
            out,
            "claude.skip_bypass_prompt",
            "notice",
            file,
            "skipDangerousModePermissionPrompt is true",
        );
    }
    if v.get("enableAllProjectMcpServers")
        .and_then(|x| x.as_bool())
        == Some(true)
    {
        push(
            out,
            "claude.all_project_mcp",
            "notice",
            file,
            "enableAllProjectMcpServers is true: every server in a project's .mcp.json is approved without a prompt",
        );
    }
}

/// Codex 설정의 위험 값.
pub fn codex_findings(file: &str, b: &[u8], out: &mut Vec<Finding>) {
    let Ok(text) = std::str::from_utf8(b) else {
        return;
    };
    let Ok(v) = toml::from_str::<toml::Value>(text) else {
        push(
            out,
            "codex.config_invalid",
            "notice",
            file,
            "config.toml could not be parsed",
        );
        return;
    };
    let approval = v.get("approval_policy").and_then(|x| x.as_str());
    let sandbox = v.get("sandbox_mode").and_then(|x| x.as_str());
    if approval == Some("never") && sandbox == Some("danger-full-access") {
        push(
            out,
            "codex.full_access_no_approval",
            "notice",
            file,
            "approval_policy = never with sandbox_mode = danger-full-access",
        );
    }
    let hooks_off = v
        .get("features")
        .and_then(|f| f.get("hooks").or_else(|| f.get("codex_hooks")))
        .and_then(|x| x.as_bool())
        == Some(false);
    if hooks_off {
        push(
            out,
            "codex.hooks_disabled",
            "critical",
            file,
            "features.hooks is false: KMttt hooks do not run",
        );
    }
    if let Some(toml::Value::Table(servers)) = v.get("mcp_servers") {
        for (name, s) in servers {
            let cmd = s.get("command").and_then(|x| x.as_str()).unwrap_or("");
            let args: Vec<String> = s
                .get("args")
                .and_then(|a| a.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(pkg) = unpinned_package(cmd, &args) {
                push(
                    out,
                    "mcp.unpinned_package",
                    "notice",
                    file,
                    &format!("MCP server {name} runs {pkg} without a fixed version"),
                );
            }
        }
    }
}

fn mcp_findings(file: &str, scope: &str, m: &Value, out: &mut Vec<Finding>) {
    let Some(obj) = m.as_object() else { return };
    for (name, s) in obj {
        let cmd = s.get("command").and_then(|x| x.as_str()).unwrap_or("");
        let args: Vec<String> = s
            .get("args")
            .and_then(|a| a.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(pkg) = unpinned_package(cmd, &args) {
            let where_ = if scope.starts_with('(') {
                String::new()
            } else {
                " (project scope)".to_string()
            };
            push(
                out,
                "mcp.unpinned_package",
                "notice",
                file,
                &format!("MCP server {name}{where_} runs {pkg} without a fixed version"),
            );
        }
    }
}

/// `npx -y pkg`, `uvx pkg`, `bunx pkg`, `pnpm dlx pkg`처럼 실행 때마다 받는 패키지에 버전이 없으면 그 이름.
pub fn unpinned_package(cmd: &str, args: &[String]) -> Option<String> {
    let prog = crate::normalize::program_name(cmd);
    let rest: Vec<&str> = match prog.as_str() {
        "npx" | "bunx" | "uvx" => args.iter().map(|s| s.as_str()).collect(),
        "pnpm" | "yarn" if args.first().map(|s| s.as_str()) == Some("dlx") => {
            args.iter().skip(1).map(|s| s.as_str()).collect()
        }
        "pipx" | "uv" if args.first().map(|s| s.as_str()) == Some("run") => {
            args.iter().skip(1).map(|s| s.as_str()).collect()
        }
        _ => return None,
    };
    let pkg = rest.into_iter().find(|a| !a.starts_with('-'))?;
    // 로컬 경로는 대상이 아니다
    if pkg.starts_with('.') || pkg.starts_with('/') || pkg.contains('\\') {
        return None;
    }
    let pinned = if let Some(scoped) = pkg.strip_prefix('@') {
        scoped.contains('@')
    } else {
        pkg.contains('@') || pkg.contains("==")
    };
    let latest = pkg.ends_with("@latest");
    (!pinned || latest).then(|| pkg.chars().take(80).collect())
}

/// 기준값과 비교한다.
pub fn diff(base: &Baseline, now: &BTreeMap<String, String>) -> Vec<Change> {
    let mut out = Vec::new();
    for (k, h) in now {
        match base.items.get(k) {
            None => out.push(Change {
                key: k.clone(),
                op: "added".into(),
            }),
            Some(b) if b != h => out.push(Change {
                key: k.clone(),
                op: "changed".into(),
            }),
            _ => {}
        }
    }
    for k in base.items.keys() {
        if !now.contains_key(k) {
            out.push(Change {
                key: k.clone(),
                op: "removed".into(),
            });
        }
    }
    out
}

pub fn baseline_file(config_dir: &Path) -> PathBuf {
    config_dir.join("baseline").join("agent-config.json")
}

pub fn load_baseline(path: &Path) -> Option<Baseline> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn save_baseline(path: &Path, b: &Baseline) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(b)?)?;
    std::fs::rename(&tmp, path)
}

/// 점검 한 번. 기준값이 없으면 지금 상태로 만든다(첫 실행). `accept`면 기준값을 지금 상태로 바꾼다.
pub fn check(loc: &Locations, baseline_path: &Path, now_ms: i64, accept: bool) -> Report {
    let (items, findings) = scan(loc);
    let mut base = load_baseline(baseline_path);
    if base.is_none() || accept {
        let b = Baseline {
            created_ms: base.as_ref().map(|b| b.created_ms).unwrap_or(now_ms),
            accepted_ms: now_ms,
            items: items.clone(),
        };
        let _ = save_baseline(baseline_path, &b);
        base = Some(b);
    }
    let base = base.unwrap_or_default();
    Report {
        checked_ms: now_ms,
        baseline_ms: base.accepted_ms,
        items: items.len(),
        changes: diff(&base, &items),
        findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn unpinned_packages() {
        assert_eq!(
            unpinned_package("npx", &s(&["-y", "@acme/mcp"])).as_deref(),
            Some("@acme/mcp")
        );
        assert_eq!(
            unpinned_package("npx", &s(&["-y", "@acme/mcp@1.2.3"])),
            None
        );
        assert_eq!(
            unpinned_package("npx", &s(&["mcp-x@latest"])).as_deref(),
            Some("mcp-x@latest")
        );
        assert_eq!(
            unpinned_package("uvx", &s(&["mcp-server-git"])).as_deref(),
            Some("mcp-server-git")
        );
        assert_eq!(
            unpinned_package("uvx", &s(&["mcp-server-git==0.6.2"])),
            None
        );
        assert_eq!(unpinned_package("node", &s(&["server.js"])), None);
        assert_eq!(unpinned_package("npx", &s(&["./local"])), None);
    }

    #[test]
    fn risky_settings_are_found() {
        let mut f = Vec::new();
        claude_settings_findings(
            "x",
            br#"{"disableAllHooks":true,"permissions":{"defaultMode":"bypassPermissions"},"enableAllProjectMcpServers":true}"#,
            &mut f,
        );
        let ids: Vec<&str> = f.iter().map(|x| x.id.as_str()).collect();
        assert!(ids.contains(&"claude.hooks_disabled"));
        assert!(ids.contains(&"claude.bypass_permissions"));
        assert!(ids.contains(&"claude.all_project_mcp"));
        let mut f = Vec::new();
        codex_findings(
            "c",
            b"approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n[features]\nhooks = false\n[mcp_servers.git]\ncommand = \"uvx\"\nargs = [\"mcp-server-git\"]\n",
            &mut f,
        );
        let ids: Vec<&str> = f.iter().map(|x| x.id.as_str()).collect();
        assert!(ids.contains(&"codex.full_access_no_approval"));
        assert!(ids.contains(&"codex.hooks_disabled"));
        assert!(ids.contains(&"mcp.unpinned_package"));
        let mut f = Vec::new();
        claude_settings_findings("x", br#"{"permissions":{"defaultMode":"default"}}"#, &mut f);
        assert!(f.is_empty());
    }

    #[test]
    fn baseline_detects_added_changed_removed_and_accept_resets() {
        let d = std::env::temp_dir().join(format!("kmttt-posture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let home = d.join("home");
        let cd = home.join(".claude");
        std::fs::create_dir_all(cd.join("skills/a")).unwrap();
        std::fs::write(cd.join("settings.json"), "{}").unwrap();
        std::fs::write(cd.join("skills/a/SKILL.md"), "one").unwrap();
        std::fs::write(
            home.join(".claude.json"),
            r#"{"numStartups":1,"mcpServers":{"x":{"command":"npx","args":["-y","pkg@1.0.0"]}}}"#,
        )
        .unwrap();
        let loc = Locations {
            home: Some(home.clone()),
            claude_dir: Some(cd.clone()),
            claude_json: Some(home.join(".claude.json")),
            codex_dir: Some(home.join(".codex")),
            projects: vec![],
        };
        let bf = d.join("cfg/baseline/agent-config.json");
        let r = check(&loc, &bf, 1, false);
        assert!(r.changes.is_empty());
        assert_eq!(r.items, 3);
        // 자주 바뀌는 부분(numStartups)은 변경으로 보지 않는다
        std::fs::write(
            home.join(".claude.json"),
            r#"{"numStartups":2,"mcpServers":{"x":{"command":"npx","args":["-y","pkg@1.0.0"]}}}"#,
        )
        .unwrap();
        assert!(check(&loc, &bf, 2, false).changes.is_empty());
        std::fs::write(cd.join("skills/a/SKILL.md"), "two").unwrap();
        std::fs::write(cd.join("skills/a/run.sh"), "x").unwrap();
        std::fs::remove_file(cd.join("settings.json")).unwrap();
        std::fs::write(
            home.join(".claude.json"),
            r#"{"mcpServers":{"x":{"command":"npx","args":["-y","pkg"]}}}"#,
        )
        .unwrap();
        let r = check(&loc, &bf, 3, false);
        let ops: Vec<(String, String)> = r
            .changes
            .iter()
            .map(|c| (c.key.clone(), c.op.clone()))
            .collect();
        assert!(
            ops.contains(&("~/.claude/skills/a/SKILL.md".into(), "changed".into())),
            "{ops:?}"
        );
        assert!(ops.contains(&("~/.claude/skills/a/run.sh".into(), "added".into())));
        assert!(ops.contains(&("~/.claude/settings.json".into(), "removed".into())));
        assert!(ops.contains(&("~/.claude.json#mcpServers".into(), "changed".into())));
        assert!(r.findings.iter().any(|f| f.id == "mcp.unpinned_package"));
        let r = check(&loc, &bf, 4, true);
        assert!(r.changes.is_empty());
        assert_eq!(r.baseline_ms, 4);
        let _ = std::fs::remove_dir_all(&d);
    }
}
