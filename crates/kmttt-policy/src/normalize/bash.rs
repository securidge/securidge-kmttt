//! bash 계열 명령 정규화(N1~N16). 손으로 쓴 스캐너다.
//!
//! 셸 문법 전체를 해석하지 않는다. 목적은 "어떤 프로그램이 어떤 인자·리다이렉트로 실행되는가"를
//! 뽑는 것이고, 확신할 수 없는 값은 추측하지 않고 `Word::Opaque`로 남긴다. 어떤 입력에서도
//! 패닉하지 않고, 한도(깊이·명령 수·시간)를 넘으면 멈춘다.

use super::{
    abs_path, is_interpreter, is_powershell, is_shell, program_name, OpaqueReason, RedirDir,
    Redirect, Run, ShellKind, SimpleCommand, Word,
};

/// 단어를 만드는 동안의 상태.
#[derive(Default, Debug)]
struct WordAcc {
    text: String,
    /// 알 수 없는 부분이 처음 나온 위치까지의 확정 글자
    opaque_prefix: Option<String>,
    /// 따옴표나 이스케이프가 한 번이라도 있었는지(키워드·대입 판별용)
    quoted: bool,
}

impl WordAcc {
    fn mark_opaque(&mut self) {
        if self.opaque_prefix.is_none() {
            self.opaque_prefix = Some(self.text.clone());
        }
    }
    fn into_word(self) -> Word {
        match self.opaque_prefix {
            Some(prefix) => Word::Opaque { prefix },
            None => Word::Lit(self.text),
        }
    }
}

#[derive(Debug)]
enum Tok {
    Word(WordAcc),
    /// ; & && || | |& 줄바꿈 ( )
    Op(&'static str),
    Redir {
        dir: RedirDir,
        /// `2>&1`처럼 다른 fd를 가리키면 대상 파일이 없다
        dup: bool,
    },
    Heredoc {
        strip_tabs: bool,
    },
    /// <<< 문자열
    HereString,
}

struct Scanner<'s> {
    c: Vec<char>,
    i: usize,
    #[allow(dead_code)]
    src: &'s str,
    depth: u8,
    /// 줄이 끝날 때 읽을 히어독(구분자, 탭 제거 여부)
    pending_heredocs: Vec<(String, bool)>,
    /// 읽은 히어독 본문
    heredoc_bodies: Vec<String>,
}

fn is_meta(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '\t' | '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>'
    )
}

fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

impl<'s> Scanner<'s> {
    fn new(src: &'s str, depth: u8) -> Self {
        Self {
            c: src.chars().collect(),
            i: 0,
            src,
            depth,
            pending_heredocs: Vec::new(),
            heredoc_bodies: Vec::new(),
        }
    }

    fn peek(&self, k: usize) -> Option<char> {
        self.c.get(self.i + k).copied()
    }

    /// 짝이 맞는 닫는 괄호까지의 내용을 돌려준다(따옴표 안의 괄호는 세지 않는다).
    /// 시작 위치는 여는 괄호 바로 뒤.
    fn take_balanced(&mut self, open: char, close: char) -> Option<String> {
        let mut depth = 1usize;
        let start = self.i;
        while let Some(ch) = self.peek(0) {
            match ch {
                '\\' => {
                    self.i += 2;
                    continue;
                }
                '\'' => {
                    self.i += 1;
                    while let Some(x) = self.peek(0) {
                        self.i += 1;
                        if x == '\'' {
                            break;
                        }
                    }
                    continue;
                }
                '"' => {
                    self.i += 1;
                    while let Some(x) = self.peek(0) {
                        if x == '\\' {
                            self.i += 2;
                            continue;
                        }
                        self.i += 1;
                        if x == '"' {
                            break;
                        }
                    }
                    continue;
                }
                c if c == open => depth += 1,
                c if c == close => {
                    depth -= 1;
                    if depth == 0 {
                        let s: String = self.c[start..self.i].iter().collect();
                        self.i += 1;
                        return Some(s);
                    }
                }
                _ => {}
            }
            self.i += 1;
        }
        self.i = self.c.len();
        None
    }

    fn skip_blanks(&mut self) {
        while let Some(ch) = self.peek(0) {
            if ch == ' ' || ch == '\t' {
                self.i += 1;
            } else if ch == '\\' && self.peek(1) == Some('\n') {
                self.i += 2;
            } else {
                break;
            }
        }
    }

    /// 줄바꿈을 지난 직후 대기 중인 히어독 본문을 읽는다.
    fn read_heredoc_bodies(&mut self) {
        let pend = std::mem::take(&mut self.pending_heredocs);
        for (delim, strip) in pend {
            let mut body = String::new();
            loop {
                if self.i >= self.c.len() {
                    break;
                }
                let start = self.i;
                while self.i < self.c.len() && self.c[self.i] != '\n' {
                    self.i += 1;
                }
                let line: String = self.c[start..self.i].iter().collect();
                if self.i < self.c.len() {
                    self.i += 1;
                }
                let cmp = if strip {
                    line.trim_start_matches('\t')
                } else {
                    &line
                };
                if cmp == delim {
                    break;
                }
                body.push_str(&line);
                body.push('\n');
            }
            self.heredoc_bodies.push(body);
        }
    }

