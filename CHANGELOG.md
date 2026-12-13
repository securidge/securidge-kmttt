# Changelog

## 1.6.0 — 2026-12-14

- 에이전트를 고르면 바로 실행됩니다: 첫 실행 안내에서 고른 에이전트가 빈 셸로 남던 문제를 고쳤습니다(방금 만든 창 대신 다른 창을 가리키거나, 셸이 뜨기 전에 명령을 입력해 버려지던 두 원인). 이제 서버가 셸 프롬프트를 기다렸다가 `claude`·`codex`를 입력합니다 / Picking an agent now starts it: the first-run setup no longer leaves an empty shell (it pointed at the wrong pane or typed the command before the shell was ready). The server now waits for the shell prompt before typing `claude` or `codex`
- 셸 창 머리의 [▶ Claude]·[▶ Codex]로 한 번에 시작하고, 새 워크스페이스에서 바로 시작할 에이전트를 고릅니다(기본 Claude Code) / Start an agent with one click from a shell pane's header ([▶ Claude], [▶ Codex]); new workspaces can start an agent right away (Claude Code by default)
- [설정] > 에이전트: 실행 명령 뒤에 붙일 옵션과 *승인 없이 실행(위험)*(`--dangerously-skip-permissions`, Codex `--yolo`). 기본은 꺼짐이며, policy.toml에 저장되어 에이전트가 고칠 수 없고, 켤 때 한 번 더 묻고 감사 로그에 남깁니다 / Settings > Agents: options for the launch command and *Start without approvals (risky)* (`--dangerously-skip-permissions`, Codex `--yolo`). Off by default, stored in policy.toml (agents cannot change it), confirmed again and recorded in the audit log when turned on
- 로컬 모델: 이 PC에서 켜 둔 Ollama·LM Studio·llama.cpp·Strata 서버를 127.0.0.1에서 찾아, Claude Code·Codex를 그 모델로 시작합니다(그 명령에만 적용, 사용자 설정은 그대로). 창 머리에 로컬 배지, 같은 서버를 여러 창이 쓰면 경고. KMttt는 모델을 받거나 실행하지 않습니다 / Local models: find Ollama, LM Studio, llama.cpp or Strata servers already running on 127.0.0.1 and start Claude Code or Codex on them (for that command only; your settings are untouched). Local badge in the pane header, with a warning when panes share a server. KMttt does not download or run models
- 작업 넘기기가 같은 에이전트의 로컬 모델 창으로도 갑니다. 같은 회사의 클라우드 창끼리는 계속 막습니다 / Handoff can go to a local-model pane of the same agent; same-vendor cloud panes stay blocked
- 감사 로그의 도구 호출과 에이전트 시작 기록에 백엔드(클라우드/로컬)와 모델 이름이 남습니다 / Tool calls and agent starts in the audit log record the backend (cloud or local) and model
- 명령줄: `kmttt agent local`, `kmttt agent start NAME --kind claude --local URL --model M` / CLI: `kmttt agent local`, `kmttt agent start NAME --kind claude --local URL --model M`

자세한 내용은 [릴리스 노트](docs/releases/v1.6.0.md)를 보세요. See the [release notes](docs/releases/v1.6.0.md).

## 1.5.3 — 2026-12-12

- 보안: 충돌 레이더가 에이전트 작업 폴더에서 git을 실행할 때 저장소 설정(`.git/config`의 `core.fsmonitor`, `.gitattributes`의 clean 필터)에 적힌 프로그램을 실행할 수 있던 문제를 고쳤습니다. 레이더는 서버 권한(격리 밖)으로 30초마다 돌기 때문에, 이 설정을 바꾼 에이전트가 격리·행동 정책·승인을 거치지 않고 명령을 실행할 수 있었습니다. 이제 fsmonitor를 끄고 `git status` 대신 필터를 부르지 않는 명령으로 바뀐 파일을 모읍니다 / Security: the conflict radar could run programs named in repository config (`core.fsmonitor` in `.git/config`, clean filters in `.gitattributes`) when it ran git in an agent's folder. The radar runs with server rights (outside the sandbox) every 30 seconds, so an agent that changed this config could run commands without isolation, the action policy or approvals. fsmonitor is now off and changed files are collected without `git status`, using commands that do not run filters
- 창 머리·상태 줄·사이드바의 에이전트 상태(작업 중·입력 대기·유휴)가 화면 추정이 잠깐 바뀔 때마다 빠르게 깜박이던 문제를 고쳤습니다. 새 상태가 2초 이어질 때만 바뀝니다 / Agent states in pane headers, the status bar and the sidebar (working, waiting for input, idle) no longer flicker when the screen-based guess changes for a moment; a new state shows once it has lasted 2 seconds

