// 화면 점검용 고정 데이터 만들기: 실제 kmttt 서버를 임시 폴더에서 띄우고, 데스크톱 앱이 받는 응답을 그대로 저장한다.
// 사용: node ci/ui-check/capture.js <kmttt 실행 파일>           → ci/ui-check/fixtures/server.json
//       node ci/ui-check/capture.js <kmttt 실행 파일> --check   → 새로 받은 응답의 키 구조가 저장된 고정 데이터와 같은지 확인(CI)
//
// 서버에서 실제로 받는 것: session.snapshot(작업 공간 1개, 창 4개 배치), approval.list(창 사이 실행 요청 승인 대기),
// approval.grants, control.snapshot, policy.show, server.status, 에이전트 종류(server agent-manifests).
// 에이전트 자체(Claude Code·Codex 실행)는 CI에서 띄울 수 없으므로, 창 위에 얹을 에이전트 정보는
// fixtures/overlay.json에 손으로 적고 그 사실을 파일에 밝힌다.
"use strict";
const { spawn, execFileSync } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const exe = path.resolve(process.argv[2] || "target/debug/kmttt");
const CHECK = process.argv.includes("--check");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "kmttt-uicheck-"));
const SESSION = "uicheck";
// 작업 공간 폴더는 지금 폴더(저장소)다. 이 PC 경로는 저장할 때 "~/work/kmttt-web"으로 바꾼다.
const project = process.cwd();
const env = {
  ...process.env,
  KMTTT_CONFIG_DIR: path.join(tmp, "cfg"),
  KMTTT_DATA_DIR: path.join(tmp, "data"),
  KMTTT_SOCKET_DIR: path.join(tmp, "sock"),
  KMTTT_SESSION_NAME: SESSION,
};
// 비밀처럼 보이는 환경 변수가 학습돼 출력이 가려지지 않게 뺀다.
for (const k of Object.keys(env)) if (/TOKEN|SECRET|PASSWORD|KEY/i.test(k)) delete env[k];

const cli = (...args) => execFileSync(exe, args, { env, encoding: "utf8", timeout: 60000 });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// kmttt server stdio에 길이 접두 프레임(JSON-RPC)으로 말한다.
// Windows에서 server stdio는 파이프가 잠시 바쁠 때(ERROR_PIPE_BUSY) 다시 시도하지 않고 끝나므로, 여기서 다시 띄운다.
function spawnClient() {
  const p = spawn(exe, ["server", "stdio"], { env, stdio: ["pipe", "pipe", "ignore"] });
  let buf = Buffer.alloc(0);
  let id = 0;
  const wait = new Map();
  p.on("exit", () => {
    for (const [, [, bad]] of wait) bad(new Error("server stdio exited"));
    wait.clear();
  });
  p.stdout.on("data", (d) => {
    buf = Buffer.concat([buf, d]);
    while (buf.length >= 4) {
      const n = buf.readUInt32BE(0);
      if (buf.length < 4 + n) break;
      const msg = JSON.parse(buf.subarray(4, 4 + n).toString("utf8"));
      buf = buf.subarray(4 + n);
      if (msg.id != null && wait.has(msg.id)) {
        const [ok, bad] = wait.get(msg.id);
        wait.delete(msg.id);
        msg.error ? bad(new Error(JSON.stringify(msg.error))) : ok(msg.result);
      }
    }
  });
  return {
    call(method, params) {
      const body = Buffer.from(JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params: params || {} }));
      const len = Buffer.alloc(4);
      len.writeUInt32BE(body.length);
      return new Promise((ok, bad) => {
        wait.set(id, [ok, bad]);
        const timer = setTimeout(() => bad(new Error("timeout " + method)), 30000);
        const done = (f) => (v) => (clearTimeout(timer), f(v));
        wait.set(id, [done(ok), done(bad)]);
        p.stdin.write(Buffer.concat([len, body]), () => {});
      });
    },
    close: () => p.kill(),
  };
}
async function client() {
  for (let i = 0; i < 150; i++) {
    const c = spawnClient();
    try {
      await c.call("server.status");
      return c;
    } catch (_) {
      c.close();
      await sleep(200);
    }
  }
  throw new Error("could not connect through kmttt server stdio");
}