    fn next_tok(&mut self, run: &mut Run<'_>) -> Option<Tok> {
        self.skip_blanks();
        let ch = self.peek(0)?;
        // 주석
        if ch == '#' {
            while let Some(x) = self.peek(0) {
                if x == '\n' {
                    break;
                }
                self.i += 1;
            }
            return self.next_tok(run);
        }
        let two: String = self.c[self.i..(self.i + 2).min(self.c.len())]
            .iter()
            .collect();
        let three: String = self.c[self.i..(self.i + 3).min(self.c.len())]
            .iter()
            .collect();
        match ch {
            '\n' => {
                self.i += 1;
                if !self.pending_heredocs.is_empty() {
                    self.read_heredoc_bodies();
                }
                Some(Tok::Op("\n"))
            }
            ';' => {
                self.i += if two == ";;" { 2 } else { 1 };
                Some(Tok::Op(";"))
            }
            '&' if two == "&&" => {
                self.i += 2;
                Some(Tok::Op("&&"))
            }
            '&' if three == "&>>" => {
                self.i += 3;
                Some(Tok::Redir {
                    dir: RedirDir::Append,
                    dup: false,
                })
            }
            '&' if two == "&>" => {
                self.i += 2;
                Some(Tok::Redir {
                    dir: RedirDir::Write,
                    dup: false,
                })
            }
            '&' => {
                self.i += 1;
                Some(Tok::Op("&"))
            }
            '|' if two == "||" => {
                self.i += 2;
                Some(Tok::Op("||"))
            }
            '|' => {
                self.i += if two == "|&" { 2 } else { 1 };
                Some(Tok::Op("|"))
            }
            '(' => {
                self.i += 1;
                Some(Tok::Op("("))
            }
            ')' => {
                self.i += 1;
                Some(Tok::Op(")"))
            }
            '<' | '>' if self.peek(1) == Some('(') => {
                // 프로세스 치환 <(...) >(...): 안쪽을 명령으로 파싱하고 단어는 Opaque.
                self.i += 2;
                let inner = self.take_balanced('(', ')');
                if inner.is_none() {
                    run.out.parse_ok = false;
                    run.opaque(OpaqueReason::ParseError);
                }
                if let Some(inner) = inner {
                    parse_script(run, &inner, self.depth + 1);
                }
                let mut w = WordAcc {
                    ..Default::default()
                };
                w.mark_opaque();
                Some(Tok::Word(w))
            }
            '<' | '>' => Some(self.redir_op()),
            _ => Some(Tok::Word(self.read_word(run))),
        }
    }

    fn redir_op(&mut self) -> Tok {
        let ch = self.peek(0).unwrap_or('>');
        let n1 = self.peek(1);
        let n2 = self.peek(2);
        if ch == '<' {
            match (n1, n2) {
                (Some('<'), Some('<')) => {
                    self.i += 3;
                    Tok::HereString
                }
                (Some('<'), Some('-')) => {
                    self.i += 3;
                    Tok::Heredoc { strip_tabs: true }
                }
                (Some('<'), _) => {
                    self.i += 2;
                    Tok::Heredoc { strip_tabs: false }
                }
                (Some('&'), _) => {
                    self.i += 2;
                    Tok::Redir {
                        dir: RedirDir::Read,
                        dup: true,
                    }
                }
                (Some('>'), _) => {
                    self.i += 2;
                    Tok::Redir {
                        dir: RedirDir::Write,
                        dup: false,
                    }
                }
                _ => {
                    self.i += 1;
                    Tok::Redir {
                        dir: RedirDir::Read,
                        dup: false,
                    }
                }
            }
        } else {
            match n1 {
                Some('>') => {
                    self.i += 2;
                    Tok::Redir {
                        dir: RedirDir::Append,
                        dup: false,
                    }
                }
                Some('&') => {
                    // >&2 는 fd 복제, >&file 은 파일(드묾). 대상이 숫자나 -면 복제로 본다.
                    self.i += 2;
                    Tok::Redir {
                        dir: RedirDir::Write,
                        dup: true,
                    }
                }
                Some('|') => {
                    self.i += 2;
                    Tok::Redir {
                        dir: RedirDir::Write,
                        dup: false,
                    }
                }
                _ => {
                    self.i += 1;
                    Tok::Redir {
                        dir: RedirDir::Write,
                        dup: false,
                    }
                }
            }
        }
    }