자세한 내용은 [릴리스 노트](docs/releases/v1.5.3.md)를 보세요. See the [release notes](docs/releases/v1.5.3.md).

## 1.5.2 — 2026-12-12

- Windows에서 KMttt가 백그라운드로 실행하는 git 등 콘솔 프로그램 때문에 30초마다 cmd 창이 깜박이던 문제를 고쳤습니다(충돌 레이더, 작업 넘기기, worktree, 계정 프로필 훅 설치, 플러그인, ssh 원격 연결) / Fixed cmd windows flashing every 30 seconds on Windows when KMttt ran git and other console programs in the background (conflict radar, handoff, worktrees, account profile hook install, plugins, ssh remote connections)

자세한 내용은 [릴리스 노트](docs/releases/v1.5.2.md)를 보세요. See the [release notes](docs/releases/v1.5.2.md).

## 1.5.1 — 2026-12-12

- 승인 알림 막대에 "null" 글자가 보이던 문제를 고쳤습니다 / Fixed a stray "null" label in the approval banner
- 좁은 창 머리에서 에이전트 이름이 밀려 잘리던 문제와 충돌 카드의 창 버튼 이름을 고쳤습니다 / Pane headers keep the agent name visible when space is tight; conflict cards name panes by agent
- 화면 언어와 서버 설정 언어를 맞춰, 한국어 화면에서 서버 알림(파일 충돌 등)이 영어로 나오지 않습니다 / The UI language is synced to the server, so server notices such as conflict toasts follow it
- 데스크톱 앱을 다시 연결했을 때 변화가 없는 세션에서 창 제목 줄(버튼 포함)이 사라지던 문제를 고쳤습니다 / Pane title rows (and their buttons) no longer disappear when the desktop app reconnects to an idle session
- 계정 프로필로 시작한 창의 훅 상태를 1분마다 다시 확인합니다(이전에는 시작 시점 값에 머묾) / Hook status of panes started with an account profile is refreshed every minute instead of staying at its start-time value
- 가이드의 작업별 안내에 계정 프로필, 작업 넘기기, 충돌 확인을 더했습니다 / The guide's how-to list covers account profiles, handoff and conflicts
- README와 사용 가이드를 1.5.0 화면으로 바꾸고, 실행 파일에 OS 코드 서명이 없다는 점과 확인 방법(minisign, 빌드 출처 증명), macOS Gatekeeper 안내를 더했습니다 / README and user guide show the 1.5.0 screens, state that executables are not OS code-signed, explain verification (minisign, build provenance) and add macOS Gatekeeper steps
- 좁은 창에서 승인 알림 막대의 요청 내용, 창 머리의 닫기·최대화 버튼, 상태 줄의 승인·입력 대기 칩이 잘리던 문제를 고쳤습니다. 공간이 모자라면 단축키 표시와 버튼 라벨이 짧아지고, 창 머리 표시는 우선순위대로 아이콘으로 접히거나 새 ⋯ 메뉴로 옮겨집니다 / In narrow windows the approval banner's request text, the pane header's close and zoom buttons and the status bar's waiting chip are no longer cut off: shortcut hints and button labels shorten, and pane header indicators fold to icons or move into a new ⋯ menu by priority
- 화면 글자 크기(UI 배율) 90~150%를 [보기] 메뉴와 [설정] > 일반에 더했습니다. 터미널 글꼴 크기와 따로 정합니다 / Added an interface text size (UI scale, 90-150%) to the View menu and Settings > General, separate from the terminal font size
- 명령 팔레트에서 창(에이전트 이름·종류·워크스페이스)과 워크스페이스를 찾아 바로 이동합니다 / The command palette also finds panes (by agent name, kind or workspace) and workspaces and jumps to them
- 다음 대기 에이전트로 이동(Ctrl+Shift+J): 입력이나 승인을 기다리는 창을 차례로 돕니다. 상태 줄의 대기 칩도 같은 순서로 이동하고, 승인을 요청한 창도 대기로 셉니다 / Go to the next waiting agent (Ctrl+Shift+J) cycles through panes waiting for input or approval; the status bar waiting chip uses the same order and counts panes with a pending approval request
- 입력칸 테두리·창 외곽선·창 구분선을 배경과 3:1 이상으로, 입력 안내 글자와 작은 글자를 4.5:1·12px 이상으로, 작은 버튼의 클릭 영역을 24px 이상으로 맞췄습니다(창 머리는 높이가 터미널 한 줄이라 폭만) / Input borders, pane outlines and dividers reach 3:1 against the background, placeholders and small text reach 4.5:1 and 12px, and small buttons get a 24px target (pane header buttons in width only, as the header is one terminal row tall)

