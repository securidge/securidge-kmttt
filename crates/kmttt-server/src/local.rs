//! 로컬 백엔드: 사용자가 이미 띄운 로컬 모델 서버(Ollama, LM Studio, llama.cpp, Strata 등)를 찾고,
//! 에이전트 창을 그 서버에 붙이는 명령을 만든다.
//!
//! 원칙
//! - KMttt는 모델을 받거나 돌리지 않는다. 127.0.0.1의 알려진 포트(와 사용자가 적은 localhost 주소)만 묻는다.
//! - LAN·원격 주소는 받지 않는다. 창 환경변수로 비밀이 다른 곳에 새지 않게 하기 위해서다.
//! - 사용자 전역 설정(~/.claude, ~/.codex)은 건드리지 않는다. 그 창에서 시작하는 명령에만 붙인다.
//! - 감지는 사람이 에이전트 실행 창을 열 때만 한다(앱 시작 시간에 영향 없음).

use std::time::Duration;

use kmttt_proto::types::LocalBackend;
use serde_json::{json, Value};

/// 기본으로 묻는 포트: Ollama, LM Studio, llama.cpp·Strata.
pub const DEFAULT_PORTS: [u16; 3] = [11434, 1234, 8080];
const TIMEOUT: Duration = Duration::from_millis(700);
const MAX_MODELS: usize = 30;

/// localhost 주소만 받아 `http://127.0.0.1:PORT` 꼴로 바꾼다. 경로·질의·사용자 정보는 버린다.
pub fn normalize_url(raw: &str) -> Result<String, String> {
    let s = raw.trim().trim_end_matches('/');
    let rest = s
        .strip_prefix("http://")
        .ok_or("only http://localhost addresses are allowed")?;
    let rest = rest.strip_suffix("/v1").unwrap_or(rest);
    if rest.contains(['/', '@', '?', '#', ' ']) {
        return Err("give only http://localhost:PORT".into());
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) if !h.ends_with('[') && !p.contains(']') => (h, p),
        _ => return Err("the address needs a port, e.g. http://127.0.0.1:8000".into()),
    };
    let port: u16 = port.parse().map_err(|_| "bad port")?;
    if port == 0 {
        return Err("bad port".into());
    }
    match host.to_ascii_lowercase().as_str() {
        "127.0.0.1" | "localhost" | "[::1]" => {}
        _ => return Err("only localhost (127.0.0.1) addresses are allowed".into()),
    }
    let host = if host == "[::1]" {
        "[::1]"
    } else {
        "127.0.0.1"
    };
    Ok(format!("http://{host}:{port}"))
}

/// 모델 이름: 명령줄에 그대로 넣으므로 셸에 의미 있는 글자를 막는다.
pub fn valid_model(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 128
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/' | '@'))
}

fn port_of(url: &str) -> u16 {
    url.rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0)
}

/// 서버 이름 추정(표시용). 같은 포트를 여러 서버가 쓰므로 단정하지 않는다.
fn guess_server(url: &str, ollama: bool) -> &'static str {
    if ollama {
        return "ollama";
    }
    match port_of(url) {
        1234 => "lmstudio",
        _ => "local",
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        // 창의 HTTP(S)_PROXY를 따르면 localhost 질의가 프록시로 나간다.
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn get_json(a: &ureq::Agent, url: &str) -> Option<Value> {
    let mut r = a.get(url).call().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let text = r
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .ok()?;
    serde_json::from_str(&text).ok()
}

/// `/v1/models`(OpenAI 호환) 응답에서 모델 이름을 뽑는다.
pub fn parse_models(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        // 임베딩 모델은 에이전트에 쓸 수 없다.
        .filter(|id| !id.to_ascii_lowercase().contains("embed"))
        .filter(|id| valid_model(id))
        .map(String::from)
        .take(MAX_MODELS)
        .collect();
    out.dedup();
    out
}

/// 서버 하나를 묻는다. 응답이 없으면 None.
pub fn probe(url: &str) -> Option<Value> {
    let a = agent();
    let models = get_json(&a, &format!("{url}/v1/models"))?;
    let models = parse_models(&models);
    let ollama =
        get_json(&a, &format!("{url}/api/version")).is_some_and(|v| v["version"].is_string());
    Some(json!({
        "url": url,
        "port": port_of(url),
        "server": guess_server(url, ollama),
        "models": models,
    }))
}

/// 기본 포트와 사용자 주소를 동시에 묻는다(블로킹, 최대 약 1.5초).
pub fn detect(extra: &[String]) -> Vec<Value> {
    let mut urls: Vec<String> = DEFAULT_PORTS
        .iter()
        .map(|p| format!("http://127.0.0.1:{p}"))
        .collect();
    for e in extra {
        if let Ok(u) = normalize_url(e) {
            if !urls.contains(&u) {
                urls.push(u);
            }
        }
    }
    let handles: Vec<_> = urls
        .into_iter()
        .map(|u| std::thread::spawn(move || probe(&u)))
        .collect();
    handles
        .into_iter()
        .filter_map(|h| h.join().ok().flatten())
        .collect()
}

/// 셸 종류: 환경변수를 붙이는 문법이 다르다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    Posix,
    PowerShell,
    Cmd,
}

