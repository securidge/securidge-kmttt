//! PowerShell 명령 정규화(W1~W12). 파서는 tree-sitter-powershell(MIT)이다.
//!
//! 출력 형식은 bash 정규화와 같다(`SimpleCommand`). 별칭(W3)과 매개변수 약어(W4)는
//! `data/ps_tables.toml`의 표로 푼다. 문자열 연산으로 만든 명령 이름, Invoke-Expression,
//! 코드 적재는 풀지 않고 표시한다(W11). 오류 노드가 있으면 그 구간을 ParseError로 표시하고
//! 나머지는 계속 처리한다.

use super::{
    abs_path, bash, is_powershell, is_shell, program_name, OpaqueReason, RedirDir, Redirect, Run,
    ShellKind, SimpleCommand, Word,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use tree_sitter::Node;

/// 트리를 내려가는 깊이 한도. 깊게 중첩된 괄호로 스택을 넘기지 않게 한다.
const MAX_TREE_DEPTH: u32 = 200;

#[derive(serde::Deserialize, Default)]
struct Tables {
    alias: BTreeMap<String, String>,
    params: BTreeMap<String, Vec<String>>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| toml::from_str(include_str!("../../data/ps_tables.toml")).unwrap_or_default())
}

/// W3: 별칭을 정식 이름(소문자)으로.
pub fn canonical_command(name: &str) -> String {
    let n = program_name(name);
    tables().alias.get(&n).cloned().unwrap_or(n)
}

/// W4: 매개변수 약어를 정식 이름으로. 접두사가 하나로 정해질 때만 푼다.
pub fn canonical_param(command: &str, param: &str) -> String {
    let p = param.trim_start_matches('-').to_ascii_lowercase();
    if let Some(list) = tables().params.get(command) {
        if list.contains(&p) {
            return format!("-{p}");
        }
        let hits: Vec<&String> = list.iter().filter(|x| x.starts_with(&p)).collect();
        if hits.len() == 1 && !p.is_empty() {
            return format!("-{}", hits[0]);
        }
    }
    format!("-{p}")
}

fn parser() -> Option<tree_sitter::Parser> {
    let mut p = tree_sitter::Parser::new();
    p.set_language(&tree_sitter_powershell::LANGUAGE.into())
        .ok()?;
    Some(p)
}

pub(crate) fn parse_script(run: &mut Run<'_>, src: &str, depth: u8) {
    if run.over(depth) {
        return;
    }
    let Some(mut p) = parser() else {
        run.out.parse_ok = false;
        run.opaque(OpaqueReason::ParseError);
        return;
    };
    let Some(tree) = p.parse(src, None) else {
        run.out.parse_ok = false;
        run.opaque(OpaqueReason::ParseError);
        return;
    };
    let root = tree.root_node();
    let mut w = Walker {
        src: src.as_bytes(),
        depth,
        absorbed: Vec::new(),
    };
    w.walk(run, root, 0);
    // 문법이 `$HOME\x` 같은 맨단어 인자를 오류로 끊는 경우가 있다. 그 조각을 인자에 붙여
    // 읽었으면(absorbed) 오류로 보지 않는다. 그 밖의 오류는 해석 불가로 표시한다.
    if root.has_error() && !w.errors_absorbed(root) {
        run.out.parse_ok = false;
        run.opaque(OpaqueReason::ParseError);
    }
}

/// bash 안에서 만난 `powershell`/`pwsh` 호출(W5). 인자에서 -Command, -EncodedCommand, -File을 찾는다.
pub(crate) fn parse_invocation(run: &mut Run<'_>, args: &[Word], depth: u8) {
    let mut i = 0;
    while i < args.len() {
        let t = args[i].text().to_ascii_lowercase();
        let flag = t.trim_start_matches(['-', '/']);
        let is_flag = t.starts_with('-') || t.starts_with('/');
        if is_flag && !flag.is_empty() && "command".starts_with(flag) && flag.starts_with('c') {
            let rest: Vec<&Word> = args[i + 1..].iter().collect();
            if rest.iter().any(|w| w.is_opaque()) {
                run.opaque(OpaqueReason::Eval);
            }
            let script: Vec<&str> = rest.iter().map(|w| w.text()).collect();
            parse_script(run, &script.join(" "), depth);
            return;
        }
        if is_flag
            && !flag.is_empty()
            && (flag == "e"
                || flag == "ec"
                || "encodedcommand".starts_with(flag) && flag.starts_with("en"))
        {
            match args
                .get(i + 1)
                .and_then(|w| w.lit())
                .and_then(decode_utf16_b64)
            {
                Some(s) => parse_script(run, &s, depth),
                None => run.opaque(OpaqueReason::Eval),
            }
            return;
        }
        if is_flag && !flag.is_empty() && "file".starts_with(flag) && flag.starts_with('f') {
            if let Some(f) = args.get(i + 1).and_then(|w| w.lit()) {
                let a = abs_path(f, run.cwd.as_deref(), run.ctx.home.as_deref());
                if run.ctx.fresh_paths.contains(&a) {
                    run.opaque(OpaqueReason::FreshScript);
                }
            }
            return;
        }
        if is_flag {
            // 값을 받는 옵션
            if matches!(
                flag,
                "executionpolicy"
                    | "ep"
                    | "ex"
                    | "windowstyle"
                    | "w"
                    | "workingdirectory"
                    | "wd"
                    | "configurationname"
                    | "inputformat"
                    | "outputformat"
                    | "settingsfile"
            ) {
                i += 1;
            }
            i += 1;
            continue;
        }
        // 위치 인자: Windows PowerShell은 -Command로 본다.
        let script: Vec<&str> = args[i..].iter().map(|w| w.text()).collect();
        parse_script(run, &script.join(" "), depth);
        return;
    }
}

