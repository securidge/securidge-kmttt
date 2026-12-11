//! 학습 모드와 프로젝트 프로필의 서버 쪽(3단계).
//!
//! - 학습은 사용자가 프로젝트별로 켜고 끈다(D24). 학습은 기록만 하고 판정을 바꾸지 않는다.
//! - 관찰: 훅 판정(룰 일치 대상, 홈 아래 쓰기 경로)과 막힌 송신(창 전용 포트로 확인한 것만).
//! - 제외 사유는 기록할 때 붙인다: 거부됨, 보호·비밀 위치, 세션 상태(비밀 읽음·외부 내용·보호 대상),
//!   해석 불가 명령.
//! - 적용과 되돌리기는 사람(`Caller::User`)만 한다(D26). 기록은 `policy.profile`.

use std::path::Path;
use std::sync::Arc;

use kmttt_policy::profile::{self, LearnLog, Observation, Profile, Store};
use serde_json::{json, Value};

use crate::Server;

pub fn store() -> Store {
    Store::new(&kmttt_core::paths::profiles_dir())
}

/// 작업 폴더 → (저장소 루트, 해시). 저장소가 아니면 작업 폴더 자체를 쓴다.
pub fn project_of(cwd: &str) -> Option<(String, String)> {
    let c = Path::new(cwd);
    if !c.is_absolute() {
        return None;
    }
    let mut cur = c;
    let root = loop {
        if cur.join(".git").exists() {
            break cur.to_path_buf();
        }
        match cur.parent() {
            Some(p) => cur = p,
            None => break c.to_path_buf(),
        }
    };
    let r = root.to_string_lossy().into_owned();
    let h = profile::project_hash(&r);
    Some((r, h))
}

fn slot(project: &str, agent: &str) -> String {
    format!("{project}-{agent}")
}

/// 학습 기록을 멈추게 하는 세션 상태(이 동안 본 것은 제안에서 뺀다)
const TAINT: &[&str] = &["secret_read", "untrusted_content", "policy_touch"];