자세한 내용은 [릴리스 노트](docs/releases/v1.5.1.md)를 보세요. See the [release notes](docs/releases/v1.5.1.md).

## 1.5.0 — 2026-12-11

- 관제 탭(이전 "통합 관제"): 에이전트 작업 보드(창별 상태, 에이전트가 알린 진행 상태, Claude Code 에이전트 팀 작업 칸반)와 보안 보드(승인 대기, 차단·차단 예정, 알림)를 나란히 보여 줍니다 / Control center: an agent work board (pane states, progress reported by agents, Claude Code agent team task board) next to a security board (pending approvals, blocked and would-block calls, alerts)
- 에이전트 충돌 레이더: 두 에이전트가 같은 저장소의 다른 작업 폴더나 같은 폴더에서 같은 파일을 바꾸면 알려 줍니다 / Agent conflict radar: warns when two agents change the same file in different worktrees of one repository or in the same folder
- 창별 계정 프로필: 창마다 다른 Claude Code·Codex 계정으로 시작하고, 창 머리에서 계정 확인·로그인·로그아웃을 합니다. 자동 계정 전환은 없습니다 / Per-pane account profiles: start Claude Code or Codex with a different account per pane and check, sign in or sign out from the pane header; there is no automatic switching
- 작업 넘기기(바통 터치): 사용 한도가 기준 아래로 떨어지면 고칠 수 있는 작업 요약과 함께 다른 회사 에이전트로 작업을 넘깁니다. 언제나 사람이 확인합니다 / Handoff: when a usage limit runs low, hand the work to another vendor's agent with an editable summary, always after your confirmation
- OSC 7501 프로그램 상태: 에이전트가 직접 알린 상태·진행률·메시지를 화면 추측보다 먼저 쓰고, 기능 질의에 답합니다 / OSC 7501 program status: state, progress and messages reported by the agent take precedence over screen guesses, and the feature query is answered
- 에이전트 행동 정책 엔진: bash·PowerShell 정규화, 행동 분류, 세션 흐름, OWASP CRS 방식의 이상 점수, 관찰(기본)·강제·끔 모드, 사용자 룰 팩(`rules.d`). Codex도 훅으로 연동합니다 / Agent Action Policy Engine: bash and PowerShell normalization, capability classification, session flows, OWASP CRS-style anomaly scoring, observe (default) / enforce / off modes and user rule packs (`rules.d`); Codex now connects through hooks
- 학습 모드와 프로젝트 프로필: 정상 작업에서 필요한 주소·경로·룰 예외를 제안하고, 사람이 골라 적용·되돌립니다 / Learning mode and project profiles: proposes hosts, paths and rule exceptions seen in normal work; you choose what to apply and can roll back
- 에이전트 설정 점검: 설정·스킬·MCP 설정의 해시를 기준값과 비교하고 위험 설정을 알려 줍니다 / Agent configuration check: compares hashes of settings, skills and MCP settings with a baseline and flags risky settings
- 판정 기록 내보내기: OCSF Detection Finding 파일과 https 웹훅(기본 끔, 명령 원문 제외, HMAC 서명) / Decision export: OCSF Detection Finding file and https webhook (off by default, no command text, HMAC signature)
- 릴리스: GitHub Actions를 커밋 SHA로 고정하고 SLSA 빌드 출처 증명을 붙입니다. README의 코드 서명 안내를 실제와 맞게 고쳤습니다(코드 서명 인증서 없음, minisign으로 확인) / Release: GitHub Actions pinned to commit SHAs and SLSA build provenance attached; the README code signing section now matches reality (no code signing certificate; verify with minisign)