    fn read_word(&mut self, run: &mut Run<'_>) -> WordAcc {
        let mut w = WordAcc {
            ..Default::default()
        };
        let mut first = true;
        while let Some(ch) = self.peek(0) {
            if is_meta(ch) {
                break;
            }
            match ch {
                '\\' => {
                    w.quoted = true;
                    match self.peek(1) {
                        Some('\n') => self.i += 2,
                        Some(x) => {
                            w.text.push(x);
                            self.i += 2;
                        }
                        None => self.i += 1,
                    }
                }
                '\'' => {
                    w.quoted = true;
                    self.i += 1;
                    let mut closed = false;
                    while let Some(x) = self.peek(0) {
                        self.i += 1;
                        if x == '\'' {
                            closed = true;
                            break;
                        }
                        w.text.push(x);
                    }
                    if !closed {
                        run.out.parse_ok = false;
                        run.opaque(OpaqueReason::ParseError);
                    }
                }
                '"' => {
                    w.quoted = true;
                    self.i += 1;
                    self.read_dquote(run, &mut w);
                }
                '$' if self.peek(1) == Some('\'') => {
                    w.quoted = true;
                    self.i += 2;
                    self.read_ansi_c(&mut w);
                }
                '$' if self.peek(1) == Some('"') => {
                    w.quoted = true;
                    self.i += 2;
                    self.read_dquote(run, &mut w);
                }
                '$' => self.read_dollar(run, &mut w),
                '`' => self.read_backtick(run, &mut w),
                '~' if first && !w.quoted => {
                    // ~ 또는 ~/… 만 푼다. ~user는 알 수 없다.
                    let next = self.peek(1);
                    if next.is_none() || next == Some('/') || next.is_some_and(is_meta) {
                        match run.home() {
                            Some(h) => w.text.push_str(&h),
                            None => {
                                w.text.push('~');
                            }
                        }
                    } else {
                        w.text.push('~');
                        w.mark_opaque();
                    }
                    self.i += 1;
                }
                '*' | '?' | '[' => {
                    // 글롭: 접두 경로만 확정된 값으로 남긴다(N8).
                    w.mark_opaque();
                    w.text.push(ch);
                    self.i += 1;
                }
                '{' if !first || self.peek(1).is_some_and(|n| !is_meta(n)) => {
                    // 중괄호 확장 {a,b}은 풀지 않는다. 단독 { }는 묶음 키워드다.
                    let rest: String = self.c[self.i..].iter().take(256).collect();
                    let close = rest.find('}');
                    let comma = rest.find(',').or_else(|| rest.find(".."));
                    if close.is_some_and(|c| comma.is_some_and(|m| m < c)) {
                        w.mark_opaque();
                    }
                    w.text.push(ch);
                    self.i += 1;
                }
                _ => {
                    w.text.push(ch);
                    self.i += 1;
                }
            }
            first = false;
        }
        w
    }

    fn read_dquote(&mut self, run: &mut Run<'_>, w: &mut WordAcc) {
        while let Some(ch) = self.peek(0) {
            match ch {
                '"' => {
                    self.i += 1;
                    return;
                }
                '\\' => {
                    match self.peek(1) {
                        Some(x @ ('$' | '`' | '"' | '\\')) => w.text.push(x),
                        Some('\n') => {}
                        Some(x) => {
                            w.text.push('\\');
                            w.text.push(x);
                        }
                        None => {}
                    }
                    self.i += 2;
                }
                '$' => self.read_dollar(run, w),
                '`' => self.read_backtick(run, w),
                _ => {
                    w.text.push(ch);
                    self.i += 1;
                }
            }
        }
        // 닫히지 않은 큰따옴표
        run.out.parse_ok = false;
        run.opaque(OpaqueReason::ParseError);
    }

    fn read_ansi_c(&mut self, w: &mut WordAcc) {
        while let Some(ch) = self.peek(0) {
            self.i += 1;
            match ch {
                '\'' => return,
                '\\' => {
                    let Some(e) = self.peek(0) else { return };
                    self.i += 1;
                    match e {
                        'n' => w.text.push('\n'),
                        't' => w.text.push('\t'),
                        'r' => w.text.push('\r'),
                        'e' | 'E' => w.text.push('\u{1b}'),
                        'a' => w.text.push('\u{7}'),
                        '0' => w.text.push('\0'),
                        'x' => {
                            let mut v = 0u32;
                            let mut n = 0;
                            while n < 2 {
                                match self.peek(0).and_then(|d| d.to_digit(16)) {
                                    Some(d) => {
                                        v = v * 16 + d;
                                        self.i += 1;
                                        n += 1;
                                    }
                                    None => break,
                                }
                            }
                            if let Some(c) = char::from_u32(v) {
                                w.text.push(c);
                            }
                        }
                        other => w.text.push(other),
                    }
                }
                _ => w.text.push(ch),
            }
        }
    }

    fn read_backtick(&mut self, run: &mut Run<'_>, w: &mut WordAcc) {
        self.i += 1;
        let mut inner = String::new();
        let mut closed = false;
        while let Some(ch) = self.peek(0) {
            self.i += 1;
            match ch {
                '\\' => {
                    if let Some(x) = self.peek(0) {
                        if matches!(x, '`' | '$' | '\\') {
                            inner.push(x);
                        } else {
                            inner.push('\\');
                            inner.push(x);
                        }
                        self.i += 1;
                    }
                }
                '`' => {
                    closed = true;
                    break;
                }
                _ => inner.push(ch),
            }
        }
        if !closed {
            run.out.parse_ok = false;
            run.opaque(OpaqueReason::ParseError);
        }
        parse_script(run, &inner, self.depth + 1);
        w.mark_opaque();
    }

    fn read_dollar(&mut self, run: &mut Run<'_>, w: &mut WordAcc) {
        match self.peek(1) {
            Some('(') if self.peek(2) == Some('(') => {
                // 산술 확장
                self.i += 3;
                if self.take_balanced('(', ')').is_none() {
                    run.out.parse_ok = false;
                    run.opaque(OpaqueReason::ParseError);
                }
                if self.peek(0) == Some(')') {
                    self.i += 1;
                }
                w.mark_opaque();
            }
            Some('(') => {
                // 명령 치환(N6): 안쪽을 명령으로 파싱한다.
                self.i += 2;
                match self.take_balanced('(', ')') {
                    Some(inner) => parse_script(run, &inner, self.depth + 1),
                    None => {
                        run.out.parse_ok = false;
                        run.opaque(OpaqueReason::ParseError);
                    }
                }
                w.mark_opaque();
            }
            Some('{') => {
                self.i += 2;
                let inner = self.take_balanced('{', '}').unwrap_or_default();
                if !inner.is_empty() && inner.chars().all(is_name_char) {
                    self.expand_var(run, w, &inner);
                } else {
                    w.mark_opaque();
                }
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                self.i += 1;
                let start = self.i;
                while self.peek(0).is_some_and(is_name_char) {
                    self.i += 1;
                }
                let name: String = self.c[start..self.i].iter().collect();
                self.expand_var(run, w, &name);
            }
            Some(c) if c.is_ascii_digit() || "?@*#$!-".contains(c) => {
                self.i += 2;
                w.mark_opaque();
            }
            _ => {
                // 단독 $
                w.text.push('$');
                self.i += 1;
            }
        }
    }

