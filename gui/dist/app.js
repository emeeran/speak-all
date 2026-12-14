// Speak All window: one main screen (player, read actions, books to continue) and one
// Settings panel. Every action goes to the speak-all daemon through the Tauri `daemon` command.
const T = window.__TAURI__;
const invoke = T.core.invoke;
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

let status = null;
let config = null;
let voices = [];
let rate = 1;
let rateHold = 0;

// ════════════════════════════════════════════════════════════ views
const SECTIONS = [
  { key: "voice", label: "Voice", kw: "voice edge neural language accent multilingual preview microsoft detect automatic offline local kokoro piper engine install download model" },
  { key: "books", label: "Books", kw: "book books epub mobi pdf chapter front matter title author cover contents skip" },
  { key: "privacy", label: "Privacy", kw: "privacy online consent microsoft google gtts cloud local only private terminal secrets password sites domains deny leaves" },
  { key: "shortcuts", label: "Shortcuts & menus", kw: "shortcut hotkey keyboard keys register gnome change assign conflict menu pointer mouse button side thumb input remapper chrome browser extension right click context accessibility electron obsidian vscode cursor" },
  { key: "appearance", label: "Appearance & startup", kw: "theme dark light sepia grey gray appearance text size highlight start login autostart boot minimized tray hidden background" },
  { key: "about", label: "About", kw: "about version licence license diagnostics doctor check logs engines breaker status" },
];

const nav = $("nav");
nav.innerHTML = SECTIONS.map((s) => `<button data-key="${s.key}">${esc(s.label)}</button>`).join("");

function sectionEl(key) {
  return document.querySelector(`#settingsview .sec[data-key="${key}"]`);
}

// Reading (the text, full size) and Library (open things, continue reading) tabs; Settings
// covers both. The media dock stays at the bottom of all three.
let tab = "reader";
function showTab(t) {
  tab = t;
  for (const b of document.querySelectorAll("#tabs [data-tab]")) b.setAttribute("aria-selected", String(b.dataset.tab === t));
  if (!$("settingsview").hidden) return closeSettings();
  $("readerview").hidden = t !== "reader";
  $("homeview").hidden = t !== "home";
  if (t === "home") loadRecent();
  if (t === "reader") follow(true);
}
$("tabs").addEventListener("click", (e) => {
  const b = e.target.closest("[data-tab]");
  if (b) showTab(b.dataset.tab);
});
document.addEventListener("click", (e) => {
  const a = e.target.closest("[data-tab-go]");
  if (a) {
    e.preventDefault();
    showTab(a.dataset.tabGo);
  }
});

function openSettings(key = null) {
  $("readerview").hidden = true;
  $("homeview").hidden = true;
  $("settingsview").hidden = false;
  $("opensettings").hidden = true;
  loadConfig();
  loadVoices();
  loadHotkeys();
  pointerMenuState();
  refreshStatus().then(renderBreakers);
  if (key) jumpTo(key);
  else $("body").scrollTop = 0;
}

function closeSettings() {
  $("settingsview").hidden = true;
  $("opensettings").hidden = false;
  clearSearch();
  showTab(tab);
}

function jumpTo(key) {
  const el = sectionEl(key);
  if (!el) return;
  for (const d of el.querySelectorAll("details")) if (key === "about") d.open = true;
  el.scrollIntoView({ block: "start" });
  el.classList.remove("pulse");
  void el.offsetWidth;
  el.classList.add("pulse");
}

$("opensettings").addEventListener("click", () => openSettings());
$("back").addEventListener("click", closeSettings);
$("title").addEventListener("click", () => showTab("reader"));
nav.addEventListener("click", (e) => {
  const b = e.target.closest("button[data-key]");
  if (b) jumpTo(b.dataset.key);
});
document.addEventListener("click", (e) => {
  const g = e.target.closest("[data-goto]");
  if (g) {
    e.preventDefault();
    openSettings(g.dataset.goto);
  }
});

// Search: show only the sections that match.
function matches(q) {
  const words = q.toLowerCase().trim().split(/\s+/).filter(Boolean);
  return words.length ? SECTIONS.filter((s) => words.every((w) => (s.label + " " + s.kw).toLowerCase().includes(w))) : null;
}
$("search").addEventListener("input", () => {
  const q = $("search").value;
  const m = matches(q);
  $("searchclear").hidden = !q;
  const keys = m ? new Set(m.map((s) => s.key)) : null;
  for (const s of SECTIONS) {
    sectionEl(s.key).hidden = keys ? !keys.has(s.key) : false;
    nav.querySelector(`[data-key="${s.key}"]`).hidden = keys ? !keys.has(s.key) : false;
    if (keys && keys.has(s.key)) for (const d of sectionEl(s.key).querySelectorAll("details")) d.open = s.key === "about";
  }
  $("nomatch").hidden = !(keys && keys.size === 0);
});
$("search").addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    e.stopPropagation();
    if ($("search").value) clearSearch();
    else $("search").blur();
  }
});
function clearSearch() {
  $("search").value = "";
  $("search").dispatchEvent(new Event("input"));
}
$("searchclear").addEventListener("click", clearSearch);

// ════════════════════════════════════════════════════════════ daemon I/O
async function send(req, { quiet = true } = {}) {
  try {
    const r = await invoke("daemon", { request: req });
    if (!quiet || !r.ok) toast(r.message, r.ok ? "success" : "error");
    if (toastKind === "conn") hideToast();
    return r;
  } catch (e) {
    toast(String(e), "error", "conn");
    return { ok: false, message: String(e), data: null };
  }
}

let toastTimer, toastKind = null;
function toast(msg, type = "info", kind = null) {
  if (!msg) return;
  $("toast").className = "toast " + type;
  $("toasticon").innerHTML = `<use href="#i-${type === "error" ? "alert" : type === "success" ? "check" : "about"}"/>`;
  $("toasttext").textContent = msg;
  $("toast").hidden = false;
  toastKind = kind;
  clearTimeout(toastTimer);
  if (!kind) toastTimer = setTimeout(hideToast, type === "error" ? 5000 : 2500);
}
function hideToast() {
  $("toast").hidden = true;
  toastKind = null;
}
$("toastclose").addEventListener("click", hideToast);

async function busy(btn, fn) {
  btn.disabled = true;
  try { return await fn(); } finally { btn.disabled = false; }
}

// Toggle switches: <button class="toggle" role="switch" aria-checked>.
function setToggle(id, on) { $(id).setAttribute("aria-checked", String(!!on)); }
function onToggle(id, fn) {
  $(id).addEventListener("click", async () => {
    const on = $(id).getAttribute("aria-checked") !== "true";
    setToggle(id, on);
    if ((await fn(on)) === false) setToggle(id, !on);
  });
}

