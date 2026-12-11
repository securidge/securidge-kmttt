//! 이그레스 프록시: 격리된 pane의 HTTP(S) 요청을 도메인 허용 목록으로 거른다.
//! HTTPS는 CONNECT 터널(내용은 보지 않음), HTTP는 절대 URI 요청을 지원한다.
//! 환경 변수 프록시라서 프록시를 무시하는 프로그램은 우회할 수 있다(restricted의 한계).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq)]
pub struct EgressEvent {
    pub host: String,
    pub port: u16,
    pub allowed: bool,
    /// 어느 창에서 왔는지. `trusted`면 창 전용 포트로 알아본 값, 아니면 프록시 주소에 넣어 준 표식(화면 표시용).
    pub tag: Option<String>,
    pub trusted: bool,
    /// 외부 접속 잠금 때문에 막혔는지
    pub locked: bool,
}

/// 창 하나의 전용 리스너. 포트로 창을 알아보므로 표식을 믿을 수 있다(D16).
struct PaneListener {
    port: u16,
    /// 잠금: 켜지면 에이전트 서비스 주소만 허용한다(D17).
    locked: Arc<AtomicBool>,
    /// 이 창에만 더하는 허용 주소(프로젝트 프로필)
    extra: Arc<RwLock<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Clone)]
pub struct EgressProxy {
    /// 공용 포트(창 전용 리스너를 열지 못했을 때)
    pub port: u16,
    allow: Arc<RwLock<Vec<String>>>,
    /// 잠금 중에도 허용하는 주소(에이전트 로그인·모델 호출)
    always: Arc<RwLock<Vec<String>>>,
    panes: Arc<Mutex<HashMap<String, PaneListener>>>,
    events: mpsc::UnboundedSender<EgressEvent>,
}

impl EgressProxy {
    /// 127.0.0.1의 빈 포트에서 프록시를 시작한다.
    pub async fn start(
        allow: Vec<String>,
        events: mpsc::UnboundedSender<EgressEvent>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let allow = Arc::new(RwLock::new(allow));
        let always = Arc::new(RwLock::new(Vec::new()));
        let ctx = Ctx {
            allow: allow.clone(),
            always: always.clone(),
            events: events.clone(),
            tag: None,
            locked: None,
            extra: None,
        };
        tokio::spawn(serve(listener, ctx));
        Ok(Self {
            port,
            allow,
            always,
            panes: Arc::new(Mutex::new(HashMap::new())),
            events,
        })
    }

    pub fn set_allow(&self, list: Vec<String>) {
        if let Ok(mut a) = self.allow.write() {
            *a = list;
        }
    }

    /// 잠금 중에도 허용할 주소(에이전트 서비스).
    pub fn set_always(&self, list: Vec<String>) {
        if let Ok(mut a) = self.always.write() {
            *a = list;
        }
    }

    /// 창 전용 리스너를 연다(이미 있으면 그 포트). tokio 런타임 안에서 불러야 한다.
    pub fn open_pane(&self, tag: &str) -> std::io::Result<u16> {
        let mut panes = self
            .panes
            .lock()
            .map_err(|_| std::io::Error::other("lock"))?;
        if let Some(p) = panes.get(tag) {
            return Ok(p.port);
        }
        let std_l = std::net::TcpListener::bind("127.0.0.1:0")?;
        std_l.set_nonblocking(true)?;
        let port = std_l.local_addr()?.port();
        let listener = TcpListener::from_std(std_l)?;
        let locked = Arc::new(AtomicBool::new(false));
        let extra = Arc::new(RwLock::new(Vec::new()));
        let ctx = Ctx {
            allow: self.allow.clone(),
            always: self.always.clone(),
            events: self.events.clone(),
            tag: Some(tag.to_string()),
            locked: Some(locked.clone()),
            extra: Some(extra.clone()),
        };
        let task = tokio::spawn(serve(listener, ctx));
        panes.insert(
            tag.to_string(),
            PaneListener {
                port,
                locked,
                extra,
                task,
            },
        );
        Ok(port)
    }