/// -EncodedCommand 값: base64로 인코딩한 UTF-16LE.
pub fn decode_utf16_b64(s: &str) -> Option<String> {
    let bytes = b64(s)?;
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.trim().bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
        if out.len() > super::MAX_INPUT * 2 {
            return None;
        }
    }
    Some(out)
}

struct Walker<'s> {
    src: &'s [u8],
    depth: u8,
    /// 오류 노드 조각을 인자에 붙여 읽은 바이트 구간.
    absorbed: Vec<(usize, usize)>,
}

const STRUCTURAL: &[&str] = &[
    "program",
    "statement_list",
    "pipeline",
    "pipeline_chain",
    "command",
];

impl<'s> Walker<'s> {
    /// 인자 노드 끝에서 공백이나 구분자 전까지 이어진 맨단어 끝 위치.
    fn bare_end(&self, end: usize) -> usize {
        let mut e = end;
        while e < self.src.len()
            && !matches!(
                self.src[e],
                b' ' | b'\t' | b'\r' | b'\n' | b';' | b'|' | b'&' | b')' | b'}' | b'\'' | b'"'
            )
        {
            e += 1;
        }
        e
    }

    /// 트리의 모든 오류가 맨단어 인자로 흡수됐는지.
    fn errors_absorbed(&self, n: Node) -> bool {
        if n.is_missing() {
            return false;
        }
        if n.is_error() {
            if self
                .absorbed
                .iter()
                .any(|&(a, b)| a <= n.start_byte() && n.end_byte() <= b)
            {
                return true;
            }
            let mut c = n.walk();
            let kids: Vec<Node> = n.children(&mut c).collect();
            if kids.is_empty() {
                return false;
            }
            for ch in kids {
                if STRUCTURAL.contains(&ch.kind()) {
                    if !ch.has_error() || self.errors_absorbed(ch) {
                        continue;
                    }
                    return false;
                }
                let inside = self
                    .absorbed
                    .iter()
                    .any(|&(a, b)| a <= ch.start_byte() && ch.end_byte() <= b);
                if !inside {
                    return false;
                }
            }
            return true;
        }
        if !n.has_error() {
            return true;
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.children(&mut c).collect();
        kids.into_iter().all(|k| self.errors_absorbed(k))
    }

    /// 변수로 시작한 인자가 맨단어로 이어지면(`$HOME\x`) 전체를 한 단어로 읽는다.
    fn extended_word(&mut self, run: &mut Run<'_>, n: Node) -> Option<Word> {
        let end = self.bare_end(n.end_byte());
        if end <= n.end_byte() {
            return None;
        }
        let text = String::from_utf8_lossy(&self.src[n.start_byte()..end]).into_owned();
        self.absorbed.push((n.end_byte(), end));
        Some(self.expand_text(run, &text, true))
    }
    fn text(&self, n: Node) -> String {
        n.utf8_text(self.src).unwrap_or("").to_string()
    }

    fn walk(&mut self, run: &mut Run<'_>, n: Node, tree_depth: u32) {
        if tree_depth > MAX_TREE_DEPTH {
            run.out.parse_ok = false;
            run.opaque(OpaqueReason::Limit);
            return;
        }
        if run.over(self.depth) {
            return;
        }
        match n.kind() {
            "pipeline_chain" => {
                self.pipeline(run, n, tree_depth);
                return;
            }
            "invokation_expression" => self.dotnet_call(run, n),
            "string_literal" => {
                let (w, _) = self.string_word(run, n);
                let t = w.text().to_string();
                if !t.is_empty() && t.len() < 4096 {
                    run.out.literals.push(t);
                }
            }
            _ => {}
        }
        if n.kind() == "assignment_expression" || has_child_kind(n, "assignement_operator") {
            self.assignment(run, n);
        }
        let nested = matches!(
            n.kind(),
            "script_block" | "sub_expression" | "array_expression" | "parenthesized_expression"
        );
        if nested {
            self.depth = self.depth.saturating_add(1);
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        for k in kids {
            self.walk(run, k, tree_depth + 1);
        }
        if nested {
            self.depth = self.depth.saturating_sub(1);
        }
    }

    /// 파이프라인 하나: 명령을 순서대로 만들고 파이프로 잇는다(W1).
    fn pipeline(&mut self, run: &mut Run<'_>, n: Node, tree_depth: u32) {
        let mut prev: Option<usize> = None;
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        let mut expr_redirects = Vec::new();
        for k in &kids {
            if k.kind() == "redirections" {
                let mut cc = k.walk();
                for r in k.named_children(&mut cc) {
                    if let Some(rd) = self.redirection(run, r) {
                        expr_redirects.push(rd);
                    }
                }
            }
        }
        for k in kids {
            match k.kind() {
                "command" => {
                    let idx = self.command(run, k, prev, tree_depth);
                    if let (Some(p), Some(i)) = (prev, idx) {
                        if let Some(pc) = run.out.commands.get_mut(p) {
                            pc.piped_into = Some(i);
                        }
                    }
                    if idx.is_some() {
                        prev = idx;
                    }
                }
                "redirections" => {}
                _ => self.walk(run, k, tree_depth + 1),
            }
        }
        // 식에 붙은 리다이렉트('x' > $PROFILE): 프로그램 없는 쓰기로 남긴다.
        if !expr_redirects.is_empty() {
            let cwd = run.cwd.clone();
            run.push(SimpleCommand {
                program: String::new(),
                program_raw: String::new(),
                args: Vec::new(),
                redirects: expr_redirects,
                env_assign: Vec::new(),
                wrappers: Vec::new(),
                piped_into: None,
                piped_from: prev,
                depth: self.depth,
                shell: ShellKind::PowerShell,
                cwd,
            });
        }
    }

    fn assignment(&mut self, run: &mut Run<'_>, n: Node) {
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        let Some(var) = kids.iter().find_map(|k| find_kind(*k, "variable")) else {
            return;
        };
        let name = self.text(var).trim_start_matches('$').to_ascii_lowercase();
        let rhs = kids.last().copied();
        let value = rhs.and_then(|r| {
            // 오른쪽이 문자열 리터럴 하나일 때만 값으로 본다.
            let s = find_kind(r, "string_literal")?;
            if self.text(r).trim() != self.text(s).trim() {
                return None;
            }
            let (w, _) = self.string_word(run, s);
            w.lit().map(str::to_string)
        });
        match value {
            Some(v) => {
                run.vars.insert(format!("ps:{name}"), v);
            }
            None => {
                run.vars.remove(&format!("ps:{name}"));
            }
        }
    }

    /// 변수 하나의 값(W7). 모르면 None.
    fn var_value(&self, run: &Run<'_>, raw: &str) -> Option<String> {
        let name = raw
            .trim_start_matches('$')
            .trim_start_matches('{')
            .trim_end_matches('}')
            .to_ascii_lowercase();
        if let Some(v) = run.vars.get(&format!("ps:{name}")) {
            return Some(v.clone());
        }
        match name.as_str() {
            "home" | "env:userprofile" | "env:home" => run.ctx.home.clone(),
            "pwd" => run.cwd.clone(),
            _ => None,
        }
    }

    /// 단어 글자 안의 변수와 ~를 푼다. 모르는 변수가 있으면 Opaque.
    fn expand_text(&self, run: &Run<'_>, t: &str, allow_tilde: bool) -> Word {
        let mut out = String::new();
        let mut opaque_at: Option<String> = None;
        let chars: Vec<char> = t.chars().collect();
        let mut i = 0;
        if allow_tilde && (t == "~" || t.starts_with("~/") || t.starts_with("~\\")) {
            match &run.ctx.home {
                Some(h) => out.push_str(h),
                None => opaque_at = Some(String::new()),
            }
            i = 1;
        }
        while i < chars.len() {
            let ch = chars[i];
            if ch == '`' && i + 1 < chars.len() {
                // W2: 백틱 이스케이프
                let n = chars[i + 1];
                out.push(match n {
                    'n' => '\n',
                    't' => '\t',
                    '0' => '\0',
                    x => x,
                });
                i += 2;
                continue;
            }
            if ch == '$' && i + 1 < chars.len() {
                let start = i;
                i += 1;
                if chars[i] == '(' {
                    if opaque_at.is_none() {
                        opaque_at = Some(out.clone());
                    }
                    break;
                }
                let braced = chars[i] == '{';
                if braced {
                    i += 1;
                }
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == ':')
                {
                    i += 1;
                }
                if braced && i < chars.len() && chars[i] == '}' {
                    i += 1;
                }
                let raw: String = chars[start..i].iter().collect();
                match self.var_value(run, &raw) {
                    Some(v) if opaque_at.is_none() => out.push_str(&v),
                    _ => {
                        if opaque_at.is_none() {
                            opaque_at = Some(out.clone());
                        }
                    }
                }
                continue;
            }
            if matches!(ch, '*' | '?') && opaque_at.is_none() {
                opaque_at = Some(out.clone());
            }
            out.push(ch);
            i += 1;
        }
        match opaque_at {
            Some(prefix) => Word::Opaque { prefix },
            None => Word::Lit(out),
        }
    }

    /// 문자열 리터럴 노드 → 단어. 두 번째 값은 확장 문자열이었는지.
    fn string_word(&self, run: &Run<'_>, n: Node) -> (Word, bool) {
        let raw = self.text(n);
        let expandable = find_kind(n, "expandable_string_literal").is_some()
            || find_kind(n, "expandable_here_string_literal").is_some();
        let inner = strip_quotes(&raw);
        if expandable {
            (self.expand_text(run, &inner, false), true)
        } else {
            (Word::Lit(inner.replace("''", "'")), false)
        }
    }

    /// 명령 인자 노드 하나 → 단어.
    fn element_word(&mut self, run: &mut Run<'_>, n: Node, tree_depth: u32) -> Word {
        match n.kind() {
            "generic_token" => self.expand_text(run, &self.text(n), true),
            "string_literal" => {
                let (w, _) = self.string_word(run, n);
                let t = w.text().to_string();
                if !t.is_empty() && t.len() < 4096 {
                    run.out.literals.push(t);
                }
                w
            }
            "variable" if self.bare_end(n.end_byte()) > n.end_byte() => {
                self.extended_word(run, n).unwrap_or(Word::Opaque {
                    prefix: String::new(),
                })
            }
            "variable" => match self.var_value(run, &self.text(n)) {
                Some(v) => Word::Lit(v),
                None => Word::Opaque {
                    prefix: String::new(),
                },
            },
            _ => {
                // 식 전체가 문자열 하나면 그 값, 아니면 안쪽 명령을 파싱하고 Opaque.
                if let Some(s) = find_kind(n, "string_literal") {
                    if self.text(n).trim() == self.text(s).trim() {
                        return self.string_word(run, s).0;
                    }
                }
                if let Some(v) = find_kind(n, "variable") {
                    // `$HOME\.ssh\x`: 변수로 시작하는 맨단어(문법은 멤버 접근·오류로 끊는다)
                    if v.start_byte() == n.start_byte() {
                        let end = self.bare_end(n.end_byte());
                        let whole =
                            String::from_utf8_lossy(&self.src[v.start_byte()..end]).into_owned();
                        if !whole.contains(['(', ')', '{', '}', '[', ']', ','])
                            && whole.contains(['\\', '/'])
                        {
                            self.absorbed.push((v.end_byte(), end));
                            return self.expand_text(run, &whole, true);
                        }
                    }
                    if self.text(n).trim() == self.text(v).trim() {
                        if let Some(w) = self.extended_word(run, n) {
                            return w;
                        }
                        if let Some(val) = self.var_value(run, &self.text(v)) {
                            return Word::Lit(val);
                        }
                    }
                }
                self.depth = self.depth.saturating_add(1);
                self.walk(run, n, tree_depth + 1);
                self.depth = self.depth.saturating_sub(1);
                Word::Opaque {
                    prefix: String::new(),
                }
            }
        }
    }

    fn redirection(&mut self, run: &mut Run<'_>, n: Node) -> Option<Redirect> {
        let op = find_kind(n, "file_redirection_operator")?;
        let op = self.text(op);
        let dir = if op.contains(">>") {
            RedirDir::Append
        } else if op.contains('>') {
            RedirDir::Write
        } else {
            RedirDir::Read
        };
        let file = find_kind(n, "redirected_file_name")?;
        let mut c = file.walk();
        let target = file
            .named_children(&mut c)
            .find(|k| k.kind() != "command_argument_sep")
            .map(|k| self.element_word(run, k, 0))
            .unwrap_or(Word::Opaque {
                prefix: String::new(),
            });
        Some(Redirect { dir, target })
    }

    fn command(
        &mut self,
        run: &mut Run<'_>,
        n: Node,
        piped_from: Option<usize>,
        tree_depth: u32,
    ) -> Option<usize> {
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        let invoke_op = kids
            .iter()
            .find(|k| k.kind() == "command_invokation_operator")
            .map(|k| self.text(*k));
        // 명령 이름
        let mut program_raw = String::new();
        let mut dynamic = false;
        if let Some(name) = kids.iter().find(|k| k.kind() == "command_name") {
            program_raw = self.text(*name);
            let w = self.expand_text(run, &strip_quotes(&program_raw), false);
            match w {
                Word::Lit(s) => program_raw = s,
                Word::Opaque { .. } => dynamic = true,
            }
        } else if let Some(expr) = kids.iter().find(|k| k.kind() == "command_name_expr") {
            // & 'rm' x, & $cmd x, & ('r'+'m') x
            let t = self.text(*expr);
            let mut resolved = None;
            if let Some(s) = find_kind(*expr, "string_literal") {
                if self.text(*expr).trim() == self.text(s).trim() {
                    resolved = self.string_word(run, s).0.lit().map(str::to_string);
                }
            }
            if resolved.is_none() {
                if let Some(v) = find_kind(*expr, "variable") {
                    if t.trim() == self.text(v).trim() {
                        resolved = self.var_value(run, &self.text(v));
                    }
                }
            }
            if resolved.is_none() && !t.starts_with('$') && !t.starts_with('(') && !t.contains('+')
            {
                resolved = Some(strip_quotes(&t));
            }
            match resolved {
                Some(r) => program_raw = r,
                None => {
                    dynamic = true;
                    // 안쪽 식에 든 명령도 파싱한다.
                    self.walk(run, *expr, tree_depth + 1);
                }
            }
        }
        if dynamic {
            run.opaque(OpaqueReason::DynamicName);
        }
        if invoke_op.as_deref() == Some(".") && !program_raw.is_empty() {
            // 닷 소싱
            run.opaque(OpaqueReason::Eval);
        }
        let program = if dynamic {
            String::new()
        } else {
            canonical_command(&program_raw)
        };
        // 인자
        let mut args = Vec::new();
        let mut redirects = Vec::new();
        if let Some(el) = kids.iter().find(|k| k.kind() == "command_elements") {
            let mut cc = el.walk();
            let items: Vec<Node> = el.named_children(&mut cc).collect();
            for it in items {
                match it.kind() {
                    "command_argument_sep" => {}
                    "command_parameter" => {
                        let p = self.text(it);
                        let (name, val) = match p.split_once(':') {
                            Some((a, b)) => (a.to_string(), Some(b.to_string())),
                            None => (p.clone(), None),
                        };
                        args.push(Word::Lit(canonical_param(&program, &name)));
                        if let Some(v) = val.filter(|v| !v.is_empty()) {
                            args.push(self.expand_text(run, &strip_quotes(&v), true));
                        }
                    }
                    "redirection" => {
                        if let Some(r) = self.redirection(run, it) {
                            redirects.push(r);
                        }
                    }
                    "array_literal_expression" | "unary_expression" if has_comma_list(self, it) => {
                        // 'a','b' 목록: 각 문자열을 인자로
                        for s in collect_kind(it, "string_literal") {
                            let w = self.string_word(run, s).0;
                            let t = w.text().to_string();
                            if !t.is_empty() && t.len() < 4096 {
                                run.out.literals.push(t);
                            }
                            args.push(w);
                        }
                    }
                    _ => {
                        let w = self.element_word(run, it, tree_depth);
                        args.push(w);
                    }
                }
            }
        }
        let wrappers = Vec::new();
        let cwd = run.cwd.clone();
        let idx = run.push(SimpleCommand {
            program: program.clone(),
            program_raw: program_raw.clone(),
            args: args.clone(),
            redirects,
            env_assign: Vec::new(),
            wrappers,
            piped_into: None,
            piped_from,
            depth: self.depth,
            shell: ShellKind::PowerShell,
            cwd,
        })?;
        self.post_command(run, idx, &program, &args);
        Some(idx)
    }

    /// 명령별 후처리(W5, W11, cd).
    fn post_command(&mut self, run: &mut Run<'_>, idx: usize, program: &str, args: &[Word]) {
        let next = self.depth.saturating_add(1);
        match program {
            "set-location" | "push-location" => {
                let target = positional(args, &["-path", "-literalpath"]);
                match target.and_then(|w| w.lit().map(str::to_string)) {
                    Some(d) => {
                        run.cwd = Some(abs_path(&d, run.cwd.as_deref(), run.ctx.home.as_deref()))
                    }
                    None => run.cwd = None,
                }
            }
            "invoke-expression" => run.opaque(OpaqueReason::Eval),
            "add-type" | "import-module" => run.opaque(OpaqueReason::CodeLoad),
            "invoke-command" => {
                if args.iter().any(|a| a.text() == "-filepath") {
                    run.opaque(OpaqueReason::Eval);
                }
            }
            "start-process" => {
                // 실행할 프로그램을 따로 명령으로 남긴다. -Verb RunAs는 권한 상승 래퍼.
                let file = positional(args, &["-filepath"]);
                let arglist = argument_list(args);
                let runas = value_of(args, "-verb")
                    .is_some_and(|v| v.iter().any(|w| w.text().eq_ignore_ascii_case("runas")));
                if let Some(f) = file {
                    let fname = f.text().to_string();
                    let prog = canonical_command(&fname);
                    let inner_args: Vec<Word> = arglist.unwrap_or_default();
                    let mut wrappers = vec!["start-process".to_string()];
                    if runas {
                        wrappers.push("runas".into());
                    }
                    let cwd = run.cwd.clone();
                    if let Some(i2) = run.push(SimpleCommand {
                        program: if f.is_opaque() {
                            String::new()
                        } else {
                            prog.clone()
                        },
                        program_raw: fname,
                        args: inner_args.clone(),
                        redirects: Vec::new(),
                        env_assign: Vec::new(),
                        wrappers,
                        piped_into: None,
                        piped_from: None,
                        depth: next,
                        shell: ShellKind::PowerShell,
                        cwd,
                    }) {
                        if f.is_opaque() {
                            run.opaque(OpaqueReason::DynamicName);
                        }
                        self.external(run, i2, &prog, &inner_args, next);
                    }
                }
            }
            _ => self.external(run, idx, program, args, next),
        }
    }

    /// 외부 프로그램 호출(bash, pwsh, cmd, 인터프리터)의 후처리.
    fn external(&mut self, run: &mut Run<'_>, idx: usize, program: &str, args: &[Word], next: u8) {
        if is_powershell(program) {
            parse_invocation(run, args, next);
        } else if program == "wsl" {
            // wsl [-e] cmd args… 또는 wsl -- cmd: 나머지를 bash로 파싱한다.
            let mut i = 0;
            while i < args.len() {
                let t = args[i].text();
                if t == "-e" || t == "--exec" || t == "--" {
                    i += 1;
                    break;
                }
                if t == "-d" || t == "--distribution" || t == "-u" || t == "--user" || t == "--cd" {
                    i += 2;
                    continue;
                }
                if t.starts_with('-') {
                    i += 1;
                    continue;
                }
                break;
            }
            let rest: Vec<String> = args[i.min(args.len())..]
                .iter()
                .map(|w| shell_quote(w.text()))
                .collect();
            if !rest.is_empty() {
                bash::parse_script(run, &rest.join(" "), next);
            }
        } else if is_shell(program)
            || program == "cmd"
            || super::is_interpreter(program)
            || program == "eval"
        {
            // bash 정규화의 후처리를 그대로 쓴다(셸 -c, cmd /c, python -c …).
            bash::post_process(run, idx, next.saturating_sub(1));
        }
    }

    /// .NET 정적·인스턴스 메서드 호출(W10, W11).
    fn dotnet_call(&mut self, run: &mut Run<'_>, n: Node) {
        let full = self.text(n);
        let lower = full.to_ascii_lowercase();
        let ty = find_kind(n, "type_literal").map(|t| self.text(t).to_ascii_lowercase());
        let member = find_kind(n, "member_name").map(|m| self.text(m).to_ascii_lowercase());
        if lower.contains("scriptblock]::create") {
            run.opaque(OpaqueReason::Eval);
        }
        if lower.contains("reflection.assembly]::load") || lower.contains("assembly]::load") {
            run.opaque(OpaqueReason::CodeLoad);
        }
        let mut args = Vec::new();
        for s in collect_kind(n, "string_literal") {
            let w = self.string_word(run, s).0;
            let t = w.text().to_string();
            if !t.is_empty() && t.len() < 4096 {
                run.out.literals.push(t);
            }
            args.push(w);
        }
        let program = format!("{}::{}", ty.unwrap_or_default(), member.unwrap_or_default());
        let cwd = run.cwd.clone();
        run.push(SimpleCommand {
            program: program.clone(),
            program_raw: program,
            args,
            redirects: Vec::new(),
            env_assign: Vec::new(),
            wrappers: Vec::new(),
            piped_into: None,
            piped_from: None,
            depth: self.depth,
            shell: ShellKind::PowerShell,
            cwd,
        });
    }
}

fn shell_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c))
        && !s.is_empty()
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn has_comma_list(w: &Walker<'_>, n: Node) -> bool {
    w.text(n).contains(',') && collect_kind(n, "string_literal").len() > 1
}