// ════════════════════════════════════════════════════════════ player
function setPlayIcon(btn, state) {
  const name = state === "playing" ? "pause-s" : "play-s";
  if (btn.dataset.icon !== name) {
    btn.innerHTML = `<svg class="s"><use href="#i-${name}"/></svg>`;
    btn.dataset.icon = name;
  }
}
function setRate(r) {
  rate = Number(r) || 1;
  $("rateval").textContent = rate.toFixed(2) + "×";
}

function render(s) {
  status = s;
  const d = s.data || {};
  const info = d.info || {};
  const state = d.state || "idle";

  let label = "☁ Online", online = true;
  if (info.local_only || info.profile === "private" || info.profile === "local-only") [label, online] = ["⌂ Local", false];
  else if (!info.consent_third_party) [label, online] = ["⌂ Offline", false];
  else if (info.online_only) label = "☁ Online only";
  $("path").textContent = label;
  $("path").classList.toggle("online", online);

  if (typeof info.rate === "number" && Date.now() > rateHold) setRate(info.rate);

  $("state").textContent = state;
  $("state").className = "chip " + state;
  $("ministate").className = "dot " + state;
  setPlayIcon($("play"), state);

  const ocr = info.ocr;
  if (state === "idle" && !d.title) {
    $("title").textContent = ocr ? ocr.title : "Nothing playing";
    $("bar").style.width = ocr ? Math.round((ocr.done * 100) / Math.max(1, ocr.total)) + "%" : "0";
    $("pct").textContent = "";
    $("engine").textContent = "";
    $("pos").textContent = ocr ? `Recognising the text (OCR): ${ocr.done} of ${ocr.total} pages · reading starts when it's ready` : "";
    if (ocr) $("state").textContent = "preparing";
    $("pagebtn").hidden = true;
    showReader(null, ocr);
    return;
  }
  $("title").textContent = d.title || "";
  $("bar").style.width = (d.percent || 0) + "%";
  $("pct").textContent = Math.round(d.percent || 0) + "%";
  const remote = d.engine === "edge" || d.engine === "gtts";
  const vname = (d.voice || "").replace(/^[a-z]{2,3}-[A-Z]{2,4}-/, "").replace(/(Multilingual)?Neural$/, "");
  $("engine").textContent = d.engine ? `${remote ? "☁" : "⌂"} ${vname || d.engine}` : state === "idle" ? "" : "Preparing…";
  $("engine").title = d.offline_reason ? `Offline voice: ${d.offline_reason}` : "";
  // Documents show their page (a button to go to another); other text its sentence.
  const paged = d.target && d.page && d.pages > 1;
  $("pagebtn").hidden = !paged;
  if (paged) {
    $("pagebtn").textContent = `Page ${d.page}${d.page_range ? " of " + d.page_range.split("–")[1] : ""}${d.pages_exact ? "" : " (est.)"}`;
    $("pos").textContent = "";
  } else {
    $("pos").textContent = d.sentence_count ? `Sentence ${d.sentence_index + 1} of ${d.sentence_count}` : "";
  }
  showReader(d, null);
  if (d.error) toast(d.error, "error", "play");
}

// ════════════════════════════════════════════════════════════ reading view
// The sentences around the reading position, fetched in windows; the current one is
// highlighted and kept in view unless the user has scrolled away to look elsewhere.
const WINDOW_BEFORE = 60, WINDOW_AFTER = 240;
let rv = { session: null, from: 0, to: 0, current: -1, loading: false };
let userScrolledAt = 0;
let lastSession = null;

async function loadSentences(title, around) {
  rv.loading = true;
  const from = Math.max(0, around - WINDOW_BEFORE);
  const r = await send({ cmd: "sentences", from, count: WINDOW_BEFORE + WINDOW_AFTER });
  rv.loading = false;
  if (!r.ok || !r.data) return;
  const box = $("readertext");
  box.replaceChildren();
  let p = document.createElement("p");
  r.data.items.forEach((it, k) => {
    const span = document.createElement("span");
    span.className = "s";
    span.dataset.i = String(r.data.from + k);
    span.textContent = it.text + " ";
    p.appendChild(span);
    if (it.para_end) {
      box.appendChild(p);
      p = document.createElement("p");
    }
  });
  if (p.childNodes.length) box.appendChild(p);
  rv = { session: r.data.reading, title, from: r.data.from, to: r.data.from + r.data.items.length, total: r.data.total, current: -1, loading: false };
}

function showReader(d, ocr) {
  const box = $("readertext");
  if (!d) {
    // Nothing is being read: say so, or show the recognition in progress.
    if (rv.session !== null) {
      rv = { session: null, from: 0, to: 0, current: -1, loading: false };
      box.replaceChildren();
    }
    box.hidden = true;
    $("readerempty").hidden = false;
    $("readerempty").firstElementChild.textContent = ocr ? `Recognising the text of ${ocr.title} (OCR): ${ocr.done} of ${ocr.total} pages. This happens once; reading starts when it's ready.` : "Nothing is being read.";
    $("readerempty").lastElementChild.hidden = !!ocr;
    $("follow").hidden = true;
    return;
  }
  box.hidden = false;
  $("readerempty").hidden = true;
  const i = d.sentence_index ?? 0;
  // A new text started (a seek or speed change keeps its `reading` id): show it.
  if (d.reading !== lastSession) {
    lastSession = d.reading;
    // Something new started: show it (not while Settings is open, e.g. a voice preview).
    if (tab !== "reader" && $("settingsview").hidden && d.state === "playing") showTab("reader");
  }
  // The same text after a jump keeps its window; fetch ahead before reaching its end.
  const same = rv.session === d.reading;
  const nearEnd = i >= rv.to - 15 && rv.to < rv.total;
  if (!same || i < rv.from || i >= rv.to || nearEnd) {
    if (!rv.loading) loadSentences(d.title, i).then(() => {
      highlight(i, d.word);
      if (Date.now() - userScrolledAt > 5000) follow(true);
    });
    if (!same || i < rv.from || i >= rv.to) return;
  }
  rv.session = d.reading;
  highlight(i, d.word);
}

