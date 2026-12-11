//! 0.5초마다: 전면 프로세스 확인 → 에이전트 식별·상태 감지 → 자원 사용량 → 기록 비우기 → 승인 만료.

use crate::state::AgentRt;
use crate::Server;
use kmttt_detect::ProcView;
use kmttt_proto::*;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const RECENT: Duration = Duration::from_millis(1500);
/// 훅 신호를 받은 뒤 이 시간 동안은 화면 추정으로 덮어쓰지 않는다.
const HOOK_HOLD: Duration = Duration::from_secs(3);

struct FgInfo {
    pane: String,
    fg: Option<(u32, String, String)>,
    chain: Vec<ProcView>,
    usage: (f32, u64, u32),
}

fn expire_marks(server: &Arc<Server>) {
    let now = std::time::Instant::now();
    let mut changed: Vec<(String, kmttt_policy::flow::MarkChange)> = Vec::new();
    let panes: Vec<String> = if let Ok(mut st) = server.st.lock() {
        for (id, p) in st.panes.iter_mut() {
            for ch in p.marks.expire(now) {
                changed.push((id.clone(), ch));
            }
        }
        st.panes.keys().cloned().collect()
    } else {
        return;
    };
    for (pane, ch) in changed {
        server.emit(
            "policy.state",
            &pane,
            json!({"state": ch.state, "op": ch.op, "count": ch.count}),
        );
    }
    for p in panes {
        server.update_egress_lock(&p);
    }
}

fn check_hooks(server: &Arc<Server>) {
    let now = crate::hookwatch::check();
    let prev = server
        .st
        .lock()
        .map(|st| st.hooks.clone())
        .unwrap_or_default();
    for h in &now {
        if let Some(p) = prev.iter().find(|p| p.agent == h.agent) {
            if crate::hookwatch::degraded(&p.state, &h.state) {
                server.security_event(
                    Severity::Critical,
                    "integration.hook_missing",
                    "user",
                    "",
                    &format!("{} hooks changed: {} -> {}", h.agent, p.state, h.state),
                );
            }
        }
    }
    let mut changed = prev != now;
    // 계정 프로필 창은 그 프로필 폴더의 훅 등록을 다시 읽는다(시작 뒤 다시 설치한 경우).
    let accts: Vec<(String, String, String)> = server
        .st
        .lock()
        .map(|st| {
            st.panes
                .iter()
                .filter_map(|(id, p)| {
                    let (name, _) = p.account.as_ref()?;
                    Some((id.clone(), p.agent.as_ref()?.kind.clone(), name.clone()))
                })
                .collect()
        })
        .unwrap_or_default();
    let fresh: Vec<(String, String)> = accts
        .into_iter()
        .filter_map(|(id, kind, name)| {
            let a = crate::accounts::Account {
                name,
                agent: kind.clone(),
            };
            let d = crate::accounts::dir_of(&a)?;
            Some((id, crate::hookwatch::state_in_dir(&kind, &d).to_string()))
        })
        .collect();
    if let Ok(mut st) = server.st.lock() {
        st.hooks = now;
        for (id, state) in fresh {
            if let Some(acc) = st.panes.get_mut(&id).and_then(|p| p.account.as_mut()) {
                if acc.1 != state {
                    acc.1 = state;
                    changed = true;
                }
            }
        }
    }
    if changed {
        server.push_snapshot(true);
    }
}

