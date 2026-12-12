# 데스크톱 화면 점검 (ui-check)

`desktop/ui`를 Chromium(Playwright)에서 열고, Tauri 대신 고정 데이터를 돌려주는 대역(`tauri-mock.js`)을 붙여
상태·창 크기·언어·테마·배율마다 화면을 잰다. 픽셀 비교가 아니라 기하 검사다. 배포물에는 들어가지 않는다.

## 실행

```sh
cd ci/ui-check && npm ci && npx playwright install chromium   # Windows에서 Edge를 쓰면 install 생략, UICHECK_CHANNEL=msedge
node ci/ui-check/run.js            # 전체 검사(실패가 있으면 종료 코드 1)
node ci/ui-check/run.js --quick    # 900×560·1360×860, 어두운 테마만
node ci/ui-check/run.js --measure  # 결함별 측정값 표
node ci/ui-check/run.js --docs     # README·사용 가이드 그림(docs/images/desktop) 다시 찍기
node ci/ui-check/run.js --shots ci/ui-check/screenshots   # 대표 화면(deviceScaleFactor 2)
```

## 무엇을 재는가 (`checks.js`)

- `clip`: 보이는 버튼·선택 상자·입력칸·칩이 잘림 부모(overflow hidden) 안에 다 들어가는지
- `covered`: 가운데 점을 다른 요소가 덮지 않는지(토큰 패널·메뉴·알림 같은 의도된 겹침 층은 제외)
- `ellipsis`, `ellipsis-title`: 말줄임(…)은 허용 목록에만, 그때는 title로 전체 내용을 볼 수 있어야 함
- `text-cut`: 말줄임 없이 글자가 잘림
- `hscroll`: 가로 스크롤
- `band-width`, `band-height`: 승인 알림 막대의 요청 내용 폭 160px 이상, 막대 높이 34px 유지
- `wait-chip`: 상태 줄의 승인·입력 대기 칩이 잘리지 않고 보임, `credit`: 저작자 표시가 보임
- `config.json`의 `contrast`가 켜져 있으면 `contrast`(글자 4.5:1, 큰 글자 3:1), `edge-contrast`(입력칸 테두리·창 외곽선·구분선 3:1),
  `target-size`(클릭 대상 24×24px), `font-size`(12px 이상, kbd 제외)

## 고정 데이터

- `fixtures/server.json`: `node ci/ui-check/capture.js <kmttt 실행 파일>`로 실제 서버를 임시 폴더에서 띄워 받은 응답
  (session.snapshot, approval.list, control.snapshot, policy.show 등). 경로·PID·메일 주소·머신 이름은 바꿔 저장한다.
  CI는 `--check`로 이 커밋의 서버 응답과 키 구조가 같은지 확인한다.
- `fixtures/overlay.json`: 손으로 적은 값. 에이전트(Claude Code·Codex)는 CI에서 띄울 수 없어서 창 위에 얹는 에이전트 정보,
  사용량 %, 토큰 수, 설정 기본값(config)이 들어 있다. 사용량·토큰 숫자는 가짜다.

## 알려진 실패와 예외

- `known-failures.json`: 고치기 전 main에 있던 위반(`검사@영역`). 목록에 있는데 더 이상 생기지 않으면 실패로 본다.
- `exceptions.json`: 기준을 지킬 수 없는 곳과 그 이유.

## 한계

브라우저(Chromium) 검사이므로 실제 앱의 웹뷰(Windows WebView2, macOS WKWebView, Linux WebKitGTK)와 글꼴이 다르면 결과가 다를 수 있다.

## 편의 기능 동작 확인

검사 뒤에 한 번, UI 배율(보기 메뉴 150% → `--ui-scale`과 서버에 보내는 터미널 크기), 명령 팔레트의 창 이동,
Ctrl+Shift+J와 상태 줄 대기 칩의 대기 창 이동, 좁은 창 머리의 ⋯ 메뉴를 실제로 눌러 본다(`featureChecks`).