function highlight(i, word) {
  const box = $("readertext");
  if (rv.current !== i) {
    const old = box.querySelector(".s.cur");
    if (old) {
      // Drop its word highlight too, or every sentence read keeps one marked word.
      old.classList.remove("cur");
      if (old.dataset.mark) {
        old.replaceChildren(document.createTextNode(old.textContent));
        old.dataset.mark = "";
      }
    }
    rv.current = i;
  }
  const el = box.querySelector(`.s[data-i="${i}"]`);
  if (!el) return;
  el.classList.add("cur");
  // The spoken word, inside the current sentence.
  const hl = localStorage.getItem("speakall-wordhl") !== "off";
  const text = el.textContent;
  const at = hl && word ? text.indexOf(word) : -1;
  const want = at >= 0 ? `${at}:${word}` : "";
  if (el.dataset.mark !== want) {
    el.dataset.mark = want;
    if (at >= 0) {
      el.replaceChildren(document.createTextNode(text.slice(0, at)), Object.assign(document.createElement("mark"), { textContent: word }), document.createTextNode(text.slice(at + word.length)));
    } else {
      el.replaceChildren(document.createTextNode(text));
    }
  }
  follow(false);
}

// Keep the current sentence a third of the way down, unless the user scrolled recently.
function follow(force) {
  const el = $("readertext").querySelector(".s.cur");
  const view = $("readerview");
  if (!el || view.hidden) return;
  const away = Date.now() - userScrolledAt < 5000;
  const r = el.getBoundingClientRect(), v = view.getBoundingClientRect();
  const offscreen = r.bottom < v.top || r.top > v.bottom;
  $("follow").hidden = !(away && offscreen);
  if (away && !force) return;
  const target = view.scrollTop + (r.top - v.top) - v.height / 3;
  if (force || r.top < v.top + 40 || r.bottom > v.top + v.height * 0.7) {
    programmaticScroll = true;
    view.scrollTo({ top: Math.max(0, target), behavior: force ? "auto" : "smooth" });
    setTimeout(() => (programmaticScroll = false), 600);
  }
}
let programmaticScroll = false;
$("readerview").addEventListener("scroll", () => {
  if (!programmaticScroll) userScrolledAt = Date.now();
});
$("readerview").addEventListener("wheel", () => (userScrolledAt = Date.now()), { passive: true });
$("follow").addEventListener("click", () => {
  userScrolledAt = 0;
  follow(true);
  $("follow").hidden = true;
});
// Click a sentence to read from there.
$("readertext").addEventListener("click", (e) => {
  const el = e.target.closest(".s[data-i]");
  if (!el || window.getSelection()?.toString()) return;
  userScrolledAt = 0;
  send({ cmd: "seek_to", sentence: Number(el.dataset.i) });
});

// Fast while something is happening (playing, preparing, OCR) for the word highlight;
// slower when idle or paused, where only a read started elsewhere (a hotkey) can change it.
async function poll() {
  const s = await send({ cmd: "status" });
  if (s.ok) render(s);
  const st = s.ok ? s.data?.state || "idle" : "idle";
  const busy = st !== "idle" && st !== "paused";
  setTimeout(poll, document.hidden ? 2000 : busy ? 400 : 1500);
}
async function refreshStatus() {
  const s = await send({ cmd: "status" });
  if (s.ok) render(s);
}

document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-cmd]");
  if (b) send(JSON.parse(b.dataset.cmd));
});
function playPause() {
  const st = status?.data?.state;
  if (st === "playing" || st === "paused") return send({ cmd: "toggle" });
  if ($("text").value.trim()) return readBox();
  toast("Nothing to play yet: read a selection, open a book or paste some text", "info");
}
$("play").addEventListener("click", playPause);

let rateTimer;
function changeRate(r) {
  r = Math.min(3, Math.max(0.5, Math.round(r * 20) / 20));
  setRate(r);
  rateHold = Date.now() + 1500;
  clearTimeout(rateTimer);
  rateTimer = setTimeout(() => send({ cmd: "set_rate", rate: r }), 250);
}
$("slower").addEventListener("click", () => changeRate(rate - 0.1));
$("faster").addEventListener("click", () => changeRate(rate + 0.1));
$("rateval").addEventListener("click", () => changeRate(1));
$("volume").addEventListener("input", () => ($("volval").textContent = Math.round($("volume").value * 100) + "%"));
$("volume").addEventListener("change", () => configure({ voice: { volume: Number($("volume").value) } }));

$("path").addEventListener("click", async () => {
  await send({ cmd: "local_only", mode: "toggle" }, { quiet: false });
  loadConfig();
});

// Go to page: in the book that is playing, or in a book from the list.
let pageTarget = null;
function askPage(target, title) {
  pageTarget = target;
  $("pageform").hidden = false;
  $("pageform").querySelector("span").textContent = title ? `Go to page in ${title}` : "Go to page";
  $("pageinput").value = "";
  $("pageinput").focus();
}
function closePage() {
  $("pageform").hidden = true;
  pageTarget = null;
}
$("pagebtn").addEventListener("click", () => askPage(status?.data?.target, ""));
$("pagecancel").addEventListener("click", closePage);
$("pageform").addEventListener("submit", (e) => {
  e.preventDefault();
  const page = $("pageinput").value.trim();
  if (!page || !pageTarget) return;
  const target = pageTarget;
  busy($("pageform").querySelector("button"), async () => {
    const r = await openTarget(target, { page });
    if (r.ok) closePage();
  });
});
$("pageinput").addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    e.stopPropagation();
    closePage();
  }
});

document.addEventListener("keydown", (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key.toLowerCase() === "k") {
    e.preventDefault();
    if ($("settingsview").hidden) openSettings();
    $("search").focus();
    $("search").select();
    return;
  }
  if (mod && e.key === ",") {
    e.preventDefault();
    return $("settingsview").hidden ? openSettings() : closeSettings();
  }
  if (e.target.matches("input, textarea, select")) return;
  if (e.key === "Escape" && !$("settingsview").hidden) {
    e.preventDefault();
    return closeSettings();
  }
  const keys = {
    " ": playPause,
    Escape: () => send({ cmd: "stop" }),
    ArrowRight: () => send(e.shiftKey ? { cmd: "seek_paragraph", paragraphs: 1 } : { cmd: "seek", sentences: 1 }),
    ArrowLeft: () => send(e.shiftKey ? { cmd: "seek_paragraph", paragraphs: -1 } : { cmd: "seek", sentences: -1 }),
    "+": () => changeRate(rate + 0.1),
    "=": () => changeRate(rate + 0.1),
    "-": () => changeRate(rate - 0.1),
    g: () => !$("pagebtn").hidden && $("pagebtn").click(),
  };
  if (keys[e.key] && !mod && !e.altKey && !e.target.matches("button.toggle, .seg button")) {
    e.preventDefault();
    keys[e.key]();
  }
});