자세한 내용은 [릴리스 노트](docs/releases/v1.5.0.md)를 보세요. See the [release notes](docs/releases/v1.5.0.md).

## 1.3.6 — 2026-12-11

1.3.6은 따로 배포하지 않았고, 아래 변경은 1.5.0에 함께 들어 있습니다 / 1.3.6 was not published on its own; these changes ship in 1.5.0.

- 보안: Claude Code 2.1.295 이상에서 PreToolUse 훅을 `"onFailure": "block"`으로 등록해, 훅이 실패하면 도구 호출을 막습니다. 낮은 버전이면 넣지 않고 `integration status`가 `hooks_fail_open`으로 알려 줍니다 / Security: with Claude Code 2.1.295 or later the PreToolUse hook is registered with `"onFailure": "block"`, so a failing hook blocks the tool call; with older versions it is left out and `integration status` reports `hooks_fail_open`
- 보안: 자기 보호 규칙(`guard:self-tamper`)을 사용자 `[[tool_rule]]`보다 먼저 평가하고, `disable_builtin_tool_rules`로도 끌 수 없게 했습니다 / Security: the self-protection rule (`guard:self-tamper`) is checked before user `[[tool_rule]]` entries and cannot be turned off with `disable_builtin_tool_rules`
- 보안: 에이전트가 Claude Code·Codex 훅 설정 파일과 KMttt 실행 파일을 쓰거나 지우지 못하게 했습니다. 대소문자와 Windows 경로 구분자도 같은 경로로 봅니다 / Security: agents can no longer write or delete Claude Code and Codex hook settings or the KMttt executable; letter case and Windows path separators are treated as the same path
- 보안: 공개된 취약점이 있는 의존성을 올렸습니다(serde_json 1.0.157: 깊게 중첩된 입력의 스택 넘침 등 RUSTSEC-2026-0649·0650·0659, curve25519-dalek 5.1.0: RUSTSEC-2026-0620). 훅 입력 JSON을 읽는 경로가 영향을 받았습니다 / Security: updated dependencies with published advisories (serde_json 1.0.157 for RUSTSEC-2026-0649, 0650 and 0659, including a stack overflow on deeply nested input; curve25519-dalek 5.1.0 for RUSTSEC-2026-0620); the path that reads hook input JSON was affected

자세한 내용은 [릴리스 노트](docs/releases/v1.3.6.md)를 보세요. See the [release notes](docs/releases/v1.3.6.md).

## 1.3.5 — 2026-11-28

- `integration status`가 읽기 권한 같은 파일 접근 오류를 내용 오류와 구분해 `config_unreadable`·`chain_unreadable`로 알려 줍니다 / `integration status` reports file access errors such as missing permissions as `config_unreadable` or `chain_unreadable`, separate from broken contents
- `kmttt integration status`가 연동마다 고정 사유 코드(`reason`)와 짧은 설명(`reason_text`)을 함께 보여 줍니다. 설정 파일 없음·깨짐, 다른 프로그램의 notify, 등록 불일치, 연결 대상 없음·거부 등을 경로나 명령 없이 알려 줍니다 / `kmttt integration status` now adds a fixed reason code (`reason`) and a short explanation (`reason_text`) per integration, such as a missing or broken settings file, a notify setting owned by another program, a registration mismatch, or a missing or refused chained program, without paths or commands
- Codex notify 감사 기록을 제한할 때는 어느 창인지 식별하지 못한 호출자를 창과 겹치지 않는 별도 묶음으로 집계하고, 요약에 "unknown callers"와 서로 다른 프로세스 수를 적습니다 / Notify chain audit throttling counts callers that cannot be attributed to a pane in a separate group, and its summary names them "unknown callers" with the number of distinct processes

