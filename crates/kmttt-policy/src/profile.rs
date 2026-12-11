//! 학습 모드와 프로젝트 프로필(3단계).
//!
//! 사용자가 프로젝트별로 학습을 켜면 서버가 관찰 기록(`Observation`)을 모은다. 학습을 끄거나 제안을
//! 보면 기록을 집계해 프로필 제안(`Proposal`)을 만들고, 사용자가 고른 항목만 프로필 새 판으로 저장한다.
//!
//! 원칙
//! - 학습은 기록만 한다. 학습 중에도 판정과 차단은 평소와 같다.
//! - 프로필은 기본 설정을 넓히기만 한다. 명령 문자열은 넣지 않는다(표기를 바꾸면 빠져나가므로).
//! - 자기 보호(KM-SLF-001, 고정 차단), 비밀 경로 접근은 프로필로 풀 수 없다(D27).
//! - 서로 다른 세션 2개 이상에서 본 항목만 제안한다(D25).
//! - 프로젝트 경로는 해시로만 저장한다.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// 제안에 필요한 최소 세션 수(D25)
pub const MIN_SESSIONS: usize = 2;
/// 학습 기록 한도(이보다 많으면 오래된 것부터 버린다)
pub const MAX_OBSERVATIONS: usize = 20_000;
/// 프로필로 풀 수 없는 룰
pub const NEVER_EXCEPT: &[&str] = &["KM-SLF-001"];
/// 예외의 대상이 될 수 없는 위치 분류
pub const NEVER_EXCEPT_CLASS: &[&str] = &["secret", "protected", "root", "startup"];

