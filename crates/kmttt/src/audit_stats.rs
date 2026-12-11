//! `kmttt audit stats`: 감사 로그의 행동 정책 판정 기록(policy.verdict)을 집계한다.
//! 기록 본문의 요약·해시는 출력하지 않는다(건수와 이름만).

use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn collect(records: &[Value], since_ms: Option<i64>) -> Value {
    let mut total = 0u64;
    let mut decision: BTreeMap<String, u64> = BTreeMap::new();
    let mut decided_by: BTreeMap<String, u64> = BTreeMap::new();
    let mut rules: BTreeMap<String, u64> = BTreeMap::new();
    let mut flows: BTreeMap<String, u64> = BTreeMap::new();
    let mut caps: BTreeMap<String, u64> = BTreeMap::new();
    let mut parse: BTreeMap<String, u64> = BTreeMap::new();
    let mut agents: BTreeMap<String, u64> = BTreeMap::new();
    let mut would_block = 0u64;
    let mut injection = 0u64;
    let mut eval: Vec<u64> = Vec::new();
    let mut first: Option<i64> = None;
    let mut last: Option<i64> = None;
    for r in records {
        if r["kind"] != "policy.verdict" {
            continue;
        }
        let ts = r["ts_ms"].as_i64().unwrap_or(0);
        if since_ms.is_some_and(|s| ts < s) {
            continue;
        }
        let d = &r["data"];
        if d.get("enc").is_some() {
            // 복호화 키가 없으면 셀 수 없다.
            continue;
        }
        if d["phase"] == "post" {
            if d["injection"].is_array() {
                injection += 1;
            }
            continue;
        }
        total += 1;
        first = Some(first.map_or(ts, |f: i64| f.min(ts)));
        last = Some(last.map_or(ts, |l: i64| l.max(ts)));
        *decision
            .entry(d["outcome"].as_str().unwrap_or("unknown").to_string())
            .or_default() += 1;
        *decided_by
            .entry(d["decided_by"].as_str().unwrap_or("unknown").to_string())
            .or_default() += 1;
        *agents
            .entry(d["agent"].as_str().unwrap_or("unknown").to_string())
            .or_default() += 1;
        if let Some(p) = d["parse"].as_str() {
            *parse.entry(p.to_string()).or_default() += 1;
        }
        if d["would_block"] == true && !d["outcome"].as_str().unwrap_or("").ends_with("deny") {
            would_block += 1;
        }
        for x in d["rules"].as_array().into_iter().flatten() {
            if let Some(id) = x["id"].as_str() {
                *rules.entry(id.to_string()).or_default() += 1;
            }
        }
        for x in d["flows"].as_array().into_iter().flatten() {
            if let Some(id) = x["id"].as_str() {
                *flows.entry(id.to_string()).or_default() += 1;
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for x in d["capabilities"].as_array().into_iter().flatten() {
            if let Some(id) = x["id"].as_str() {
                if seen.insert(id.to_string()) {
                    *caps.entry(id.to_string()).or_default() += 1;
                }
            }
        }
        if let Some(ms) = d["eval_ms"].as_u64() {
            eval.push(ms);
        }
    }
    eval.sort_unstable();
    let pct = |p: f64| -> Option<u64> {
        if eval.is_empty() {
            None
        } else {
            let i = ((eval.len() as f64 - 1.0) * p).round() as usize;
            Some(eval[i.min(eval.len() - 1)])
        }
    };
    json!({
        "calls": total,
        "first_ms": first,
        "last_ms": last,
        "would_block": would_block,
        "injection_warnings": injection,
        "decision": decision,
        "decided_by": decided_by,
        "agents": agents,
        "parse": parse,
        "rules": rules,
        "flows": flows,
        "capabilities": caps,
        "eval_ms": {"p50": pct(0.5), "p95": pct(0.95), "max": eval.last()},
    })
}

pub fn table(v: &Value) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "action policy verdicts: {} calls, {} would block (observe mode), {} injection warnings\n",
        v["calls"], v["would_block"], v["injection_warnings"]
    ));
    out.push_str(&format!(
        "evaluation time ms: p50 {} · p95 {} · max {}\n",
        v["eval_ms"]["p50"], v["eval_ms"]["p95"], v["eval_ms"]["max"]
    ));
    for (title, key) in [
        ("decision", "decision"),
        ("decided by", "decided_by"),
        ("agent", "agents"),
        ("command parse", "parse"),
        ("rules", "rules"),
        ("session flows", "flows"),
        ("actions", "capabilities"),
    ] {
        let Some(m) = v[key].as_object() else {
            continue;
        };
        if m.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{title}\n"));
        let mut rows: Vec<(&String, u64)> = m
            .iter()
            .map(|(k, n)| (k, n.as_u64().unwrap_or(0)))
            .collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        for (k, n) in rows {
            out.push_str(&format!("  {n:>7}  {k}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_pre_verdicts_and_skips_others() {
        let recs = vec![
            json!({"kind": "policy.verdict", "ts_ms": 10, "data": {"phase": "pre", "agent": "claude", "outcome": "allow", "decided_by": "pack", "would_block": true, "parse": "ok", "rules": [{"id": "KM-FS-001"}], "capabilities": [{"id": "fs.delete.broad"}, {"id": "fs.delete.broad"}], "eval_ms": 1}}),
            json!({"kind": "policy.verdict", "ts_ms": 20, "data": {"phase": "pre", "agent": "codex", "outcome": "deny", "decided_by": "guard", "would_block": true, "eval_ms": 3}}),
            json!({"kind": "policy.verdict", "ts_ms": 30, "data": {"phase": "post", "injection": ["x"]}}),
            json!({"kind": "hook.tool", "ts_ms": 40, "data": {}}),
            json!({"kind": "policy.verdict", "ts_ms": 50, "data": {"enc": "zzz"}}),
        ];
        let v = collect(&recs, None);
        assert_eq!(v["calls"], 2);
        assert_eq!(v["would_block"], 1);
        assert_eq!(v["injection_warnings"], 1);
        assert_eq!(v["rules"]["KM-FS-001"], 1);
        assert_eq!(v["capabilities"]["fs.delete.broad"], 1);
        assert_eq!(v["eval_ms"]["max"], 3);
        assert!(table(&v).contains("KM-FS-001"));
        assert_eq!(collect(&recs, Some(15))["calls"], 1);
    }
}
