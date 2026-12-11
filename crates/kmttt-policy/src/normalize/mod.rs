//! 셸 명령 정규화: 명령 문자열을 "실제로 실행될 단순 명령들"의 목록으로 바꾼다.
//!
//! 출력은 고쳐 쓴 문자열이 아니라 구조(프로그램, 인자, 리다이렉트)이며, 풀 수 없는 부분은
//! 추측하지 않고 `Word::Opaque`나 `OpaqueReason`으로 남긴다. 판정은 이 결과를 보고 행위를 분류한다.
//! 정규화는 판정을 막지 않는다: 실패해도 기존 정규식 판정은 원본 문자열로 그대로 돈다.

pub mod bash;
pub mod ps;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// N16·W12 한도. 측정 전 출발값이다.
pub const MAX_DEPTH: u8 = 8;
pub const MAX_COMMANDS: usize = 256;
pub const MAX_INPUT: usize = 64 * 1024;
pub const MAX_TIME: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Word {
    /// 값이 확정된 단어(따옴표·이스케이프를 푼 뒤)
    Lit(String),
    /// 값을 알 수 없는 단어. `prefix`는 알 수 없는 부분 앞까지의 확정된 글자(글롭 `/*`이면 `/`).
    Opaque { prefix: String },
}

impl Word {
    pub fn lit(&self) -> Option<&str> {
        match self {
            Word::Lit(s) => Some(s),
            Word::Opaque { .. } => None,
        }
    }
    /// 확정된 글자(Opaque면 접두어).
    pub fn text(&self) -> &str {
        match self {
            Word::Lit(s) => s,
            Word::Opaque { prefix } => prefix,
        }
    }
    pub fn is_opaque(&self) -> bool {
        matches!(self, Word::Opaque { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedirDir {
    Read,
    Write,
    Append,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redirect {
    pub dir: RedirDir,
    pub target: Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ShellKind {
    Bash,
    PowerShell,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimpleCommand {
    /// 래퍼를 벗긴 실제 프로그램 이름(경로 제외, 소문자, .exe 제외). PowerShell은 별칭을 푼 정식 이름.
    pub program: String,
    /// 원래 적힌 프로그램(경로 포함)
    pub program_raw: String,
    pub args: Vec<Word>,
    pub redirects: Vec<Redirect>,
    /// 앞에 붙은 VAR=값의 이름
    pub env_assign: Vec<String>,
    /// 벗겨 낸 래퍼(sudo, env …)
    pub wrappers: Vec<String>,
    /// 파이프로 이어지는 다음 명령의 번호
    pub piped_into: Option<usize>,
    /// 앞 명령에서 파이프로 받는지
    pub piped_from: Option<usize>,
    /// 중첩 깊이($(...), bash -c, pwsh -c)
    pub depth: u8,
    pub shell: ShellKind,
    /// 이 명령이 실행될 때의 작업 폴더(같은 줄의 `cd`를 반영)
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpaqueReason {
    /// N8: 값을 모르는 변수·산술·중괄호 확장
    Variable,
    /// N11·N14: 인터프리터 한 줄 실행, 히어독 스크립트
    InlineScript,
    /// N12: 디코딩한 내용을 셸·인터프리터로 실행
    DecodedExec,
    /// N13: eval, source, Invoke-Expression, [ScriptBlock]::Create
    Eval,
    /// N15: 이번 세션에서 쓴 파일을 실행
    FreshScript,
    /// N16: 한도 초과
    Limit,
    /// 파싱 실패(닫히지 않은 따옴표, 문법 오류)
    ParseError,
    /// W11: 문자열 연산으로 만든 명령 이름, 변수에 든 명령
    DynamicName,
    /// cmd /c 본문(cmd 배치 문법은 해석하지 않음)
    CmdBatch,
    /// Add-Type, 리플렉션 로드 등 코드 적재
    CodeLoad,
}

impl OpaqueReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Variable => "variable",
            Self::InlineScript => "inline_script",
            Self::DecodedExec => "decoded_exec",
            Self::Eval => "eval",
            Self::FreshScript => "fresh_script",
            Self::Limit => "limit",
            Self::ParseError => "parse_error",
            Self::DynamicName => "dynamic_name",
            Self::CmdBatch => "cmd_batch",
            Self::CodeLoad => "code_load",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Normalized {
    pub commands: Vec<SimpleCommand>,
    pub opaque: BTreeSet<OpaqueReason>,
    pub parse_ok: bool,
    /// 명령 문자열에서 수집한 경로·호스트 후보(W10: PowerShell 문자열 리터럴, .NET 호출 인자)
    pub literals: Vec<String>,
}

impl Normalized {
    pub fn is_opaque(&self) -> bool {
        !self.opaque.is_empty()
    }
}

/// 정규화에 필요한 주변 정보.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub cwd: Option<String>,
    pub home: Option<String>,
    /// 이번 세션(창)에서 쓴 파일의 절대 경로(N15)
    pub fresh_paths: BTreeSet<String>,
}

/// 한 번의 정규화가 공유하는 상태(한도, 같은 줄의 변수).
pub(crate) struct Run<'a> {
    pub ctx: &'a Context,
    pub out: Normalized,
    pub started: Instant,
    pub vars: BTreeMap<String, String>,
    pub cwd: Option<String>,
}

impl<'a> Run<'a> {
    pub fn new(ctx: &'a Context) -> Self {
        Self {
            ctx,
            out: Normalized {
                parse_ok: true,
                ..Default::default()
            },
            started: Instant::now(),
            vars: BTreeMap::new(),
            cwd: ctx.cwd.clone(),
        }
    }

    /// 한도를 넘었으면 true(그리고 Limit을 남긴다).
    pub fn over(&mut self, depth: u8) -> bool {
        if depth > MAX_DEPTH
            || self.out.commands.len() >= MAX_COMMANDS
            || self.started.elapsed() > MAX_TIME
        {
            self.out.parse_ok = false;
            self.out.opaque.insert(OpaqueReason::Limit);
            return true;
        }
        false
    }

    pub fn opaque(&mut self, r: OpaqueReason) {
        self.out.opaque.insert(r);
    }

    pub fn push(&mut self, c: SimpleCommand) -> Option<usize> {
        if self.out.commands.len() >= MAX_COMMANDS {
            self.out.parse_ok = false;
            self.out.opaque.insert(OpaqueReason::Limit);
            return None;
        }
        self.out.commands.push(c);
        Some(self.out.commands.len() - 1)
    }

    pub fn home(&self) -> Option<String> {
        self.ctx.home.clone()
    }
}

/// bash 명령을 정규화한다.
pub fn normalize_bash(cmd: &str, ctx: &Context) -> Normalized {
    let mut run = Run::new(ctx);
    if cmd.len() > MAX_INPUT {
        run.out.parse_ok = false;
        run.opaque(OpaqueReason::Limit);
        return run.out;
    }
    bash::parse_script(&mut run, cmd, 0);
    finish(run)
}

/// PowerShell 명령을 정규화한다.
pub fn normalize_powershell(cmd: &str, ctx: &Context) -> Normalized {
    let mut run = Run::new(ctx);
    if cmd.len() > MAX_INPUT {
        run.out.parse_ok = false;
        run.opaque(OpaqueReason::Limit);
        return run.out;
    }
    ps::parse_script(&mut run, cmd, 0);
    finish(run)
}

fn finish(mut run: Run<'_>) -> Normalized {
    // N12: 디코더 출력이 셸·인터프리터로 들어가면 표시한다.
    let cmds = &run.out.commands;
    let mut decoded = false;
    for c in cmds {
        if let Some(n) = c.piped_into {
            if is_decoder(c)
                && cmds
                    .get(n)
                    .is_some_and(|d| is_shell_or_interpreter(&d.program))
            {
                decoded = true;
            }
        }
    }
    if decoded {
        run.opaque(OpaqueReason::DecodedExec);
    }
    run.out
}

fn is_decoder(c: &SimpleCommand) -> bool {
    let has = |f: &str| c.args.iter().any(|a| a.lit() == Some(f));
    match c.program.as_str() {
        "base64" | "base32" | "basenc" => has("-d") || has("--decode") || has("-D"),
        "xxd" => has("-r") || has("-revert"),
        "openssl" => has("-d") || has("base64") && has("-d"),
        "gunzip" | "zcat" | "uudecode" | "rev" | "tr" => true,
        _ => false,
    }
}

pub fn is_shell(p: &str) -> bool {
    matches!(
        p,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "ash" | "busybox"
    )
}

pub fn is_powershell(p: &str) -> bool {
    matches!(p, "powershell" | "pwsh" | "powershell_ise")
}

pub fn is_interpreter(p: &str) -> bool {
    let base = p.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    matches!(
        base,
        "python"
            | "py"
            | "node"
            | "nodejs"
            | "perl"
            | "ruby"
            | "php"
            | "deno"
            | "bun"
            | "lua"
            | "tclsh"
            | "osascript"
            | "invoke-expression"
    )
}

pub fn is_shell_or_interpreter(p: &str) -> bool {
    is_shell(p) || is_powershell(p) || is_interpreter(p)
}

/// 프로그램 경로를 이름으로: 경로 제거, 소문자, .exe 제거(N3).
pub fn program_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let lower = base.to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .map(str::to_string)
        .unwrap_or(lower)
}

/// 경로를 작업 폴더 기준 절대 경로로 만들고 `.`·`..`을 정리한다(N9, W8). 심볼릭 링크는 따라가지 않는다.
/// Windows 경로는 구분자를 `/`로 통일하고 드라이브 문자를 소문자로 둔다.
pub fn abs_path(p: &str, cwd: Option<&str>, home: Option<&str>) -> String {
    let mut s = p.replace('\\', "/");
    if let Some(h) = home {
        let h = h.replace('\\', "/");
        if s == "~" {
            s = h.clone();
        } else if let Some(rest) = s.strip_prefix("~/") {
            s = format!("{}/{rest}", h.trim_end_matches('/'));
        }
    }
    let is_drive = |t: &str| {
        let b = t.as_bytes();
        b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
    };
    let absolute = s.starts_with('/') || is_drive(&s);
    if !absolute {
        if let Some(c) = cwd {
            s = format!("{}/{s}", c.replace('\\', "/").trim_end_matches('/'));
        }
    }
    let (prefix, rest) = if is_drive(&s) {
        (s[..2].to_ascii_lowercase(), s[2..].to_string())
    } else {
        (String::new(), s.clone())
    };
    let lead = rest.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    let body = parts.join("/");
    if lead || !prefix.is_empty() {
        format!("{prefix}/{body}")
    } else {
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abs_path_rules() {
        assert_eq!(
            abs_path("../../etc/passwd", Some("/a/b/c"), None),
            "/a/etc/passwd"
        );
        assert_eq!(abs_path("~/x", None, Some("/home/u")), "/home/u/x");
        assert_eq!(abs_path(".env", Some("/repo"), None), "/repo/.env");
        assert_eq!(abs_path("C:\\Users\\U\\..\\x", None, None), "c:/Users/x");
        assert_eq!(abs_path("/", None, None), "/");
        assert_eq!(abs_path("x/./y/", None, None), "x/y");
    }

    #[test]
    fn program_names() {
        assert_eq!(program_name("/bin/RM"), "rm");
        assert_eq!(program_name("./rm"), "rm");
        assert_eq!(program_name("C:\\Windows\\System32\\cmd.EXE"), "cmd");
    }
}

#[cfg(test)]
mod fuzz_tests {
    use super::*;

    /// 결정적 의사 난수 입력으로 두 정규화기가 패닉 없이 제한 시간 안에 끝나는지 본다.
    #[test]
    fn random_inputs_do_not_panic_or_hang() {
        let alphabet: Vec<char> = "abcdefrm -/\\$(){}[]<>|&;'\"`~*?!#=%@^,.:\n\t0123456789xyzIEX"
            .chars()
            .collect();
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let ctx = Context::default();
        for _ in 0..3000 {
            let len = (next() % 120) as usize;
            let s: String = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect();
            let t0 = std::time::Instant::now();
            let _ = normalize_bash(&s, &ctx);
            let _ = normalize_powershell(&s, &ctx);
            assert!(t0.elapsed() < std::time::Duration::from_secs(2), "{s:?}");
        }
    }
}