/// 저장소 루트 경로 → 프로필 키(SHA-256 앞 16자). 경로 원문은 저장하지 않는다.
pub fn project_hash(root: &str) -> String {
    use sha2::{Digest, Sha256};
    let norm = root.replace('\\', "/");
    let norm = norm.trim_end_matches('/');
    #[cfg(windows)]
    let norm = norm.to_ascii_lowercase();
    Sha256::digest(norm.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LearnedFrom {
    #[serde(default)]
    pub start_ms: i64,
    #[serde(default)]
    pub end_ms: i64,
    #[serde(default)]
    pub sessions: usize,
    #[serde(default)]
    pub observations: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ProfileMeta {
    pub version: u32,
    /// 저장소 루트의 해시
    pub project: String,
    pub agent: String,
    #[serde(default)]
    pub created_ms: i64,
    #[serde(default)]
    pub learned_from: LearnedFrom,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EgressSection {
    #[serde(default)]
    pub allow: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FsSection {
    /// 홈 폴더 기준 상대 경로(격리 설정의 writable_home과 같은 형식)
    #[serde(default)]
    pub writable: Vec<String>,
}

/// 룰 예외: 이 룰이 이 대상(호스트 또는 경로)에 맞을 때만 점수에서 뺀다.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Exception {
    pub rule: String,
    pub target: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub profile: ProfileMeta,
    #[serde(default)]
    pub egress: EgressSection,
    #[serde(default)]
    pub fs: FsSection,
    #[serde(default)]
    pub exception: Vec<Exception>,
}

impl Profile {
    pub fn parse(s: &str) -> Result<Self, String> {
        let p: Profile = toml::from_str(s).map_err(|e| e.to_string())?;
        p.validate()?;
        Ok(p)
    }

    /// 프로필로 넓힐 수 없는 것을 거른다(손으로 고친 파일도 같은 검사를 거친다).
    pub fn validate(&self) -> Result<(), String> {
        for h in &self.egress.allow {
            if !host_ok(h) {
                return Err(format!("egress host not allowed in a profile: {h}"));
            }
        }
        for w in &self.fs.writable {
            if !writable_ok(w) {
                return Err(format!("writable path not allowed in a profile: {w}"));
            }
        }
        for e in &self.exception {
            if NEVER_EXCEPT.contains(&e.rule.as_str()) {
                return Err(format!("rule {} cannot be excepted", e.rule));
            }
            if e.target.trim().is_empty() {
                return Err(format!("exception for {} has no target", e.rule));
            }
        }
        Ok(())
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    pub fn item_count(&self) -> usize {
        self.egress.allow.len() + self.fs.writable.len() + self.exception.len()
    }
}

/// 호스트 이름으로 허용할 수 있는가: IP 주소, 와일드카드, 최상위 도메인 하나는 안 된다.
pub fn host_ok(h: &str) -> bool {
    let h = h.trim().trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() || h.len() > 253 || h.contains('*') || h.contains('/') || h.contains(':') {
        return false;
    }
    if h.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    if h.split('.').all(|x| x.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    h.contains('.')
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

/// 홈 기준 쓰기 경로로 허용할 수 있는가: 홈 전체, 상위 이동, 숨은 설정의 위험 위치는 안 된다.
pub fn writable_ok(w: &str) -> bool {
    let w = w.trim().replace('\\', "/");
    let w = w.trim_matches('/');
    if w.is_empty() || w == "." || w.split('/').any(|x| x == ".." || x.is_empty()) {
        return false;
    }
    let lower = w.to_ascii_lowercase();
    // 자기 보호·시작 프로그램·자격 증명 위치
    const DENY: &[&str] = &[
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".docker",
        ".config/gcloud",
        ".config/kmttt",
        ".claude",
        ".codex",
        ".config/autostart",
        ".bashrc",
        ".zshrc",
        ".profile",
        ".bash_profile",
        "library/launchagents",
        "appdata/roaming/microsoft/windows/start menu",
        ".local/share/kmttt",
        "library/application support/kmttt",
        "appdata/roaming/kmttt",
    ];
    !DENY
        .iter()
        .any(|d| lower == *d || lower.starts_with(&format!("{d}/")))
}

// ───────────── 학습 기록 ─────────────

/// 관찰 한 건.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    /// 세션(창 하나의 실행) 구분
    pub session: String,
    pub ts_ms: i64,
    /// egress, write, rule
    pub kind: String,
    /// 호스트, 홈 기준 경로, 또는 룰 예외 대상
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(default)]
    pub tool: String,
    /// 승인 요청을 거쳐 허용됨
    #[serde(default)]
    pub asked: bool,
    /// 기록할 때 이미 제외 사유가 있으면 그 사유(denied, protected, session_state, opaque, broad)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<String>,
}

/// 프로젝트 하나(에이전트 하나)의 학습 상태.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LearnLog {
    pub project: String,
    pub agent: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub started_ms: i64,
    #[serde(default)]
    pub stopped_ms: i64,
    #[serde(default)]
    pub observations: Vec<Observation>,
}

impl LearnLog {
    pub fn push(&mut self, o: Observation) {
        if !self.active {
            return;
        }
        if self.observations.len() >= MAX_OBSERVATIONS {
            let drop = self.observations.len() + 1 - MAX_OBSERVATIONS;
            self.observations.drain(0..drop);
        }
        self.observations.push(o);
    }
}

/// 제안 항목 하나.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ProposalItem {
    /// 항목 키(kind:value 또는 rule:rule:value). 적용할 때 이 키로 고른다.
    pub key: String,
    pub kind: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    pub count: usize,
    pub sessions: usize,
    pub first_ms: i64,
    pub last_ms: i64,
    pub tools: Vec<String>,
    /// broad(범위 넓음), rare(드물게 관찰), asked(승인 요청을 거쳐 허용됨)
    pub risk: Vec<String>,
    /// 제외되었으면 사유
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Proposal {
    pub project: String,
    pub agent: String,
    pub learned_from: LearnedFrom,
    pub items: Vec<ProposalItem>,
    pub excluded: Vec<ProposalItem>,
}

fn item_key(o: &Observation) -> String {
    match &o.rule {
        Some(r) => format!("rule:{r}:{}", o.value),
        None => format!("{}:{}", o.kind, o.value),
    }
}

/// 학습 기록을 집계해 제안을 만든다. 제외 규칙: 기록 시점 제외 사유가 한 번이라도 있으면 제외,
/// 형식 검사(host_ok, writable_ok, NEVER_EXCEPT)에 걸리면 제외, 세션 1개에서만 보았으면 제외.
pub fn propose(log: &LearnLog) -> Proposal {
    struct Acc {
        kind: String,
        value: String,
        rule: Option<String>,
        count: usize,
        sessions: BTreeSet<String>,
        first: i64,
        last: i64,
        tools: BTreeSet<String>,
        asked: bool,
        excluded: Option<String>,
    }
    let mut m: BTreeMap<String, Acc> = BTreeMap::new();
    let mut all_sessions = BTreeSet::new();
    for o in &log.observations {
        all_sessions.insert(o.session.clone());
        let a = m.entry(item_key(o)).or_insert_with(|| Acc {
            kind: o.kind.clone(),
            value: o.value.clone(),
            rule: o.rule.clone(),
            count: 0,
            sessions: BTreeSet::new(),
            first: o.ts_ms,
            last: o.ts_ms,
            tools: BTreeSet::new(),
            asked: false,
            excluded: None,
        });
        a.count += 1;
        a.sessions.insert(o.session.clone());
        a.first = a.first.min(o.ts_ms);
        a.last = a.last.max(o.ts_ms);
        if !o.tool.is_empty() && a.tools.len() < 8 {
            a.tools.insert(o.tool.clone());
        }
        a.asked |= o.asked;
        if a.excluded.is_none() {
            a.excluded = o.excluded.clone();
        }
    }
    let mut p = Proposal {
        project: log.project.clone(),
        agent: log.agent.clone(),
        learned_from: LearnedFrom {
            start_ms: log.started_ms,
            end_ms: if log.stopped_ms > 0 {
                log.stopped_ms
            } else {
                log.observations.last().map(|o| o.ts_ms).unwrap_or(0)
            },
            sessions: all_sessions.len(),
            observations: log.observations.len(),
        },
        ..Default::default()
    };
    for (key, a) in m {
        let mut excluded = a.excluded.clone();
        if excluded.is_none() {
            let shape_ok = match a.kind.as_str() {
                "egress" => host_ok(&a.value),
                "write" => writable_ok(&a.value),
                "rule" => a
                    .rule
                    .as_deref()
                    .is_some_and(|r| !NEVER_EXCEPT.contains(&r)),
                _ => false,
            };
            if !shape_ok {
                excluded = Some("broad".into());
            } else if a.sessions.len() < MIN_SESSIONS {
                excluded = Some("single_session".into());
            }
        }
        let mut risk = Vec::new();
        if a.kind == "write" && a.value.split('/').count() < 2 {
            risk.push("broad".into());
        }
        if a.kind == "egress" && a.value.split('.').count() <= 2 {
            risk.push("broad".into());
        }
        if a.count < 3 {
            risk.push("rare".into());
        }
        if a.asked {
            risk.push("asked".into());
        }
        let item = ProposalItem {
            key,
            kind: a.kind,
            value: a.value,
            rule: a.rule,
            count: a.count,
            sessions: a.sessions.len(),
            first_ms: a.first,
            last_ms: a.last,
            tools: a.tools.into_iter().collect(),
            risk,
            excluded,
        };
        if item.excluded.is_some() {
            p.excluded.push(item);
        } else {
            p.items.push(item);
        }
    }
    p
}

/// 고른 항목으로 새 판 프로필을 만든다(이전 판에 더한다). 고르지 않은 항목은 들어가지 않는다.
pub fn build_profile(
    prev: Option<&Profile>,
    proposal: &Proposal,
    selected: &[String],
    now_ms: i64,
) -> Profile {
    let mut p = prev.cloned().unwrap_or_default();
    p.profile.version = prev.map(|x| x.profile.version + 1).unwrap_or(1);
    p.profile.project = proposal.project.clone();
    p.profile.agent = proposal.agent.clone();
    p.profile.created_ms = now_ms;
    p.profile.learned_from = proposal.learned_from.clone();
    let sel: BTreeSet<&str> = selected.iter().map(|s| s.as_str()).collect();
    for it in proposal
        .items
        .iter()
        .filter(|i| sel.contains(i.key.as_str()))
    {
        match it.kind.as_str() {
            "egress" if !p.egress.allow.contains(&it.value) => {
                p.egress.allow.push(it.value.clone())
            }
            "write" if !p.fs.writable.contains(&it.value) => p.fs.writable.push(it.value.clone()),
            "rule" => {
                if let Some(r) = &it.rule {
                    let e = Exception {
                        rule: r.clone(),
                        target: it.value.clone(),
                        reason: format!(
                            "{} observations in {} sessions{}",
                            it.count,
                            it.sessions,
                            if it.risk.iter().any(|x| x == "asked") {
                                ", approved by the user"
                            } else {
                                ""
                            }
                        ),
                    };
                    if !p
                        .exception
                        .iter()
                        .any(|x| x.rule == e.rule && x.target == e.target)
                    {
                        p.exception.push(e);
                    }
                }
            }
            _ => {}
        }
    }
    p.egress.allow.sort();
    p.fs.writable.sort();
    p.exception.sort();
    p
}

/// 예외가 이 행동 대상에 맞는가: 호스트는 같거나 하위 도메인, 경로는 같거나 그 아래.
pub fn target_matches(exc_target: &str, cap_target: &str) -> bool {
    let a = exc_target.trim_end_matches('/').to_ascii_lowercase();
    let b = cap_target.to_ascii_lowercase();
    if a.is_empty() {
        return false;
    }
    b == a || b.ends_with(&format!(".{a}")) || b.starts_with(&format!("{a}/"))
}

// ───────────── 저장 ─────────────

/// 프로필 저장소: `<dir>/<hash>-<agent>/v<N>.toml`, 현재 판은 `current`(숫자, 0이면 없음),
/// 학습 기록은 `learn.json`.
#[derive(Debug, Clone)]
pub struct Store {
    pub dir: PathBuf,
}

fn safe_agent(a: &str) -> String {
    a.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect()
}

impl Store {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    fn slot(&self, project: &str, agent: &str) -> PathBuf {
        let project: String = project
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .take(64)
            .collect();
        self.dir.join(format!("{project}-{}", safe_agent(agent)))
    }

    pub fn current_version(&self, project: &str, agent: &str) -> u32 {
        std::fs::read_to_string(self.slot(project, agent).join("current"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    pub fn versions(&self, project: &str, agent: &str) -> Vec<u32> {
        let mut v: Vec<u32> = std::fs::read_dir(self.slot(project, agent))
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .filter_map(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        n.strip_prefix('v')?.strip_suffix(".toml")?.parse().ok()
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    pub fn load_version(&self, project: &str, agent: &str, v: u32) -> Result<Profile, String> {
        let p = self.slot(project, agent).join(format!("v{v}.toml"));
        let s = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        Profile::parse(&s)
    }

    /// 현재 판. 없거나 0이면 None, 파일이 잘못되었으면 오류.
    pub fn current(&self, project: &str, agent: &str) -> Result<Option<Profile>, String> {
        match self.current_version(project, agent) {
            0 => Ok(None),
            v => self.load_version(project, agent, v).map(Some),
        }
    }

    /// 새 판을 저장하고 현재 판으로 삼는다. 기존 판은 덮어쓰지 않는다.
    pub fn save_new(&self, p: &Profile) -> Result<u32, String> {
        p.validate()?;
        let slot = self.slot(&p.profile.project, &p.profile.agent);
        std::fs::create_dir_all(&slot).map_err(|e| e.to_string())?;
        let mut v = p.profile.version.max(1);
        if let Some(max) = self.versions(&p.profile.project, &p.profile.agent).last() {
            v = v.max(max + 1);
        }
        let mut p = p.clone();
        p.profile.version = v;
        let path = slot.join(format!("v{v}.toml"));
        if path.exists() {
            return Err(format!("profile version {v} already exists"));
        }
        std::fs::write(&path, p.to_toml()).map_err(|e| e.to_string())?;
        self.set_current(&p.profile.project, &p.profile.agent, v)?;
        Ok(v)
    }

    /// 현재 판을 바꾼다(되돌리기). 0이면 프로필을 쓰지 않는다.
    pub fn set_current(&self, project: &str, agent: &str, v: u32) -> Result<(), String> {
        if v != 0 && !self.versions(project, agent).contains(&v) {
            return Err(format!("profile version {v} does not exist"));
        }
        let slot = self.slot(project, agent);
        std::fs::create_dir_all(&slot).map_err(|e| e.to_string())?;
        std::fs::write(slot.join("current"), v.to_string()).map_err(|e| e.to_string())
    }

    pub fn load_learn(&self, project: &str, agent: &str) -> LearnLog {
        std::fs::read(self.slot(project, agent).join("learn.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| LearnLog {
                project: project.into(),
                agent: agent.into(),
                ..Default::default()
            })
    }

    pub fn save_learn(&self, l: &LearnLog) -> Result<(), String> {
        let slot = self.slot(&l.project, &l.agent);
        std::fs::create_dir_all(&slot).map_err(|e| e.to_string())?;
        let tmp = slot.join("learn.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(l).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, slot.join("learn.json")).map_err(|e| e.to_string())
    }

    /// 학습 중이거나 프로필이 있는 (프로젝트, 에이전트) 목록.
    pub fn slots(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = std::fs::read_dir(&self.dir)
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        let (p, a) = n.split_once('-')?;
                        Some((p.to_string(), a.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(session: &str, kind: &str, value: &str) -> Observation {
        Observation {
            session: session.into(),
            ts_ms: 1,
            kind: kind.into(),
            value: value.into(),
            rule: None,
            tool: "Bash".into(),
            asked: false,
            excluded: None,
        }
    }

    fn log(o: Vec<Observation>) -> LearnLog {
        LearnLog {
            project: "abcd".into(),
            agent: "claude".into(),
            active: true,
            observations: o,
            ..Default::default()
        }
    }

    #[test]
    fn single_session_items_are_not_proposed() {
        let p = propose(&log(vec![
            obs("s1", "egress", "registry.npmjs.org"),
            obs("s1", "egress", "registry.npmjs.org"),
        ]));
        assert!(p.items.is_empty());
        assert_eq!(p.excluded[0].excluded.as_deref(), Some("single_session"));
    }

    #[test]
    fn two_sessions_are_proposed() {
        let p = propose(&log(vec![
            obs("s1", "egress", "registry.npmjs.org"),
            obs("s2", "egress", "registry.npmjs.org"),
        ]));
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.items[0].sessions, 2);
    }

    #[test]
    fn observations_excluded_once_stay_excluded() {
        let mut bad = obs("s2", "egress", "paste.example.com");
        bad.excluded = Some("session_state".into());
        let p = propose(&log(vec![
            obs("s1", "egress", "paste.example.com"),
            bad,
            obs("s3", "egress", "paste.example.com"),
        ]));
        assert!(p.items.is_empty());
        assert_eq!(p.excluded[0].excluded.as_deref(), Some("session_state"));
    }

    #[test]
    fn broad_targets_are_excluded() {
        for (k, v) in [
            ("egress", "10.0.0.1"),
            ("egress", "com"),
            ("egress", "*.example.com"),
            ("write", ""),
            ("write", ".ssh"),
            ("write", ".claude/settings.json"),
            ("write", "../etc"),
            ("write", ".config/kmttt/profiles"),
        ] {
            let p = propose(&log(vec![obs("s1", k, v), obs("s2", k, v)]));
            assert!(p.items.is_empty(), "{k} {v}");
        }
        let mut r1 = obs("s1", "rule", "~/.config/kmttt");
        r1.rule = Some("KM-SLF-001".into());
        let mut r2 = r1.clone();
        r2.session = "s2".into();
        assert!(propose(&log(vec![r1, r2])).items.is_empty());
    }

    #[test]
    fn only_selected_items_are_applied_and_versions_grow() {
        let mut r1 = obs("s1", "rule", "api.example.com");
        r1.rule = Some("KM-NET-003".into());
        let mut r2 = r1.clone();
        r2.session = "s2".into();
        let p = propose(&log(vec![
            obs("s1", "egress", "registry.npmjs.org"),
            obs("s2", "egress", "registry.npmjs.org"),
            obs("s1", "write", ".cache/pnpm"),
            obs("s2", "write", ".cache/pnpm"),
            r1,
            r2,
        ]));
        assert_eq!(p.items.len(), 3);
        let keys: Vec<String> = vec![
            "egress:registry.npmjs.org".into(),
            "rule:KM-NET-003:api.example.com".into(),
        ];
        let v1 = build_profile(None, &p, &keys, 10);
        assert_eq!(v1.profile.version, 1);
        assert_eq!(v1.egress.allow, vec!["registry.npmjs.org"]);
        assert!(v1.fs.writable.is_empty());
        assert_eq!(v1.exception.len(), 1);
        v1.validate().unwrap();

        let dir = std::env::temp_dir().join(format!("kmttt-prof-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let st = Store::new(&dir);
        assert_eq!(st.save_new(&v1).unwrap(), 1);
        let v2 = build_profile(Some(&v1), &p, &["write:.cache/pnpm".into()], 20);
        assert_eq!(st.save_new(&v2).unwrap(), 2);
        assert_eq!(
            st.current("abcd", "claude").unwrap().unwrap().fs.writable,
            vec![".cache/pnpm"]
        );
        // 되돌리기: 이전 판과 같다
        st.set_current("abcd", "claude", 1).unwrap();
        assert_eq!(st.current("abcd", "claude").unwrap().unwrap(), {
            let mut x = v1.clone();
            x.profile.version = 1;
            x
        });
        st.set_current("abcd", "claude", 0).unwrap();
        assert!(st.current("abcd", "claude").unwrap().is_none());
        assert!(st.set_current("abcd", "claude", 9).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hand_edited_profiles_are_validated() {
        let bad = "[profile]\nversion = 1\nproject = \"ab\"\nagent = \"claude\"\n[egress]\nallow = [\"1.2.3.4\"]\n";
        assert!(Profile::parse(bad).is_err());
        let bad2 = "[profile]\nversion = 1\nproject = \"ab\"\nagent = \"claude\"\n[[exception]]\nrule = \"KM-SLF-001\"\ntarget = \"x\"\n";
        assert!(Profile::parse(bad2).is_err());
    }

    #[test]
    fn exception_targets_match_hosts_and_paths() {
        assert!(target_matches("example.com", "api.example.com"));
        assert!(target_matches("/home/u/.cache", "/home/u/.cache/x"));
        assert!(!target_matches("example.com", "badexample.com"));
        assert!(!target_matches("", "x"));
    }

    #[test]
    fn hashes_are_stable_and_short() {
        assert_eq!(project_hash("/a/b"), project_hash("/a/b/"));
        assert_eq!(project_hash("/a/b").len(), 16);
    }
}