// ════════════════════════════════════════════════════════════ read
// One box: a web address opens the page, anything else is read as text.
const isUrl = (t) => /^https?:\/\/\S+$/i.test(t);
function readBox() {
  const text = $("text").value.trim();
  if (!text) return toast("Paste a web address or type some text first", "error");
  return isUrl(text) ? openTarget(text) : send({ cmd: "say", text });
}
$("compose").addEventListener("submit", (e) => {
  e.preventDefault();
  busy($("say"), readBox);
});
function sizeBox() {
  const t = $("text");
  t.style.height = "auto";
  t.style.height = Math.min(t.scrollHeight, 180) + "px";
  const v = t.value.trim();
  const n = v && !isUrl(v) ? v.split(/\s+/).length : 0;
  $("charcount").textContent = n > 20 ? `${n} words · ~${Math.max(1, Math.round(n / 160))} min` : "";
  $("say").textContent = isUrl(v) ? "Open page" : "Read";
}
$("text").addEventListener("input", sizeBox);
$("text").addEventListener("keydown", (e) => {
  // Enter reads; Shift+Enter starts a new line.
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    $("compose").requestSubmit();
  }
});

$("selection").addEventListener("click", (e) => busy(e.currentTarget, () => send({ cmd: "read_selection" })));
$("cursor").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    // Clicking here makes this window the active one, and its focused button has no text.
    // Step aside so the window the user was reading becomes active again, then capture.
    const win = T.window.getCurrentWindow();
    await win.minimize();
    await new Promise((res) => setTimeout(res, 450));
    const r = await send({ cmd: "read_cursor" });
    if (!r.ok) {
      await win.unminimize();
      await win.setFocus();
    }
  })
);

async function openTarget(target, { page = null, fromStart = false } = {}) {
  toast("Opening " + decodeURIComponent(target.split("/").pop() || target) + "…", "info");
  const r = await send({ cmd: "open", target, from_start: fromStart, page });
  if (r.ok) {
    toast(r.message, "success");
    closeSettings();
  }
  return r;
}

// Books and pages opened before, most recent first.
async function loadRecent() {
  const r = await send({ cmd: "recent" });
  const rows = r.ok && Array.isArray(r.data) ? r.data.slice(0, 6) : [];
  $("recentcard").hidden = rows.length === 0;
  const list = $("recentlist");
  list.replaceChildren();
  for (const d of rows) {
    const row = document.createElement("div");
    row.className = "book";
    const name = d.title || d.target;
    const where = /^https?:/.test(d.target) ? new URL(d.target).hostname : d.target.split("/").pop();
    row.innerHTML = `<div class="book-text"><b></b><small></small><div class="book-bar"><div></div></div></div>
      <div class="book-btns"><button class="sbtn primary" data-a="resume"></button><button class="sbtn ghost" data-a="page" title="Start from a page">Page…</button><button class="sbtn ghost" data-a="start" title="Start from the beginning">Start over</button></div>`;
    row.querySelector("b").textContent = name;
    row.querySelector("small").textContent = `${d.percent > 0 ? d.percent + "% read · " : ""}${where}`;
    row.querySelector("small").title = d.target;
    row.querySelector(".book-bar div").style.width = (d.percent || 0) + "%";
    row.querySelector('[data-a="resume"]').textContent = d.percent > 0 ? "Resume" : "Read";
    row.addEventListener("click", (e) => {
      const b = e.target.closest("button[data-a]");
      if (!b) return;
      if (b.dataset.a === "page") return askPage(d.target, name);
      busy(b, () => openTarget(d.target, { fromStart: b.dataset.a === "start" }));
    });
    list.appendChild(row);
  }
}
$("clearrecent").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    const ok = await T.dialog.confirm("Remove every book from the list? Speak All will also forget where you stopped in each.", {
      title: "Clear the list?", kind: "warning", okLabel: "Clear", cancelLabel: "Cancel",
    });
    if (!ok) return;
    const r = await send({ cmd: "clear_recent" }, { quiet: false });
    if (r.ok) loadRecent();
  })
);
$("openfile").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    const path = await T.dialog.open({
      multiple: false,
      filters: [
        { name: "Books and documents", extensions: ["pdf", "epub", "mobi", "azw3", "azw", "docx", "odt", "md", "markdown", "txt", "html", "htm"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    if (path) await openTarget(typeof path === "string" ? path : path.path);
  })
);
try {
  T.webview.getCurrentWebview().onDragDropEvent((ev) => {
    const p = ev.payload;
    $("drop").hidden = !(p.type === "enter" || p.type === "over");
    if (p.type === "drop" && p.paths?.length) openTarget(p.paths[0]);
  });
} catch (_) { /* drag and drop unavailable */ }

// Menu at the pointer (GNOME Shell extension).
function renderPointerMenu(s) {
  setToggle("pointermenu", s.enabled);
  const el = $("pmstate");
  if (!s.supported) {
    el.textContent = "Needs GNOME · the Speak menu shortcut opens Speak All's own pop-up instead";
    $("pointermenu").disabled = true;
  } else if (s.active) el.textContent = "On · the Speak menu shortcut and mouse button open it where the mouse is";
  else if (s.needs_relogin) el.textContent = "Log out and back in to start it (GNOME loads new extensions at log-in)";
  else el.textContent = "The Speak menu opens where the mouse is, with Speak selected and Speak from cursor";
}
async function pointerMenuState() {
  try { renderPointerMenu(await invoke("pointer_menu", { action: "status" })); } catch (_) {}
}
onToggle("pointermenu", async (on) => {
  try {
    const s = await invoke("pointer_menu", { action: on ? "enable" : "disable" });
    renderPointerMenu(s);
    toast(on ? (s.active ? "Menu at the pointer is on" : "Installed · log out and back in to start it") : "Menu at the pointer is off", "success");
    return true;
  } catch (e) {
    toast(String(e), "error");
    return false;
  }
});

// ════════════════════════════════════════════════════════════ settings
$("denyform").addEventListener("submit", (e) => {
  e.preventDefault();
  // "https://www.Bank.com:443/login" → "bank.com"; "bücher.de" → "xn--bcher-kva.de"
  const host = (s) => {
    s = s.trim().replace(/^\*\./, "");
    if (!s) return "";
    try {
      return new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : `http://${s}`).hostname.replace(/\.$/, "").replace(/^www\./, "");
    } catch (_) {
      return "";
    }
  };
  const sites = $("denydomains").value.split(/[\s,;]+/).map(host).filter(Boolean);
  const unique = [...new Set(sites)];
  $("denydomains").value = unique.join(", ");
  configure({ privacy: { deny_domains: unique } });
});
async function configure(patch) {
  const r = await send({ cmd: "configure", patch });
  if (r.ok) {
    config = r.data;
    toast("Saved", "success");
  }
  return r;
}

async function loadConfig() {
  const r = await send({ cmd: "get_config" });
  if (!r.ok) return;
  config = r.data;
  setToggle("consent", config.privacy.consent_third_party);
  setToggle("localonly", config.privacy.local_only);
  setToggle("onlineonly", config.routing.online_only);
  setToggle("terminal", config.privacy.terminal_to_third_party);
  $("denydomains").value = (config.privacy.deny_domains || []).join(", ");
  setToggle("autolang", config.voice.auto_language);
  setToggle("skipfront", config.text?.skip_front_matter !== false);
  $("volume").value = config.voice.volume;
  $("volval").textContent = Math.round(config.voice.volume * 100) + "%";
  $("localvoice").value = config.local.per_language?.en || config.local.paired_voice?.[config.edge.voice] || config.local.voice;
  const online = config.privacy.consent_third_party && !config.privacy.local_only;
  $("onlineoff").hidden = online;
  $("onlinecard").classList.toggle("dim", !online);
}

const displayName = (type) => {
  let dn;
  try { dn = new Intl.DisplayNames(["en"], { type }); } catch (_) {}
  return (c) => { try { return dn?.of(c) || c; } catch (_) { return c; } };
};
const langName = displayName("language");
const regionName = displayName("region");

function fillVoices(lang) {
  const sel = $("voice");
  sel.innerHTML = "";
  for (const v of voices.filter((v) => v.Locale.split("-")[0] === lang)) {
    const o = document.createElement("option");
    o.value = v.ShortName;
    const multi = /Multilingual/.test(v.ShortName);
    const name = v.ShortName.split("-").slice(2).join("-").replace(/(Multilingual)?Neural$/, "");
    const region = v.Locale.split("-").slice(1).join("-");
    o.textContent = `${name}${multi ? " ✦" : ""} · ${region.length === 2 ? regionName(region) : region} · ${v.Gender === "Female" ? "female" : "male"}`;
    o.selected = v.ShortName === config?.edge?.voice;
    sel.appendChild(o);
  }
}

async function loadVoices() {
  await loadConfig();
  await refreshStatus();
  renderProviders();
  if (!voices.length) {
    $("lang").innerHTML = "<option>Loading voices…</option>";
    const r = await send({ cmd: "voices", lang: null });
    if (!r.ok || !Array.isArray(r.data)) {
      $("lang").innerHTML = "<option>Online voices unavailable</option>";
      return;
    }
    voices = r.data.sort((a, b) => a.ShortName.localeCompare(b.ShortName));
    const langs = [...new Set(voices.map((v) => v.Locale.split("-")[0]))].map((c) => [c, langName(c)]).sort((a, b) => a[1].localeCompare(b[1]));
    $("lang").innerHTML = langs.map(([c, n]) => `<option value="${esc(c)}">${esc(n)}</option>`).join("");
  }
  const lang = (config?.edge?.voice || "en-US").split("-")[0];
  $("lang").value = lang;
  fillVoices(lang);
}
$("lang").addEventListener("change", (e) => {
  fillVoices(e.target.value);
  if ($("voice").value) configure({ edge: { voice: $("voice").value } });
});
$("voice").addEventListener("change", (e) => configure({ edge: { voice: e.target.value } }));
$("localvoice").addEventListener("change", (e) => configure({ local: { voice: e.target.value, per_language: { en: e.target.value } } }));
$("preview").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    const v = $("voice").value;
    if (v && v !== config?.edge?.voice) await configure({ edge: { voice: v } });
    if (!(config?.privacy?.consent_third_party && !config?.privacy?.local_only)) return toast("Online voices are off · turn them on under Privacy below", "info");
    await send({ cmd: "say", text: "Hello! This is how I sound when I read your documents and web pages." });
  })
);
onToggle("autolang", (on) => configure({ voice: { auto_language: on } }));
onToggle("skipfront", async (on) => (await configure({ text: { skip_front_matter: on } })).ok);

