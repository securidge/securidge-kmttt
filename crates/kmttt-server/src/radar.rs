//! 에이전트 충돌 레이더: 서로 다른 작업 폴더(git worktree)에서 일하는 에이전트가 같은 파일을 바꾸면
//! 병합하기 전에 미리 알린다. 같은 작업 폴더 안에서 두 에이전트가 같은 파일을 쓴 경우도 알린다.
//!
//! - 30초마다 에이전트 창의 저장소 루트별로 바뀐 파일을 모은다: 커밋하지 않은 변경(`git status`)과
//!   기본 브랜치에서 갈라진 뒤의 커밋(`git diff --name-only <merge-base>..HEAD`).
//! - 같은 저장소(같은 git common dir)의 서로 다른 루트가 같은 경로를 바꿨으면 충돌 후보다.
//! - 파일 내용은 읽지 않는다. 경로만 비교한다.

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

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = background_command("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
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
pub fn changed_files(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(b) = git(
        root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=normal"],
    ) {
        let items = split_z(&b);
        let mut i = 0;
        while i < items.len() && out.len() < MAX_FILES {
            let e = &items[i];
            if e.len() > 3 {
                out.insert(e[3..].to_string());
            }
            // 이름 바꾸기(R)·복사(C)는 다음 항목이 원래 이름
            if e.starts_with('R') || e.starts_with('C') {
                i += 1;
            }
            i += 1;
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
}
