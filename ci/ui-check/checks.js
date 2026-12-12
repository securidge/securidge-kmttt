// 화면 기하 검사. 페이지 안에서 실행된다(page.evaluate). 픽셀 비교가 아니라 위치·크기·색 값을 잰다.
// 돌려주는 값: [{ check, area, sel, text, msg }]
module.exports = function uiChecks(opt) {
  "use strict";
  const out = [];
  const AREAS = ["#alerts", "#tipbar", ".pane-head", "#statusbar", "#toolbar", "#top", "#sidebar", "#viewtabs", "#termbar", "#tokpanel", ".dropdown", ".ctxmenu", ".modal", "#view-control", "#view-approvals", "#view-log", "#panes"];
  const areaOf = (el) => AREAS.find((a) => el.closest(a)) || "other";
  const describe = (el) => {
    let s = el.tagName.toLowerCase();
    if (el.id) s += "#" + el.id;
    if (el.classList.length) s += "." + [...el.classList].slice(0, 3).join(".");
    return s;
  };
  const text1 = (el) => (el.textContent || "").replace(/\s+/g, " ").trim().slice(0, 60);
  const EXC = opt.exceptions || [];
  const excepted = (check, el) => EXC.some((x) => x.check === check && el.matches(x.selector));
  const add = (check, el, msg, extra) => {
    if (el && excepted(check, el)) return;
    out.push(Object.assign({ check, area: el ? areaOf(el) : "page", sel: el ? describe(el) : "", text: el ? text1(el) : "", msg }, extra || {}));
  };
  const cs = (el) => getComputedStyle(el);
  const visible = (el) => {
    if (!el.getClientRects().length) return false;
    const s = cs(el);
    if (s.visibility === "hidden" || s.visibility === "collapse") return false;
    for (let e = el; e && e !== document.documentElement; e = e.parentElement) if (parseFloat(cs(e).opacity) === 0) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0.5 && r.height > 0.5;
  };
  const skip = (el) => !!el.closest(".xterm, .probe, #toasts, [aria-hidden='true']");
  // 맨 위 층만 본다: 대화 상자가 열려 있으면 그 안만.
  const backs = document.querySelectorAll(".backdrop");
  const layer = backs.length ? backs[backs.length - 1] : document.body;
  const OVERLAYS = "#tokpanel, #toasts, .dropdown, .ctxmenu, .tc-tip, .backdrop";
  const inLayer = (el) => layer.contains(el) && (!backs.length || true);
  const T = 0.75; // 반올림 여유(px)

  // 잘림 부모: overflow hidden/clip 은 숨김, auto/scroll 은 스크롤로 볼 수 있으므로 화면 밖이면 건너뛴다.
  function clipCheck(el) {
    const r = el.getBoundingClientRect();
    for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
      const s = cs(p);
      const ox = s.overflowX, oy = s.overflowY;
      if (ox === "visible" && oy === "visible") continue;
      const pr = p.getBoundingClientRect();
      const bl = parseFloat(s.borderLeftWidth) || 0, bt = parseFloat(s.borderTopWidth) || 0;
      const inner = { l: pr.left + bl, t: pr.top + bt, r: pr.left + bl + p.clientWidth, b: pr.top + bt + p.clientHeight };
      const scrolls = (o) => o === "auto" || o === "scroll";
      const cutX = r.left < inner.l - T || r.right > inner.r + T;
      const cutY = r.top < inner.t - T || r.bottom > inner.b + T;
      if ((cutX && scrolls(ox)) || (cutY && scrolls(oy))) return "scroll";
      if ((cutX && !scrolls(ox)) || (cutY && !scrolls(oy))) {
        add("clip", el, `cut by ${describe(p)}: el [${r.left.toFixed(0)},${r.top.toFixed(0)} ${r.width.toFixed(0)}x${r.height.toFixed(0)}] box [${inner.l.toFixed(0)},${inner.t.toFixed(0)} ${(inner.r - inner.l).toFixed(0)}x${(inner.b - inner.t).toFixed(0)}]`);
        return "cut";
      }
    }
    // 창(뷰포트) 밖으로 나간 것
    if (r.right > innerWidth + T || r.bottom > innerHeight + T || r.left < -T || r.top < -T) {
      add("clip", el, `outside the window [${r.left.toFixed(0)},${r.top.toFixed(0)} ${r.width.toFixed(0)}x${r.height.toFixed(0)}]`);
      return "cut";
    }
    return "ok";
  }
  function hitCheck(el) {
    const r = el.getBoundingClientRect();
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    const hit = document.elementFromPoint(x, y);
    if (!hit || hit === el || el.contains(hit)) return;
    if (hit.closest(OVERLAYS) && !el.closest(OVERLAYS)) return; // 의도된 겹침 층(토큰 패널·메뉴·알림)
    add("covered", el, `center point hits ${describe(hit)} "${text1(hit).slice(0, 30)}"`);
  }

  const CTRL = "button, select, input, textarea, .chip, [role=button]";
  const ctrls = [...document.querySelectorAll(CTRL)].filter((el) => inLayer(el) && !skip(el) && visible(el));
  for (const el of ctrls) {
    const c = clipCheck(el);
    if (c === "ok") hitCheck(el);
  }

  // 글자 잘림: 자기 글자가 넘치는 요소. 말줄임은 허용 목록 + title로 전체를 볼 수 있을 때만.
  const ELLIPSIS_OK = opt.ellipsisAllow || [];
  const textEls = [...layer.querySelectorAll("*")].filter((el) => !skip(el) && [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()) && visible(el));
  for (const el of textEls) {
    const s = cs(el);
    if (s.overflowX === "visible" && s.textOverflow !== "ellipsis") continue;
    if (el.scrollWidth <= el.clientWidth + 1) continue;
    if (s.overflowX === "auto" || s.overflowX === "scroll") continue;
    const full = (el.textContent || "").replace(/\s+/g, " ").trim();
    if (s.textOverflow === "ellipsis") {
      if (!ELLIPSIS_OK.some((q) => el.matches(q))) add("ellipsis", el, "truncated with … but not on the allow list");
      else {
        const holder = el.closest("[title]");
        const title = holder ? holder.getAttribute("title").replace(/\s+/g, " ") : "";
        if (!title.includes(full.replace(/…$/, ""))) add("ellipsis-title", el, "truncated with … and the full text is not in a title");
      }
    } else add("text-cut", el, `text overflows (${el.scrollWidth}px in ${el.clientWidth}px) without …`);
  }

  // 가로 스크롤 없음
  for (const sel of ["html", "body", "#app", ".view:not(.hidden)", ".m-body", "#alerts", "#statusbar"]) {
    for (const el of document.querySelectorAll(sel)) {
      if (!visible(el)) continue;
      const s = cs(el);
      const can = sel === "html" || sel === "body" || s.overflowX === "auto" || s.overflowX === "scroll";
      if (can && el.scrollWidth > el.clientWidth + 1) add("hscroll", el, `horizontal scroll ${el.scrollWidth}px > ${el.clientWidth}px`);
    }
  }

  // D1: 승인 알림 막대의 요청 내용 폭
  const bt = document.querySelector("#alerts .band .band-t");
  if (opt.expect.approvalBand) {
    if (!bt || !visible(bt)) add("band-width", document.querySelector("#alerts") || document.body, "approval band is missing");
    else {
      const w = bt.getBoundingClientRect().width;
      if (w < 160) add("band-width", bt, `approval request text is ${w.toFixed(0)}px wide (< 160px)`, { value: w });
    }
    const band = document.querySelector("#alerts .band");
    // 34px 고정(UI 배율을 바꾸면 그 배율만큼). 줄 수가 바뀌면 Windows ConPTY가 화면을 지운다.
    const want = 34 * (opt.uiScale || 1);
    if (band && Math.abs(band.getBoundingClientRect().height - want) > 0.5) add("band-height", band, `band height ${band.getBoundingClientRect().height}px (must stay ${want}px)`);
  }
  // D4: 승인·입력 대기 칩은 상태 줄에 항상 보인다.
  if (opt.expect.waitChip) {
    // 보이기만 하는 것이 아니라 상태 줄 안에서 잘리지 않아야 한다.
    const sb = document.querySelector("#statusbar");
    const inside = (el) => {
      const r = el.getBoundingClientRect();
      for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) {
        if (cs(p).overflowX === "visible") continue;
        const q = p.getBoundingClientRect();
        if (r.left < q.left - T || r.right > q.right + T) return false;
      }
      return r.right <= innerWidth + T;
    };
    const chip = [...document.querySelectorAll("#statusbar .sbchip.warn")].find((el) => visible(el) && inside(el));
    if (!chip) add("wait-chip", sb, "the waiting-agents chip is hidden or cut in the status bar");
  }
  // 저작자 표시는 항상 보인다(짧은 형태 허용).
  const credit = document.querySelector("#credit");
  if (credit && !opt.expect.modal && (!visible(credit) || credit.getBoundingClientRect().width < 20)) add("credit", credit, "the author credit is not visible");

  // ── S3부터: 대비·글자 크기·클릭 대상 ──
  if (opt.contrast) {
    const parse = (c) => {
      const m = c.match(/rgba?\(([^)]+)\)/);
      if (!m) return null;
      const v = m[1].split(/[ ,/]+/).filter(Boolean).map(Number);
      return { r: v[0], g: v[1], b: v[2], a: v.length > 3 ? v[3] : 1 };
    };
    const over = (top, bot) => ({ r: top.r * top.a + bot.r * (1 - top.a), g: top.g * top.a + bot.g * (1 - top.a), b: top.b * top.a + bot.b * (1 - top.a), a: 1 });
    // 요소 뒤의 실제 배경색(투명한 층을 위로부터 섞는다)
    const bgOf = (el) => {
      const stack = [];
      for (let e = el; e; e = e.parentElement) {
        const c = parse(cs(e).backgroundColor);
        if (c && c.a > 0) {
          stack.push(c);
          if (c.a >= 1) break;
        }
      }
      let base = parse(cs(document.documentElement).backgroundColor) || { r: 255, g: 255, b: 255, a: 1 };
      if (base.a < 1) base = { r: 255, g: 255, b: 255, a: 1 };
      for (let i = stack.length - 1; i >= 0; i--) base = over(stack[i], base);
      return base;
    };
    const lum = (c) => {
      const f = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4));
      return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b);
    };
    const ratio = (a, b) => {
      const x = lum(a), y = lum(b);
      return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
    };
    const inactive = (el) => !!el.closest(":disabled, [aria-disabled='true']");
    for (const el of textEls) {
      if (inactive(el) || el.closest("svg")) continue;
      const s = cs(el);
      const fs = parseFloat(s.fontSize);
      const bold = parseInt(s.fontWeight, 10) >= 700;
      const minFs = 12 * (opt.uiScale || 1) - 0.05;
      if (fs < minFs && !el.closest("kbd")) add("font-size", el, `font-size ${fs}px < ${minFs.toFixed(1)}px`, { value: fs });
      let fg = parse(s.color);
      if (!fg) continue;
      let op = 1;
      for (let e = el; e; e = e.parentElement) op *= parseFloat(cs(e).opacity);
      const bg = bgOf(el);
      fg = over({ ...fg, a: fg.a * op }, bg);
      const big = fs >= 24 || (bold && fs >= 18.66);
      const need = big ? 3 : 4.5;
      const r = ratio(fg, bg);
      if (r < need - 0.01) add("contrast", el, `text contrast ${r.toFixed(2)}:1 < ${need}:1 (${s.color} on rgb(${bg.r | 0},${bg.g | 0},${bg.b | 0}))`, { value: r });
    }
    // placeholder 글자
    for (const el of layer.querySelectorAll("input[placeholder]:placeholder-shown, textarea[placeholder]:placeholder-shown")) {
      if (!visible(el) || skip(el)) continue;
      const ps = getComputedStyle(el, "::placeholder");
      let fg = parse(ps.color);
      if (!fg) continue;
      const bg = bgOf(el);
      fg = over({ ...fg, a: fg.a * parseFloat(ps.opacity || 1) }, bg);
      const r = ratio(fg, bg);
      if (r < 4.49) add("contrast", el, `placeholder contrast ${r.toFixed(2)}:1 < 4.5:1`, { value: r });
    }
    // 조작용 경계: 입력칸 테두리, 창 외곽선, 창 구분선
    const edge = (el, color, what) => {
      const c = parse(color);
      if (!c) return;
      const bg = bgOf(el.parentElement || el);
      const r = ratio(over(c, bg), bg);
      if (r < 2.99) add("edge-contrast", el, `${what} contrast ${r.toFixed(2)}:1 < 3:1`, { value: r });
    };
    for (const el of layer.querySelectorAll("input[type=text], input[type=number], input:not([type]), select, textarea")) if (visible(el) && !skip(el)) edge(el, cs(el).borderTopColor, "input border");
    if (!backs.length) {
      const panes = [...document.querySelectorAll("#panes .pane")].filter(visible);
      if (panes.length > 1) for (const el of panes) if (!el.classList.contains("focused")) edge(el, cs(el).outlineColor, "pane outline");
      for (const el of document.querySelectorAll("#panes .divider-line")) if (visible(el)) edge(el, cs(el).backgroundColor, "pane divider");
    }
    // 클릭 대상 24×24 이상
    for (const el of ctrls) {
      if (el.matches(".chip:not(button)") || el.matches("input[type=checkbox], input[type=radio]")) continue;
      const r = el.getBoundingClientRect();
      if (r.width < 24 - 0.5 || r.height < 24 - 0.5) add("target-size", el, `target ${r.width.toFixed(1)}x${r.height.toFixed(1)}px < 24x24`, { value: Math.min(r.width, r.height) });
    }
  }
  return out;
};
