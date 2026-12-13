// Tauri 대역: desktop/ui를 브라우저에서 열 때 window.__TAURI__ 자리에 들어간다.
// 고정 데이터(fixtures/server.json + overlay.json)를 돌려주고, 창 배치는 서버와 같은 계산으로 다시 낸다.
// app.js는 점검을 위해 바꾸지 않는다. 시나리오 값은 window.__UICHECK = { fix, overlay, scen }로 받는다.
(() => {
  "use strict";
  const U = window.__UICHECK;
  const scen = U.scen || {};
  const clone = (v) => JSON.parse(JSON.stringify(v));
  const now0 = Date.now();
  const listeners = new Map();
  const emit = (ev, payload) => (listeners.get(ev) || []).forEach((fn) => fn({ event: ev, payload }));
  const note = (method, params) => emit("kmttt-note", { gen: 1, method, params });
  U.calls = [];
  // 기능 검사용: 서버 알림을 흉내 내 보낸다(상태 깜박임 확인 등).
  U.note = (method, params) => note(method, params);

  // ── 스냅숏: 실제 서버 응답 위에 시나리오(에이전트·상태)를 얹는다 ──
  const snap = clone(U.fix.snapshot);
  U.snap = snap;
  if (scen.noWorkspace) {
    snap.workspaces = [];
    snap.panes = [];
    snap.focus_workspace = "";
  }
  if (scen.agents !== false) {
    for (const p of snap.panes) {
      const o = U.overlay.panes[p.id];
      if (!o) continue;
      Object.assign(p, clone(o));
      if (p.agent) p.agent.since_ms = now0 + p.agent.since_ms * 1000;
      if (scen.states && scen.states[p.id]) p.agent.state = scen.states[p.id];
    }
  }
  // 1.6.0: 로컬 모델 서버로 돈 창(같은 서버 두 창 → 혼잡 경고), 셸만 있는 창(빠른 실행 버튼)
  if (scen.local) {
    for (const id of ["w1:p3", "w1:p4"]) {
      const p = snap.panes.find((x) => x.id === id);
      if (p && p.agent) p.backend = { url: "http://127.0.0.1:11434", model: "qwen3.8-flash-next:q2", server: "ollama" };
    }
  }
  if (scen.shellPane) {
    const p = snap.panes.find((x) => x.id === scen.shellPane);
    if (p) {
      delete p.agent;
      delete p.protection;
      delete p.account;
      delete p.program_status;
      delete p.flow_states;
    }
  }
  if (scen.focus) snap.workspaces.forEach((w) => w.tabs.forEach((tb) => (tb.focus = scen.focus)));

  // kmttt-core layout::compute와 같은 계산(나뉜 두 쪽 사이 1칸 경계선)
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  function compute(node, a, out) {
    if (node.type === "leaf") return out.push([node.pane, a]);
    const r = clamp(node.ratio, 0.1, 0.9);
    if (node.dir === "right") {
      const u = Math.max(0, a.w - 1);
      const aw = clamp(Math.round(u * r), Math.min(1, u), Math.max(u - 1, 1));
      compute(node.a, { x: a.x, y: a.y, w: aw, h: a.h }, out);
      compute(node.b, { x: a.x + aw + 1, y: a.y, w: Math.max(0, u - aw), h: a.h }, out);
    } else {
      const u = Math.max(0, a.h - 1);
      const ah = clamp(Math.round(u * r), Math.min(1, u), Math.max(u - 1, 1));
      compute(node.a, { x: a.x, y: a.y, w: a.w, h: ah }, out);
      compute(node.b, { x: a.x, y: a.y + ah + 1, w: a.w, h: Math.max(0, u - ah) }, out);
    }
  }
  let header = 0;
  function relayout(cols, rows) {
    for (const ws of snap.workspaces) {
      for (const tb of ws.tabs) {
        // 왼쪽 열 폭을 픽셀로 정한 시나리오(창 머리 300/420/600px 확인)
        if (scen.leftPx && tb.layout.type === "split" && tb.layout.dir === "right") {
          const box = document.getElementById("panes");
          const cw = box ? (box.getBoundingClientRect().width - 4) / cols : 8;
          tb.layout.ratio = clamp(Math.round(scen.leftPx / cw) / Math.max(1, cols - 1), 0.1, 0.9);
        }
        const out = [];
        compute(tb.layout, { x: 0, y: 0, w: cols, h: rows }, out);
        for (const [id, r] of out) {
          const p = snap.panes.find((x) => x.id === id);
          if (p) Object.assign(p, { cols: Math.max(1, r.w), rows: Math.max(1, r.h - header) });
        }
      }
    }
  }

  // ── 터미널 내용(스크린숏이 비어 보이지 않게 몇 줄) ──
  const SAMPLE = {
    "w1:p1": "\x1b[1m● cc-frontend\x1b[0m  desktop/ui/app.js\r\n  Edit renderAlerts(): keep the band at 34px\r\n\r\n\x1b[33m? Allow Bash: npm run lint -- --fix\x1b[0m\r\n  1. Yes   2. No\r\n",
    "w1:p2": "$ cargo test --workspace\r\n   Compiling kmttt-server v1.5.1\r\n    Finished test profile in 41.2s\r\n     Running unittests src/lib.rs\r\ntest rpc::tests::approval_roundtrip ... ok\r\n",
    "w1:p3": "\x1b[1m● cc-reviewer\x1b[0m  reviewing styles.css\r\n  The pane head should keep close/zoom visible.\r\n",
    "w1:p4": "codex-docs> docs/USER_GUIDE.md is up to date.\r\n> ",
  };
  const b64 = (s) => btoa(unescape(encodeURIComponent(s)));
  function bootstrap() {
    for (const p of snap.panes) note("pane.bootstrap", { pane: p.id, cols: p.cols, rows: p.rows, data: b64(SAMPLE[p.id] || "PS ~/work/kmttt-web> ") });
  }

  // ── 시간 값은 페이지를 연 시각 기준으로 바꾼다 ──
  const approvals = () => {
    if (!scen.approvals) return [];
    const base = U.fix.approvals[0].ts_ms;
    return U.fix.approvals.map((a) => ({
      ...a,
      ts_ms: now0 - 5000,
      expires_ms: now0 - 5000 + (a.expires_ms - base),
      detail: scen.detail || a.detail,
      session_ok: scen.sessionOk === false ? false : a.session_ok,
    }));
  };
  const control = () => {
    const c = clone(U.fix.control);
    c.panes = snap.panes;
    c.approvals = approvals();
    if (scen.agents !== false) c.conflicts = clone(U.overlay.conflicts);
    return c;
  };
  function usage() {
    const u = clone(U.overlay.usage);
    for (const k of ["claude", "codex"]) {
      const x = u[k];
      x.updated_ms = now0 + x.updated_ms * 1000;
      for (const w of ["primary", "secondary"]) {
        x[w].resets_at = Math.round(now0 / 1000) + x[w].resets_at;
        if (!scen.lowUsage && x[w].used_percent > 80) x[w].used_percent = 46;
      }
    }
    u.now_ms = Date.now();
    return u;
  }
  function tokens() {
    const n = Date.now();
    const panes = Object.entries(U.overlay.tokens).map(([pane, d]) => {
      const samples = [];
      d.rate.forEach((v, i) => {
        for (let j = 0; j < 5; j++) if (v) samples.push([n - (15 - i * 2.5) * 60000 + j * 30000, Math.round(v / 2)]);
      });
      return { pane, kind: d.kind, total: d.total, samples, guess: !!d.guess };
    });
    return { now_ms: n, panes };
  }

  const RPC = {
    "session.snapshot": () => snap,
    "client.viewport": (p) => {
      header = p.header_rows || 0;
      relayout(p.cols, p.rows);
      setTimeout(() => note("snapshot", clone(snap)), 0);
      return { ok: true };
    },
    "approval.list": approvals,
    "approval.grants": () => U.fix.grants,
    "control.snapshot": control,
    "policy.show": () => U.fix.policy,
    "server.status": () => U.fix.status,
    "account.list": () => U.fix.accounts.concat([{ agent: "claude", name: "work-team", status: { logged_in: true } }, { agent: "claude", name: "personal", status: { logged_in: false } }]),
    "tasks.board": () => U.fix.tasks,
    "profile.list": () => U.fix.profiles,
    "local.detect": () => ({
      enabled: true,
      servers: [
        { url: "http://127.0.0.1:11434", port: 11434, server: "ollama", models: ["qwen3.8-flash-next:q2", "gpt-oss:20b"] },
        { url: "http://127.0.0.1:8080", port: 8080, server: "local", models: ["Qwen3.8-Flash-Next-IQ3_S"] },
      ],
    }),
    "audit.status": () => ({ ok: true, records: U.fix.control.integrity.records }),
  };
  const CMD = {
    prefs_get: () => Object.assign({ wizardDone: true }, scen.prefs || {}),
    prefs_set: () => null,
    app_info: () => ({ version: U.fix.status.version, os: "windows", session: "default", kmttt: "kmttt", config_dir: "~/.config/kmttt", log_file: "~/.config/kmttt/kmttt.log" }),
    agent_kinds: () => U.fix.kinds,
    connect: (a) => {
      if (scen.disconnected) throw "no server for session 'default': connect \\\\.\\pipe\\kmttt-default: The system cannot find the file specified. (os error 2)";
      header = 0;
      relayout(a.cols, a.rows);
      setTimeout(bootstrap, 50);
      return { gen: 1, session: a.session, snapshot: clone(snap) };
    },
    rpc: (a) => {
      const f = RPC[a.method];
      return f ? f(a.params || {}) : {};
    },
    settings_read: () => ({ config: Object.assign(clone(U.overlay.config), { _note: undefined }), policy: U.fix.policy, config_path: "~/.config/kmttt/config.toml", policy_path: "~/.config/kmttt/policy.toml", config_error: null, policy_error: null }),
    settings_raw: () => ({ path: "~/.config/kmttt/config.toml", text: "" }),
    usage_read: usage,
    tokens_read: tokens,
    notify: () => false,
  };
  window.__TAURI__ = {
    core: {
      invoke(cmd, args) {
        U.calls.push(cmd === "rpc" ? "rpc:" + args.method + " " + JSON.stringify(args.params || {}) : cmd);
        try {
          const f = CMD[cmd];
          return Promise.resolve(f ? f(args || {}) : null);
        } catch (e) {
          return Promise.reject(e);
        }
      },
    },
    event: {
      listen(ev, fn) {
        if (!listeners.has(ev)) listeners.set(ev, []);
        listeners.get(ev).push(fn);
        return Promise.resolve(() => {});
      },
    },
  };
})();