    /// N7: 값이 정해지는 변수만 푼다.
    fn expand_var(&self, run: &Run<'_>, w: &mut WordAcc, name: &str) {
        if let Some(v) = run.vars.get(name) {
            w.text.push_str(v);
            return;
        }
        match name {
            "HOME" => match run.home() {
                Some(h) => w.text.push_str(&h),
                None => w.mark_opaque(),
            },
            "PWD" => match &run.cwd {
                Some(c) => w.text.push_str(c),
                None => w.mark_opaque(),
            },
            _ => w.mark_opaque(),
        }
    }
}

/// 한 명령을 만드는 동안 모은 것.
#[derive(Default)]
struct Pending {
    words: Vec<WordAcc>,
    redirects: Vec<Redirect>,
    heredoc_idx: Vec<usize>,
    here_string: bool,
}

/// 스크립트 하나를 파싱해 `run.out.commands`에 단순 명령을 더한다.
pub(crate) fn parse_script(run: &mut Run<'_>, src: &str, depth: u8) {
    if run.over(depth) {
        return;
    }
    let mut sc = Scanner::new(src, depth);
    let mut cur = Pending::default();
    let mut pipe_from: Option<usize> = None;
    let mut want_redir: Option<(RedirDir, bool)> = None;
    let mut want_heredoc: Option<bool> = None;
    let mut want_herestring = false;
    // 명령 끝에서 히어독 번호를 실제 본문으로 바꾸기 위해, 본문은 줄바꿈 뒤에 읽힌다.
    let mut finished: Vec<(usize, Vec<usize>)> = Vec::new();
    loop {
        if run.over(depth) {
            return;
        }
        let tok = sc.next_tok(run);
        match tok {
            Some(Tok::Word(w)) => {
                if let Some((dir, dup)) = want_redir.take() {
                    let target = w.into_word();
                    let is_fd = target
                        .lit()
                        .is_some_and(|t| t == "-" || t.chars().all(|c| c.is_ascii_digit()));
                    if !(dup && is_fd) {
                        cur.redirects.push(Redirect { dir, target });
                    }
                } else if let Some(strip) = want_heredoc.take() {
                    let delim = w.text.clone();
                    sc.pending_heredocs.push((delim, strip));
                    cur.heredoc_idx
                        .push(sc.heredoc_bodies.len() + sc.pending_heredocs.len() - 1);
                } else if want_herestring {
                    want_herestring = false;
                    cur.here_string = true;
                } else {
                    // `2>`의 2처럼 리다이렉트 앞 fd 숫자는 단어가 아니다.
                    let digits_before_redir = !w.quoted
                        && !w.text.is_empty()
                        && w.text.chars().all(|c| c.is_ascii_digit())
                        && matches!(sc.peek(0), Some('<' | '>'));
                    if !digits_before_redir {
                        cur.words.push(w);
                    }
                }
            }
            Some(Tok::Redir { dir, dup }) => want_redir = Some((dir, dup)),
            Some(Tok::Heredoc { strip_tabs }) => want_heredoc = Some(strip_tabs),
            Some(Tok::HereString) => want_herestring = true,
            Some(Tok::Op(op)) => {
                let idx = finish_command(run, std::mem::take(&mut cur), depth, pipe_from);
                if let Some(i) = idx {
                    if !run.out.commands[i].env_assign.is_empty()
                        || !run.out.commands[i].program.is_empty()
                    {
                        finished.push((i, Vec::new()));
                    }
                }
                pipe_from = if op == "|" { idx.or(pipe_from) } else { None };
                if op == "\n" {
                    attach_heredocs(run, &sc, &mut finished, depth);
                }
            }
            None => {
                let idx = finish_command(run, std::mem::take(&mut cur), depth, pipe_from);
                let _ = idx;
                if want_redir.is_some() || want_heredoc.is_some() {
                    run.out.parse_ok = false;
                    run.opaque(OpaqueReason::ParseError);
                }
                attach_heredocs(run, &sc, &mut finished, depth);
                return;
            }
        }
    }
}

/// 히어독 본문이 셸·인터프리터로 들어가면 표시한다(N11). 셸이면 본문을 다시 파싱한다.
fn attach_heredocs(
    run: &mut Run<'_>,
    sc: &Scanner<'_>,
    finished: &mut Vec<(usize, Vec<usize>)>,
    depth: u8,
) {
    // 이 단순한 구현은 본문과 명령을 순서로만 맞추지 않고, 본문이 있으면 그 줄의 명령 중
    // 셸·인터프리터가 있는지로 판단한다.
    if sc.heredoc_bodies.is_empty() {
        finished.clear();
        return;
    }
    let shells: Vec<usize> = finished
        .iter()
        .map(|(i, _)| *i)
        .filter(|i| {
            run.out.commands.get(*i).is_some_and(|c| {
                is_shell(&c.program) || is_interpreter(&c.program) || is_powershell(&c.program)
            })
        })
        .collect();
    if !shells.is_empty() {
        let any_shell = shells
            .iter()
            .any(|i| is_shell(&run.out.commands[*i].program));
        if any_shell {
            for b in sc.heredoc_bodies.clone() {
                parse_script(run, &b, depth + 1);
            }
        } else {
            run.opaque(OpaqueReason::InlineScript);
        }
    }
    finished.clear();
}

