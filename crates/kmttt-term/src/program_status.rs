//! OSC 7501 프로그램 상태 보고(program status, rev 0.4).
//!
//! 형식: `ESC ] 7501 ; key=value:key=value ST` (ST는 `ESC \` 또는 BEL).
//! 키: state(필수: idle, working, done, blocked, error, clear), id, kind(blocked일 때 permission,
//! question, auth), progress(0–100, -1은 알 수 없음), app, title, msg(title·msg는 base64).
//! 기능 질의 `ESC ] 7501 ; ? ST`에는 지원하는 상태와 종류로 답한다.
//! 한도를 넘는 보고는 통째로 버린다.

use serde::{Deserialize, Serialize};

/// 시퀀스 전체 한도(바이트)
pub const MAX_SEQ: usize = 4096;
pub const STATES: &[&str] = &["idle", "working", "done", "blocked", "error", "clear"];
pub const KINDS: &[&str] = &["permission", "question", "auth"];

/// 기능 질의에 대한 답
pub fn query_reply() -> Vec<u8> {
    format!(
        "\x1b]7501;?:states={}:kinds={}\x1b\\",
        STATES.join(","),
        KINDS.join(",")
    )
    .into_bytes()
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProgramStatus {
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<String>,
}

fn ident_ok(s: &str, max_segments: usize) -> bool {
    let segs: Vec<&str> = s.split('/').collect();
    !s.is_empty()
        && s.len() <= 128
        && segs.len() <= max_segments
        && segs.iter().all(|g| {
            !g.is_empty()
                && g.len() <= 32
                && g.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c))
        })
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// 화면에 쓸 글자로: base64를 풀고, 제어 문자는 공백으로, 길이는 자른다.
fn text(v: &str, enc_max: usize, dec_max: usize) -> Option<String> {
    if v.len() > enc_max {
        return None;
    }
    let raw = b64(v)
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_else(|| v.to_string());
    Some(
        raw.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(dec_max)
            .collect(),
    )
}

/// 본문(`7501;` 뒤, ST 앞)을 읽는다. 잘못되었으면 None.
pub fn parse(body: &str) -> Option<ProgramStatus> {
    if body.len() > MAX_SEQ - 8 {
        return None;
    }
    let mut s = ProgramStatus::default();
    for pair in body.split(':') {
        let (k, v) = pair.split_once('=')?;
        if k.len() > 16 {
            return None;
        }
        match k {
            "state" => {
                if !STATES.contains(&v) {
                    return None;
                }
                s.state = v.into();
            }
            "id" => {
                if !ident_ok(v, 8) {
                    return None;
                }
                s.id = Some(v.into());
            }
            "kind" => {
                if !KINDS.contains(&v) {
                    return None;
                }
                s.kind = Some(v.into());
            }
            "progress" => {
                let p: i16 = v.parse().ok()?;
                if !(-1..=100).contains(&p) {
                    return None;
                }
                s.progress = Some(p as i8);
            }
            "app" => {
                if !ident_ok(v, 1) {
                    return None;
                }
                s.app = Some(v.into());
            }
            "title" => s.title = Some(text(v, 256, 192)?),
            "msg" => s.msg = Some(text(v, 2732, 2048)?),
            // 모르는 키는 건너뛴다(뒤 버전 호환)
            _ => {}
        }
    }
    if s.state.is_empty() {
        return None;
    }
    if s.state != "blocked" {
        s.kind = None;
    }
    if s.state != "working" && s.state != "blocked" {
        s.progress = None;
    }
    Some(s)
}

/// 바이트열에서 OSC 7501을 찾는다. (마지막 보고, 기능 질의가 있었는지, 끝나지 않은 꼬리)
pub fn scan(bytes: &[u8]) -> (Option<ProgramStatus>, bool, Vec<u8>) {
    const HEAD: &[u8] = b"\x1b]7501;";
    let mut last = None;
    let mut query = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            i += 1;
            continue;
        }
        let rest = &bytes[i..];
        if rest.len() < HEAD.len() {
            if HEAD.starts_with(rest) {
                return (last, query, rest.to_vec());
            }
            break;
        }
        if !rest.starts_with(HEAD) {
            i += 1;
            continue;
        }
        let start = i + HEAD.len();
        let mut j = start;
        let mut end = None;
        while j < bytes.len() && j - i <= MAX_SEQ {
            if bytes[j] == 0x07 {
                end = Some((j, j + 1));
                break;
            }
            if bytes[j] == 0x1b && bytes.get(j + 1) == Some(&b'\\') {
                end = Some((j, j + 2));
                break;
            }
            j += 1;
        }
        match end {
            Some((e, next)) => {
                let body = String::from_utf8_lossy(&bytes[start..e]);
                if body == "?" {
                    query = true;
                } else if let Some(s) = parse(&body) {
                    last = Some(s);
                }
                i = next;
            }
            None if j >= bytes.len() && j - i <= MAX_SEQ => {
                // 청크 경계에서 잘림: 다음 청크와 합쳐 본다
                return (last, query, rest.to_vec());
            }
            None => i = j,
        }
    }
    (last, query, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reports_and_decodes_text() {
        let s =
            parse("state=working:id=build/step1:progress=40:app=claude:msg=Y29tcGlsaW5n").unwrap();
        assert_eq!(s.state, "working");
        assert_eq!(s.id.as_deref(), Some("build/step1"));
        assert_eq!(s.progress, Some(40));
        assert_eq!(s.msg.as_deref(), Some("compiling"));
        let b = parse("state=blocked:kind=permission").unwrap();
        assert_eq!(b.kind.as_deref(), Some("permission"));
        assert!(parse("state=sleeping").is_none());
        assert!(parse("state=working:progress=101").is_none());
        assert!(parse("state=working:id=a b").is_none());
        assert!(parse("id=x").is_none());
        // kind는 blocked일 때만
        assert_eq!(parse("state=idle:kind=auth").unwrap().kind, None);
    }

    #[test]
    fn scans_chunks_queries_and_both_terminators() {
        let (s, q, tail) = scan(b"abc\x1b]7501;state=idle\x07xyz\x1b]7501;?\x1b\\");
        assert_eq!(s.unwrap().state, "idle");
        assert!(q);
        assert!(tail.is_empty());
        let (s, _, tail) = scan(b"x\x1b]7501;state=work");
        assert!(s.is_none());
        let mut joined = tail.clone();
        joined.extend_from_slice(b"ing\x1b\\");
        assert_eq!(scan(&joined).0.unwrap().state, "working");
        let (_, _, tail) = scan(b"x\x1b]75");
        assert_eq!(tail, b"\x1b]75");
        // 한도를 넘으면 버린다
        let mut long = b"\x1b]7501;state=idle:title=".to_vec();
        long.extend(std::iter::repeat_n(b'A', 5000));
        long.extend_from_slice(b"\x07");
        assert!(scan(&long).0.is_none());
    }
}