자세한 내용은 [릴리스 노트](docs/releases/v1.3.5.md)를 보세요. See the [release notes](docs/releases/v1.3.5.md).

## 1.3.4 — 2026-11-28

- 승인 알림 막대·Windows 알림·승인 상세·감사 로그에서 요청한 창이 `w2:p6(codex)` 같은 가공 전 표기 대신 창 이름으로 보이고, 식별하지 못한 창은 그렇다고 표시합니다. 감사 로그를 창으로 걸러 볼 때 이름이 붙은 에이전트의 기록이 빠지던 문제도 고쳤습니다 / The approval banner, Windows notification, approval details and audit log now name the requesting pane instead of a raw label like `w2:p6(codex)` and indicate when the pane cannot be identified; filtering the audit log by pane no longer drops records from named agents
- 문서 전수 검수 반영: 메뉴 이름, 제거 시 Codex `notify` 복원 안내, Codex 연동 방법, 영어판 용어·문법과 빠진 내용, 한국어 조사를 바로잡고, SECURITY.md에 지원 버전과 한국어 요약을 넣었습니다 / Docs audit: fixed menu names, the uninstall note on restoring Codex `notify`, how to connect Codex, English terms, grammar and missing lines, and Korean particles; SECURITY.md now lists supported versions and has a Korean summary
- 문서: GitHub에서 깨진 링크로 보이던 버튼·단축키 표기를 고치고, README 라이선스 절에 두 라이선스 파일 링크를 넣었습니다. CI가 공개 문서의 빈 절·깨진 링크·한영 제목 짝을 검사합니다 / Docs: fixed button and shortcut notes that GitHub rendered as broken links, linked both license files from the README, and CI now checks public docs for empty sections, broken links and Korean/English heading parity
- KMttt X 버튼의 [창 닫기]를 [트레이로 숨기기]로 바꿔, 터미널 창을 닫는 [창 닫기]와 헷갈리지 않게 했습니다. 동작은 같습니다 / The KMttt window's "Close window" choice is now "Hide to tray", so it is not confused with closing a pane; behavior is unchanged
- 승인 버튼 [허용]을 [이번만 허용]으로 바꾸고, 승인 상세 창에 [이 세션 동안 허용]이 무엇을 언제까지 허용하는지, 또는 왜 쓸 수 없는지 한 줄로 보여 줍니다 / The approval button now reads "Allow once", and the approval details say exactly what "Allow for this session" covers and when it expires, or why it is unavailable
- 탭을 닫을 때도 확인 창을 띄웁니다. Windows에서는 서버 종료와 프로그램 끝내기 확인 문구에도, 창에서 시작한 프로그램과 처음 연 앱이 함께 닫힌다고 안내합니다 / Closing a tab now prompts for confirmation, and on Windows the stop-server and quit confirmations also say that programs started from panes, including apps first opened from them, close too
- Windows에서 창이나 워크스페이스를 닫을 때, 그 창에서 시작한 프로그램과 처음 연 앱(VS Code, 로그인 브라우저 등)도 함께 닫힌다고 확인 창에 안내합니다 / On Windows, the close confirmation for a pane or workspace now says that programs started from it, including apps first opened from it, close too
- Codex notify 연결은 WSL·콘솔 호스트·원격 셸 실행 파일을 거부하고 실행 결과를 감사 로그에 남깁니다(서버가 없으면 생략). / Codex notify chaining rejects shell forwarding hosts and audits execution outcomes when a server is available.
- Codex notify 연결의 감사 기록은 호출자별로 분당 `rate_per_min`건까지 남기고, 넘는 시작·완료 기록은 건수와 기간을 담은 요약 한 줄로 합칩니다. 실패·시간 초과는 따로 분당 20건까지 개별로 남기고, 넘는 것도 요약에 건수로 셉니다. / Codex notify chain audit records are limited to `rate_per_min` per caller per minute; extra start/completion records are merged into one summary with counts and a time range. Failures and timeouts are recorded individually up to a separate limit of 20 per minute, and any beyond that are counted in the summary.