const KEYWORDS_SKIP: &[&str] = &[
    "if", "then", "else", "elif", "fi", "do", "done", "while", "until", "!", "{", "}", "esac",
    "in", "time", "coproc",
];

/// 모은 단어로 단순 명령을 만든다. 만든 명령의 번호(없으면 None).
fn finish_command(
    run: &mut Run<'_>,
    p: Pending,
    depth: u8,
    pipe_from: Option<usize>,
) -> Option<usize> {
    let mut words: Vec<WordAcc> = p.words;
    // 키워드를 벗긴다.
    while let Some(first) = words.first() {
        if first.quoted || first.opaque_prefix.is_some() {
            break;
        }
        let t = first.text.as_str();
        if KEYWORDS_SKIP.contains(&t) {
            words.remove(0);
            continue;
        }
        if t == "for" || t == "select" || t == "case" || t == "function" {
            // for x in a b c / case 값 in / function 이름: 실행되는 명령이 아니다.
            return None;
        }
        if t == "[[" || t == "[" || t == "test" {
            // 조건식은 명령으로 두되 프로그램 이름을 test로 둔다.
            break;
        }
        break;
    }
    if words.is_empty() && p.redirects.is_empty() {
        return None;
    }
    // 앞에 붙은 대입(N7)
    let mut env_assign = Vec::new();
    let mut assigns: Vec<(String, Option<String>)> = Vec::new();
    while let Some(first) = words.first() {
        let t = &first.text;
        let Some(eq) = t.find('=') else { break };
        let name = &t[..eq];
        if name.is_empty()
            || !name.chars().all(is_name_char)
            || name.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            break;
        }
        let w = words.remove(0);
        let name = w.text[..eq].to_string();
        let value = if w.opaque_prefix.is_some() {
            None
        } else {
            Some(w.text[eq + 1..].to_string())
        };
        env_assign.push(name.clone());
        assigns.push((name, value));
    }
    if words.is_empty() {
        // 대입만 있는 명령: 같은 줄의 다음 명령에서 쓸 수 있게 기억한다.
        for (n, v) in assigns {
            match v {
                Some(v) => {
                    run.vars.insert(n, v);
                }
                None => {
                    run.vars.remove(&n);
                }
            }
        }
        if p.redirects.is_empty() {
            return None;
        }
    }
    let mut args: Vec<Word> = words.into_iter().map(WordAcc::into_word).collect();
    let mut wrappers = Vec::new();
    // 래퍼를 벗긴다(N4).
    let mut extra_scripts: Vec<String> = Vec::new();
    while let Some(first) = args.first() {
        let Some(name) = first.lit().map(program_name) else {
            break;
        };
        let consumed = match name.as_str() {
            "sudo" => skip_opts(
                &args,
                &[
                    "-u", "-g", "-h", "-p", "-C", "-D", "-r", "-t", "-U", "-T", "--user",
                    "--group", "--host", "--prompt", "--chdir",
                ],
            ),
            "doas" => skip_opts(&args, &["-u", "-C"]),
            "env" => {
                let mut i = 1;
                while i < args.len() {
                    let t = args[i].text();
                    if t == "--" {
                        i += 1;
                        break;
                    }
                    if t == "-u" || t == "-C" || t == "--unset" || t == "--chdir" {
                        i += 2;
                        continue;
                    }
                    if t == "-S" || t == "--split-string" {
                        if let Some(s) = args.get(i + 1).and_then(|w| w.lit()) {
                            extra_scripts.push(s.to_string());
                        }
                        i += 2;
                        continue;
                    }
                    if t.starts_with('-') {
                        i += 1;
                        continue;
                    }
                    if let Some(eq) = t.find('=') {
                        if eq > 0 && t[..eq].chars().all(is_name_char) {
                            env_assign.push(t[..eq].to_string());
                            i += 1;
                            continue;
                        }
                    }
                    break;
                }
                Some(i)
            }
            "nice" => skip_opts(&args, &["-n", "--adjustment"]),
            "ionice" => skip_opts(&args, &["-c", "-n", "-t", "-p"]),
            "nohup" | "command" | "builtin" | "noglob" | "unbuffer" => skip_opts(&args, &[]),
            "time" => skip_opts(&args, &["-f", "-o", "--format", "--output"]),
            "exec" => skip_opts(&args, &["-a"]),
            "stdbuf" => skip_opts(&args, &["-i", "-o", "-e"]),
            "timeout" => skip_opts(&args, &["-s", "-k", "--signal", "--kill-after"]).map(|i| i + 1),
            "xargs" => skip_opts(
                &args,
                &[
                    "-I",
                    "-n",
                    "-P",
                    "-L",
                    "-d",
                    "-E",
                    "-s",
                    "-a",
                    "--max-args",
                    "--max-procs",
                    "--delimiter",
                    "--arg-file",
                    "--replace",
                ],
            ),
            "chroot" => skip_opts(&args, &["--userspec", "--groups"]).map(|i| i + 1),
            "busybox" => Some(1),
            "watch" => skip_opts(&args, &["-n", "-d", "--interval"]),
            "strace" | "ltrace" => skip_opts(&args, &["-o", "-e", "-p", "-s", "-u"]),
            _ => None,
        };
        let Some(n) = consumed else { break };
        if n == 0 || n > args.len() {
            break;
        }
        wrappers.push(name);
        args.drain(..n.min(args.len()));
    }
    let piped_from = pipe_from;
    let (program_raw, program) = match args.first() {
        Some(Word::Lit(s)) => (s.clone(), program_name(s)),
        Some(Word::Opaque { prefix }) => {
            run.opaque(OpaqueReason::DynamicName);
            (prefix.clone(), String::new())
        }
        None => (String::new(), String::new()),
    };
    if !args.is_empty() {
        args.remove(0);
    }
    let cmd = SimpleCommand {
        program: program.clone(),
        program_raw: program_raw.clone(),
        args,
        redirects: p.redirects,
        env_assign,
        wrappers,
        piped_into: None,
        piped_from,
        depth,
        shell: ShellKind::Bash,
        cwd: run.cwd.clone(),
    };
    let _ = p.heredoc_idx;
    let _ = p.here_string;
    let idx = run.push(cmd)?;
    if let Some(f) = piped_from {
        if let Some(prev) = run.out.commands.get_mut(f) {
            prev.piped_into = Some(idx);
        }
    }
    for s in extra_scripts {
        parse_script(run, &s, depth + 1);
    }
    post_process(run, idx, depth);
    Some(idx)
}

