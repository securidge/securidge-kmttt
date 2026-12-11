//! 행동 정책의 명령 정규화와 행동 분류(`kmttt-policy`). 명령 문자열은 에이전트가 만든다.
//!
//! 첫 바이트로 셸 종류(bash/PowerShell)를 고르고, 나머지를 명령으로 넣는다.
//! 어떤 입력에도 패닉하지 않고, 같은 입력이면 같은 결과가 나와야 한다.
//! 분류 단계(훅 입력 → 행동 목록)도 같은 입력으로 돌린다.
#![no_main]

use kmttt_policy::action::parse_hook;
use kmttt_policy::capability::{classify, ClassifyContext};
use kmttt_policy::normalize::{normalize_bash, normalize_powershell, Context};
use libfuzzer_sys::fuzz_target;
use serde_json::json;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() {
        return;
    }
    let ps = data[0] & 1 == 1;
    let cmd = String::from_utf8_lossy(&data[1..]);
    let ctx = Context {
        cwd: Some("/home/user/project".into()),
        home: Some("/home/user".into()),
        fresh_paths: Default::default(),
    };
    let a = if ps { normalize_powershell(&cmd, &ctx) } else { normalize_bash(&cmd, &ctx) };
    let b = if ps { normalize_powershell(&cmd, &ctx) } else { normalize_bash(&cmd, &ctx) };
    assert_eq!(format!("{a:?}"), format!("{b:?}"));

    let tool = if ps { "PowerShell" } else { "Bash" };
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": { "command": cmd },
        "cwd": "/home/user/project",
    });
    if let Ok(ev) = parse_hook("claude", "PreToolUse", &payload) {
        let cctx = ClassifyContext {
            workspace: Some("/home/user/project".into()),
            home: Some("/home/user".into()),
            fresh_paths: Default::default(),
        };
        let x = classify(&ev, &cctx);
        let y = classify(&ev, &cctx);
        assert_eq!(format!("{x:?}"), format!("{y:?}"));
    }
});
