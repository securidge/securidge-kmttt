// 데스크톱 화면 점검: desktop/ui를 Chromium(Playwright)에서 Tauri 대역과 함께 열고, 상태·크기·언어·테마마다 기하 검사를 한다.
// 사용:
//   node ci/ui-check/run.js                     검사(실패가 있으면 종료 코드 1)
//   node ci/ui-check/run.js --quick             900×560·1360×860, 한국어·영어, 어두운 테마만
//   node ci/ui-check/run.js --shots <폴더>      대표 화면 스크린숏(deviceScaleFactor 2)만 찍는다
//   node ci/ui-check/run.js --docs              README·사용 가이드 그림(docs/images/desktop, 1440×880) 다시 찍기
//   UICHECK_CHANNEL=msedge                      설치된 Edge로 실행(Windows에서 브라우저를 따로 받지 않을 때)
"use strict";
const fs = require("fs");
const path = require("path");
const { pathToFileURL } = require("url");
const { chromium } = require("playwright");
const uiChecks = require("./checks.js");

const HERE = __dirname;
const ROOT = path.resolve(HERE, "../..");
const CONF = JSON.parse(fs.readFileSync(path.join(HERE, "config.json"), "utf8"));
const KNOWN = JSON.parse(fs.readFileSync(path.join(HERE, "known-failures.json"), "utf8")).known;
const EXCEPTIONS = JSON.parse(fs.readFileSync(path.join(HERE, "exceptions.json"), "utf8")).exceptions;
const FIX = JSON.parse(fs.readFileSync(path.join(HERE, "fixtures/server.json"), "utf8"));
const OVERLAY = JSON.parse(fs.readFileSync(path.join(HERE, "fixtures/overlay.json"), "utf8"));
const MOCK = fs.readFileSync(path.join(HERE, "tauri-mock.js"), "utf8");
const PAGE = pathToFileURL(path.join(ROOT, "desktop/ui/index.html")).href;
const args = process.argv.slice(2);
const QUICK = args.includes("--quick");
const SHOTS = args.includes("--shots") ? path.resolve(args[args.indexOf("--shots") + 1] || path.join(HERE, "screenshots")) : null;
const WORKERS = Number(process.env.UICHECK_WORKERS || 4);

// 넓은 글꼴로 바꿔 여유를 확인할 때 쓰는 글꼴(Linux: DejaVu Sans, Windows: Verdana)
const WIDE_FONT = '"DejaVu Sans", Verdana, "Noto Sans CJK KR", "Malgun Gothic", sans-serif';

const SIZES = QUICK ? [[900, 560], [1360, 860]] : [[900, 560], [1100, 700], [1280, 720], [1360, 860], [1920, 1080]];
const LANGS = ["ko", "en"];
const THEMES = QUICK ? ["dark"] : ["dark", "light"];
const DPRS = QUICK ? [1] : [1, 1.5];
const SCALES = CONF.uiScale ? [1, 1.5] : [1];
// 화면의 설정 탭 순서와 같아야 한다(desktop/ui/app.js dlgSettings의 panes).
const SETTINGS_TABS = ["general", "agents", "policy", "action", "sandbox", "ledger", "connection"];