async function main() {
  cli("workspace", "create", "--label", "kmttt-web");
  const a = JSON.parse(cli("pane", "list"))[0].id;
  const b = JSON.parse(cli("pane", "split", a, "--direction", "right", "--no-focus")).pane;
  const c = JSON.parse(cli("pane", "split", a, "--direction", "down", "--no-focus")).pane;
  const d = JSON.parse(cli("pane", "split", b, "--direction", "down", "--no-focus")).pane;
  await sleep(1500);
  // 창 A가 창 B에 명령을 실행하려 하면 승인 요청이 생긴다(긴 명령으로 알림 막대 말줄임을 확인).
  const long = "echo uicheck; git log --oneline --decorate --graph --all --max-count=200 -- crates/kmttt-server/src/rpc.rs desktop/ui/app.js";
  const inner = process.platform === "win32" ? `& '${exe}' pane run ${b} '${long}'` : `'${exe}' pane run ${b} '${long}'`;
  cli("pane", "run", a, inner);
  const rpc = await client();
  let approvals = [];
  for (let i = 0; i < 100 && !approvals.length; i++) {
    await sleep(200);
    approvals = await rpc.call("approval.list");
  }
  if (!approvals.length) throw new Error("no approval request was queued");
  await rpc.call("client.attach", { cols: 160, rows: 48 });
  await rpc.call("client.viewport", { cols: 160, rows: 48, header_rows: 1 });
  await sleep(800);
  const out = {
    _note:
      "Captured from a real kmttt server by ci/ui-check/capture.js. Machine-specific values (paths, pids, times) are replaced. Agent details on panes are not here: see overlay.json.",
    panes: { a, b, c, d },
    snapshot: await rpc.call("session.snapshot"),
    approvals,
    grants: await rpc.call("approval.grants"),
    control: await rpc.call("control.snapshot"),
    policy: await rpc.call("policy.show"),
    status: await rpc.call("server.status"),
    accounts: await rpc.call("account.list"),
    tasks: await rpc.call("tasks.board"),
    profiles: await rpc.call("profile.list"),
    kinds: JSON.parse(cli("server", "agent-manifests")).manifests.map((m) => ({ kind: m.kind, display: m.display, launch: m.launch })),
  };
  rpc.close();
  // 계정 상태는 이 PC에 로그인한 실제 계정을 읽으므로 모양만 남기고 값은 예시로 바꾼다.
  out.accounts = (out.accounts || []).map((a) => ({
    ...a,
    status: a.status && { logged_in: !!a.status.logged_in, ...(a.status.email ? { email: "dev@example.com", org: "Example Org" } : {}) },
  }));
  // 이 PC에만 있는 값(경로·PID·시각·메일 주소)은 지운다.
  let text = JSON.stringify(out, null, 2).replace(/[\w.+-]+@[\w-]+\.[\w.-]+/g, (m) => (m === "dev@example.com" ? m : "dev@example.com"));
  const home = os.homedir();
  for (const s of [project, tmp, exe, path.dirname(exe), home].sort((x, y) => y.length - x.length)) {
    for (const v of [s, s.replace(/\\/g, "\\\\"), s.replace(/\\/g, "/")]) text = text.split(v).join(s === project ? "~/work/kmttt-web" : "<redacted>");
  }
  text = text.replace(/"pid": \d+/g, '"pid": 4242').replace(/"machine": "[^"]*"/g, '"machine": "build-host"');
  // 셸 프롬프트 한 줄에는 잘린 경로 조각이 남을 수 있어 같은 모양의 프롬프트로 바꾼다.
  text = text.replace(/"last_line": "[^"]*>"/g, '"last_line": "PS ~/work/kmttt-web>"');
  const saved = path.join(__dirname, "fixtures", "server.json");
  if (CHECK) return compareShape(JSON.parse(fs.readFileSync(saved, "utf8")), JSON.parse(text));
  fs.writeFileSync(saved, text + "\n");
  console.log("wrote fixtures/server.json:", out.snapshot.panes.length, "panes,", approvals.length, "approval(s)");
}

// 키 경로 모음(배열은 원소들의 합집합). 값이 null인 키는 이름만 본다.
function shape(v, pre, set, depth) {
  if (depth === 0) return set;
  if (Array.isArray(v)) v.forEach((x) => shape(x, pre + "[]", set, depth));
  else if (v && typeof v === "object")
    for (const [k, x] of Object.entries(v)) {
      set.add(pre + "." + k);
      shape(x, pre + "." + k, set, depth - 1);
    }
  return set;
}
function compareShape(old, now) {
  // 화면이 기대는 응답만 비교한다. 창·승인은 끝까지, 관제·정책·상태는 맨 위 키만(내용이 OS마다 다르다).
  let bad = 0;
  for (const [k, depth] of [["snapshot", 99], ["approvals", 99], ["control", 1], ["policy", 1], ["status", 1]]) {
    const a = shape(old[k], k, new Set(), depth), b = shape(now[k], k, new Set(), depth);
    for (const x of b) if (!a.has(x)) (bad++, console.log("NEW in server response:", x));
    for (const x of a) if (!b.has(x)) (bad++, console.log("GONE from server response:", x));
  }
  if (bad) {
    console.log("The fixtures no longer match the server. Run: node ci/ui-check/capture.js <kmttt> and review fixtures/overlay.json.");
    process.exitCode = 1;
  } else console.log("fixtures match the server response shape");
}

main()
  .catch((e) => {
    console.error(e);
    process.exitCode = 1;
  })
  .finally(() => {
    try {
      cli("server", "stop");
    } catch (_) {}
    setTimeout(() => fs.rmSync(tmp, { recursive: true, force: true }), 1500);
  });