/// 에이전트 설정 점검(기준값 비교, 위험 설정). 새로 생긴 변경·위험만 알린다.
pub fn check_posture(
    server: &Arc<Server>,
    accept: bool,
    by: &str,
) -> kmttt_policy::posture::Report {
    use kmttt_policy::posture;
    let roots: Vec<std::path::PathBuf> = server
        .st
        .lock()
        .map(|st| {
            let mut v: Vec<std::path::PathBuf> = st
                .panes
                .values()
                .filter(|p| p.agent.is_some())
                .filter_map(|p| p.project.as_ref().and_then(|h| st.proj_roots.get(h)))
                .map(std::path::PathBuf::from)
                .collect();
            v.sort();
            v.dedup();
            v
        })
        .unwrap_or_default();
    let loc = posture::Locations::from_env(roots);
    let r = posture::check(
        &loc,
        &posture::baseline_file(&kmttt_core::paths::config_dir()),
        crate::now_ms_pub(),
        accept,
    );
    let prev = server
        .st
        .lock()
        .ok()
        .and_then(|st| st.posture.clone())
        .unwrap_or_default();
    if accept {
        server.emit(
            "policy.posture",
            by,
            serde_json::json!({"op": "accept", "items": r.items}),
        );
    }
    let new_changes: Vec<&posture::Change> = r
        .changes
        .iter()
        .filter(|c| !prev.changes.contains(c))
        .collect();
    for c in new_changes.iter().take(10) {
        server.security_event(
            Severity::Notice,
            "config.changed",
            "user",
            &c.key,
            &format!(
                "agent configuration {}: {} (not in the accepted baseline)",
                c.op, c.key
            ),
        );
    }
    if new_changes.len() > 10 {
        server.security_event(
            Severity::Notice,
            "config.changed",
            "user",
            "",
            &format!(
                "{} more agent configuration changes",
                new_changes.len() - 10
            ),
        );
    }
    for f in r.findings.iter().filter(|f| !prev.findings.contains(f)) {
        server.security_event(
            if f.severity == "critical" {
                Severity::Critical
            } else {
                Severity::Notice
            },
            "config.risky_setting",
            "user",
            &f.file,
            &format!("{}: {}", f.id, f.note),
        );
    }
    let changed = prev.changes != r.changes || prev.findings != r.findings || prev.checked_ms == 0;
    if let Ok(mut st) = server.st.lock() {
        st.posture = Some(r.clone());
    }
    if changed {
        server.push_snapshot(true);
    }
    r
}

pub async fn run(server: Arc<Server>) {
    let mut tick: u64 = 0;
    let mut webhook_dropped_seen: u64 = 0;
    let mut iv = tokio::time::interval(Duration::from_millis(500));
    loop {
        iv.tick().await;
        tick += 1;
        detect(&server, tick.is_multiple_of(2));
        if tick.is_multiple_of(4) {
            flush_output(&server);
        }
        expire_approvals(&server);
        // 1분마다(시작 직후 한 번 포함) 에이전트 훅 등록 점검.
        if tick == 2 || tick.is_multiple_of(120) {
            check_hooks(&server);
        }
        // 30초마다 충돌 레이더(같은 저장소의 다른 작업 폴더가 같은 파일을 바꿨는지)
        if tick.is_multiple_of(60) && tick > 0 {
            let s = server.clone();
            tokio::task::spawn_blocking(move || crate::radar::scan(&s));
        }
        // 웹훅이 밀려 버린 기록이 있으면 5분마다 한 번 알린다.
        if tick.is_multiple_of(600) {
            let d = crate::export::dropped();
            if d > webhook_dropped_seen {
                server.security_event(
                    Severity::Notice,
                    "export.webhook_dropped",
                    "kmttt",
                    "",
                    &format!(
                        "{} records were not sent to the webhook (queue full)",
                        d - webhook_dropped_seen
                    ),
                );
                webhook_dropped_seen = d;
            }
        }
        // 5분마다(시작 직후 한 번 포함) 에이전트 설정 점검. 파일을 읽으므로 따로 돌린다.
        if tick == 4 || tick.is_multiple_of(600) {
            let s = server.clone();
            tokio::task::spawn_blocking(move || {
                check_posture(&s, false, "kmttt");
            });
        }
        // 30초마다 지난 세션 흐름 상태를 지우고 외부 접속 잠금을 맞춘다.
        if tick.is_multiple_of(60) {
            expire_marks(&server);
            server.flush_learn();
        }
        if tick.is_multiple_of(10) {
            server.flush_notify_audit(false);
        }
        // subreaper로 입양된 고아(pane에서 빠져나온 프로세스)의 좀비를 치운다.
        let reaped = kmttt_pty::reaper::reap_adopted();
        if reaped > 0 {
            tracing::debug!(reaped, "reaped adopted orphans");
        }
        if let Ok(mut l) = server.ledger.lock() {
            if let Some(l) = l.as_mut() {
                let _ = l.tick();
            }
        }
        server.push_snapshot(false);
        // 하루가 바뀌면 "오늘 차단" 수를 0으로(대략 UTC 기준).
        if tick.is_multiple_of(7200) {
            if let Ok(mut st) = server.st.lock() {
                st.blocked_today = 0;
                st.would_block_today = 0;
            }
        }
    }
}