onToggle("consent", async (on) => {
  if (on) {
    const ok = await T.dialog.confirm(
      "Text you listen to will be sent to Microsoft (and to Google for languages without an offline voice). These free services are unofficial and may stop working.\n\nSecrets, private windows and password managers always stay on this computer.",
      { title: "Enable online voices?", kind: "warning", okLabel: "Enable", cancelLabel: "Cancel" }
    );
    if (!ok) return false;
  }
  const r = await configure({ privacy: { consent_third_party: on }, routing: { profile: on ? "best-quality" : "private" } });
  return r.ok;
});
// Local only and online only exclude each other: reload so the other switch follows.
onToggle("localonly", async (on) => { const ok = (await send({ cmd: "local_only", mode: on ? "on" : "off" }, { quiet: false })).ok; await loadConfig(); return ok; });
onToggle("onlineonly", async (on) => { const ok = (await send({ cmd: "online_only", mode: on ? "on" : "off" }, { quiet: false })).ok; await loadConfig(); return ok; });
// Start at login (writes ~/.config/autostart/speak-all-gui.desktop).
function renderAutostart(a) {
  setToggle("autostart", a.enabled);
  setToggle("autostartmin", a.minimized);
  $("autostartmin").disabled = !a.enabled;
  $("autostartmin").closest(".row").classList.toggle("dim", !a.enabled);
}
async function setAutostart(enabled, minimized) {
  try {
    renderAutostart(await invoke("autostart_set", { enabled, minimized }));
    toast(!enabled ? "Won't start at login" : minimized ? "Starts at login, minimized to the top bar" : "Starts at login", "success");
    return true;
  } catch (e) { toast(String(e), "error"); return false; }
}
invoke("autostart_get").then(renderAutostart).catch(() => {});
onToggle("autostart", (on) => setAutostart(on, $("autostartmin").getAttribute("aria-checked") === "true"));
onToggle("autostartmin", (on) => setAutostart(true, on));
// Right-click menus: Chrome extension and mouse button.
async function chromeState() {
  try {
    const s = await invoke("chrome_status");
    const added = s.browsers.filter((b) => b.installed).map((b) => b.name);
    if (added.length) {
      $("chromestate").textContent = `Added to ${added.join(", ")} · right-click any page → Speak All`;
      $("chromesetup").textContent = "Open again";
    }
  } catch (_) {}
}
chromeState();
$("chromesetup").addEventListener("click", async () => {
  try {
    const folder = await invoke("chrome_setup");
    toast(`In Chrome: Developer mode → Load unpacked → ${folder}`, "info");
  } catch (e) { toast(String(e), "error"); }
});
async function mouseCall(button) {
  const btn = $(button === "off" ? "mouseoff" : "mousedetect");
  btn.disabled = true;
  if (button === "detect") toast("Press the mouse button to use for the Speak menu…", "info");
  try {
    const out = await invoke("mouse_button", { button });
    $("mousestate").textContent = out.split("\n")[0];
    toast(out.split("\n")[0], "success");
  } catch (e) { toast(String(e).trim().split("\n").pop(), "error"); }
  btn.disabled = false;
}
$("mousedetect").addEventListener("click", () => mouseCall("detect"));
$("mouseoff").addEventListener("click", () => mouseCall("off"));
window.addEventListener("focus", chromeState);
onToggle("terminal", async (on) => (await configure({ privacy: { terminal_to_third_party: on } })).ok);