pub fn shell_kind(program: &str) -> ShellKind {
    let p = kmttt_policy::normalize::program_name(program);
    match p.as_str() {
        "pwsh" | "powershell" => ShellKind::PowerShell,
        "cmd" => ShellKind::Cmd,
        _ => ShellKind::Posix,
    }
}

/// 에이전트 명령에 로컬 백엔드를 붙인 셸 한 줄.
///
/// - Claude Code: 그 명령에만 ANTHROPIC_BASE_URL·ANTHROPIC_AUTH_TOKEN을 주고 ANTHROPIC_API_KEY를 비운다.
///   PowerShell·cmd는 명령 하나에만 붙이는 문법이 없어, 끝나면 지운다.
/// - Codex: `-c` 설정 덮어쓰기로 이번 실행에만 공급자를 바꾼다(~/.codex/config.toml은 그대로).
///   값에 공백·따옴표가 없어 셸마다 따로 감쌀 필요가 없다.
pub fn launch_line(
    kind: &str,
    base: &str,
    b: &LocalBackend,
    shell: ShellKind,
) -> Result<String, String> {
    if !valid_model(&b.model) {
        return Err("bad model name".into());
    }
    let url = normalize_url(&b.url)?;
    match kind {
        "claude" => {
            let token = if b.server == "lmstudio" {
                "lmstudio"
            } else {
                "ollama"
            };
            let cmd = format!("{base} --model {}", b.model);
            let vars = [
                ("ANTHROPIC_BASE_URL", url.as_str()),
                ("ANTHROPIC_AUTH_TOKEN", token),
                ("ANTHROPIC_API_KEY", ""),
            ];
            Ok(match shell {
                ShellKind::Posix => {
                    let env: Vec<String> = vars.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    format!("env {} {cmd}", env.join(" "))
                }
                ShellKind::PowerShell => {
                    let set: Vec<String> = vars
                        .iter()
                        .map(|(k, v)| format!("$env:{k}='{v}'"))
                        .collect();
                    // 원래 값을 보관했다가 되돌린다(API 키를 쓰는 사용자의 셸 값을 지우지 않게).
                    let save: Vec<String> = vars
                        .iter()
                        .enumerate()
                        .map(|(i, (k, _))| format!("$kmttt{i}=$env:{k}"))
                        .collect();
                    let restore: Vec<String> = vars
                        .iter()
                        .enumerate()
                        .map(|(i, (k, _))| format!("$env:{k}=$kmttt{i}"))
                        .collect();
                    format!(
                        "{}; {}; {cmd}; {}",
                        save.join("; "),
                        set.join("; "),
                        restore.join("; ")
                    )
                }
                ShellKind::Cmd => {
                    let set: Vec<String> = vars
                        .iter()
                        .map(|(k, v)| format!("set \"{k}={v}\""))
                        .collect();
                    let unset: Vec<String> =
                        vars.iter().map(|(k, _)| format!("set \"{k}=\"")).collect();
                    format!("{} & {cmd} & {}", set.join(" & "), unset.join(" & "))
                }
            })
        }
        "codex" => Ok(format!(
            "{base} -c model_provider=kmttt_local -c model_providers.kmttt_local.name=Local \
             -c model_providers.kmttt_local.base_url={url}/v1 \
             -c model_providers.kmttt_local.wire_api=responses -m {}",
            b.model
        )),
        _ => Err(format!(
            "local backends support Claude Code and Codex, not '{kind}'"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(url: &str, model: &str, server: &str) -> LocalBackend {
        LocalBackend {
            url: url.into(),
            model: model.into(),
            server: server.into(),
        }
    }

    #[test]
    fn only_localhost_urls() {
        assert_eq!(
            normalize_url("http://localhost:11434/").unwrap(),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            normalize_url("http://127.0.0.1:8080/v1").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(normalize_url("http://192.168.0.2:8080").is_err());
        assert!(normalize_url("https://127.0.0.1:8080").is_err());
        assert!(normalize_url("http://evil.com@127.0.0.1:80").is_err());
        assert!(normalize_url("http://127.0.0.1").is_err());
        assert!(normalize_url("http://127.0.0.1.evil.com:80").is_err());
    }

    #[test]
    fn model_names_cannot_inject() {
        assert!(valid_model("qwen3.8-flash-next:q2"));
        assert!(valid_model("openai/gpt-oss-20b"));
        assert!(!valid_model("x; rm -rf /"));
        assert!(!valid_model("$(id)"));
        assert!(!valid_model(""));
    }

    #[test]
    fn parses_openai_model_list_without_embeddings() {
        let v =
            json!({"data": [{"id": "qwen3:8b"}, {"id": "nomic-embed-text"}, {"id": "bad name"}]});
        assert_eq!(parse_models(&v), vec!["qwen3:8b".to_string()]);
    }

    #[test]
    fn claude_env_is_scoped_to_the_command() {
        let x = b("http://127.0.0.1:11434", "qwen3:8b", "ollama");
        let p = launch_line("claude", "claude", &x, ShellKind::Posix).unwrap();
        assert_eq!(
            p,
            "env ANTHROPIC_BASE_URL=http://127.0.0.1:11434 ANTHROPIC_AUTH_TOKEN=ollama ANTHROPIC_API_KEY= claude --model qwen3:8b"
        );
        let w = launch_line("claude", "claude.cmd", &x, ShellKind::PowerShell).unwrap();
        assert!(w.starts_with("$kmttt0=$env:ANTHROPIC_BASE_URL;"));
        assert!(w.contains("$env:ANTHROPIC_BASE_URL='http://127.0.0.1:11434';"));
        assert!(w.contains("claude.cmd --model qwen3:8b;"));
        assert!(w.ends_with("$env:ANTHROPIC_API_KEY=$kmttt2"));
    }

    #[test]
    fn codex_uses_per_run_overrides() {
        let x = b("http://127.0.0.1:1234", "openai/gpt-oss-20b", "lmstudio");
        let c = launch_line("codex", "codex", &x, ShellKind::PowerShell).unwrap();
        assert!(c.contains("model_providers.kmttt_local.base_url=http://127.0.0.1:1234/v1"));
        assert!(c.ends_with("-m openai/gpt-oss-20b"));
        assert!(!c.contains('"') && !c.contains('\''));
    }

    #[test]
    fn other_agents_are_refused() {
        let x = b("http://127.0.0.1:1234", "m", "local");
        assert!(launch_line("gemini", "gemini", &x, ShellKind::Posix).is_err());
    }

    #[test]
    fn shell_kinds() {
        assert_eq!(shell_kind("pwsh.exe"), ShellKind::PowerShell);
        assert_eq!(shell_kind("C:\\Windows\\System32\\cmd.exe"), ShellKind::Cmd);
        assert_eq!(shell_kind("/bin/zsh"), ShellKind::Posix);
    }
}
