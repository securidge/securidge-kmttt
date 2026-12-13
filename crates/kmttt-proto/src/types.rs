//! 서버와 클라이언트가 주고받는 데이터 구조.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 에이전트 생명주기 상태 다섯 가지.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentState {
    /// 일하는 중
    Working,
    /// 입력·승인·결정을 기다림
    Blocked,
    /// 백그라운드에서 끝났고 아직 보지 않음
    Done,
    /// 준비됨, 이미 봤음
    Idle,
    /// 에이전트는 맞지만 상태를 확신할 수 없음
    #[default]
    Unknown,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentState::Working => "working",
            AgentState::Blocked => "blocked",
            AgentState::Done => "done",
            AgentState::Idle => "idle",
            AgentState::Unknown => "unknown",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "working" => AgentState::Working,
            "blocked" => AgentState::Blocked,
            "done" => AgentState::Done,
            "idle" => AgentState::Idle,
            "unknown" => AgentState::Unknown,
            _ => return None,
        })
    }
    /// 관제 화면 정렬 우선순위(작을수록 위).
    pub fn priority(self) -> u8 {
        match self {
            AgentState::Blocked => 0,
            AgentState::Done => 1,
            AgentState::Working => 2,
            AgentState::Unknown => 3,
            AgentState::Idle => 4,
        }
    }
    /// 색이 없는 터미널에서도 구분되도록 상태마다 기호를 둔다.
    pub fn icon(self) -> &'static str {
        match self {
            AgentState::Working => "●",
            AgentState::Blocked => "▲",
            AgentState::Done => "✓",
            AgentState::Idle => "○",
            AgentState::Unknown => "?",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AgentInfo {
    /// 에이전트 종류(claude, codex, opencode …)
    pub kind: String,
    /// 사용자가 붙인 별칭(reviewer 등)
    pub name: Option<String>,
    pub state: AgentState,
    /// 현재 상태가 시작된 시각(UNIX ms)
    pub since_ms: i64,
    /// 상태 판단 근거 한 줄
    pub evidence: String,
    /// 훅으로 직접 신호를 보내는지(아니면 화면 관찰 전용)
    pub hooked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitDir {
    /// 좌우로 나눔(오른쪽에 새 pane)
    Right,
    /// 위아래로 나눔(아래에 새 pane)
    Down,
}

/// 탭 하나의 pane 배치 트리.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LayoutNode {
    Leaf {
        pane: String,
    },
    Split {
        dir: SplitDir,
        ratio: f32,
        a: Box<LayoutNode>,
        b: Box<LayoutNode>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PaneInfo {
    pub id: String,
    pub workspace: String,
    pub tab: String,
    pub cwd: String,
    pub command: String,
    pub title: String,
    pub pid: Option<u32>,
    pub cols: u16,
    pub rows: u16,
    pub exited: Option<i32>,
    pub agent: Option<AgentInfo>,
    /// 격리 프로필 이름(none, restricted, container, wsl)
    pub sandbox: String,
    /// 실제 격리 강도(none, medium, high)
    pub sandbox_strength: String,
    pub cpu: f32,
    pub mem_bytes: u64,
    pub procs: u32,
    /// 마지막 출력 한 줄(마스킹 적용)
    pub last_line: String,
    /// 이 pane의 정책 차단 건수
    pub blocked_calls: u32,
    /// 보호 수준(에이전트 창만). 실제로 강제되는 것보다 강하게 표시하지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<Protection>,
    /// 지금 켜진 세션 흐름 상태(secret_read 등)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow_states: Vec<String>,
    /// 외부 접속 잠금 중
    #[serde(default)]
    pub egress_locked: bool,
    /// 이 창에 적용된 프로젝트 프로필의 판(없으면 None)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_profile: Option<u32>,
    /// 이 창의 프로젝트를 학습 중
    #[serde(default)]
    pub learning: bool,
    /// 이 창 에이전트의 계정 프로필 이름(기본 계정이면 None)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// 프로그램이 OSC 7501로 알린 상태(state, id, kind, progress, app, title, msg)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_status: Option<serde_json::Value>,
    /// 이 창의 에이전트가 쓰는 로컬 모델 서버(클라우드면 None)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<LocalBackend>,
}

/// 에이전트 창이 연결된 로컬 모델 서버(127.0.0.1의 OpenAI·Anthropic 호환 API).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalBackend {
    /// 예: http://127.0.0.1:11434
    pub url: String,
    pub model: String,
    /// 서버 이름 추정(ollama, lmstudio, local). 표시에만 쓴다.
    pub server: String,
}

/// 창 하나의 보호 수준과 점검표.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Protection {
    /// full, partial, none
    pub level: String,
    pub checks: Vec<ProtectionCheck>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ProtectionCheck {
    /// hook, rules, action_policy, isolation_files, isolation_network, ledger
    pub id: String,
    pub ok: bool,
    /// 상태를 설명하는 고정 코드(예: observe, fail_open, observe_only, windows_restricted)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TabInfo {
    pub id: String,
    pub label: String,
    pub layout: LayoutNode,
    pub focus: String,
    pub zoomed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorktreeInfo {
    pub repo: String,
    pub branch: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceInfo {
    pub id: String,
    pub label: String,
    pub cwd: String,
    pub worktree: Option<WorktreeInfo>,
    pub tabs: Vec<TabInfo>,
    pub focus_tab: String,
}

/// 세션 전체(레이아웃 + pane) 스냅숏.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SessionSnapshot {
    pub session: String,
    pub workspaces: Vec<WorkspaceInfo>,
    pub panes: Vec<PaneInfo>,
    pub focus_workspace: String,
}

impl SessionSnapshot {
    pub fn pane(&self, id: &str) -> Option<&PaneInfo> {
        self.panes.iter().find(|p| p.id == id)
    }
    pub fn workspace(&self, id: &str) -> Option<&WorkspaceInfo> {
        self.workspaces.iter().find(|w| w.id == id)
    }
    /// 현재 화면에 보여야 할 탭.
    pub fn focused_tab(&self) -> Option<&TabInfo> {
        let ws = self.workspace(&self.focus_workspace)?;
        ws.tabs.iter().find(|t| t.id == ws.focus_tab)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Notice,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Notice => "notice",
            Severity::Critical => "critical",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Severity::Info => "i",
            Severity::Notice => "!",
            Severity::Critical => "‼",
        }
    }
}

/// 관제 화면의 보안 이벤트 한 건.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecurityEvent {
    pub id: u64,
    pub ts_ms: i64,
    pub severity: Severity,
    /// policy.deny, secret.detected, injection.suspect, sandbox.egress_denied, plugin.capability …
    pub kind: String,
    pub caller: String,
    pub target: String,
    pub detail: String,
}

/// 승인 대기열 항목.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Approval {
    pub id: u64,
    pub ts_ms: i64,
    pub expires_ms: i64,
    pub caller: String,
    pub action: String,
    pub target: String,
    /// 무엇을 하려는지 사람이 읽을 수 있는 설명(마스킹 적용)
    pub detail: String,
    /// "이 세션 동안 허용"을 고를 수 있는 요청인가(창 사이 동작만, 도구 호출은 아님)
    #[serde(default)]
    pub session_ok: bool,
    /// 행동 정책이 본 내용(도구 호출 승인일 때만). 승인 화면에 근거로 보여 준다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<ApprovalPolicy>,
}