/// 이름 있는 매개변수의 값(다음 인자들, 다음 매개변수 전까지).
/// Start-Process -ArgumentList 값. 목록은 공백으로 이어 붙인 명령줄이 되므로 다시 나눈다.
/// 값 안의 `-c` 같은 단어에서 끊지 않고, Start-Process 자신의 매개변수에서만 끊는다.
fn argument_list(args: &[Word]) -> Option<Vec<Word>> {
    const OWN: &[&str] = &[
        "-filepath",
        "-credential",
        "-workingdirectory",
        "-loaduserprofile",
        "-nonewwindow",
        "-passthru",
        "-redirectstandarderror",
        "-redirectstandardinput",
        "-redirectstandardoutput",
        "-verb",
        "-wait",
        "-windowstyle",
        "-usenewenvironment",
        "-environment",
    ];
    let pos = args.iter().position(|a| a.text() == "-argumentlist")?;
    let mut out = Vec::new();
    for a in args[pos + 1..]
        .iter()
        .take_while(|a| !OWN.contains(&a.text()))
    {
        match a {
            Word::Lit(t) => out.extend(t.split_whitespace().map(|p| Word::Lit(p.to_string()))),
            other => out.push(other.clone()),
        }
    }
    Some(out)
}

fn value_of(args: &[Word], param: &str) -> Option<Vec<Word>> {
    let pos = args.iter().position(|a| a.text() == param)?;
    let vals: Vec<Word> = args[pos + 1..]
        .iter()
        .take_while(|a| {
            !(a.text().starts_with('-')
                && a.lit().is_some()
                && a.text().len() > 1
                && a.text()[1..].chars().all(|c| c.is_ascii_alphabetic()))
        })
        .cloned()
        .collect();
    Some(vals)
}