fn detect(server: &Arc<Server>, refresh_procs: bool) {
    // 1. pane 루트 PID와 전면 프로세스 그룹 힌트
    let roots: Vec<(String, u32, Option<u32>)> = match server.st.lock() {
        Ok(st) => st
            .panes
            .values()
            .filter_map(|p| {
                p.pid.map(|pid| {
                    (
                        p.id.clone(),
                        pid,
                        p.pty.as_ref().and_then(|t| t.foreground_pgid()),
                    )
                })
            })
            .collect(),
        Err(_) => return,
    };
    // 2. 프로세스 표에서 전면 프로세스·체인·사용량
    let infos: Vec<FgInfo> = {
        let Ok(mut procs) = server.procs.lock() else {
            return;
        };
        if refresh_procs || procs.procs.is_empty() {
            procs.refresh();
        }
        roots
            .iter()
            .map(|(pane, root, pg)| {
                let fg = procs.foreground(*root, *pg).cloned();
                let chain = fg
                    .as_ref()
                    .map(|f| {
                        procs
                            .chain(f.pid, *root)
                            .iter()
                            .map(|e| ProcView {
                                name: e.name.clone(),
                                cmdline: e.cmdline.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                FgInfo {
                    pane: pane.clone(),
                    fg: fg.map(|f| (f.pid, f.name, f.cmdline)),
                    chain,
                    usage: procs.usage(*root),
                }
            })
            .collect()
    };
    // 3. 식별·분류
    let mut changes: Vec<(String, Option<String>, AgentState, AgentState, String)> = Vec::new();
    let mut toasts: Vec<(String, String)> = Vec::new();
    {
        let Ok(detector) = server.detector.read() else {
            return;
        };
        let Ok(mut st) = server.st.lock() else { return };
        let visible = st.visible_panes();
        let attached = st.any_attached();
        let lang = server.lang();
        for info in infos {
            let Some(p) = st.panes.get_mut(&info.pane) else {
                continue;
            };
            p.usage = info.usage;
            p.fg_chain = info.chain.iter().map(|c| c.name.clone()).collect();
            p.fg = info.fg;
            let identified = detector
                .identify(&info.chain)
                .map(|(m, why)| (m.kind.clone(), why));
            let Some((kind, why)) = identified else {
                if p.agent.take().is_some() {
                    changes.push((
                        p.id.clone(),
                        None,
                        AgentState::Unknown,
                        AgentState::Unknown,
                        "agent exited".into(),
                    ));
                }
                continue;
            };
            let recent = p.last_output.is_some_and(|t| t.elapsed() < RECENT);
            let tail = p.screen.tail_lines(40);
            let c = detector.classify(&kind, &tail, recent);
            // 프로그램이 OSC 7501로 직접 알린 상태가 화면 추정보다 앞선다(30분 안의 보고만).
            let osc = p
                .screen
                .program_status()
                .filter(|(_, age)| *age < Duration::from_secs(1800))
                .map(|(s, _)| s.clone());
            let is_visible = attached && visible.contains(&p.id);
            let hooked_hold = p.hook_at.is_some_and(|t| t.elapsed() < HOOK_HOLD);
            let agent = p.agent.get_or_insert_with(|| AgentRt {
                kind: kind.clone(),
                state: AgentState::Unknown,
                since_ms: now_ms(),
                evidence: String::new(),
                hooked: false,
                was_working: false,
            });
            if agent.kind != kind {
                agent.kind = kind.clone();
                agent.hooked = false;
            }
            if hooked_hold {
                continue;
            }
            let prev = agent.state;
            let mut next = c.state;
            let mut evidence = c.evidence.clone();
            if let Some(o) = &osc {
                let mapped = match o.state.as_str() {
                    "working" => Some(AgentState::Working),
                    "blocked" | "error" => Some(AgentState::Blocked),
                    "done" => Some(AgentState::Done),
                    "idle" => Some(AgentState::Idle),
                    _ => None,
                };
                if let Some(m) = mapped {
                    next = m;
                    evidence = format!(
                        "osc7501 {}{}",
                        o.state,
                        o.kind
                            .as_deref()
                            .map(|k| format!(" ({k})"))
                            .unwrap_or_default()
                    );
                }
            }
            // done: 백그라운드에서 일하다 조용해졌고 아직 보지 않음
            if next == AgentState::Idle
                && (agent.was_working || prev == AgentState::Done)
                && !is_visible
            {
                next = AgentState::Done;
            }
            if prev == AgentState::Done
                && is_visible
                && next != AgentState::Working
                && next != AgentState::Blocked
            {
                next = AgentState::Idle;
            }
            agent.evidence = format!("{why}; {evidence}");
            if next == AgentState::Working {
                agent.was_working = true;
            } else if next == AgentState::Idle {
                agent.was_working = false;
            }
            if next != prev {
                agent.state = next;
                agent.since_ms = now_ms();
                changes.push((
                    p.id.clone(),
                    Some(kind.clone()),
                    prev,
                    next,
                    agent.evidence.clone(),
                ));
                let name = p.alias.clone().unwrap_or_else(|| kind.clone());
                if !is_visible {
                    match next {
                        AgentState::Done => toasts.push((
                            p.id.clone(),
                            format!(
                                "✓ {} {name}: {}",
                                p.id,
                                kmttt_core::i18n::t(&lang, "toast.done")
                            ),
                        )),
                        AgentState::Blocked => toasts.push((
                            p.id.clone(),
                            format!(
                                "▲ {} {name}: {}",
                                p.id,
                                kmttt_core::i18n::t(&lang, "toast.blocked")
                            ),
                        )),
                        _ => {}
                    }
                }
            }
        }
    }
    let delay = server
        .cfg
        .read()
        .map(|c| c.ui.toast.delay_seconds)
        .unwrap_or(0);
    for (pane, kind, prev, next, evidence) in changes {
        server.emit(
            "agent.state",
            &pane,
            json!({"pane": pane, "agent": kind, "from": prev.as_str(), "to": next.as_str(), "evidence": evidence}),
        );
    }
    for (pane, text) in toasts {
        if delay == 0 {
            server.toast(&text, "info", Some(&pane));
        } else {
            let s = server.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(delay)).await;
                s.toast(&text, "info", Some(&pane));
            });
        }
    }
}

/// 모아 둔 pane 출력을 기록한다. full이면 (마스킹될) 텍스트까지, 아니면 바이트 수만.
fn flush_output(server: &Arc<Server>) {
    let full = server
        .ledger
        .lock()
        .ok()
        .and_then(|l| l.as_ref().map(|l| l.level() == kmttt_ledger::Level::Full))
        .unwrap_or(false);
    let acc: Vec<(String, (u64, String))> = match server.st.lock() {
        Ok(mut st) => st.out_acc.drain().collect(),
        Err(_) => return,
    };
    for (pane, (bytes, text)) in acc {
        if full {
            server.emit("pane.output", &pane, json!({"bytes": bytes, "text": text}));
        } else {
            server.emit(
                "pane.output",
                &pane,
                json!({"bytes": bytes, "lines": text.matches('\n').count()}),
            );
        }
    }
}

fn expire_approvals(server: &Arc<Server>) {
    let now = now_ms();
    let expired: Vec<Approval> = match server.st.lock() {
        Ok(mut st) => {
            let mut out = Vec::new();
            st.approvals.retain_mut(|a| {
                if a.info.expires_ms <= now {
                    if let Some(tx) = a.tx.take() {
                        let _ = tx.send(false);
                    }
                    out.push(a.info.clone());
                    false
                } else {
                    true
                }
            });
            out
        }
        Err(_) => return,
    };
    if !expired.is_empty() {
        for a in expired {
            server.emit(
                "approval.expired",
                &a.caller,
                serde_json::to_value(&a).unwrap_or_default(),
            );
        }
        server.push_snapshot(true);
    }
}