    /// 창을 닫을 때 리스너를 닫는다.
    pub fn close_pane(&self, tag: &str) {
        if let Ok(mut panes) = self.panes.lock() {
            if let Some(p) = panes.remove(tag) {
                p.task.abort();
            }
        }
    }

    /// 창의 외부 접속 잠금을 켜거나 끈다. 바뀌었으면 true.
    pub fn set_lock(&self, tag: &str, on: bool) -> bool {
        self.panes
            .lock()
            .ok()
            .and_then(|p| {
                p.get(tag)
                    .map(|l| l.locked.swap(on, Ordering::SeqCst) != on)
            })
            .unwrap_or(false)
    }

    pub fn is_locked(&self, tag: &str) -> bool {
        self.panes
            .lock()
            .ok()
            .and_then(|p| p.get(tag).map(|l| l.locked.load(Ordering::SeqCst)))
            .unwrap_or(false)
    }

    /// 창에만 더하는 허용 주소를 바꾼다(프로젝트 프로필). 잠금 중에는 쓰지 않는다.
    pub fn set_pane_extra(&self, tag: &str, list: Vec<String>) {
        if let Ok(p) = self.panes.lock() {
            if let Some(l) = p.get(tag) {
                if let Ok(mut e) = l.extra.write() {
                    *e = list;
                }
            }
        }
    }

    /// 창 전용 리스너가 있는지.
    pub fn has_pane(&self, tag: &str) -> bool {
        self.panes
            .lock()
            .map(|p| p.contains_key(tag))
            .unwrap_or(false)
    }
}

#[derive(Clone)]
struct Ctx {
    allow: Arc<RwLock<Vec<String>>>,
    always: Arc<RwLock<Vec<String>>>,
    events: mpsc::UnboundedSender<EgressEvent>,
    /// 전용 리스너의 창 표식(믿을 수 있음)
    tag: Option<String>,
    locked: Option<Arc<AtomicBool>>,
    extra: Option<Arc<RwLock<Vec<String>>>>,
}

async fn serve(listener: TcpListener, ctx: Ctx) {
    loop {
        let Ok((sock, _)) = listener.accept().await else {
            continue;
        };
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let _ = handle(sock, ctx).await;
        });
    }
}

/// 접미사 일치: "github.com"은 "api.github.com"도 허용한다.
pub fn host_allowed(host: &str, allow: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    allow.iter().any(|d| {
        let d = d.trim_start_matches("*.").to_ascii_lowercase();
        host == d || host.ends_with(&format!(".{d}"))
    })
}

/// 프록시가 받은 요청 머리를 읽은 결과.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: String,
    pub host: String,
    pub port: u16,
    /// 일반 HTTP면 upstream에 보낼 경로(`/…`), CONNECT면 None
    pub origin_form: Option<String>,
    pub version: String,
    /// 요청 줄의 바이트 길이(그 뒤는 그대로 upstream에 보낸다)
    pub head_len: usize,
    /// `Proxy-Authorization: Basic …`의 사용자 이름(창 표식). 영문·숫자·`-`·`_`만, 64자까지.
    pub tag: Option<String>,
}

/// 창마다 프록시 주소에 넣는 표식(`http://<표식>@127.0.0.1:<포트>`). 창 ID의 `:` 등은 `-`로 바꾼다.
pub fn pane_tag(pane: &str) -> String {
    pane.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect()
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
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
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
        if out.len() > 512 {
            return None;
        }
    }
    Some(out)
}

/// 요청 머리에서 `Proxy-Authorization: Basic` 사용자 이름을 꺼낸다.
fn proxy_user(head: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(head);
    let headers = text.split("\r\n\r\n").next().unwrap_or("");
    for line in headers.lines().skip(1) {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        if !k.trim().eq_ignore_ascii_case("proxy-authorization") {
            continue;
        }
        let v = v.trim();
        let cred = v
            .strip_prefix("Basic ")
            .or_else(|| v.strip_prefix("basic "))?;
        let raw = b64_decode(cred)?;
        let user = String::from_utf8_lossy(&raw)
            .split(':')
            .next()
            .unwrap_or("")
            .to_string();
        let tag = pane_tag(&user);
        return (!tag.is_empty()).then_some(tag);
    }
    None
}