/// 승인 요청에 붙는 행동 정책 근거.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ApprovalPolicy {
    /// 분류된 행동(capability id)
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// 일치한 규칙 id
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub score: u32,
    #[serde(default)]
    pub threshold: u32,
    /// 일치한 세션 흐름 규칙 id
    #[serde(default)]
    pub flows: Vec<String>,
    /// 이 창의 현재 세션 상태
    #[serde(default)]
    pub states: Vec<String>,
    /// 판정을 정한 단계(guard, builtin, tool_rule, pack, flow, default, fallback)
    #[serde(default)]
    pub decided_by: String,
}

/// 에이전트 간 메시지 흐름 한 건.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Flow {
    pub ts_ms: i64,
    pub from: String,
    pub to: String,
    pub action: String,
    /// allow, deny, ask→allow, ask→deny
    pub decision: String,
}

/// 훅으로 들어온 도구 호출 한 건.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub ts_ms: i64,
    pub pane: String,
    pub agent: String,
    pub tool: String,
    pub summary: String,
    pub decision: String,
    /// 행동 정책 분류(예: fs.touch.secret)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    /// 룰 팩 점수 합
    #[serde(default)]
    pub score: u32,
    /// 맞은 룰 id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    /// 관찰 모드에서 강제였다면 막혔을 호출("차단 예정")
    #[serde(default)]
    pub would_block: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct IntegrityStatus {
    pub ok: bool,
    pub level: String,
    pub records: u64,
    pub last_checkpoint_ms: Option<i64>,
    pub key_fingerprint: String,
    pub detail: String,
}