// Appearance (stored in the window, not the daemon).
function segment(id, key, def, apply) {
  const el = $(id);
  const set = (v) => {
    el.querySelectorAll("button").forEach((b) => b.setAttribute("aria-checked", String(b.dataset.v === v)));
    localStorage.setItem(key, v);
    apply(v);
  };
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b) set(b.dataset.v);
  });
  set(localStorage.getItem(key) || def);
}
segment("theme", "speakall-theme", "system", (v) => {
  document.documentElement.classList.remove("light", "dark", "sepia", "grey");
  if (v !== "system") document.documentElement.classList.add(v);
});
// Reading text: font, size, line spacing, width. Each control appears twice (Settings and
// the reading view's "Aa" panel); both are kept in step.
const READ_DEFAULTS = { font: "serif", size: 19, leading: "normal", width: "medium" };
const READ_FONTS = {
  serif: 'Georgia, "Noto Serif", "Noto Serif Tamil", "Noto Serif Devanagari", "Noto Serif Bengali", "Noto Serif Telugu", "Noto Serif Kannada", "Noto Serif Malayalam", "Noto Sans Tamil", serif',
  sans: '"Noto Sans", "Inter", system-ui, "Noto Sans Tamil", "Noto Sans Devanagari", "Noto Sans Bengali", "Noto Sans Telugu", "Noto Sans Kannada", "Noto Sans Malayalam", sans-serif',
  easy: '"Atkinson Hyperlegible", "Lexend", "OpenDyslexic", "Noto Sans", "Inter", system-ui, "Noto Sans Tamil", "Noto Sans Devanagari", sans-serif',
};
const READ_LEADING = { tight: 1.45, normal: 1.7, loose: 2.0 };
const READ_WIDTH = { narrow: "60ch", medium: "72ch", wide: "96ch", full: "none" };
function readPref(k) {
  const v = localStorage.getItem("speakall-read-" + k);
  if (v !== null) return k === "size" ? Number(v) || READ_DEFAULTS.size : v;
  // The old S/M/L/XL size setting.
  if (k === "size") return { s: 16, m: 19, l: 24, xl: 30 }[localStorage.getItem("speakall-textsize")] || READ_DEFAULTS.size;
  return READ_DEFAULTS[k];
}
function applyReadPrefs() {
  const p = { font: readPref("font"), size: readPref("size"), leading: readPref("leading"), width: readPref("width") };
  const st = document.documentElement.style;
  st.setProperty("--reader-font", READ_FONTS[p.font] || READ_FONTS.serif);
  st.setProperty("--reader-size", p.size + "px");
  st.setProperty("--reader-leading", READ_LEADING[p.leading] || 1.7);
  st.setProperty("--reader-width", READ_WIDTH[p.width] || "72ch");
  st.setProperty("--reader-spacing", p.font === "easy" ? ".035em" : "normal");
  st.setProperty("--reader-words", p.font === "easy" ? ".12em" : "normal");
  document.documentElement.classList.toggle("reader-full", p.width === "full");
  for (const el of document.querySelectorAll(".seg[data-pref]")) {
    const v = p[el.dataset.pref];
    el.querySelectorAll("button").forEach((b) => b.setAttribute("aria-checked", String(b.dataset.v === v)));
  }
  for (const o of document.querySelectorAll(".sizeval")) o.textContent = p.size + " px";
  follow(true);
}
function setReadPref(k, v) {
  localStorage.setItem("speakall-read-" + k, String(v));
  applyReadPrefs();
}
document.addEventListener("click", (e) => {
  const b = e.target.closest(".seg[data-pref] button");
  if (b) return setReadPref(b.closest(".seg").dataset.pref, b.dataset.v);
  const step = e.target.closest("[data-pref-size] [data-step]");
  if (step) setReadPref("size", Math.min(40, Math.max(12, readPref("size") + Number(step.dataset.step))));
});
$("readprefs").addEventListener("click", (e) => {
  e.stopPropagation();
  const open = $("readpanel").hidden;
  $("readpanel").hidden = !open;
  $("readprefs").setAttribute("aria-expanded", String(open));
});
document.addEventListener("click", (e) => {
  if (!$("readpanel").hidden && !e.target.closest("#readpanel, #readprefs")) {
    $("readpanel").hidden = true;
    $("readprefs").setAttribute("aria-expanded", "false");
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !$("readpanel").hidden) {
    $("readpanel").hidden = true;
    $("readprefs").setAttribute("aria-expanded", "false");
    e.stopImmediatePropagation();
  }
}, true);
$("readreset").addEventListener("click", () => {
  for (const k of Object.keys(READ_DEFAULTS)) localStorage.removeItem("speakall-read-" + k);
  localStorage.removeItem("speakall-textsize");
  applyReadPrefs();
});
applyReadPrefs();
setToggle("wordhl", localStorage.getItem("speakall-wordhl") !== "off");
onToggle("wordhl", (on) => localStorage.setItem("speakall-wordhl", on ? "on" : "off"));

// ════════════════════════════════════════════════════════════ offline voice
const PROVIDERS = {
  kokoro: { name: "Kokoro" },
  piper: { name: "Piper" },
};


function offlineInfo() {
  return status?.data?.info?.offline || { engine: config?.local?.engine || "kokoro", kokoro: {}, piper: { voices: [] }, system: {} };
}

function renderProviders() {
  const off = offlineInfo();
  const engine = ["kokoro", "piper"].includes(config?.local?.engine) ? config.local.engine : "kokoro";
  const pv = config?.local?.piper_voices?.en || "en_US-ljspeech-medium";
  document.querySelectorAll(".prov").forEach((el) => {
    const id = el.dataset.engine;
    const st = off[id] || {};
    const ok = !!st.installed;
    const selected = id === engine;
    el.setAttribute("aria-checked", String(selected));
    el.setAttribute("aria-disabled", String(!ok));
    const statusEl = el.querySelector(".prov-status");
    if (ok) {
      statusEl.innerHTML = selected ? '<span class="badge-in-use">In use</span>' : '<span class="badge-ok">✓ Installed</span>';
    } else {
      statusEl.innerHTML = `<button class="sbtn ghost" data-install="${id}">Install</button>`;
    }
    // The voice picker shows inside the chosen, installed provider only.
    el.querySelector(".prov-voice").hidden = !(selected && ok);
  });
  $("pipervoice").value = pv;
  $("piperinstall").hidden = (off.piper?.voices || []).includes($("pipervoice").value);
}