/// upstream에 보내기 전에 프록시에만 쓰는 머리(`Proxy-Authorization`, `Proxy-Connection`)를 뺀다.
fn strip_proxy_headers(rest: &[u8]) -> Vec<u8> {
    let end = rest
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
        .unwrap_or(rest.len());
    let (hdr, body) = rest.split_at(end);
    let mut out = Vec::with_capacity(rest.len());
    for line in hdr.split_inclusive(|&b| b == b'\n') {
        let l = String::from_utf8_lossy(line).to_ascii_lowercase();
        if l.starts_with("proxy-authorization:") || l.starts_with("proxy-connection:") {
            continue;
        }
        out.extend_from_slice(line);
    }
    out.extend_from_slice(body);
    out
}

/// 호스트 이름에 쓸 수 있는 글자만 받는다(영문·숫자·`.`·`-`·`_`, 대괄호 IPv6면 16진수와 `:`).
/// 허용 목록 비교와 실제 접속이 같은 이름을 보도록, 이상한 글자가 든 이름은 처음부터 거절한다.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && (host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
            || (host.contains(':')
                && host
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')))
}

/// 요청 머리(빈 줄까지)를 읽는다. 받아들일 수 없으면 돌려줄 응답을 준다.
pub fn parse_request(head: &[u8]) -> Result<Request, &'static [u8]> {
    const BAD: &[u8] = b"HTTP/1.1 400 Bad Request\r\n\r\nkmttt egress proxy\n";
    // 요청 줄 끝: 첫 줄바꿈(앞의 \r은 빼고). 줄 뒤(\r\n 포함)는 그대로 upstream에 보낸다.
    let lf = head.iter().position(|&b| b == b'\n').unwrap_or(head.len());
    let line_end = if lf > 0 && head.get(lf - 1) == Some(&b'\r') {
        lf - 1
    } else {
        lf
    };
    let first = String::from_utf8_lossy(&head[..line_end]).to_string();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let version = parts.next().unwrap_or("HTTP/1.1").to_string();
    let (host, port, origin_form) = if method.eq_ignore_ascii_case("CONNECT") {
        let (h, p) = split_host_port(&target, 443).ok_or(BAD)?;
        (h, p, None)
    } else if let Some(rest) = target.strip_prefix("http://") {
        let (authority, path) = rest
            .split_once('/')
            .map(|(a, p)| (a, format!("/{p}")))
            .unwrap_or((rest, "/".into()));
        let (h, p) = split_host_port(authority, 80).ok_or(BAD)?;
        (h, p, Some(path))
    } else {
        return Err(BAD);
    };
    if !valid_host(&host) || port == 0 || !version.starts_with("HTTP/") {
        return Err(BAD);
    }
    Ok(Request {
        method,
        host,
        port,
        origin_form,
        version,
        head_len: line_end,
        tag: proxy_user(head),
    })
}

fn split_host_port(s: &str, default_port: u16) -> Option<(String, u16)> {
    if let Some(rest) = s.strip_prefix('[') {
        let (h, tail) = rest.split_once(']')?;
        let port = tail
            .strip_prefix(':')
            .and_then(|p| p.parse().ok())
            .unwrap_or(default_port);
        return Some((h.to_string(), port));
    }
    match s.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => {
            Some((h.to_string(), p.parse().ok()?))
        }
        _ => Some((s.to_string(), default_port)),
    }
}