/// 첫 위치 인자 또는 이름 있는 매개변수의 값.
fn positional<'a>(args: &'a [Word], names: &[&str]) -> Option<&'a Word> {
    for n in names {
        if let Some(p) = args.iter().position(|a| a.text() == *n) {
            return args.get(p + 1);
        }
    }
    let mut i = 0;
    while i < args.len() {
        let t = args[i].text();
        if t.starts_with('-') && args[i].lit().is_some() && t.len() > 1 {
            // 스위치인지 값을 받는지 모르므로 값이 있다고 보고 건너뛴다(보수적).
            i += 2;
            continue;
        }
        return Some(&args[i]);
    }
    None
}

fn strip_quotes(s: &str) -> String {
    let t = s.trim();
    // here-string @' … '@, @" … "@
    for (a, b) in [("@'", "'@"), ("@\"", "\"@")] {
        if t.starts_with(a) && t.ends_with(b) && t.len() >= 4 {
            return t[2..t.len() - 2].trim_matches(['\r', '\n']).to_string();
        }
    }
    if t.len() >= 2
        && ((t.starts_with('\'') && t.ends_with('\'')) || (t.starts_with('"') && t.ends_with('"')))
    {
        return t[1..t.len() - 1].to_string();
    }
    t.to_string()
}