async function installProvider(provider, voice, btn) {
  const label = btn?.textContent;
  if (btn) {
    btn.disabled = true;
    btn.textContent = "Installing…";
  }
  toast(`Installing ${PROVIDERS[provider].name}${voice ? " · " + voice : ""} · this can take a few minutes`, "info", "install");
  try {
    const out = await invoke("install_offline_voice", { provider, voice: voice || null });
    toast(out.split("\n").pop() || "Installed", "success");
    await send({ cmd: "reload" });
    return true;
  } catch (err) {
    toast(`${PROVIDERS[provider].name} installation failed: ${String(err).split("\n").pop()}`, "error");
    showOutput("doctorout", `${PROVIDERS[provider].name} installation failed:\n${err}`);
    return false;
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.textContent = label;
    }
    await refreshStatus();
    renderProviders();
  }
}

$("providers").addEventListener("click", async (e) => {
  const inst = e.target.closest("[data-install]");
  if (inst) {
    e.stopPropagation();
    const p = inst.dataset.install;
    if (await installProvider(p, p === "piper" ? $("pipervoice").value : null, inst)) {
      await configure({ local: { engine: p } });
      renderProviders();
    }
    return;
  }
  const el = e.target.closest(".prov");
  if (!el || e.target.closest(".prov-voice")) return;
  if (el.getAttribute("aria-disabled") === "true") {
    return toast("Install this provider first", "info");
  }
  await configure({ local: { engine: el.dataset.engine } });
  renderProviders();
});
$("providers").addEventListener("keydown", (e) => {
  if ((e.key === "Enter" || e.key === " ") && e.target.classList.contains("prov")) {
    e.preventDefault();
    e.target.click();
  }
});
$("pipervoice").addEventListener("change", async () => {
  const v = $("pipervoice").value;
  const installed = (offlineInfo().piper?.voices || []).includes(v);
  $("piperinstall").hidden = installed;
  if (installed) await configure({ local: { piper_voices: { en: v } } });
});
$("piperinstall").addEventListener("click", async (e) => {
  const v = $("pipervoice").value;
  if (await installProvider("piper", v, e.currentTarget)) {
    await configure({ local: { piper_voices: { en: v } } });
    renderProviders();
  }
});
$("offpreview").addEventListener("click", (e) =>
  busy(e.currentTarget, () => !offlineInfo().kokoro?.installed && !offlineInfo().piper?.installed
    ? toast("Install an offline voice first", "info")
    : send({ cmd: "say", text: "Hello! This is my offline voice. It works without an internet connection.", local: true }))
);

function renderBreakers() {
  const names = { edge: "Edge", gtts: "Google" };
  const b = status?.data?.info?.breakers || {};
  $("breakers").innerHTML = ["edge", "gtts"].map((k) => {
    const s = b[k];
    const bad = s && s.open_for_secs > 0;
    const title = bad ? `paused ${Math.ceil(s.open_for_secs / 60)} min: ${s.last_error || ""}` : s?.last_error ? `last error: ${s.last_error}` : "ok";
    return `<span class="breaker" title="${esc(title)}"><span class="dot ${bad ? "bad" : "ok"}"></span>${names[k]}${bad ? " · paused" : ""}</span>`;
  }).join("");
}
function showOutput(id, text) {
  $(id).textContent = text;
  $(id).hidden = false;
}
$("hotkeys").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    try {
      showOutput("hotkeysout", await invoke("setup_hotkeys", { apply: true }));
      toast("Shortcuts registered", "success");
      loadHotkeys();
    } catch (err) {
      showOutput("hotkeysout", String(err));
    }
  })
);

// ════════════════════════════════════════════════════════════ shortcuts
// "Super+Alt++" → ["Super", "Alt", "+"]
const keyParts = (pretty) => (pretty ? pretty.split(/\+(?=.)/) : []);
const kbds = (pretty, sep = "") => keyParts(pretty).map((k) => `<kbd>${esc(k)}</kbd>`).join(sep);
let hkEditing = null;

function renderHotkeys(data) {
  const list = (data && data.actions) || [];
  // Hints elsewhere in the window follow the user's keys.
  for (const el of document.querySelectorAll("[data-hk]")) {
    const a = list.find((x) => x.id === el.dataset.hk);
    if (a) el.innerHTML = a.pretty ? kbds(a.pretty, "+") : "no shortcut";
  }
  const groups = [
    ["Reading", ["read", "read-selection", "read-cursor"]],
    ["Playback", ["stop", "prev", "next", "slower", "faster"]],
    ["Voices", ["local-only"]],
  ];
  const known = new Set(groups.flatMap((g) => g[1]));
  const rest = list.filter((a) => !known.has(a.id));
  if (rest.length) groups.push(["Other", rest.map((a) => a.id)]);
  $("hklist").innerHTML = groups
    .map(([title, ids]) => {
      const rows = ids.map((id) => list.find((a) => a.id === id)).filter(Boolean);
      return rows.length ? `<div class="hk-group"><div class="hk-group-title">${esc(title)}</div>${rows.map(hkRow).join("")}</div>` : "";
    })
    .join("");
}

function hkRow(a) {
      const meta = [];
      if (a.previous_pretty) meta.push(`was ${kbds(a.previous_pretty)} <a href="#" class="hk-undo">Undo</a>`);
      if (a.keys !== a.default) meta.push(`<a href="#" class="hk-default">Default ${kbds(a.default_pretty)}</a>`);
      const warn = a.conflicts.length
        ? `<div class="hk-warn">⚠ Also used by ${a.conflicts.map(esc).join(", ")}.${a.conflicts.some((c) => !c.startsWith("Speak All")) ? " The desktop's shortcut wins, so pick another key." : ""}</div>`
        : "";
      return `<div class="hk-row" data-id="${esc(a.id)}">
        <div class="hk-main"><span>${esc(a.label)}</span>
          <button class="hk-keys${a.conflicts.length ? " clash" : ""}" title="Change shortcut">${a.pretty ? kbds(a.pretty, '<span class="plus">+</span>') : '<span class="muted">Not set</span>'}</button></div>
        ${meta.length ? `<div class="hk-meta">${meta.join(" · ")}</div>` : ""}
        ${warn}
        <div class="hk-edit" hidden>
          <div class="hk-mods">${["Super", "Ctrl", "Alt", "Shift"].map((m) => `<button class="hk-mod" data-mod="${m}" aria-pressed="false">${m}</button>`).join("")}<span>+</span>
            <input class="hk-rec" readonly placeholder="press a key"></div>
          <div class="hk-btns"><button class="sbtn primary hk-save">Save</button><button class="sbtn ghost hk-cancel">Cancel</button><button class="sbtn ghost hk-clear">No shortcut</button></div>
          <small class="muted">Press the new shortcut, or click modifiers and press just the key (useful when the combination is already taken). Esc cancels.</small>
        </div>
      </div>`;
}