// 시나리오: scen은 Tauri 대역에 넘기는 값, act는 화면 조작, expect는 검사에 알려 줄 기대.
const S_MAIN = { approvals: true };
const SCENARIOS = [
  { id: "main", scen: S_MAIN, expect: { approvalBand: true, waitChip: true } },
  { id: "approval-once", scen: { approvals: true, sessionOk: false }, expect: { approvalBand: true, waitChip: true } },
  { id: "blocked", scen: {}, expect: { waitChip: true } },
  { id: "low-usage", scen: { lowUsage: true, states: { "w1:p1": "working" } }, expect: {} },
  { id: "disconnected", scen: { disconnected: true }, expect: {} },
  { id: "no-workspace", scen: { noWorkspace: true }, expect: {} },
  { id: "view-control", scen: S_MAIN, act: { tab: 1 }, expect: { approvalBand: true, waitChip: true } },
  { id: "view-approvals", scen: S_MAIN, act: { tab: 2 }, expect: { approvalBand: true, waitChip: true } },
  { id: "view-log", scen: S_MAIN, act: { tab: 3 }, expect: { approvalBand: true, waitChip: true } },
  ...SETTINGS_TABS.map((tab, i) => ({ id: "settings-" + tab, scen: {}, act: { settings: i }, expect: { modal: true } })),
  { id: "tokens", scen: {}, act: { tokens: true }, expect: { waitChip: true } },
  { id: "palette", scen: {}, act: { palette: true }, expect: { modal: true } },
  // 1.6.0: 에이전트 실행 창(로컬 모델 선택), 로컬 모델 창 배지, 셸 창의 빠른 실행 버튼
  { id: "start-agent", scen: {}, act: { startAgent: true }, expect: { modal: true } },
  { id: "local-backend", scen: { local: true, approvals: true }, expect: { approvalBand: true, waitChip: true } },
  { id: "shell-pane", scen: { shellPane: "w1:p4", approvals: true }, expect: { approvalBand: true, waitChip: true } },
  { id: "pane-head-300", scen: { approvals: true, leftPx: 300, focus: "w1:p1" }, sizes: [[1360, 860], [1920, 1080]], expect: { approvalBand: true, waitChip: true } },
  { id: "pane-head-420", scen: { approvals: true, leftPx: 420, focus: "w1:p1" }, sizes: [[1360, 860], [1920, 1080]], expect: { approvalBand: true, waitChip: true } },
  { id: "pane-head-600", scen: { approvals: true, leftPx: 600, focus: "w1:p1" }, sizes: [[1360, 860], [1920, 1080]], expect: { approvalBand: true, waitChip: true } },
  // 터미널 글자 11px: 창 머리(터미널 한 줄 높이)가 15px보다 낮아진다.
  { id: "small-terminal-font", scen: { approvals: true, prefs: { fontSize: 11 } }, expect: { approvalBand: true, waitChip: true } },
];
// 넓은 글꼴 한 번(여유 확인)
const WIDE = ["main", "pane-head-300", "settings-general", "palette", "view-control"];

const ELLIPSIS_ALLOW = [
  // 이름·경로·요약처럼 끝까지 안 보여도 title로 볼 수 있는 것들
  ".sb-name", ".sb-agent", ".ph-name", ".ph-kind", ".pb-name", ".wstab span", ".band-t", ".tip-t", ".us-chip", ".usc-h .tiny",
  ".card-h", ".ell", ".tp-name", "td.sum", ".lastline", ".kb-t", "#conn", "#credit", ".ph-ps", ".chip", ".rail-ws", ".sb-new", ".pal-label",
];

