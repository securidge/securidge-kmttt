//! 판정 기록 내보내기: OCSF 형식 파일(JSON Lines)과 웹훅. 둘 다 기본 꺼짐.
//!
//! - 내보내는 것: 보안 이벤트, 행동 정책 판정(룰에 맞았거나 차단·승인 요청인 것), 송신 잠금 차단,
//!   프로필·설정 기준값 변경.
//! - 마스킹: 이벤트는 이미 마스킹 필터를 거친 것이다. 그래도 명령 요약·원문, 보안 이벤트의 설명 같은
//!   자유 텍스트는 내보내지 않고, 룰 번호·행동 분류·판정·입력 해시·이벤트 종류만 보낸다.
//! - 웹훅은 https만 받는다. `KMTTT_WEBHOOK_SECRET`이 있으면 본문의 HMAC-SHA256을
//!   `X-KMttt-Signature: sha256=<hex>` 머리글로 붙인다.
//! - 형식: OCSF 1.5.0 Detection Finding(class_uid 2004). 스키마 검사 도구로 검증한 것은 아니다.

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Mutex, RwLock};

use kmttt_core::filter::CoreEvent;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const OCSF_VERSION: &str = "1.5.0";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportConfig {
    pub ocsf_file: Option<PathBuf>,
    pub webhook_url: Option<String>,
}

struct Exporter {
    cfg: ExportConfig,
    file: Option<Mutex<std::fs::File>>,
    hook: Option<SyncSender<Vec<u8>>>,
}

static EXPORTER: RwLock<Option<Exporter>> = RwLock::new(None);
static DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 웹훅 주소 검사: https만, 사용자 정보(아이디:비밀번호@) 없음.
pub fn webhook_ok(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or("webhook_url must start with https://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err("webhook_url has no host".into());
    }
    if host.contains('@') {
        return Err("webhook_url must not contain credentials".into());
    }
    Ok(())
}

/// 설정을 바꾼다. 같으면 그대로 둔다. 잘못된 웹훅 주소는 끄고 사유를 돌려준다.
pub fn configure(cfg: ExportConfig) -> Option<String> {
    let mut warn = None;
    let mut cfg = cfg;
    if let Some(u) = &cfg.webhook_url {
        if let Err(e) = webhook_ok(u) {
            warn = Some(e);
            cfg.webhook_url = None;
        }
    }
    if let Ok(g) = EXPORTER.read() {
        if g.as_ref().map(|e| &e.cfg) == Some(&cfg) {
            return warn;
        }
    }
    let file = cfg.ocsf_file.as_ref().and_then(|p| {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .map_err(|e| tracing::warn!("ocsf export file: {e}"))
            .ok()
            .map(Mutex::new)
    });
    let hook = cfg.webhook_url.clone().map(|url| {
        let (tx, rx) = sync_channel::<Vec<u8>>(1000);
        std::thread::Builder::new()
            .name("kmttt-webhook".into())
            .spawn(move || {
                let agent = ureq::Agent::config_builder()
                    .timeout_global(Some(std::time::Duration::from_secs(5)))
                    .build()
                    .new_agent();
                let secret = std::env::var("KMTTT_WEBHOOK_SECRET").ok();
                while let Ok(body) = rx.recv() {
                    let mut req = agent
                        .post(&url)
                        .header("Content-Type", "application/json")
                        .header("User-Agent", "kmttt-export");
                    if let Some(s) = &secret {
                        req = req.header(
                            "X-KMttt-Signature",
                            format!("sha256={}", hmac_sha256(s.as_bytes(), &body)),
                        );
                    }
                    if let Err(e) = req.send(&body[..]) {
                        tracing::warn!("webhook export failed: {e}");
                    }
                }
            })
            .ok();
        tx
    });
    if let Ok(mut g) = EXPORTER.write() {
        *g = if cfg.ocsf_file.is_none() && cfg.webhook_url.is_none() {
            None
        } else {
            Some(Exporter { cfg, file, hook })
        };
    }
    warn
}

pub fn dropped() -> u64 {
    DROPPED.load(std::sync::atomic::Ordering::Relaxed)
}