자세한 내용은 [릴리스 노트](docs/releases/v1.3.4.md)를 보세요. See the [release notes](docs/releases/v1.3.4.md).

## 1.3.3 — 2026-11-28

- Windows E2E 점검은 KMttt 창 안에서 실행하면 안내 후 중단하며, 로컬 리다이렉트 핸들 누수 검사를 `cmd /c`와 따옴표로 감싼 경로로 수행합니다 / Windows E2E checks refuse to run inside KMttt and use `cmd /c` with quoted paths for the local redirect handle leak check
- Windows E2E 점검을 로컬에서 임시 세션·폴더로 분리하고 종료 시 정리합니다. 로컬 `default` 세션 지정은 `-Force` 없이는 거부합니다 / Local Windows E2E checks use temporary sessions and directories with cleanup; selecting `default` locally requires `-Force`
- Codex 연동의 `--chain`은 명시적으로 등록한 기존 네이티브 notify를 셸 해석 없이 KMttt 보고 뒤에 호출합니다(3초 제한). `--replace`와 연동 해제 시 보관한 설정을 복원하는 동작은 그대로 유지합니다 / Codex integration supports opt-in `--chain` to call the registered native notifier after KMttt without shell interpretation, with a three-second limit; `--replace` and uninstall restoration remain supported
- 이미 결정된 승인 ID를 다시 결정하면 오류로 거부해 세션 허용이 뒤늦게 추가되지 않도록 했습니다 / Repeated decisions for an already decided approval now return an error without creating a session grant
- Codex 연동에 `--replace`를 쓰면 기존 notify를 보관하고 해제 시 복원합니다. 설치 출력에 기존 notify와 관련 기능이 일시 중단됨을 안내합니다 / Codex integration can save an existing notify with `--replace` and restore it on uninstall; installation warns that the previous notifier and related features are temporarily disabled
- 세션 허용이 불가능한 승인 요청에서 세션 허용을 선택하면 실행을 허용하지 않고 대기 상태를 유지해, 한 번 허용이나 거부로 다시 결정할 수 있습니다 / Invalid session approval decisions leave the request pending without allowing execution, so it can be retried as a single allow or deny

자세한 내용은 [릴리스 노트](docs/releases/v1.3.3.md)를 보세요. See the [release notes](docs/releases/v1.3.3.md).

## 1.3.2 — 2026-11-28

- Windows 에이전트 점검 스크립트에서 `.exe`를 우선하고 npm의 `.cmd`로 대체하며, 가이드에 Codex 직접 실행 시 `.ps1` 차단 대처와 창 종료 시 GUI 앱 동반 종료를 안내합니다 / Windows agent checks prefer `.exe` then npm `.cmd`; the guides explain Codex `.ps1` policy errors and GUI apps closing with their terminal pane
- Windows에서 창을 닫거나 서버가 종료되면 분리된 자손 프로세스도 함께 종료됩니다 / Windows pane descendants, including detached processes, now exit when their pane closes or the server exits
- 보안: 식별하지 못한 호출자(unknown)에게는 [이 세션 동안 허용]을 적용하지 않습니다. 이전에는 이런 호출자들이 같은 이름으로 묶여, 한 에이전트에 준 세션 허용이 다른 창 에이전트의 요청까지 자동 허용할 수 있었습니다 / Security: "Allow for this session" no longer applies to unidentified callers, which shared one grant and could let a grant given to one agent approve another pane's requests
- Codex 연동 상태 수정: Codex를 연동해도 `kmttt integration status`가 `installed: false`로 나오고, 앱 시작 시 Codex용 kmttt 스킬이 새 버전으로 갱신되지 않던 문제를 고쳤습니다 / Fixed `kmttt integration status` reporting Codex as not installed after a successful install, which also kept the Codex kmttt skill from being refreshed on app start