function initScript(scen, wide) {
  const data = JSON.stringify({ fix: FIX, overlay: OVERLAY });
  return `window.__UICHECK = ${data};
window.__UICHECK.scen = JSON.parse(new URLSearchParams(location.search).get("s") || "{}");
${wide ? `document.addEventListener("DOMContentLoaded", () => { const st = document.createElement("style"); st.textContent = ':root { --font: ${WIDE_FONT.replace(/'/g, "\\'")} !important; }'; document.head.append(st); });` : ""}
${MOCK}`;
}

async function openScenario(page, sc, combo) {
  const scen = JSON.parse(JSON.stringify(sc.scen));
  scen.prefs = Object.assign({ theme: combo.theme, lang: combo.lang }, scen.prefs || {}, combo.scale !== 1 ? { uiScale: combo.scale } : {});
  await page.goto(PAGE + "?s=" + encodeURIComponent(JSON.stringify(scen)));
  await page.waitForFunction(() => document.querySelector("#conn") && document.querySelector("#conn").textContent.trim() && (document.querySelector("#panes .pane") || document.querySelector(".panes-empty")), null, { timeout: 15000 });
  // 승인 목록(1.5초 주기)과 창 배치(서버 알림)가 한 번 돌 때까지
  await page.waitForTimeout(sc.scen.approvals ? 1700 : 900);
  const a = sc.act || {};
  if (a.tab != null) await page.locator("#viewtabs .vtab").nth(a.tab).click();
  if (a.settings != null) {
    await page.keyboard.press("Control+Comma");
    await page.waitForSelector(".modal .set-tabs button");
    await page.locator(".modal .set-tabs button").nth(a.settings).click();
  }
  if (a.tokens) await page.locator("#tokbtn").click();
  if (a.startAgent) {
    await page.keyboard.press("Control+Shift+KeyA");
    await page.waitForSelector(".modal select");
    await page.waitForTimeout(400);
  }
  if (a.palette) {
    await page.keyboard.press("Control+Shift+KeyP");
    await page.waitForSelector(".modal .pal-list");
  }
  await page.waitForTimeout(a.tab != null || a.tokens ? 700 : 300);
}

function combos() {
  const list = [];
  for (const [w, hgt] of SIZES)
    for (const lang of LANGS)
      for (const theme of THEMES)
        for (const dpr of DPRS)
          for (const scale of SCALES) list.push({ w, h: hgt, lang, theme, dpr, scale, wide: false });
  // 넓은 글꼴: 가장 좁은 창과 기본 창, 어두운 테마
  for (const [w, hgt] of [[900, 560], [1360, 860]]) for (const lang of LANGS) list.push({ w, h: hgt, lang, theme: "dark", dpr: 1, scale: 1, wide: true });
  return list;
}

async function runChecks(browser) {
  const jobs = [];
  for (const c of combos()) {
    for (const sc of SCENARIOS) {
      if (c.wide && !WIDE.includes(sc.id)) continue;
      if (sc.sizes && !sc.sizes.some(([w, hh]) => w === c.w && hh === c.h) && !c.wide) continue;
      if (sc.sizes && c.wide && c.w < 1360) continue;
      jobs.push({ c, sc });
    }
  }
  const results = [];
  let done = 0;
  const started = Date.now();
  async function worker() {
    let ctx = null, page = null, key = "";
    while (jobs.length) {
      const { c, sc } = jobs.shift();
      const k = [c.w, c.h, c.dpr, c.wide].join("|");
      if (k !== key) {
        if (ctx) await ctx.close();
        ctx = await browser.newContext({ viewport: { width: c.w, height: c.h }, deviceScaleFactor: c.dpr, locale: c.lang === "ko" ? "ko-KR" : "en-US" });
        await ctx.addInitScript({ content: initScript(null, c.wide) });
        page = await ctx.newPage();
        page.on("pageerror", (e) => results.push({ c, sc, v: [{ check: "page-error", area: "page", sel: "", text: "", msg: String(e) }] }));
        key = k;
      }
      try {
        await openScenario(page, sc, c);
        const v = await page.evaluate(uiChecks, { expect: sc.expect || {}, exceptions: EXCEPTIONS, ellipsisAllow: ELLIPSIS_ALLOW, contrast: !!CONF.contrast, uiScale: c.scale });
        results.push({ c, sc, v });
      } catch (e) {
        results.push({ c, sc, v: [{ check: "scenario-error", area: "page", sel: "", text: "", msg: String(e).split("\n")[0] }] });
      }
      done++;
      if (done % 50 === 0) console.log(`  ${done} pages, ${((Date.now() - started) / 1000).toFixed(0)}s`);
    }
    if (ctx) await ctx.close();
  }
  await Promise.all(Array.from({ length: WORKERS }, worker));
  return results;
}

const SHOT_LIST = [
  { file: "main-1360", size: [1360, 860], sc: "main" },
  { file: "main-900", size: [900, 560], sc: "main" },
  { file: "main-1360-light", size: [1360, 860], sc: "main", theme: "light" },
  { file: "main-1360-en", size: [1360, 860], sc: "main", lang: "en" },
  { file: "pane-head-300", size: [1360, 860], sc: "pane-head-300" },
  { file: "control-1360", size: [1360, 860], sc: "view-control" },
  { file: "settings-general", size: [1360, 860], sc: "settings-general" },
  { file: "palette", size: [1360, 860], sc: "palette" },
  { file: "tokens", size: [1360, 860], sc: "tokens" },
  { file: "start-agent", size: [1360, 860], sc: "start-agent" },
  { file: "local-backend", size: [1360, 860], sc: "local-backend" },
  { file: "shell-pane", size: [1360, 860], sc: "shell-pane" },
  { file: "settings-agents", size: [1360, 860], sc: "settings-agents" },
];
async function shots(browser, dir) {
  fs.mkdirSync(dir, { recursive: true });
  const list = SHOT_LIST.concat(CONF.uiScale ? [{ file: "main-1360-ui150", size: [1360, 860], sc: "main", scale: 1.5 }] : []);
  for (const s of list) {
    const ctx = await browser.newContext({ viewport: { width: s.size[0], height: s.size[1] }, deviceScaleFactor: 2 });
    await ctx.addInitScript({ content: initScript(null, false) });
    const page = await ctx.newPage();
    const sc = SCENARIOS.find((x) => x.id === s.sc);
    await openScenario(page, sc, { lang: s.lang || "ko", theme: s.theme || "dark", scale: s.scale || 1 });
    await page.screenshot({ path: path.join(dir, s.file + ".png") });
    await ctx.close();
  }
  console.log("screenshots:", list.length, "→", dir);
}

// 편의 기능 동작 확인(C1 UI 배율, C2 팔레트 이동, C3 다음 대기 에이전트, C4 창 머리 ⋯ 메뉴). 실패 메시지 목록을 돌려준다.
async function featureChecks(browser) {
  const bad = [];
  const ctx = await browser.newContext({ viewport: { width: 1360, height: 860 } });
  await ctx.addInitScript({ content: initScript(null, false) });
  const page = await ctx.newPage();
  const calls = () => page.evaluate(() => window.__UICHECK.calls.splice(0));
  const sc = SCENARIOS.find((x) => x.id === "main");
  await openScenario(page, sc, { lang: "en", theme: "dark", scale: 1 });
  // C2: 팔레트에서 창 이름으로 찾아 Enter → 그 창으로
  await calls();
  await page.keyboard.press("Control+Shift+KeyP");
  await page.waitForFunction(() => document.activeElement && document.activeElement.closest(".modal") && document.activeElement.tagName === "INPUT");
  await page.keyboard.type("codex-docs");
  const first = await page.locator(".pal-item").first().innerText();
  if (!/Pane/.test(first) || !/codex-docs/.test(first)) bad.push("C2: first palette result for 'codex-docs' is not the pane: " + first.replace(/s+/g, " "));
  await page.keyboard.press("Enter");
  await page.waitForTimeout(300);
  if (!(await calls()).some((c) => c.startsWith("rpc:pane.focus") && c.includes("w1:p4"))) bad.push("C2: choosing the pane in the palette did not focus it");
  // C3: Ctrl+Shift+J → 대기 창(입력 대기 cc-frontend w1:p1, 승인 요청 창도 w1:p1)
  await page.keyboard.press("Control+Shift+KeyJ");
  await page.waitForTimeout(300);
  if (!(await calls()).some((c) => c.startsWith("rpc:pane.focus") && c.includes("w1:p1"))) bad.push("C3: Ctrl+Shift+J did not go to the waiting pane");
  await page.locator("#statusbar .sbchip.warn").click();
  await page.waitForTimeout(300);
  if (!(await calls()).some((c) => c.startsWith("rpc:pane.focus"))) bad.push("C3: the waiting chip did not cycle to a waiting pane");
  // C1: 보기 메뉴 → 150% → --ui-scale, 서버에 새 터미널 크기
  await page.locator("#menubar .menubtn").nth(5).click();
  await page.locator(".dropdown .item", { hasText: "150%" }).click();
  await page.waitForTimeout(500);
  const scale = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--ui-scale").trim());
  if (scale !== "1.5") bad.push("C1: --ui-scale is " + scale + " after choosing 150%");
  if (!(await calls()).some((c) => c.startsWith("rpc:client.viewport"))) bad.push("C1: changing the UI scale did not send a new viewport to the server");
  // 상태 표시 안정화: 서버 상태가 잠깐 바뀌었다 돌아오면 창 머리 글자를 바꾸지 않고, 2초 이어지면 바꾼다.
  const stText = () => page.evaluate(() => (document.querySelector('.pane[data-pane="w1:p2"] .ph-st') || {}).textContent || "");
  const setState = (st) =>
    page.evaluate((st) => {
      const U = window.__UICHECK;
      U.snap.panes.find((p) => p.id === "w1:p2").agent.state = st;
      U.note("snapshot", JSON.parse(JSON.stringify(U.snap)));
    }, st);
  const before = await stText();
  await setState("idle");
  await page.waitForTimeout(300);
  const during = await stText();
  await setState("working");
  await page.waitForTimeout(2600);
  if (during !== before) bad.push("state flicker: a 0.3s state change reached the pane header (" + before + " → " + during + ")");
  if ((await stText()) !== before) bad.push("state flicker: a 0.4s state change reached the pane header (" + before + " → " + (await stText()) + ")");
  await setState("idle");
  await page.waitForTimeout(2600);
  if ((await stText()) === before) bad.push("state hold: a state that lasted 2.6s was not shown in the pane header");
  await setState("working");
  await page.waitForTimeout(2600);
  // C4: 좁은 창 머리의 ⋯ 메뉴에 접힌 표시가 있다
  await openScenario(page, SCENARIOS.find((x) => x.id === "pane-head-300"), { lang: "en", theme: "dark", scale: 1 });
  await page.locator('.pane[data-pane="w1:p1"] .ph-more').click();
  const menu = await page.locator(".ctxmenu").innerText().catch(() => "");
  if (!/Protection|Session flow/.test(menu)) bad.push("C4: the ⋯ menu does not list folded indicators: " + menu.slice(0, 80));
  // 1.6.0 L1: 셸만 있는 창의 [▶ Claude]는 그 창에서 바로 claude를 시작한다.
  await openScenario(page, SCENARIOS.find((x) => x.id === "shell-pane"), { lang: "en", theme: "dark", scale: 1 });
  await calls();
  await page.locator('.pane[data-pane="w1:p4"] .ph-quick').first().click();
  await page.waitForTimeout(300);
  const qs = (await calls()).filter((c) => c.startsWith("rpc:agent.start"));
  if (!qs.some((c) => c.includes('"kind":"claude"') && c.includes('"pane":"w1:p4"'))) bad.push("L1: [▶ Claude] on a shell pane did not start claude there: " + qs.join(" | "));
  // 1.6.0 L2: 실행 창의 기본값은 클라우드(backend 없음), 로컬 모델을 고르면 backend가 붙는다.
  const startWith = async (pick) => {
    await page.keyboard.press("Control+Shift+KeyA");
    await page.waitForSelector(".modal select");
    await page.waitForTimeout(400);
    const sels = page.locator(".modal select");
    if (pick != null) await sels.nth(1).selectOption(String(pick));
    await calls();
    await page.locator(".modal .btn.primary").click();
    await page.waitForTimeout(400);
    return (await calls()).filter((c) => c.startsWith("rpc:agent.start")).join(" ");
  };
  const cloud = await startWith(null);
  if (!cloud || /"backend":\{/.test(cloud)) bad.push("L2: the default (cloud) start sent a local backend: " + cloud);
  const local = await startWith(0);
  if (!/"backend":\{"url":"http:\/\/127.0.0.1:11434","model":"qwen3.8-flash-next:q2"/.test(local)) bad.push("L2: picking a local model did not send it as the backend: " + local);
  await ctx.close();
  return bad;
}

// 문서 그림: 1440×880, deviceScaleFactor 1, 한국어·어두운 테마(기존 그림과 같은 규격). 사용량·토큰 숫자는 가짜(overlay.json).
async function docShots(browser) {
  const dir = path.join(ROOT, "docs/images/desktop");
  const list = [
    { file: "main.png", sc: "main" },
    { file: "approval-banner.png", sc: "main", clip: "#alerts .band" },
    { file: "overview.png", sc: "view-control" },
    { file: "tokens.png", sc: "tokens" },
    { file: "pane-menu.png", sc: "pane-head-300", act: async (page) => page.locator('.pane[data-pane="w1:p1"] .ph-more').click() },
    { file: "palette.png", sc: "palette", act: async (page) => page.keyboard.type("codex") },
    { file: "launch.png", sc: "start-agent" },
  ];
  for (const s of list) {
    const ctx = await browser.newContext({ viewport: { width: 1440, height: 880 } });
    await ctx.addInitScript({ content: initScript(null, false) });
    const page = await ctx.newPage();
    await openScenario(page, SCENARIOS.find((x) => x.id === s.sc), { lang: "ko", theme: "dark", scale: 1 });
    if (s.act) {
      await s.act(page);
      await page.waitForTimeout(300);
    }
    const out = path.join(dir, s.file);
    if (s.clip) {
      const r = await page.locator(s.clip).boundingBox();
      await page.screenshot({ path: out, clip: { x: 0, y: Math.floor(r.y - 4), width: 1440, height: Math.ceil(r.height + 7) } });
    } else await page.screenshot({ path: out });
    await ctx.close();
  }
  console.log("doc images:", list.map((x) => x.file).join(", "));
}

// 결함별 측정값(보고서의 수정 전/후 표). 어두운 테마, deviceScaleFactor 1.
async function measure(browser) {
  const rows = [];
  const probe = () => {
    const vis = (el) => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden";
    const within = (el) => {
      if (!vis(el)) return false;
      const r = el.getBoundingClientRect();
      for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
        const s = getComputedStyle(p);
        if (s.overflowX === "visible" && s.overflowY === "visible") continue;
        const q = p.getBoundingClientRect();
        if (r.left < q.left - 0.75 || r.right > q.right + 0.75 || r.top < q.top - 0.75 || r.bottom > q.bottom + 0.75) return false;
      }
      return true;
    };
    const bt = document.querySelector("#alerts .band .band-t");
    const btns = [...document.querySelectorAll("#alerts .band button")];
    const head = document.querySelector('.pane[data-pane="w1:p1"] .pane-head');
    const hb = head ? [...head.querySelectorAll("button, .chip")] : [];
    const close = head ? [...head.querySelectorAll("button")].find((b) => /✕/.test(b.textContent)) : null;
    const chips = head ? [...head.querySelectorAll(".chip")] : [];
    const wait = [...document.querySelectorAll("#statusbar .sbchip.warn")][0];
    return {
      bandText: bt ? Math.round(bt.getBoundingClientRect().width) : null,
      bandButtonsCut: btns.filter((b) => !within(b)).map((b) => b.textContent.trim()).join(", "),
      paneWidth: head ? Math.round(head.getBoundingClientRect().width) : null,
      headH: head ? Math.round(head.getBoundingClientRect().height * 10) / 10 : null,
      closeVisible: close ? within(close) : false,
      headCut: hb.filter((b) => vis(b) && (!within(b) || b.scrollWidth > b.clientWidth + 1)).length + "/" + hb.length,
      headMenu: hb.filter((b) => !vis(b)).length,
      chipMaxH: chips.length ? Math.max(...chips.map((c) => c.getBoundingClientRect().height)) : null,
      waitChip: wait ? within(wait) : false,
      credit: document.querySelector("#credit") ? Math.round(document.querySelector("#credit").getBoundingClientRect().width) : null,
    };
  };
  const cases = [];
  for (const [w, hh] of [[900, 560], [1100, 700], [1360, 860]]) for (const lang of LANGS) cases.push({ sc: "main", w, hh, lang });
  for (const px of [300, 420, 600]) for (const lang of LANGS) cases.push({ sc: "pane-head-" + px, w: 1360, hh: 860, lang });
  for (const lang of LANGS) cases.push({ sc: "small-terminal-font", w: 1360, hh: 860, lang });
  if (CONF.uiScale) for (const lang of LANGS) cases.push({ sc: "main", w: 900, hh: 560, lang, scale: 1.5 });
  for (const k of cases) {
    const ctx = await browser.newContext({ viewport: { width: k.w, height: k.hh } });
    await ctx.addInitScript({ content: initScript(null, false) });
    const page = await ctx.newPage();
    await openScenario(page, SCENARIOS.find((x) => x.id === k.sc), { lang: k.lang, theme: "dark", scale: k.scale || 1 });
    rows.push({ case: `${k.sc} ${k.w}x${k.hh} ${k.lang}${k.scale ? " ui" + k.scale * 100 + "%" : ""}`, ...(await page.evaluate(probe)) });
    await ctx.close();
  }
  console.table(rows);
}

(async () => {
  const browser = await chromium.launch(process.env.UICHECK_CHANNEL ? { channel: process.env.UICHECK_CHANNEL } : {});
  try {
    if (SHOTS) return await shots(browser, SHOTS);
    if (args.includes("--measure")) return await measure(browser);
    if (args.includes("--docs")) return await docShots(browser);
    const t0 = Date.now();
    const results = await runChecks(browser);
    const featureBad = await featureChecks(browser);
    for (const m of featureBad) console.log("FAIL  feature " + m);
    // 같은 위반(검사·영역·요소·메시지 모양)은 묶어서 보여 준다.
    const groups = new Map();
    for (const { c, sc, v } of results) {
      for (const x of v) {
        const key = x.check + "@" + x.area;
        const g = `${key} | ${x.sel} | ${x.msg.replace(/[\d.]+/g, "#")}`;
        if (!groups.has(g)) groups.set(g, { key, x, n: 0, where: new Set(), ex: [] });
        const e = groups.get(g);
        e.n++;
        e.where.add(sc.id);
        if (e.ex.length < 3) e.ex.push(`${sc.id} ${c.w}x${c.h} ${c.lang} ${c.theme} dpr${c.dpr}${c.scale !== 1 ? " ui" + c.scale * 100 + "%" : ""}${c.wide ? " wide-font" : ""}: ${x.msg}`);
      }
    }
    const seen = new Set([...groups.values()].map((g) => g.key));
    let fail = 0, expected = 0;
    for (const g of [...groups.values()].sort((a, b) => b.n - a.n)) {
      const isKnown = KNOWN.includes(g.key);
      if (isKnown) expected += g.n;
      else fail += g.n;
      console.log(`${isKnown ? "KNOWN" : "FAIL "} ${g.key} ×${g.n}  ${g.x.sel} "${g.x.text}"  [${[...g.where].slice(0, 6).join(", ")}]`);
      for (const e of g.ex) console.log("        " + e);
    }
    const stale = KNOWN.filter((k) => !seen.has(k));
    for (const k of stale) console.log(`STALE known failure no longer happens, remove it from known-failures.json: ${k}`);
    console.log(`\n${results.length} pages in ${((Date.now() - t0) / 1000).toFixed(0)}s · failures ${fail} · known failures ${expected} (${KNOWN.length} listed) · contrast checks ${CONF.contrast ? "on" : "off"} · UI scale ${SCALES.map((x) => x * 100 + "%").join("/")}`);
    console.log(`feature checks: ${featureBad.length ? featureBad.length + " failed" : "ok"}`);
    process.exitCode = fail || stale.length || featureBad.length ? 1 : 0;
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