/// 이벤트 하나를 내보낸다(켜져 있고 대상 종류일 때만).
pub fn export(ev: &CoreEvent) {
    let Ok(g) = EXPORTER.read() else { return };
    let Some(x) = g.as_ref() else { return };
    let Some(o) = to_ocsf(ev) else { return };
    let line = serde_json::to_vec(&o).unwrap_or_default();
    if let Some(f) = &x.file {
        if let Ok(mut f) = f.lock() {
            let _ = f.write_all(&line);
            let _ = f.write_all(b"\n");
        }
    }
    if let Some(tx) = &x.hook {
        if let Err(TrySendError::Full(_)) = tx.try_send(line) {
            DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> String {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let inner = Sha256::new()
        .chain_update(ipad)
        .chain_update(msg)
        .finalize();
    Sha256::new()
        .chain_update(opad)
        .chain_update(inner)
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn severity_id(s: &str) -> u8 {
    match s {
        "critical" => 5,
        "notice" | "warning" => 3,
        "info" => 1,
        _ => 0,
    }
}

fn base(ev: &CoreEvent, title: &str, sev: u8, uid: String, types: Vec<&str>) -> Value {
    json!({
        "class_uid": 2004,
        "class_name": "Detection Finding",
        "category_uid": 2,
        "category_name": "Findings",
        "activity_id": 1,
        "activity_name": "Create",
        "type_uid": 200401,
        "severity_id": sev,
        "status_id": 1,
        "time": ev.ts_ms,
        "message": title,
        "metadata": {
            "version": OCSF_VERSION,
            "product": {"name": "Securidge KMttt", "vendor_name": "Securidge", "version": kmttt_core::VERSION},
            "log_name": ev.kind,
        },
        "finding_info": {"uid": uid, "title": title, "types": types},
        "actor": {"app_name": ev.source},
    })
}

/// KMttt 이벤트 → OCSF Detection Finding. 내보내지 않는 종류면 None.
pub fn to_ocsf(ev: &CoreEvent) -> Option<Value> {
    let d = &ev.data;
    let uid = format!(
        "{}-{}",
        ev.ts_ms,
        kmttt_redact::fingerprint(&format!("{}{}", ev.kind, d))
    );
    match ev.kind.as_str() {
        "security.event" => {
            let kind = d.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let sev = d.get("severity").and_then(|v| v.as_str()).unwrap_or("");
            let mut o = base(
                ev,
                kind,
                severity_id(sev),
                uid,
                vec!["kmttt.security", kind],
            );
            o["unmapped"] = json!({
                "kmttt_kind": kind,
                "caller": d.get("caller"),
                "target": d.get("target"),
            });
            Some(o)
        }
        "policy.verdict" => {
            let rules = d.get("rules").cloned().unwrap_or(json!([]));
            let decision = d.get("decision").and_then(|v| v.as_str()).unwrap_or("");
            let would = d
                .get("would_block")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let has_rules = rules.as_array().is_some_and(|a| !a.is_empty());
            if !has_rules && decision == "allow" && !would {
                return None;
            }
            let sev = if decision == "deny" {
                4
            } else if would || decision == "ask" {
                3
            } else {
                2
            };
            let title = format!(
                "tool call {decision}{}",
                if would { " (would block)" } else { "" }
            );
            let mut o = base(ev, &title, sev, uid, vec!["kmttt.action_policy"]);
            o["disposition_id"] = json!(match decision {
                "deny" => 2,
                "allow" => 1,
                _ => 99,
            });
            // 자유 텍스트(명령 요약)는 보내지 않는다.
            o["unmapped"] = json!({
                "pane": ev.source,
                "agent": d.get("agent"),
                "tool": d.get("tool"),
                "phase": d.get("phase"),
                "decision": decision,
                "decided_by": d.get("decided_by"),
                "would_block": would,
                "score": d.get("score"),
                "rules": rules.as_array().map(|a| a.iter().filter_map(|r| r.get("id").cloned()).collect::<Vec<_>>()),
                "capabilities": d.get("capabilities").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|c| c.get("id").cloned()).collect::<Vec<_>>()),
                "flows": d.get("flows"),
                "input_sha256": d.get("input_sha256"),
            });
            Some(o)
        }
        "policy.egress"
        | "policy.profile"
        | "policy.posture"
        | "policy.mode"
        | "policy.pack_invalid" => {
            let mut o = base(ev, &ev.kind, 2, uid, vec![ev.kind.as_str()]);
            o["unmapped"] = d.clone();
            Some(o)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, data: Value) -> CoreEvent {
        CoreEvent {
            ts_ms: 1,
            kind: kind.into(),
            source: "w1:p1".into(),
            data,
            tags: vec![],
        }
    }

    #[test]
    fn webhook_must_be_https_without_credentials() {
        assert!(webhook_ok("https://siem.example.com/in").is_ok());
        assert!(webhook_ok("http://siem.example.com/in").is_err());
        assert!(webhook_ok("https://user:pw@siem.example.com/in").is_err());
        assert!(webhook_ok("https:///x").is_err());
    }

    #[test]
    fn verdicts_map_without_free_text() {
        let o = to_ocsf(&ev(
            "policy.verdict",
            json!({"decision":"deny","summary":"cat ~/.ssh/id_rsa","rules":[{"id":"KM-FS-003"}],"capabilities":[{"id":"fs.touch.secret","target":"/home/u/.ssh/id_rsa"}],"input_sha256":"ab"}),
        ))
        .unwrap();
        assert_eq!(o["class_uid"], 2004);
        assert_eq!(o["type_uid"], 200401);
        assert_eq!(o["severity_id"], 4);
        let s = o.to_string();
        assert!(!s.contains("id_rsa"), "{s}");
        assert!(s.contains("KM-FS-003"));
        // 아무 룰도 없는 허용은 내보내지 않는다
        assert!(to_ocsf(&ev(
            "policy.verdict",
            json!({"decision":"allow","rules":[]})
        ))
        .is_none());
        assert!(to_ocsf(&ev("pane.output", json!({}))).is_none());
    }

    #[test]
    fn hmac_matches_rfc4231_case_2() {
        assert_eq!(
            hmac_sha256(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }
}
