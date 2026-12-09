// Speak All window: full-page layout with a left navigation column (LifeLogr style).
// Every action goes to the speak-all daemon through the Tauri `daemon` command.
const T = window.__TAURI__;
const invoke = T.core.invoke;
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

let status = null;
let config = null;
let voices = [];
let rateHold = 0;

// ════════════════════════════════════════════════════════════ navigation
const PAGES = [
  { id: "now", label: "Now Playing", icon: "now", desc: "What is being read, with playback controls" },
  { id: "read", label: "Read", icon: "read", desc: "Selections, documents, web pages and text" },
  { id: "voice", label: "Voice", icon: "voice", desc: "How Speak All sounds, online and offline" },
  { id: "privacy", label: "Privacy", icon: "privacy", desc: "Choose what may leave this computer" },
  { id: "shortcuts", label: "Shortcuts", icon: "keys", desc: "Keys that work in any app" },
  { id: "general", label: "General", icon: "system", desc: "Appearance, startup and diagnostics" },
];

// Search index: which page/section a query should jump to.
const INDEX = [
  ["now", "speed", "Speed", "speed rate faster slower playback"],
  ["now", "speed", "Volume", "volume loud quiet"],
  ["now", null, "Now playing", "now playing current sentence progress pause resume stop skip"],
  ["read", "capture", "Read selection", "selection selected highlight terminal cursor capture window"],
  ["read", "documents", "Documents", "open file pdf epub mobi azw3 markdown md txt html document book resume"],
  ["read", "documents", "Web page", "url web page article link website"],
  ["read", "text", "Text", "type paste text speak"],
  ["voice", "online-voice", "Online voice", "voice edge neural language accent multilingual preview microsoft detect automatic"],
  ["voice", "offline-voice", "Offline voice", "offline local provider kokoro piper engine tts voice install download preview model"],
  ["privacy", "online", "Online voices", "online consent microsoft google gtts cloud local only private terminal"],
  ["privacy", "leaves", "What leaves this computer", "privacy secrets password data leaves send"],
  ["general", "theme", "Appearance", "theme dark light sepia grey gray appearance text size highlight"],
  ["shortcuts", "global-keys", "Global shortcuts", "shortcut hotkey keyboard keys register gnome change assign conflict screen reader"],
  ["shortcuts", "cursor-tips", "Reading from the cursor", "cursor caret accessibility electron obsidian vscode chrome terminal"],
  ["shortcuts", "right-click", "Right-click menus", "right click context menu chrome browser extension mouse button side thumb input remapper files"],
  ["general", "startup", "Startup", "start login autostart boot minimized tray hidden background"],
  ["general", "diagnostics", "Diagnostics", "diagnostics doctor check logs engines breaker status"],
  ["general", "licences", "About", "about version licence license"],
].map(([page, key, label, kw]) => ({ page, key, label, kw: (label + " " + kw).toLowerCase() }));

const nav = $("nav");
nav.innerHTML = PAGES.map(
  (p) => `<button data-page="${p.id}"><svg class="i"><use href="#i-${p.icon}"/></svg>${esc(p.label)}${p.id === "now" ? '<span class="live" id="livedot" hidden></span>' : ""}</button>`
).join("");

function showPage(id, { focusKey = null } = {}) {
  id = { keys: "shortcuts", appearance: "general", system: "general", about: "general" }[id] || id;
  if (!PAGES.some((p) => p.id === id)) id = "now";
  const page = PAGES.find((p) => p.id === id);
  nav.querySelectorAll("button").forEach((b) => (b.dataset.page === id ? b.setAttribute("aria-current", "page") : b.removeAttribute("aria-current")));
  document.querySelectorAll(".page").forEach((el) => (el.hidden = el.dataset.page !== id));
  $("pagetitle").textContent = page.label;
  $("pagedesc").textContent = page.desc;
  $("body").scrollTop = 0;
  localStorage.setItem("speakall-page", id);
  if (id === "voice") loadVoices();
  if (id === "privacy") loadConfig();
  if (id === "general") refreshStatus().then(renderBreakers);
  if (id === "shortcuts") loadHotkeys();
  if (focusKey) {
    const el = document.querySelector(`.page[data-page="${id}"] [data-key="${focusKey}"]`);
    if (el) {
      if (el.tagName === "DETAILS") el.open = true;
      el.scrollIntoView({ block: "center" });
      el.classList.remove("pulse");
      void el.offsetWidth;
      el.classList.add("pulse");
    }
  }
}
nav.addEventListener("click", (e) => {
  const b = e.target.closest("button[data-page]");
  if (b) showPage(b.dataset.page);
});
document.addEventListener("click", (e) => {
  const g = e.target.closest("[data-goto]");
  if (g) {
    e.preventDefault();
    showPage(g.dataset.goto);
  }
});