/// 홈 아래 경로 → 홈 기준 상위 폴더(두 단계까지). 예: /home/u/.cache/pnpm/x → .cache/pnpm
fn home_dir_key(abs: &str, home: &str) -> Option<String> {
    let a = abs.replace('\\', "/");
    let h = home.replace('\\', "/");
    let rest = a
        .strip_prefix(h.trim_end_matches('/'))?
        .trim_start_matches('/');
    let parts: Vec<&str> = rest.split('/').filter(|x| !x.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    // 마지막은 파일 이름으로 보고 뺀다
    let dirs = &parts[..parts.len() - 1];
    Some(dirs.iter().take(2).copied().collect::<Vec<_>>().join("/"))
}

impl Server {
    /// 이 창(에이전트)에 적용할 프로필. 캐시를 쓰고, 처음이면 파일을 읽는다.
    pub fn project_profile(&self, pane: &str, agent: &str) -> Option<Profile> {
        let project = self
            .st
            .lock()
            .ok()?
            .panes
            .get(pane)
            .and_then(|p| p.project.clone())?;
        let key = slot(&project, agent);
        if let Some(c) = self.st.lock().ok()?.proj_profiles.get(&key) {
            return c.clone();
        }
        let p = match store().current(&project, agent) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("project profile unreadable: {e}");
                None
            }
        };
        if let Ok(mut st) = self.st.lock() {
            st.proj_profiles.insert(key, p.clone());
        }
        p
    }

    /// 훅으로 에이전트 종류를 알게 되면 송신 허용 목록에 프로필을 더한다(판이 바뀌었을 때만).
    pub fn apply_project_profile(
        self: &Arc<Self>,
        pane: &str,
        agent: &str,
    ) -> Vec<profile::Exception> {
        let p = self.project_profile(pane, agent);
        let want = p.as_ref().map(|x| (agent.to_string(), x.profile.version));
        let changed = self
            .st
            .lock()
            .ok()
            .and_then(|mut st| {
                st.panes.get_mut(pane).map(|x| {
                    let ch = x.proj_applied != want;
                    x.proj_applied = want.clone();
                    ch
                })
            })
            .unwrap_or(false);
        if changed {
            if let Some(e) = self.egress.get() {
                e.set_pane_extra(
                    &kmttt_sandbox::egress::pane_tag(pane),
                    p.as_ref()
                        .map(|x| x.egress.allow.clone())
                        .unwrap_or_default(),
                );
            }
        }
        p.map(|x| x.exception).unwrap_or_default()
    }

    fn learning_slot(&self, pane: &str, agent: &str) -> Option<(String, String, Vec<String>)> {
        let st = self.st.lock().ok()?;
        let p = st.panes.get(pane)?;
        let project = p.project.clone()?;
        let key = slot(&project, agent);
        if !st.learn.get(&key).is_some_and(|l| l.active) {
            return None;
        }
        let taint: Vec<String> = TAINT
            .iter()
            .filter(|t| p.marks.active(t).is_some())
            .map(|t| t.to_string())
            .collect();
        Some((key, p.learn_session.clone(), taint))
    }

    /// 훅 판정 한 건을 학습 기록에 더한다(학습 중일 때만).
    #[allow(clippy::too_many_arguments)]
    pub fn learn_from_verdict(
        &self,
        pane: &str,
        agent: &str,
        tool: &str,
        av: &kmttt_policy::ActionVerdict,
        ctx: &kmttt_policy::capability::ClassifyContext,
        denied: bool,
        asked: bool,
    ) {
        let Some((key, session, taint)) = self.learning_slot(pane, agent) else {
            return;
        };
        let now = crate::now_ms_pub();
        let base_ex = if denied {
            Some("denied")
        } else if !taint.is_empty() {
            Some("session_state")
        } else if !av.classified.opaque.is_empty() {
            Some("opaque")
        } else {
            None
        };
        let mut out = Vec::new();
        // 룰 일치 → 룰 예외 후보(대상이 있는 행동만)
        for r in &av.pack.rules {
            let targets: Vec<&kmttt_policy::capability::Capability> = av
                .classified
                .capabilities
                .iter()
                .filter(|c| c.target.is_some())
                .collect();
            for c in targets {
                let protected = c
                    .path_class
                    .as_deref()
                    .is_some_and(|p| profile::NEVER_EXCEPT_CLASS.contains(&p))
                    || profile::NEVER_EXCEPT.contains(&r.id.as_str());
                let target = match c.id.as_str() {
                    "net.egress" | "net.upload" => c
                        .target
                        .clone()
                        .and_then(|t| kmttt_policy::capability::host_of(&t).or(Some(t))),
                    _ => c.target.clone(),
                };
                let Some(target) = target else { continue };
                out.push(Observation {
                    session: session.clone(),
                    ts_ms: now,
                    kind: "rule".into(),
                    value: target,
                    rule: Some(r.id.clone()),
                    tool: tool.into(),
                    asked,
                    excluded: base_ex
                        .map(String::from)
                        .or(protected.then(|| "protected".into())),
                });
            }
        }
        // 홈 아래(작업 폴더 밖) 쓰기 → 쓰기 경로 후보
        if let Some(home) = &ctx.home {
            for c in &av.classified.capabilities {
                if c.id != "fs.write.outside_workspace" || c.path_class.as_deref() != Some("home") {
                    continue;
                }
                let Some(k) = c.target.as_deref().and_then(|t| home_dir_key(t, home)) else {
                    continue;
                };
                out.push(Observation {
                    session: session.clone(),
                    ts_ms: now,
                    kind: "write".into(),
                    value: k,
                    rule: None,
                    tool: tool.into(),
                    asked,
                    excluded: base_ex.map(String::from),
                });
            }
        }
        if out.is_empty() {
            return;
        }
        if let Ok(mut st) = self.st.lock() {
            if let Some(l) = st.learn.get_mut(&key) {
                for o in out {
                    l.push(o);
                }
                st.learn_dirty = true;
            }
        }
    }

    /// 막힌 송신 한 건(창 전용 포트로 확인한 창만).
    pub fn learn_from_egress(&self, pane: &str, host: &str) {
        let agent = self.st.lock().ok().and_then(|st| {
            st.panes
                .get(pane)
                .and_then(|p| p.agent.as_ref().map(|a| a.kind.clone()))
        });
        let Some(agent) = agent else { return };
        let Some((key, session, taint)) = self.learning_slot(pane, &agent) else {
            return;
        };
        let o = Observation {
            session,
            ts_ms: crate::now_ms_pub(),
            kind: "egress".into(),
            value: host.to_ascii_lowercase(),
            rule: None,
            tool: "network".into(),
            asked: false,
            excluded: (!taint.is_empty()).then(|| "session_state".into()),
        };
        if let Ok(mut st) = self.st.lock() {
            if let Some(l) = st.learn.get_mut(&key) {
                l.push(o);
                st.learn_dirty = true;
            }
        }
    }

    /// 학습 기록을 파일에 쓴다(바뀐 것이 있을 때).
    pub fn flush_learn(&self) {
        let logs: Vec<LearnLog> = match self.st.lock() {
            Ok(mut st) if st.learn_dirty => {
                st.learn_dirty = false;
                st.learn.values().cloned().collect()
            }
            _ => return,
        };
        let s = store();
        for l in logs {
            if let Err(e) = s.save_learn(&l) {
                tracing::warn!("learning log not saved: {e}");
            }
        }
    }

    /// 서버를 시작할 때 학습 중이던 프로젝트를 다시 올린다.
    pub fn load_learning(&self) {
        let s = store();
        let mut map = std::collections::HashMap::new();
        for (p, a) in s.slots() {
            let l = s.load_learn(&p, &a);
            if l.active {
                map.insert(slot(&p, &a), l);
            }
        }
        if let Ok(mut st) = self.st.lock() {
            st.learn = map;
        }
    }

    fn profile_record(
        self: &Arc<Self>,
        op: &str,
        project: &str,
        agent: &str,
        version: u32,
        items: usize,
        by: &str,
    ) {
        self.emit(
            "policy.profile",
            by,
            json!({"op": op, "project": project, "agent": agent, "version": version, "items": items}),
        );
    }

    /// 창(또는 프로젝트 해시)과 에이전트로 프로젝트를 찾는다.
    pub fn resolve_project(&self, p: &Value) -> Result<(String, String), String> {
        let agent = p
            .get("agent")
            .and_then(|v| v.as_str())
            .unwrap_or("claude")
            .to_string();
        if !matches!(agent.as_str(), "claude" | "codex") {
            return Err("agent must be claude or codex".into());
        }
        if let Some(h) = p.get("project").and_then(|v| v.as_str()) {
            return Ok((h.to_string(), agent));
        }
        if let Some(cwd) = p.get("cwd").and_then(|v| v.as_str()) {
            let (root, h) = project_of(cwd).ok_or("cwd must be an absolute path")?;
            if let Ok(mut st) = self.st.lock() {
                st.proj_roots.insert(h.clone(), root);
            }
            return Ok((h, agent));
        }
        let pane = p
            .get("pane")
            .and_then(|v| v.as_str())
            .ok_or("missing pane, cwd or project")?;
        let st = self.st.lock().map_err(|_| "lock")?;
        let x = st.panes.get(pane).ok_or("no such pane")?;
        let h = x.project.clone().ok_or("pane has no project folder")?;
        let agent = p
            .get("agent")
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| x.agent.as_ref().map(|a| a.kind.clone()))
            .unwrap_or(agent);
        Ok((h, agent))
    }

    pub fn learn_set(self: &Arc<Self>, project: &str, agent: &str, on: bool, by: &str) -> Value {
        let s = store();
        let key = slot(project, agent);
        let mut l = self
            .st
            .lock()
            .ok()
            .and_then(|st| st.learn.get(&key).cloned())
            .unwrap_or_else(|| s.load_learn(project, agent));
        let now = crate::now_ms_pub();
        if on && !l.active {
            l.active = true;
            l.started_ms = now;
            l.stopped_ms = 0;
            l.observations.clear();
        } else if !on && l.active {
            l.active = false;
            l.stopped_ms = now;
        }
        let _ = s.save_learn(&l);
        if let Ok(mut st) = self.st.lock() {
            if l.active {
                st.learn.insert(key, l.clone());
            } else {
                st.learn.remove(&key);
            }
        }
        self.profile_record(
            if on { "learn_start" } else { "learn_stop" },
            project,
            agent,
            s.current_version(project, agent),
            l.observations.len(),
            by,
        );
        json!({"project": project, "agent": agent, "learning": l.active, "started_ms": l.started_ms, "observations": l.observations.len()})
    }

    pub fn propose(&self, project: &str, agent: &str) -> profile::Proposal {
        let key = slot(project, agent);
        let l = self
            .st
            .lock()
            .ok()
            .and_then(|st| st.learn.get(&key).cloned())
            .unwrap_or_else(|| store().load_learn(project, agent));
        profile::propose(&l)
    }

    pub fn profile_apply(
        self: &Arc<Self>,
        project: &str,
        agent: &str,
        keys: &[String],
        by: &str,
    ) -> Result<Value, String> {
        if keys.is_empty() {
            return Err("no items selected".into());
        }
        let s = store();
        let prev = s.current(project, agent)?;
        let prop = self.propose(project, agent);
        let known: std::collections::BTreeSet<&str> =
            prop.items.iter().map(|i| i.key.as_str()).collect();
        if let Some(k) = keys.iter().find(|k| !known.contains(k.as_str())) {
            return Err(format!("not a proposed item: {k}"));
        }
        let p = profile::build_profile(prev.as_ref(), &prop, keys, crate::now_ms_pub());
        let v = s.save_new(&p)?;
        if let Ok(mut st) = self.st.lock() {
            st.proj_profiles.remove(&slot(project, agent));
        }
        self.profile_record("apply", project, agent, v, keys.len(), by);
        Ok(json!({"version": v, "items": p.item_count()}))
    }

    pub fn profile_rollback(
        self: &Arc<Self>,
        project: &str,
        agent: &str,
        version: u32,
        by: &str,
    ) -> Result<Value, String> {
        let s = store();
        s.set_current(project, agent, version)?;
        if let Ok(mut st) = self.st.lock() {
            st.proj_profiles.remove(&slot(project, agent));
        }
        self.profile_record("rollback", project, agent, version, 0, by);
        Ok(json!({"version": version}))
    }

    /// 화면용 목록: 학습 중이거나 프로필이 있는 프로젝트, 그리고 지금 열린 에이전트 창의 프로젝트.
    #[allow(clippy::type_complexity)]
    pub fn profile_list(&self) -> Value {
        let s = store();
        let mut seen = std::collections::BTreeSet::new();
        for (p, a) in s.slots() {
            seen.insert((p, a));
        }
        let (roots, live, learning): (
            std::collections::HashMap<String, String>,
            Vec<(String, String)>,
            std::collections::HashMap<String, (i64, usize)>,
        ) = match self.st.lock() {
            Ok(st) => (
                st.proj_roots.clone(),
                st.panes
                    .values()
                    .filter_map(|p| Some((p.project.clone()?, p.agent.as_ref()?.kind.clone())))
                    .filter(|(_, a)| a == "claude" || a == "codex")
                    .collect(),
                st.learn
                    .iter()
                    .map(|(k, l)| (k.clone(), (l.started_ms, l.observations.len())))
                    .collect(),
            ),
            Err(_) => Default::default(),
        };
        for x in live {
            seen.insert(x);
        }
        let rows: Vec<Value> = seen
            .into_iter()
            .map(|(p, a)| {
                let key = slot(&p, &a);
                let cur = s.current_version(&p, &a);
                let prof = s.current(&p, &a).ok().flatten();
                let l = learning.get(&key);
                json!({
                    "project": p,
                    "agent": a,
                    "root": roots.get(&p).map(|r| Path::new(r).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.clone())),
                    "learning": l.is_some(),
                    "learn_started_ms": l.map(|x| x.0),
                    "observations": l.map(|x| x.1).unwrap_or(0),
                    "version": cur,
                    "versions": s.versions(&p, &a),
                    "profile": prof,
                })
            })
            .collect();
        json!(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_keys_keep_two_levels_and_drop_the_file() {
        assert_eq!(
            home_dir_key("/home/u/.cache/pnpm/store/x", "/home/u").as_deref(),
            Some(".cache/pnpm")
        );
        assert_eq!(home_dir_key("/home/u/.npmrc", "/home/u"), None);
        assert_eq!(home_dir_key("/etc/x/y", "/home/u"), None);
    }
}
