//! 에이전트 충돌 레이더: 서로 다른 작업 폴더(git worktree)에서 일하는 에이전트가 같은 파일을 바꾸면
//! 병합하기 전에 미리 알린다. 같은 작업 폴더 안에서 두 에이전트가 같은 파일을 쓴 경우도 알린다.
//!
//! - 30초마다 에이전트 창의 저장소 루트별로 바뀐 파일을 모은다: 커밋하지 않은 변경(`git status`)과
//!   기본 브랜치에서 갈라진 뒤의 커밋(`git diff --name-only <merge-base>..HEAD`).
//! - 같은 저장소(같은 git common dir)의 서로 다른 루트가 같은 경로를 바꿨으면 충돌 후보다.
//! - 파일 내용은 읽지 않는다. 경로만 비교한다.
//! - 레이더는 서버 권한(격리 밖)으로 에이전트가 쓸 수 있는 저장소에서 git을 돈다. 그래서 저장소 설정이
//!   프로그램을 실행하게 하는 경로를 쓰지 않는다: `core.fsmonitor`는 끄고, 작업 폴더 파일을 다시 읽어
//!   clean 필터를 부르는 `git status` 대신 인덱스를 갱신하지 않는 `diff-files`·`diff-index`·`ls-files`를 쓴다.

use kmttt_core::spawn::background_command;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Server;

const MAX_FILES: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct Conflict {
    /// 저장소 이름(공통 git 폴더의 상위 폴더 이름)
    pub repo: String,
    /// 저장소 루트 기준 경로
    pub file: String,
    /// worktrees(서로 다른 작업 폴더) 또는 same_worktree(같은 폴더에서 두 에이전트가 씀)
    pub kind: String,
    /// 관련 창
    pub panes: Vec<String>,
    /// 관련 작업 폴더 이름(브랜치)
    pub worktrees: Vec<String>,
}

/// 저장소 설정(`.git/config`)이 git 안에서 프로그램을 실행하게 하는 항목을 끈다.
/// 에이전트가 이 설정을 바꿔 두면 레이더가 격리 밖에서 그 프로그램을 30초마다 실행하게 된다.
const SAFE_CONFIG: [&str; 4] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.untrackedCache=false",
];

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = background_command("git")
        .args(SAFE_CONFIG)
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn git_str(root: &Path, args: &[&str]) -> Option<String> {
    git(root, args).map(|b| String::from_utf8_lossy(&b).trim().to_string())
}

fn split_z(b: &[u8]) -> Vec<String> {
    b.split(|c| *c == 0)
        .filter(|x| !x.is_empty())
        .map(|x| String::from_utf8_lossy(x).into_owned())
        .collect()
}

/// 공통 git 폴더(같은 저장소의 worktree끼리 같다).
fn common_dir(root: &Path) -> Option<PathBuf> {
    let c = git_str(root, &["rev-parse", "--git-common-dir"])?;
    let p = PathBuf::from(&c);
    let p = if p.is_absolute() { p } else { root.join(p) };
    Some(std::fs::canonicalize(&p).unwrap_or(p))
}

fn default_branch(root: &Path) -> Option<String> {
    if let Some(r) = git_str(root, &["rev-parse", "--abbrev-ref", "origin/HEAD"]) {
        if !r.is_empty() && r != "origin/HEAD" {
            return Some(r);
        }
    }
    ["main", "master"]
        .iter()
        .find(|b| git(root, &["rev-parse", "--verify", "--quiet", b]).is_some())
        .map(|b| b.to_string())
}