// Search: filter the nav; Enter jumps to the best match and pulses it.
function matches(q) {
  const words = q.toLowerCase().trim().split(/\s+/).filter(Boolean);
  return words.length ? INDEX.filter((e) => words.every((w) => e.kw.includes(w))) : null;
}
$("search").addEventListener("input", () => {
  const q = $("search").value;
  const m = matches(q);
  $("searchclear").hidden = !q;
  $("searchhint").hidden = !m || !m.length;
  const pages = m ? new Set(m.map((e) => e.page)) : null;
  nav.querySelectorAll("button").forEach((b) => (b.hidden = pages ? !pages.has(b.dataset.page) : false));
  $("nomatch").hidden = !(pages && pages.size === 0);
});
$("search").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    const m = matches($("search").value);
    if (m && m.length) showPage(m[0].page, { focusKey: m[0].key });
  } else if (e.key === "Escape") {
    clearSearch();
    $("search").blur();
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
  $("rate").value = r;
  $("rateval").textContent = Number(r).toFixed(2) + "×";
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
  $("livedot").hidden = state !== "playing";
  setPlayIcon($("play"), state);
  setPlayIcon($("miniplay"), state);

  if (state === "idle") {
    $("minitext").textContent = "Idle";
    $("bar").style.width = "0";
    $("pct").textContent = "";
    $("engine").textContent = "";
    $("pos").textContent = "";
    return;
  }
  $("title").textContent = d.title || "";
  $("minitext").textContent = d.title || state;
  $("bar").style.width = (d.percent || 0) + "%";
  $("pct").textContent = Math.round(d.percent || 0) + "%";
  if (d.sentence) {
    const hl = localStorage.getItem("speakall-wordhl") !== "off";
    const i = hl && d.word ? d.sentence.indexOf(d.word) : -1;
    $("sentence").innerHTML = i >= 0
      ? esc(d.sentence.slice(0, i)) + "<mark>" + esc(d.word) + "</mark>" + esc(d.sentence.slice(i + d.word.length))
      : esc(d.sentence);
  }
  const remote = d.engine === "edge" || d.engine === "gtts";
  const vname = (d.voice || "").replace(/^[a-z]{2,3}-[A-Z]{2,4}-/, "").replace(/(Multilingual)?Neural$/, "");
  $("engine").textContent = d.engine
    ? `${remote ? "☁ Online" : "⌂ Offline"} · ${vname || d.engine}${d.offline_reason ? " · " + d.offline_reason : ""}`
    : "Preparing…";
  $("pos").textContent = d.sentence_count ? `Sentence ${d.sentence_index + 1} of ${d.sentence_count}` : "";
  if (d.error) toast(d.error, "error", "play");
}

async function poll() {
  const s = await send({ cmd: "status" });
  if (s.ok) render(s);
  setTimeout(poll, document.hidden ? 2000 : 400);
}

document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-cmd]");
  if (b) send(JSON.parse(b.dataset.cmd));
});
function playPause() {
  const st = status?.data?.state;
  if (st === "playing" || st === "paused") return send({ cmd: "toggle" });
  if ($("text").value.trim()) return say();
  toast("Nothing to play yet: read a selection, open a file or type some text", "info");
  showPage("read");
}
$("play").addEventListener("click", playPause);
$("miniplay").addEventListener("click", playPause);
$("minititle").addEventListener("click", () => showPage("now"));

let rateTimer;
function changeRate(r) {
  r = Math.min(3, Math.max(0.5, Math.round(r * 20) / 20));
  setRate(r);
  rateHold = Date.now() + 1500;
  clearTimeout(rateTimer);
  rateTimer = setTimeout(() => send({ cmd: "set_rate", rate: r }), 250);
}
$("rate").addEventListener("input", () => {
  rateHold = Date.now() + 1500;
  $("rateval").textContent = Number($("rate").value).toFixed(2) + "×";
});
$("rate").addEventListener("change", () => changeRate(Number($("rate").value)));
$("ratereset").addEventListener("click", () => changeRate(1));
$("volume").addEventListener("input", () => ($("volval").textContent = Math.round($("volume").value * 100) + "%"));
$("volume").addEventListener("change", () => configure({ voice: { volume: Number($("volume").value) } }));

$("path").addEventListener("click", async () => {
  await send({ cmd: "local_only", mode: "toggle" }, { quiet: false });
  loadConfig();
});