자세한 내용은 [릴리스 노트](docs/releases/v1.3.2.md)를 보세요. See the [release notes](docs/releases/v1.3.2.md).

## 1.3.1 — 2026-11-28

공개 버전입니다. Public release.

- 터미널 멀티플렉서: 세션·워크스페이스·탭·창, 분리·재접속, 레이아웃 복원, git worktree, 플러그인, SSH 원격. 창은 제목 줄을 끌어 옮기고 경계선·단축키로 크기를 조절합니다 / Terminal multiplexer: sessions, workspaces, tabs and panes, detach and reattach, layout restore, git worktrees, plugins, SSH remotes; drag panes to move them and resize with dividers or shortcuts
- 에이전트 상태 감지: Claude Code, Codex CLI, OpenCode, Cursor CLI, Copilot CLI, Gemini CLI, Aider / Agent state detection for these agents
- 보안 통제: 정책 관문과 승인, 위변조 탐지 감사 로그, 민감정보 마스킹, 창별 격리 수준, 위험한 도구 호출을 차단하는 훅. 격리된 창에서도 에이전트 로그인·인증은 동작하고, 외부 통신 차단은 묶어서 기록합니다 / Security controls: policy gate and approvals, tamper-evident audit log, secret masking, per-pane isolation, hooks that block dangerous tool calls; agent sign-in works in isolated panes and egress blocks are grouped in the log
- 승인: [이 세션 동안 허용] (Alt+Shift+Y)으로 같은 에이전트·작업·대상 창의 반복 요청을 세션 동안 자동 허용, [승인] 탭에서 해제 / Allow for this session: repeat requests with the same agent, action and target pane are allowed until a pane closes or the server stops; revoke from the Approvals tab
- 창 닫기와 트레이: X 버튼에서 [창 닫기](트레이에 남음)·[프로그램 끝내기](서버와 에이전트까지 종료) 선택, 트레이 메뉴 [KMttt 열기]·[프로그램 끝내기], 중복 실행 시 기존 창 표시 / Close button asks Close window (stays in the tray) or Quit (stops the server and agents); tray menu Open KMttt / Quit; a second launch shows the existing window
- 에이전트 스킬: Claude Code·Codex에게 KMttt 창 안에서 일하는 법(승인 한 번으로 다른 에이전트와 대화, 승인·거부·외부 통신 차단 처리)을 알려 주는 스킬. KMttt에서 연동하면 자동 설치·제거, GitHub에서 `/plugin marketplace add securidge/securidge-kmttt`로도 설치 / An agent skill for Claude Code and Codex, installed and removed with the KMttt integration or from GitHub
- 통합 관제: TUI 관제 모드, 로컬 웹 콘솔 / Control center in the TUI and a local web console
- KMttt Desktop: Windows 설치 파일, Linux `.deb`, macOS `.app` — 알림 막대에서 즉시 승인(Alt+Y/Alt+N, 남은 시간 표시), 백그라운드 알림, 토큰 사용량 패널, 잔여 한도 경고, 감사 로그 필터와 CSV 내보내기, 명령 팔레트, 초기 설정 마법사 / Desktop app with banner approvals and countdown, background notifications, a token usage panel, low-usage alerts, audit log filters and CSV export, a command palette and a setup wizard
- AI 사용량: Claude Code·Codex의 잔여 한도와 초기화까지 남은 시간, 창별 토큰 / Remaining Claude Code and Codex usage, reset times and per-pane tokens
- 퍼즈 테스트 여섯 곳(터미널 출력, 소켓 RPC, 민감정보 마스킹, 외부 통신 프록시, 도구 호출 판정, 에이전트 기록) / Fuzzing of six attacker-facing parsers
- 한국어·영어 화면과 문서 / Korean and English interface and documentation
- 서명한 해시 목록(SHA256SUMS.txt)과 `kmttt update` / A signed checksum list and `kmttt update`

자세한 내용은 [릴리스 노트](docs/releases/v1.3.1.md)를 보세요. See the [release notes](docs/releases/v1.3.1.md).