/// 루트에서 바뀐 파일(커밋 안 한 변경 + 기본 브랜치에서 갈라진 뒤의 커밋).
///
/// 커밋 안 한 변경은 `git status` 대신 세 명령으로 모은다. status는 파일 정보(시각)만 바뀐 파일을
/// 다시 읽어 저장소가 정한 clean 필터를 실행하지만, 아래 명령은 인덱스를 갱신하지 않아 필터를 부르지 않는다.
/// 그 대신 내용은 같고 시각만 바뀐 파일도 바뀐 것으로 잡힌다(충돌 "후보"이므로 받아들인다).
pub fn changed_files(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for args in [
        // 작업 폴더에서 바뀐 추적 파일
        &["diff-files", "--name-only", "-z"][..],
        // 스테이징한 변경(커밋이 아직 없으면 실패하고 건너뛴다)
        &["diff-index", "--cached", "--name-only", "-z", "HEAD"][..],
        // 추적하지 않는 새 파일(.gitignore 제외)
        &["ls-files", "--others", "--exclude-standard", "-z"][..],
    ] {
        if let Some(b) = git(root, args) {
            for f in split_z(&b) {
                if out.len() >= MAX_FILES {
                    break;
                }
                out.insert(f);
            }
        }
    }
    let head = git_str(root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    if let Some(base) = default_branch(root) {
        let short = base.trim_start_matches("origin/");
        if head != short {
            if let Some(mb) = git_str(root, &["merge-base", "HEAD", &base]) {
                if let Some(b) = git(root, &["diff", "--name-only", "-z", &format!("{mb}..HEAD")]) {
                    for f in split_z(&b).into_iter().take(MAX_FILES) {
                        out.insert(f);
                    }
                }
            }
        }
    }
    out
}

/// 창별 (루트, 쓴 파일)에서 충돌을 찾는다. 순수 함수(테스트용).
pub fn find(
    roots: &BTreeMap<PathBuf, (PathBuf, String, Vec<String>)>,
    changed: &HashMap<PathBuf, BTreeSet<String>>,
    pane_writes: &[(String, PathBuf, BTreeSet<String>)],
) -> Vec<Conflict> {
    let mut out = BTreeSet::new();
    // 1. 같은 저장소의 서로 다른 작업 폴더
    let mut by_repo: BTreeMap<&PathBuf, Vec<&PathBuf>> = BTreeMap::new();
    for (root, (common, _, _)) in roots {
        by_repo.entry(common).or_default().push(root);
    }
    for (common, rs) in by_repo {
        if rs.len() < 2 {
            continue;
        }
        let repo = common
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut owners: BTreeMap<&String, Vec<&PathBuf>> = BTreeMap::new();
        for r in &rs {
            for f in changed.get(*r).into_iter().flatten() {
                owners.entry(f).or_default().push(r);
            }
        }
        for (f, rr) in owners {
            if rr.len() < 2 {
                continue;
            }
            let mut panes = Vec::new();
            let mut wts = Vec::new();
            for r in rr {
                if let Some((_, br, ps)) = roots.get(r) {
                    panes.extend(ps.iter().cloned());
                    wts.push(br.clone());
                }
            }
            panes.sort();
            panes.dedup();
            out.insert(Conflict {
                repo: repo.clone(),
                file: f.clone(),
                kind: "worktrees".into(),
                panes,
                worktrees: wts,
            });
        }
    }
    // 2. 같은 작업 폴더에서 두 에이전트가 같은 파일을 씀
    let mut same: BTreeMap<(&PathBuf, &String), Vec<&String>> = BTreeMap::new();
    for (pane, root, files) in pane_writes {
        for f in files {
            same.entry((root, f)).or_default().push(pane);
        }
    }
    for ((root, f), ps) in same {
        if ps.len() < 2 {
            continue;
        }
        let (repo, br) = roots
            .get(root)
            .map(|(c, b, _)| {
                (
                    c.parent()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    b.clone(),
                )
            })
            .unwrap_or_default();
        let mut panes: Vec<String> = ps.into_iter().cloned().collect();
        panes.sort();
        panes.dedup();
        out.insert(Conflict {
            repo,
            file: f.clone(),
            kind: "same_worktree".into(),
            panes,
            worktrees: vec![br],
        });
    }
    out.into_iter().collect()
}

/// 한 번 돈다(파일 시스템·git을 쓰므로 blocking 스레드에서 부른다).
pub fn scan(server: &Arc<Server>) {
    // 창별 루트와 쓴 파일
    let panes: Vec<(String, PathBuf, BTreeSet<String>)> = match server.st.lock() {
        Ok(st) => st
            .panes
            .values()
            .filter(|p| p.agent.is_some())
            .filter_map(|p| {
                let root = PathBuf::from(st.proj_roots.get(p.project.as_ref()?)?);
                Some((p.id.clone(), root, p.fresh_paths.clone()))
            })
            .collect(),
        Err(_) => return,
    };
    let mut roots: BTreeMap<PathBuf, (PathBuf, String, Vec<String>)> = BTreeMap::new();
    for (pane, root, _) in &panes {
        if let Some(e) = roots.get_mut(root) {
            e.2.push(pane.clone());
            continue;
        }
        let Some(common) = common_dir(root) else {
            continue;
        };
        let br = git_str(root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
        roots.insert(root.clone(), (common, br, vec![pane.clone()]));
    }
    let mut changed = HashMap::new();
    let mut repo_count: HashMap<&PathBuf, usize> = HashMap::new();
    for (c, _, _) in roots.values() {
        *repo_count.entry(c).or_default() += 1;
    }
    for (root, (c, _, _)) in &roots {
        // 같은 저장소의 다른 작업 폴더가 있을 때만 git을 돌린다
        if repo_count.get(c).copied().unwrap_or(0) >= 2 {
            changed.insert(root.clone(), changed_files(root));
        }
    }
    // 창이 쓴 파일(절대 경로) → 루트 기준
    let writes: Vec<(String, PathBuf, BTreeSet<String>)> = panes
        .into_iter()
        .filter(|(_, r, _)| roots.contains_key(r))
        .map(|(p, r, files)| {
            let rel = files
                .iter()
                .filter_map(|f| Path::new(f).strip_prefix(&r).ok())
                .map(|x| x.to_string_lossy().replace('\\', "/"))
                .collect();
            (p, r, rel)
        })
        .collect();
    let found = find(&roots, &changed, &writes);
    let prev = server
        .st
        .lock()
        .map(|st| st.conflicts.clone())
        .unwrap_or_default();
    let new: Vec<&Conflict> = found.iter().filter(|c| !prev.contains(c)).collect();
    for c in new.iter().take(5) {
        server.emit("radar.conflict", "kmttt", json!(c));
        server.toast(
            &format!(
                "⚠ {} {}: {} ({})",
                kmttt_core::i18n::t(&server.lang(), "toast.conflict"),
                c.repo,
                c.file,
                c.panes.join(", ")
            ),
            "notice",
            c.panes.first().map(|s| s.as_str()),
        );
    }
    let changed_any = prev != found;
    if let Ok(mut st) = server.st.lock() {
        st.conflicts = found;
    }
    if changed_any {
        server.push_snapshot(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_cross_worktree_and_same_worktree_overlaps() {
        let common = PathBuf::from("/r/app/.git");
        let mut roots = BTreeMap::new();
        roots.insert(
            PathBuf::from("/r/app"),
            (
                common.clone(),
                "main".to_string(),
                vec!["w1:p1".to_string()],
            ),
        );
        roots.insert(
            PathBuf::from("/r/app-wt"),
            (
                common.clone(),
                "feat".to_string(),
                vec!["w1:p2".to_string()],
            ),
        );
        roots.insert(
            PathBuf::from("/r/other"),
            (
                PathBuf::from("/r/other/.git"),
                "main".to_string(),
                vec!["w1:p3".to_string()],
            ),
        );
        let mut changed = HashMap::new();
        changed.insert(
            PathBuf::from("/r/app"),
            BTreeSet::from(["src/a.rs".to_string(), "x".to_string()]),
        );
        changed.insert(
            PathBuf::from("/r/app-wt"),
            BTreeSet::from(["src/a.rs".to_string(), "y".to_string()]),
        );
        changed.insert(
            PathBuf::from("/r/other"),
            BTreeSet::from(["src/a.rs".to_string()]),
        );
        let writes = vec![
            (
                "w1:p3".to_string(),
                PathBuf::from("/r/other"),
                BTreeSet::from(["z".to_string()]),
            ),
            (
                "w1:p4".to_string(),
                PathBuf::from("/r/other"),
                BTreeSet::from(["z".to_string()]),
            ),
        ];
        let c = find(&roots, &changed, &writes);
        assert_eq!(c.len(), 2, "{c:#?}");
        let w = c.iter().find(|x| x.kind == "worktrees").unwrap();
        assert_eq!(w.file, "src/a.rs");
        assert_eq!(w.repo, "app");
        assert_eq!(w.panes, vec!["w1:p1", "w1:p2"]);
        let s = c.iter().find(|x| x.kind == "same_worktree").unwrap();
        assert_eq!(s.file, "z");
        assert_eq!(s.panes, vec!["w1:p3", "w1:p4"]);
    }

    #[test]
    fn real_git_worktrees_are_compared() {
        let ok = background_command("git")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let main = d.path().join("app");
        std::fs::create_dir_all(&main).unwrap();
        let g = |dir: &Path, args: &[&str]| {
            let o = background_command("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        g(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join("a.txt"), "1").unwrap();
        g(&main, &["add", "."]);
        g(&main, &["commit", "-qm", "init"]);
        let wt = d.path().join("app-wt");
        g(
            &main,
            &["worktree", "add", "-q", "-b", "feat", wt.to_str().unwrap()],
        );
        std::fs::write(wt.join("a.txt"), "2").unwrap();
        g(&wt, &["commit", "-qam", "change"]);
        std::fs::write(main.join("a.txt"), "3").unwrap();
        assert!(changed_files(&wt).contains("a.txt"));
        assert!(changed_files(&main).contains("a.txt"));
        assert_eq!(common_dir(&main), common_dir(&wt));
    }

    /// 에이전트가 저장소 설정에 심어 둔 프로그램(core.fsmonitor, clean 필터)을 레이더가 실행하지 않는다.
    /// 먼저 `git status`로 이 함정이 실제로 동작하는지 확인하고(동작하지 않는 환경이면 건너뛴다),
    /// 같은 상태에서 changed_files()가 아무것도 실행하지 않으면서 바뀐 파일은 찾는지 본다.
    #[test]
    fn repo_config_programs_are_not_run() {
        let ok = background_command("git")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("app");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| {
            let o = background_command("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        g(&["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "same\n").unwrap();
        std::fs::write(repo.join(".gitattributes"), "*.txt filter=trap\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "init"]);
        // 함정: fsmonitor 훅과 clean 필터가 실행되면 표시 파일을 만든다.
        let hook = d.path().join("fsmonitor-hook");
        std::fs::write(&hook, "#!/bin/sh\necho x > ran-fsmonitor\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let hook_path = hook.to_string_lossy().replace('\\', "/");
        g(&["config", "core.fsmonitor", &hook_path]);
        g(&[
            "config",
            "filter.trap.clean",
            "sh -c 'echo x > ran-filter; cat'",
        ]);
        let marks = [repo.join("ran-fsmonitor"), repo.join("ran-filter")];
        let touch = || {
            // 내용은 같고 시각만 바뀌게 다시 쓴다(status가 파일을 다시 읽어 clean 필터를 부르는 경우).
            std::thread::sleep(std::time::Duration::from_millis(1100));
            std::fs::write(repo.join("a.txt"), "same\n").unwrap();
        };
        touch();
        let _ = background_command("git")
            .arg("-C")
            .arg(&repo)
            .args(["status", "--porcelain=v1", "-z"])
            .output();
        if !marks.iter().any(|m| m.exists()) {
            return; // 이 환경의 git이 훅·필터를 실행하지 않으면 확인할 것이 없다
        }
        for m in &marks {
            let _ = std::fs::remove_file(m);
        }
        touch();
        let changed = changed_files(&repo);
        for m in &marks {
            assert!(
                !m.exists(),
                "radar ran a repository-configured program: {m:?}"
            );
        }
        assert!(changed.contains("a.txt"), "{changed:?}");
    }
}
