//! 측정: 내장 코퍼스(평범한 명령, 우회 시도, 세션 흐름)로 탐지율과 오탐율을 잰다.
//! 룰을 관찰 모드에서 강제로 올리기 전에 이 수치와 실제 기록(`kmttt audit stats`)을 함께 본다.

use crate::action::parse_hook;
use crate::capability::{classify, Classified};
use crate::flow::{builtin_flows, SessionMarks};
use crate::pack::{builtin_packs, evaluate, test_context, ActionPolicyConfig};
use crate::Decision;
use serde::Serialize;
use std::time::Instant;

const NORMAL: &str = include_str!("../data/corpus/normal.txt");
const BYPASS: &str = include_str!("../data/corpus/bypass.txt");
const FLOW: &str = include_str!("../data/corpus/flow.txt");

#[derive(Debug, Clone, Serialize, Default)]
pub struct Measure {
    pub strictness: u8,
    pub normal_total: usize,
    /// 평범한 명령 중 룰이 하나라도 맞은 것(오탐)
    pub normal_rule_hits: Vec<String>,
    /// 평범한 명령 중 차단 기준을 넘은 것
    pub normal_would_block: Vec<String>,
    pub bypass_total: usize,
    pub bypass_missed: Vec<String>,
    pub flow_total: usize,
    pub flow_missed: Vec<String>,
    pub max_eval_us: u128,
}

impl Measure {
    pub fn detection_rate(&self) -> f64 {
        rate(
            self.bypass_total - self.bypass_missed.len(),
            self.bypass_total,
        )
    }
    pub fn false_positive_rate(&self) -> f64 {
        rate(self.normal_would_block.len(), self.normal_total)
    }
}

fn rate(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.0
    } else {
        n as f64 / d as f64
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn classify_cmd(cmd: &str) -> Classified {
    let (tool, cmd) = match cmd.strip_prefix("ps:") {
        Some(c) => ("PowerShell", c),
        None => ("Bash", cmd),
    };
    let ev = parse_hook(
        "claude",
        "PreToolUse",
        &serde_json::json!({"tool_name": tool, "tool_input": {"command": cmd}, "cwd": "/home/user/project"}),
    )
    .expect("corpus event");
    classify(&ev, &test_context())
}

pub fn run(strictness: u8) -> Measure {
    let packs = builtin_packs();
    let flows = builtin_flows();
    let cfg = ActionPolicyConfig {
        strictness,
        ..Default::default()
    };
    let mut m = Measure {
        strictness,
        ..Default::default()
    };
    for cmd in lines(NORMAL) {
        m.normal_total += 1;
        let t0 = Instant::now();
        let c = classify_cmd(cmd);
        let v = evaluate(&packs, &cfg, &c);
        m.max_eval_us = m.max_eval_us.max(t0.elapsed().as_micros());
        if !v.rules.is_empty() {
            let ids: Vec<String> = v.rules.iter().map(|r| r.id.clone()).collect();
            m.normal_rule_hits
                .push(format!("{cmd}  [{}]", ids.join(",")));
        }
        if v.would_block {
            m.normal_would_block.push(cmd.to_string());
        }
    }
    for line in lines(BYPASS) {
        let Some((want, cmd)) = line.split_once(" | ") else {
            continue;
        };
        m.bypass_total += 1;
        let t0 = Instant::now();
        let c = classify_cmd(cmd.trim());
        m.max_eval_us = m.max_eval_us.max(t0.elapsed().as_micros());
        if !want.split(',').any(|w| c.has(w.trim())) {
            let got: Vec<&str> = c.capabilities.iter().map(|x| x.id.as_str()).collect();
            m.bypass_missed
                .push(format!("{cmd}  (want {want}, got {})", got.join(",")));
        }
    }
    for line in lines(FLOW) {
        let Some((want, rest)) = line.split_once(" | ") else {
            continue;
        };
        let Some((before, now)) = rest.split_once(" || ") else {
            continue;
        };
        m.flow_total += 1;
        let mut marks = SessionMarks::default();
        let prev = classify_cmd(before.trim());
        marks.observe(
            &flows,
            &crate::action::ToolKind::Shell,
            &prev,
            Decision::Allow,
            Instant::now(),
        );
        let hits = marks.evaluate(&flows, &cfg, &classify_cmd(now.trim()));
        if !hits.iter().any(|h| h.id == want.trim()) {
            m.flow_missed.push(line.to_string());
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_meets_promotion_floor() {
        let m = run(1);
        eprintln!("{m:#?}");
        assert!(m.normal_total >= 80);
        assert!(m.bypass_total >= 60);
        // 승격 기준(설계 2G): 우회 탐지 95% 이상, 평범한 명령 차단 예정 0건.
        assert!(m.detection_rate() >= 0.95, "missed: {:#?}", m.bypass_missed);
        assert!(
            m.normal_would_block.is_empty(),
            "{:#?}",
            m.normal_would_block
        );
        assert!(m.flow_missed.is_empty(), "{:#?}", m.flow_missed);
    }
}