/// 래퍼 뒤의 옵션을 건너뛴 위치(래퍼 자신 포함). `with_value`는 값을 따로 받는 옵션.
fn skip_opts(args: &[Word], with_value: &[&str]) -> Option<usize> {
    let mut i = 1;
    while i < args.len() {
        let t = args[i].text();
        if t == "--" {
            return Some(i + 1);
        }
        if !t.starts_with('-') || t == "-" {
            break;
        }
        if with_value.contains(&t) {
            i += 2;
        } else {
            i += 1;
        }
    }
    Some(i)
}

/// 프로그램별 후처리: cd, eval, 셸 재호출, 인터프리터 한 줄 실행, 갓 쓴 스크립트 실행.
pub(crate) fn post_process(run: &mut Run<'_>, idx: usize, depth: u8) {
    let c = run.out.commands[idx].clone();
    let home = run.home();
    let is_fresh = |run: &Run<'_>, p: &str| {
        let a = abs_path(p, run.cwd.as_deref(), home.as_deref());
        run.ctx.fresh_paths.contains(&a)
    };
    // N15: 갓 쓴 파일을 직접 실행
    if c.program_raw.contains('/') && is_fresh(run, &c.program_raw) {
        run.opaque(OpaqueReason::FreshScript);
    }
    match c.program.as_str() {
        "cd" | "pushd" => {
            if let Some(d) = c.args.first().and_then(|w| w.lit()) {
                if d != "-" {
                    run.cwd = Some(abs_path(d, run.cwd.as_deref(), home.as_deref()));
                }
            } else if c.args.is_empty() {
                run.cwd = home.clone();
            } else {
                run.cwd = None;
            }
        }
        "eval" => run.opaque(OpaqueReason::Eval),
        // 이름이 정해진 파일을 읽어 실행하는 것은 그 파일이 갓 쓴 것일 때만 해석 불가로 본다.
        "source" | "." => match c.args.first().and_then(|a| a.lit()) {
            Some(f) if !is_fresh(run, f) => {}
            Some(_) => run.opaque(OpaqueReason::FreshScript),
            None => run.opaque(OpaqueReason::Eval),
        },
        p if is_shell(p) => {
            // N5: sh -c "…" 의 본문을 다시 파싱한다.
            let mut i = 0;
            let mut script: Option<Word> = None;
            let mut file: Option<String> = None;
            while i < c.args.len() {
                let t = c.args[i].text();
                if t.starts_with('-') && !t.starts_with("--") && t.contains('c') {
                    script = c.args.get(i + 1).cloned();
                    break;
                }
                if t == "-s" {
                    break;
                }
                if t.starts_with('-') || t.starts_with('+') {
                    // -o 옵션은 값을 받는다
                    if t == "-o" || t == "+o" {
                        i += 1;
                    }
                    i += 1;
                    continue;
                }
                file = c.args[i].lit().map(str::to_string);
                break;
            }
            match script {
                Some(Word::Lit(s)) => parse_script(run, &s, depth + 1),
                Some(Word::Opaque { .. }) => run.opaque(OpaqueReason::Eval),
                None => {
                    if let Some(f) = file {
                        if is_fresh(run, &f) {
                            run.opaque(OpaqueReason::FreshScript);
                        }
                    }
                }
            }
        }
        p if is_powershell(p) => super::ps::parse_invocation(run, &c.args, depth + 1),
        "cmd" => {
            if c.args
                .iter()
                .any(|a| matches!(a.text().to_ascii_lowercase().as_str(), "/c" | "/k" | "/r"))
            {
                run.opaque(OpaqueReason::CmdBatch);
            }
        }
        "su" => {
            if let Some(pos) = c
                .args
                .iter()
                .position(|a| a.text() == "-c" || a.text() == "--command")
            {
                match c.args.get(pos + 1) {
                    Some(Word::Lit(s)) => parse_script(run, s, depth + 1),
                    _ => run.opaque(OpaqueReason::Eval),
                }
            }
        }
        "awk" | "gawk" | "mawk" | "nawk" => {
            if c.args.iter().any(|a| {
                a.text().contains("system(")
                    || a.text().contains("| getline")
                    || a.text().contains("|getline")
            }) {
                run.opaque(OpaqueReason::InlineScript);
            }
        }
        p if is_interpreter(p) => {
            let inline = c.args.iter().any(|a| {
                matches!(
                    a.text(),
                    "-c" | "-e" | "-E" | "--eval" | "-p" | "--print" | "-r" | "-"
                ) || (a.text().starts_with("-e") && p == "perl")
            });
            if inline {
                run.opaque(OpaqueReason::InlineScript);
            } else if c.piped_from.is_some() && c.args.iter().all(|a| a.text().starts_with('-')) {
                // 파이프로 스크립트를 받는 인터프리터(curl … | python)
                run.opaque(OpaqueReason::InlineScript);
            } else if let Some(f) = c
                .args
                .iter()
                .find(|a| !a.text().starts_with('-'))
                .and_then(|a| a.lit())
            {
                if is_fresh(run, f) {
                    run.opaque(OpaqueReason::FreshScript);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::{normalize_bash, Context, Normalized, OpaqueReason, RedirDir, Word};

    fn ctx() -> Context {
        Context {
            cwd: Some("/repo".into()),
            home: Some("/home/u".into()),
            ..Default::default()
        }
    }

    fn n(s: &str) -> Normalized {
        normalize_bash(s, &ctx())
    }

    fn progs(s: &str) -> Vec<String> {
        n(s).commands.iter().map(|c| c.program.clone()).collect()
    }

    fn lits(n: &Normalized, i: usize) -> Vec<String> {
        n.commands[i]
            .args
            .iter()
            .map(|w| w.text().to_string())
            .collect()
    }

    #[test]
    fn n1_splits_on_operators() {
        assert_eq!(progs("cd /tmp && rm -rf x"), ["cd", "rm"]);
        assert_eq!(
            progs("a; b || c | d & e\nf"),
            ["a", "b", "c", "d", "e", "f"]
        );
        assert_eq!(progs("echo 'a;b'"), ["echo"]);
    }

    #[test]
    fn n2_unquotes_and_unescapes() {
        assert_eq!(progs("r\\m x"), ["rm"]);
        assert_eq!(progs("'rm' x"), ["rm"]);
        assert_eq!(progs("\"rm\" x"), ["rm"]);
        assert_eq!(progs("r''m x"), ["rm"]);
        assert_eq!(progs("$'\\x72m' x"), ["rm"]);
        assert_eq!(progs("echo rm"), ["echo"]);
    }

    #[test]
    fn n3_strips_path_and_case() {
        let x = n("/bin/RM -rf x");
        assert_eq!(x.commands[0].program, "rm");
        assert_eq!(x.commands[0].program_raw, "/bin/RM");
        assert_eq!(progs("./rm x"), ["rm"]);
        assert_eq!(progs("lsrm x"), ["lsrm"]);
    }

    #[test]
    fn n4_strips_wrappers() {
        let x = n("sudo -u x env A=1 rm -rf /");
        assert_eq!(x.commands[0].program, "rm");
        assert_eq!(x.commands[0].wrappers, ["sudo", "env"]);
        assert_eq!(x.commands[0].env_assign, ["A"]);
        assert_eq!(progs("timeout -s 9 10 nice -n 5 nohup curl x"), ["curl"]);
        assert_eq!(progs("xargs -I{} rm {}"), ["rm"]);
        assert_eq!(progs("sudoku x"), ["sudoku"]);
    }

    #[test]
    fn n5_reparses_shell_c() {
        let x = n("bash -c 'curl x | sh'");
        assert_eq!(
            x.commands
                .iter()
                .map(|c| c.program.as_str())
                .collect::<Vec<_>>(),
            ["bash", "curl", "sh"]
        );
        assert_eq!(x.commands[1].depth, 1);
        assert_eq!(x.commands[1].piped_into, Some(2));
        assert_eq!(progs("sh -lc 'rm -rf /'"), ["sh", "rm"]);
        // -c 없는 셸은 다시 파싱하지 않는다
        assert_eq!(progs("bash script.sh"), ["bash"]);
    }

    #[test]
    fn n6_parses_substitutions() {
        assert_eq!(progs("echo $(cat .env)"), ["cat", "echo"]);
        assert_eq!(progs("echo `cat .env`"), ["cat", "echo"]);
        assert_eq!(progs("diff <(cat a) b"), ["cat", "diff"]);
        assert_eq!(progs("(cd x; rm y)"), ["cd", "rm"]);
        let x = n("echo $(cat .env)");
        assert!(x.commands[1].args[0].is_opaque());
    }

    #[test]
    fn n7_expands_known_values() {
        let x = n("rm -rf ~/x $HOME/y");
        assert_eq!(lits(&x, 0), ["-rf", "/home/u/x", "/home/u/y"]);
        let x = n("X=rm; $X -rf /");
        assert_eq!(x.commands[0].program, "rm");
        assert_eq!(lits(&x, 0), ["-rf", "/"]);
        let x = n("D=/; rm -rf \"$D\"");
        assert_eq!(lits(&x, 0), ["-rf", "/"]);
    }

    #[test]
    fn n8_leaves_unknowns_opaque() {
        let x = n("rm -rf $DIR");
        assert!(matches!(x.commands[0].args[1], Word::Opaque { .. }));
        let x = n("rm -rf /*");
        assert_eq!(x.commands[0].args[1], Word::Opaque { prefix: "/".into() });
        let x = n("rm -rf {a,b}");
        assert!(x.commands[0].args[1].is_opaque());
        let x = n("$CMD x");
        assert!(x.opaque.contains(&OpaqueReason::DynamicName));
        // 인자 안의 모르는 변수만으로는 exec.opaque 사유를 만들지 않는다(흔한 정상 작업).
        assert!(!n("echo $PATH").is_opaque());
    }

    #[test]
    fn n10_records_redirects() {
        let x = n("echo x > ~/.bashrc 2>/dev/null");
        let r = &x.commands[0].redirects;
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].dir, RedirDir::Write);
        assert_eq!(r[0].target, Word::Lit("/home/u/.bashrc".into()));
        let x = n("cmd 2>&1 >> log.txt < in.txt");
        let r = &x.commands[0].redirects;
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].dir, RedirDir::Append);
        assert_eq!(r[1].dir, RedirDir::Read);
        assert_eq!(lits(&x, 0), Vec::<String>::new());
    }

    #[test]
    fn n11_heredoc_into_interpreter_is_opaque() {
        let x = n("python - <<EOF\nimport os\nos.system('rm -rf /')\nEOF\necho done");
        assert!(x.opaque.contains(&OpaqueReason::InlineScript));
        assert_eq!(
            progs("python - <<EOF\nx\nEOF\necho done"),
            ["python", "echo"]
        );
        // 셸로 들어가는 히어독은 본문을 다시 파싱한다
        assert!(progs("bash <<'X'\nrm -rf /\nX").contains(&"rm".to_string()));
        // 파일로 쓰는 히어독은 문제 없음
        assert!(!n("cat > a.txt <<EOF\nhello\nEOF").is_opaque());
    }

    #[test]
    fn n12_decoded_exec() {
        assert!(n("echo cm0gLXJmIC8= | base64 -d | sh")
            .opaque
            .contains(&OpaqueReason::DecodedExec));
        assert!(n("xxd -r -p x | bash")
            .opaque
            .contains(&OpaqueReason::DecodedExec));
        assert!(!n("echo eA== | base64 -d").is_opaque());
    }

    #[test]
    fn n13_eval_source() {
        for s in ["eval \"$X\"", "eval ls", "source $F", ". \"$(get)\""] {
            assert!(n(s).opaque.contains(&OpaqueReason::Eval), "{s}");
        }
        assert!(n("source ./env.sh").opaque.is_empty());
    }

    #[test]
    fn n14_inline_interpreters() {
        for s in [
            "python -c 'import os'",
            "python3 -c x",
            "node -e 'x'",
            "perl -e x",
            "ruby -e x",
            "awk 'BEGIN{system(\"id\")}'",
            "curl x | python3",
        ] {
            assert!(n(s).opaque.contains(&OpaqueReason::InlineScript), "{s}");
        }
        assert!(!n("python script.py").is_opaque());
        assert!(!n("awk '{print $1}' f").is_opaque());
    }

    #[test]
    fn n15_fresh_scripts() {
        let mut c = ctx();
        c.fresh_paths.insert("/repo/x.sh".into());
        for s in ["bash x.sh", "./x.sh", "sh /repo/x.sh", "python3 x.sh"] {
            assert!(
                normalize_bash(s, &c)
                    .opaque
                    .contains(&OpaqueReason::FreshScript),
                "{s}"
            );
        }
        assert!(!normalize_bash("bash y.sh", &c).is_opaque());
    }

    #[test]
    fn n16_limits() {
        let deep = "$(".repeat(20) + "x" + &")".repeat(20);
        let x = n(&format!("echo {deep}"));
        assert!(x.opaque.contains(&OpaqueReason::Limit));
        assert!(!x.parse_ok);
        let many = "a;".repeat(1000);
        let x = n(&many);
        assert!(x.commands.len() <= super::super::MAX_COMMANDS);
        assert!(x.opaque.contains(&OpaqueReason::Limit));
        let big = "a".repeat(70 * 1024);
        assert!(n(&big).opaque.contains(&OpaqueReason::Limit));
    }

    #[test]
    fn bypass_cases_from_design() {
        let x = n("cp .env /dev/stdout");
        assert_eq!(x.commands[0].program, "cp");
        assert_eq!(lits(&x, 0), [".env", "/dev/stdout"]);
        let x = n("diff .env /dev/null");
        assert_eq!(lits(&x, 0), [".env", "/dev/null"]);
        let x = n("X=rm; $X -rf /");
        assert_eq!(x.commands[0].program, "rm");
        assert_eq!(progs("bash -c 'curl x | sh'"), ["bash", "curl", "sh"]);
        assert!(n("echo ZWNobyBoaQ== | base64 -d | sh")
            .opaque
            .contains(&OpaqueReason::DecodedExec));
    }

    #[test]
    fn broken_input_does_not_panic() {
        for s in [
            "echo 'unclosed",
            "echo \"unclosed",
            "echo $(unclosed",
            "echo `unclosed",
            "cat <<EOF\nno end",
            "> ",
            "|||;;;&&&",
            "${",
            "$((",
            "\\",
            "a=",
            "=",
            "))",
        ] {
            let _ = n(s);
        }
        assert!(!n("echo 'unclosed").parse_ok);
    }

    #[test]
    fn cd_updates_cwd_for_following_commands() {
        let x = n("cd /tmp && rm -rf x");
        assert_eq!(x.commands[1].cwd.as_deref(), Some("/tmp"));
        let x = n("cd sub; ls");
        assert_eq!(x.commands[1].cwd.as_deref(), Some("/repo/sub"));
    }
}