/// 관제 화면 한 장에 필요한 모든 것.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ControlSnapshot {
    pub machine: String,
    pub session: String,
    pub ts_ms: i64,
    pub panes: Vec<PaneInfo>,
    pub approvals: Vec<Approval>,
    pub events: Vec<SecurityEvent>,
    pub flows: Vec<Flow>,
    pub tools: Vec<ToolCall>,
    pub integrity: IntegrityStatus,
    pub blocked_today: u64,
    pub version: String,
    /// 관찰 모드에서 "차단 예정"이었던 호출 수(오늘)
    #[serde(default)]
    pub would_block_today: u64,
    /// 행동 정책 엔진 상태
    #[serde(default)]
    pub action_policy: ActionPolicyStatus,
    /// 에이전트 훅 등록 상태(1분마다 점검)
    #[serde(default)]
    pub hooks: Vec<AgentHookStatus>,
    /// 에이전트 설정 상태 점검(기준값 대비 변경, 위험 설정). 아직 점검 전이면 null.
    #[serde(default)]
    pub posture: serde_json::Value,
    /// 충돌 레이더: 같은 파일을 바꾼 작업 폴더·창
    #[serde(default)]
    pub conflicts: serde_json::Value,
}

/// 에이전트 하나의 KMttt 훅 등록 상태.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AgentHookStatus {
    /// claude, codex
    pub agent: String,
    /// ok, fail_open(Claude: 훅 실패 시 도구 실행), partial, missing, absent(에이전트 설정 없음), invalid
    pub state: String,
}

/// 행동 정책 엔진 설정 요약(화면 표시용).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ActionPolicyStatus {
    /// observe, enforce, off
    pub mode: String,
    pub strictness: u8,
    pub threshold: u32,
    /// 평가하는 룰 수(엄격도 이하)
    pub rules_active: u32,
    /// 그중 강제 모드 룰 수
    pub rules_enforce: u32,
    pub user_packs: u32,
    /// 읽지 못한 사용자 팩 수
    pub pack_errors: u32,
}

/// 이벤트 구독으로 오는 알림 한 건.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventMsg {
    pub kind: String,
    pub ts_ms: i64,
    pub data: Value,
}

/// 서버 상태 요약(`kmttt status`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServerStatus {
    pub version: String,
    pub session: String,
    pub pid: u32,
    pub uptime_secs: u64,
    pub panes: usize,
    pub clients: usize,
    pub protocol: u32,
}

/// 프로토콜 버전. 호환되지 않는 변경 때만 올린다.
pub const PROTOCOL_VERSION: u32 = 1;

/// 현재 시각(UNIX ms).
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