async fn handle(mut client: TcpStream, ctx: Ctx) -> std::io::Result<()> {
    // 요청 머리(빈 줄까지)를 최대 16KB 읽는다.
    let mut head = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        let n = client.read(&mut buf).await?;
        if n == 0 {
            return Ok(());
        }
        head.extend_from_slice(&buf[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if head.len() > 16 * 1024 {
            return client
                .write_all(b"HTTP/1.1 431 Request Header Fields Too Large\r\n\r\n")
                .await;
        }
    }
    let req = match parse_request(&head) {
        Ok(r) => r,
        Err(resp) => return client.write_all(resp).await,
    };
    let Request {
        method,
        host,
        port,
        origin_form,
        version,
        head_len,
        tag,
    } = req;
    let locked = ctx
        .locked
        .as_ref()
        .is_some_and(|l| l.load(Ordering::SeqCst));
    let always = ctx
        .always
        .read()
        .map(|a| host_allowed(&host, &a))
        .unwrap_or(false);
    let allowed = if locked {
        always
    } else {
        always
            || ctx
                .allow
                .read()
                .map(|a| host_allowed(&host, &a))
                .unwrap_or(false)
            || ctx
                .extra
                .as_ref()
                .is_some_and(|e| e.read().map(|a| host_allowed(&host, &a)).unwrap_or(false))
    };
    let trusted = ctx.tag.is_some();
    let _ = ctx.events.send(EgressEvent {
        host: host.clone(),
        port,
        allowed,
        tag: ctx.tag.clone().or(tag),
        trusted,
        locked: locked && !allowed,
    });
    if !allowed {
        let body = if locked {
            format!("kmttt: egress to {host} is locked for this pane after a secret file was read (action policy session flow)\n")
        } else {
            format!("kmttt: egress to {host} is not in the sandbox allow list (policy.toml [sandbox] egress_allow)\n")
        };
        let resp = format!("HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        return client.write_all(resp.as_bytes()).await;
    }
    let mut upstream = match TcpStream::connect((host.as_str(), port)).await {
        Ok(s) => s,
        Err(_) => return client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await,
    };
    match origin_form {
        None => {
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await?
        }
        Some(path) => {
            // 요청 줄을 origin-form으로 바꿔 보낸다. 머리 뒤에 따라온 본문도 그대로 보낸다.
            let rest = strip_proxy_headers(&head[head_len..]);
            upstream
                .write_all(format!("{method} {path} {version}").as_bytes())
                .await?;
            upstream.write_all(&rest).await?;
        }
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn connect_status(port: u16, host: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("CONNECT {host}:443 HTTP/1.1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut buf = vec![0u8; 512];
        let n = s.read(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }

    #[tokio::test]
    async fn pane_listener_lock_allows_only_agent_services() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let p = EgressProxy::start(vec![], tx).await.unwrap();
        p.set_always(vec!["agent.invalid".into()]);
        let port = p.open_pane("w1-p1").unwrap();
        assert_eq!(p.open_pane("w1-p1").unwrap(), port);
        assert_ne!(port, p.port);
        // 허용 목록에 없는 주소: 거부, 창 표식은 포트로 안다.
        let r = connect_status(port, "blocked.invalid").await;
        assert!(r.starts_with("HTTP/1.1 403"), "{r}");
        let ev = rx.recv().await.unwrap();
        assert_eq!(ev.tag.as_deref(), Some("w1-p1"));
        assert!(ev.trusted && !ev.locked);
        // 잠금: 허용 목록에 있어도 막고, 사유가 잠금이다.
        p.set_allow(vec!["allowed.invalid".into()]);
        assert!(p.set_lock("w1-p1", true));
        assert!(!p.set_lock("w1-p1", true));
        let r = connect_status(port, "allowed.invalid").await;
        assert!(r.contains("locked"), "{r}");
        let ev = rx.recv().await.unwrap();
        assert!(ev.locked);
        p.close_pane("w1-p1");
        assert!(!p.has_pane("w1-p1"));
    }

    #[test]
    fn request_parsing() {
        let r = parse_request(b"CONNECT api.example.com:8443 HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        assert_eq!(
            (r.host.as_str(), r.port, r.origin_form.clone()),
            ("api.example.com", 8443, None)
        );
        let r = parse_request(b"GET http://a.example/x?y HTTP/1.0\nHost: a\n\n").unwrap();
        assert_eq!(
            (
                r.host.as_str(),
                r.port,
                r.origin_form.as_deref(),
                r.version.as_str()
            ),
            ("a.example", 80, Some("/x?y"), "HTTP/1.0")
        );
        assert_eq!(r.head_len, b"GET http://a.example/x?y HTTP/1.0".len());
        let r = parse_request(b"CONNECT [::1]:443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.host, "::1");
        // 허용 목록 비교와 실제 접속 이름이 어긋날 수 있는 글자는 거절
        for bad in [
            &b"CONNECT evil.com#.allowed.com:443 HTTP/1.1\r\n\r\n"[..],
            b"GET http://evil.com\x00.allowed.com/ HTTP/1.1\r\n\r\n",
            b"GET http://user@allowed.com/ HTTP/1.1\r\n\r\n",
            b"CONNECT allowed.com:0 HTTP/1.1\r\n\r\n",
            b"CONNECT allowed.com:99999 HTTP/1.1\r\n\r\n",
            b"GET /relative HTTP/1.1\r\n\r\n",
            b"CONNECT  HTTP/1.1\r\n\r\n",
        ] {
            assert!(
                parse_request(bad).is_err(),
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn pane_tag_from_proxy_authorization() {
        // "w1-p3:" → base64 "dzEtcDM6"
        let r = parse_request(b"CONNECT a.example:443 HTTP/1.1\r\nHost: a\r\nProxy-Authorization: Basic dzEtcDM6\r\n\r\n").unwrap();
        assert_eq!(r.tag.as_deref(), Some("w1-p3"));
        assert_eq!(pane_tag("w1:p3"), "w1-p3");
        let r = parse_request(b"CONNECT a.example:443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.tag, None);
        // 이상한 글자는 바꾸고, 깨진 값은 무시
        let r = parse_request(
            b"CONNECT a.example:443 HTTP/1.1\r\nproxy-authorization: Basic !!!\r\n\r\n",
        )
        .unwrap();
        assert_eq!(r.tag, None);
        let stripped = strip_proxy_headers(b"\r\nHost: a\r\nProxy-Authorization: Basic dzEtcDM6\r\nProxy-Connection: keep-alive\r\nX: 1\r\n\r\nbody");
        assert_eq!(stripped, b"\r\nHost: a\r\nX: 1\r\n\r\nbody");
    }

    #[test]
    fn suffix_matching() {
        let allow = vec!["github.com".to_string(), "*.npmjs.org".to_string()];
        assert!(host_allowed("github.com", &allow));
        assert!(host_allowed("api.github.com", &allow));
        assert!(host_allowed("registry.npmjs.org", &allow));
        assert!(!host_allowed("evilgithub.com", &allow));
        assert!(!host_allowed("example.com", &allow));
    }

    #[test]
    fn host_port() {
        assert_eq!(
            split_host_port("a.com:8443", 443),
            Some(("a.com".into(), 8443))
        );
        assert_eq!(split_host_port("a.com", 443), Some(("a.com".into(), 443)));
        assert_eq!(split_host_port("[::1]:80", 443), Some(("::1".into(), 80)));
    }

    #[tokio::test]
    async fn connect_denied_and_allowed() {
        // 대상 서버
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tport = target.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut s, _) = target.accept().await.unwrap();
            s.write_all(b"pong").await.unwrap();
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        let p = EgressProxy::start(vec!["127.0.0.1".into()], tx)
            .await
            .unwrap();

        let mut c = TcpStream::connect(("127.0.0.1", p.port)).await.unwrap();
        c.write_all(b"CONNECT evil.example:443 HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        let mut resp = String::new();
        c.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 403"), "{resp}");
        assert!(!rx.recv().await.unwrap().allowed);

        let mut c = TcpStream::connect(("127.0.0.1", p.port)).await.unwrap();
        c.write_all(format!("CONNECT 127.0.0.1:{tport} HTTP/1.1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut resp = vec![0u8; 64];
        let mut got = Vec::new();
        while !String::from_utf8_lossy(&got).contains("pong") {
            let n = c.read(&mut resp).await.unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&resp[..n]);
        }
        let s = String::from_utf8_lossy(&got);
        assert!(s.starts_with("HTTP/1.1 200"), "{s}");
        assert!(s.contains("pong"));
        assert!(rx.recv().await.unwrap().allowed);
    }
}