document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    $("search").focus();
    $("search").select();
    return;
  }
  if (e.target.matches("input, textarea, select")) {
    if (e.target.id === "text" && e.key === "Enter" && e.ctrlKey) {
      e.preventDefault();
      say();
    }
    return;
  }
  const rate = () => Number($("rate").value) || 1;
  const keys = {
    " ": playPause,
    Escape: () => send({ cmd: "stop" }),
    ArrowRight: () => send(e.shiftKey ? { cmd: "seek_paragraph", paragraphs: 1 } : { cmd: "seek", sentences: 1 }),
    ArrowLeft: () => send(e.shiftKey ? { cmd: "seek_paragraph", paragraphs: -1 } : { cmd: "seek", sentences: -1 }),
    "+": () => changeRate(rate() + 0.1),
    "=": () => changeRate(rate() + 0.1),
    "-": () => changeRate(rate() - 0.1),
  };
  if (keys[e.key] && !e.ctrlKey && !e.altKey && !e.target.matches("button.toggle, .seg button")) {
    e.preventDefault();
    keys[e.key]();
  }
});

// ════════════════════════════════════════════════════════════ read
function say() {
  const text = $("text").value.trim();
  if (!text) return toast("Type or paste some text first", "error");
  showPage("now");
  return send({ cmd: "say", text });
}
$("say").addEventListener("click", (e) => busy(e.currentTarget, say));
$("text").addEventListener("input", () => {
  const n = $("text").value.trim() ? $("text").value.trim().split(/\s+/).length : 0;
  $("charcount").textContent = n ? `${n} word${n === 1 ? "" : "s"} · ~${Math.max(1, Math.round(n / 160))} min` : "";
});
$("selection").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    const r = await send({ cmd: "read_selection" });
    if (r.ok) showPage("now");
  })
);
$("cursor").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    // Clicking here makes this window the active one, and its focused button has no text.
    // Step aside so the window the user was reading becomes active again, then capture.
    const win = T.window.getCurrentWindow();
    await win.minimize();
    await new Promise((res) => setTimeout(res, 450));
    const r = await send({ cmd: "read_cursor" });
    if (r.ok) {
      showPage("now");
    } else {
      await win.unminimize();
      await win.setFocus();
    }
  })
);
async function openTarget(target) {
  toast("Opening " + decodeURIComponent(target.split("/").pop() || target) + "…", "info");
  const r = await send({ cmd: "open", target, from_start: $("fromstart").checked });
  if (r.ok) {
    toast(r.message, "success");
    showPage("now");
  }
  return r;
}
$("openfile").addEventListener("click", (e) =>
  busy(e.currentTarget, async () => {
    const path = await T.dialog.open({
      multiple: false,
      filters: [
        { name: "Documents", extensions: ["pdf", "epub", "mobi", "azw3", "azw", "md", "markdown", "txt", "html", "htm"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    if (path) await openTarget(typeof path === "string" ? path : path.path);
  })
);
$("urlform").addEventListener("submit", (e) => {
  e.preventDefault();
  const url = $("url").value.trim();
  if (!/^https?:\/\//i.test(url)) return toast("Enter an address starting with https://", "error");
  busy($("urlform").querySelector("button"), () => openTarget(url));
});
try {
  T.webview.getCurrentWebview().onDragDropEvent((ev) => {
    const p = ev.payload;
    $("drop").hidden = !(p.type === "enter" || p.type === "over");
    if (p.type === "drop" && p.paths?.length) openTarget(p.paths[0]);
  });
} catch (_) { /* drag and drop unavailable */ }

// ════════════════════════════════════════════════════════════ settings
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
  setToggle("autolang", config.voice.auto_language);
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
    if (!(config?.privacy?.consent_third_party && !config?.privacy?.local_only)) return toast("Online voices are off · turn them on under Privacy", "info");
    await send({ cmd: "say", text: "Hello! This is how I sound when I read your documents and web pages." });
  })
);
onToggle("autolang", (on) => configure({ voice: { auto_language: on } }));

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
segment("textsize", "speakall-textsize", "m", (v) => {
  document.documentElement.style.setProperty("--reading", { s: "16px", m: "20px", l: "24px", xl: "30px" }[v] || "20px");
});
setToggle("wordhl", localStorage.getItem("speakall-wordhl") !== "off");
onToggle("wordhl", (on) => localStorage.setItem("speakall-wordhl", on ? "on" : "off"));

// ════════════════════════════════════════════════════════════ offline voice
const PROVIDERS = {
  kokoro: { name: "Kokoro" },
  piper: { name: "Piper" },
};

async function refreshStatus() {
  const s = await send({ cmd: "status" });
  if (s.ok) render(s);
}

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
  showPage(localStorage.getItem("speakall-page") || "now");
  await loadConfig();
  loadHotkeys();
  if (config && !config.privacy.consent_third_party && !config.privacy.local_only) {
    toast("Online voices are off · turn them on under Privacy, or install an offline voice under Voice", "info", "info");
  }
  poll();
})();