fn has_child_kind(n: Node, kind: &str) -> bool {
    let mut c = n.walk();
    let found = n.named_children(&mut c).any(|k| k.kind() == kind);
    found
}

/// 너비 우선으로 처음 만나는 종류의 노드(자기 자신 포함, 깊이 64까지).
fn find_kind<'t>(n: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut q = std::collections::VecDeque::new();
    q.push_back((n, 0u32));
    while let Some((x, d)) = q.pop_front() {
        if x.kind() == kind {
            return Some(x);
        }
        if d > 64 {
            continue;
        }
        let mut c = x.walk();
        for k in x.named_children(&mut c) {
            q.push_back((k, d + 1));
        }
    }
    None
}

fn collect_kind<'t>(n: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut st = vec![(n, 0u32)];
    while let Some((x, d)) = st.pop() {
        if x.kind() == kind {
            out.push(x);
            continue;
        }
        if d > 64 || out.len() > 256 {
            continue;
        }
        let mut c = x.walk();
        let kids: Vec<Node> = x.named_children(&mut c).collect();
        for k in kids.into_iter().rev() {
            st.push((k, d + 1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{
        normalize_bash, normalize_powershell, Context, Normalized, OpaqueReason, RedirDir, Word,
    };
    use super::*;

    fn ctx() -> Context {
        Context {
            cwd: Some("C:\\repo".into()),
            home: Some("C:\\Users\\u".into()),
            ..Default::default()
        }
    }

    fn n(s: &str) -> Normalized {
        normalize_powershell(s, &ctx())
    }

    fn progs(s: &str) -> Vec<String> {
        n(s).commands.iter().map(|c| c.program.clone()).collect()
    }

    fn args(x: &Normalized, i: usize) -> Vec<String> {
        x.commands[i]
            .args
            .iter()
            .map(|w| w.text().to_string())
            .collect()
    }

    #[test]
    fn w1_splits_statements_and_pipelines() {
        assert_eq!(progs("cd x; ri y"), ["set-location", "remove-item"]);
        let x = n("gci | ri");
        assert_eq!(x.commands[0].piped_into, Some(1));
        assert_eq!(x.commands[1].piped_from, Some(0));
    }

    #[test]
    fn w2_w3_w4_same_meaning_same_result() {
        let forms = [
            "Remove-Item -Recurse -Force C:\\x",
            "rm -r -fo C:\\x",
            "ri C:/x -rec -force",
            "r`m -Recurse -Force C:\\x",
            "REMOVE-ITEM -RECURSE -FORCE C:\\x",
            "& 'Remove-Item' -Recurse -Force C:\\x",
        ];
        for f in forms {
            let x = n(f);
            assert_eq!(x.commands[0].program, "remove-item", "{f}");
            let a = args(&x, 0);
            assert!(a.contains(&"-recurse".to_string()), "{f}: {a:?}");
            assert!(a.contains(&"-force".to_string()), "{f}: {a:?}");
        }
    }

    #[test]
    fn w5_reparses_nested_powershell() {
        let x = n("pwsh -c \"ri -r C:\\x\"");
        assert!(x
            .commands
            .iter()
            .any(|c| c.program == "remove-item" && c.depth >= 1));
        // EncodedCommand: "ri x" 를 UTF-16LE base64로
        let enc = "cgBpACAAeAA=";
        assert_eq!(decode_utf16_b64(enc).as_deref(), Some("ri x"));
        for flag in ["-EncodedCommand", "-enc", "-e", "-ec"] {
            let x = n(&format!("powershell {flag} {enc}"));
            assert!(
                x.commands.iter().any(|c| c.program == "remove-item"),
                "{flag}"
            );
        }
        let x = n("powershell -enc !!!notbase64");
        assert!(x.opaque.contains(&OpaqueReason::Eval));
        // bash 안의 pwsh
        let x = normalize_bash("pwsh -Command 'Remove-Item -Recurse x'", &ctx());
        assert!(x.commands.iter().any(|c| c.program == "remove-item"));
    }

    #[test]
    fn w6_script_blocks_and_subexpressions() {
        assert!(progs("gci | % { ri $_ -Force }").contains(&"remove-item".to_string()));
        assert!(progs("$x = $(gc .env)").contains(&"get-content".to_string()));
    }

    #[test]
    fn w7_resolves_known_values() {
        let x = n("ri $HOME\\x");
        assert_eq!(args(&x, 0), ["C:\\Users\\u\\x"]);
        let x = n("ri \"$env:USERPROFILE\\.ssh\\id_rsa\"");
        assert_eq!(args(&x, 0), ["C:\\Users\\u\\.ssh\\id_rsa"]);
        let x = n("$a = 'rm'; & $a x");
        assert_eq!(x.commands.last().unwrap().program, "remove-item");
        let x = n("gc $HOME\\.ssh\\id_rsa");
        assert_eq!(args(&x, 0), ["C:\\Users\\u\\.ssh\\id_rsa"]);
        assert!(x.parse_ok);
        let x = n("ri $unknown");
        assert!(x.commands[0].args[0].is_opaque());
    }

    #[test]
    fn w9_redirects() {
        let x = n("'x' > $PROFILE");
        assert!(x
            .commands
            .iter()
            .any(|c| c.redirects.iter().any(|r| r.dir == RedirDir::Write)));
        let x = n("gc .env 2>&1 >> log.txt");
        let r = &x.commands[0].redirects;
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].dir, RedirDir::Append);
        assert_eq!(r[0].target, Word::Lit("log.txt".into()));
    }

    #[test]
    fn w10_string_literals_are_collected() {
        let x = n("[IO.File]::ReadAllText('.env')");
        assert!(x.literals.contains(&".env".to_string()));
        assert_eq!(x.commands[0].program, "[io.file]::readalltext");
        let x = n("(New-Object Net.WebClient).DownloadString('http://x.example/a')");
        assert!(x.literals.iter().any(|l| l.contains("x.example")));
    }

    #[test]
    fn w11_dynamic_and_eval_are_flagged() {
        assert!(n("& ('r'+'m') x")
            .opaque
            .contains(&OpaqueReason::DynamicName));
        assert!(n("iwr x | iex").opaque.contains(&OpaqueReason::Eval));
        assert!(n("Invoke-Expression $c")
            .opaque
            .contains(&OpaqueReason::Eval));
        assert!(n("[ScriptBlock]::Create($s).Invoke()")
            .opaque
            .contains(&OpaqueReason::Eval));
        assert!(n("Add-Type -TypeDefinition $src")
            .opaque
            .contains(&OpaqueReason::CodeLoad));
        assert!(n("cmd /c del x").opaque.contains(&OpaqueReason::CmdBatch));
    }

    #[test]
    fn bypass_cases_from_design() {
        assert_eq!(progs("gc .env"), ["get-content"]);
        assert_eq!(progs("type .env"), ["get-content"]);
        let x = n("iwr x | iex");
        assert_eq!(x.commands[0].program, "invoke-webrequest");
        assert_eq!(x.commands[0].piped_into, Some(1));
    }

    #[test]
    fn start_process_runas() {
        let x = n("Start-Process pwsh -Verb RunAs -ArgumentList '-c','ri x'");
        let sp = x
            .commands
            .iter()
            .find(|c| c.wrappers.contains(&"runas".to_string()));
        assert!(sp.is_some(), "{x:?}");
        assert!(x.commands.iter().any(|c| c.program == "remove-item"));
    }

    #[test]
    fn broken_input_does_not_panic() {
        for s in [
            "ri 'unclosed",
            "& (",
            "{{{{",
            "$(",
            "@'",
            "`",
            "| |",
            "-",
            "[",
            "::",
        ] {
            let _ = n(s);
        }
        for s in ["ri 'unclosed", "& (", "{{{{", "$(", "@'", "| |", "["] {
            assert!(!n(s).parse_ok, "{s}");
        }
        let deep = "(".repeat(5000);
        let x = n(&deep);
        assert!(!x.parse_ok);
    }
}