async function loadHotkeys() {
  try { renderHotkeys(await invoke("hotkeys_list")); }
  catch (err) { $("hklist").innerHTML = `<div class="muted">${esc(String(err))}</div>`; }
}

async function hotkeyCall(cmd, args) {
  try {
    const data = await invoke(cmd, args);
    renderHotkeys(data);
    const a = data.actions.find((x) => x.id === args.action);
    if (a && a.conflicts.length) toast(`${a.label}: ${a.pretty} is also used by ${a.conflicts.join(", ")}`, "error");
    else toast(a ? `${a.label}: ${a.pretty || "no shortcut"}` : "Shortcuts reset", "success");
  } catch (err) {
    toast(String(err), "error");
  }
}

const CODE_KEYS = { BracketLeft: "[", BracketRight: "]", Period: ".", Comma: ",", Minus: "-", Equal: "=", Slash: "/",
  Backslash: "\\", Semicolon: ";", Quote: "'", Backquote: "`", Space: "Space", ArrowLeft: "Left", ArrowRight: "Right",
  ArrowUp: "Up", ArrowDown: "Down", PageUp: "PageUp", PageDown: "PageDown", Home: "Home", End: "End",
  Insert: "Insert", Delete: "Delete", Enter: "Enter", Tab: "Tab", Pause: "Pause" };
function keyFromEvent(e) {
  if (/^Key[A-Z]$/.test(e.code)) return e.code.slice(3);
  if (/^Digit\d$/.test(e.code)) return e.code.slice(5);
  if (/^F\d{1,2}$/.test(e.code)) return e.code;
  return CODE_KEYS[e.code] || null;
}
function editRow(row) {
  return { row, mods: [...row.querySelectorAll(".hk-mod")], rec: row.querySelector(".hk-rec") };
}
function openEditor(row) {
  if (hkEditing) closeEditor();
  hkEditing = editRow(row);
  row.classList.add("editing");
  row.querySelector(".hk-edit").hidden = false;
  hkEditing.rec.value = "";
  hkEditing.rec.focus();
}
function closeEditor() {
  if (!hkEditing) return;
  hkEditing.row.classList.remove("editing");
  hkEditing.row.querySelector(".hk-edit").hidden = true;
  hkEditing = null;
}

$("hklist").addEventListener("click", (e) => {
  const row = e.target.closest(".hk-row");
  if (!row) return;
  const id = row.dataset.id;
  const t = e.target.closest("button, a");
  if (!t) return;
  e.preventDefault();
  if (t.classList.contains("hk-keys")) openEditor(row);
  else if (t.classList.contains("hk-undo")) hotkeyCall("hotkey_undo", { action: id });
  else if (t.classList.contains("hk-default")) hotkeyCall("hotkey_reset", { action: id });
  else if (t.classList.contains("hk-cancel")) closeEditor();
  else if (t.classList.contains("hk-clear")) { closeEditor(); hotkeyCall("hotkey_set", { action: id, keys: "" }); }
  else if (t.classList.contains("hk-mod")) {
    t.setAttribute("aria-pressed", String(t.getAttribute("aria-pressed") !== "true"));
    row.querySelector(".hk-rec").focus();
  } else if (t.classList.contains("hk-save")) {
    const ed = editRow(row);
    const key = ed.rec.value.trim();
    if (!key) return toast("Press the key for this shortcut first", "error");
    const mods = ed.mods.filter((m) => m.getAttribute("aria-pressed") === "true").map((m) => m.dataset.mod);
    if (!mods.length && !/^F\d+$/.test(key)) return toast("Add at least one modifier (Super, Ctrl, Alt or Shift)", "error");
    closeEditor();
    hotkeyCall("hotkey_set", { action: id, keys: [...mods, key].join("+") });
  }
});

$("hklist").addEventListener("keydown", (e) => {
  if (!e.target.classList.contains("hk-rec")) return;
  e.preventDefault();
  e.stopPropagation();
  const ed = editRow(e.target.closest(".hk-row"));
  const held = { Super: e.metaKey || e.getModifierState("Super") || e.getModifierState("OS") || e.getModifierState("Meta"),
    Ctrl: e.ctrlKey, Alt: e.altKey, Shift: e.shiftKey };
  const anyHeld = Object.values(held).some(Boolean);
  if (e.key === "Escape" && !anyHeld) return closeEditor();
  if (e.key === "Enter" && !anyHeld && ed.rec.value) return ed.row.querySelector(".hk-save").click();
  if (e.key === "Backspace" && !anyHeld) { ed.rec.value = ""; return; }
  // Holding modifiers sets the toggles; pressing a key alone keeps the clicked ones.
  if (anyHeld) for (const m of ed.mods) m.setAttribute("aria-pressed", String(!!held[m.dataset.mod]));
  const key = keyFromEvent(e);
  if (key) ed.rec.value = key;
});

$("a11yon").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    try { toast(await invoke("setup_accessibility"), "success"); } catch (err) { toast(String(err), "error"); }
  })
);
$("hkresetall").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    if (!(await T.dialog.confirm("Put every shortcut back to its default?", { title: "Reset shortcuts" }))) return;
    await hotkeyCall("hotkey_reset", {});
  })
);
$("doctor").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    try { showOutput("doctorout", await invoke("doctor")); } catch (err) { showOutput("doctorout", String(err)); }
  })
);

// ════════════════════════════════════════════════════════════ start
(async () => {
  try { $("version").textContent = "v" + (await T.app.getVersion()); } catch (_) {}
  await loadConfig();
  loadHotkeys(); // also fills in the shortcut hints on the main screen
  loadRecent();
  if (config && !config.privacy.consent_third_party && !config.privacy.local_only) {
    toast("Online voices are off · turn them on in Settings → Privacy, or install an offline voice in Settings → Voice", "info", "info");
  }
  poll();
})();
