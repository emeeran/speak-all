// Pop-up "Speak…" menu (`speak-all menu`). The choice runs in Rust after this window hides,
// so the window the user was reading is active again when the text is captured.
const T = window.__TAURI__;
const theme = localStorage.getItem("speakall-theme");
if (theme && theme !== "system") document.documentElement.classList.add(theme);

const items = [...document.querySelectorAll("[data-a]")];
let sel = 0;
let done = false;
const mark = () => items.forEach((b, i) => b.classList.toggle("sel", i === sel));

async function choose(action) {
  if (done) return;
  done = true;
  try {
    await T.core.invoke("menu_action", { action });
  } catch (_) {
    // The daemon already shows a notification when it can't read; just go away.
  }
  T.window.getCurrentWindow().close();
}
const cancel = () => { if (!done) { done = true; T.window.getCurrentWindow().close(); } };

items.forEach((b, i) => {
  b.addEventListener("click", () => choose(b.dataset.a));
  b.addEventListener("mousemove", () => { sel = i; mark(); });
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") return cancel();
  if (e.key === "ArrowDown") { sel = (sel + 1) % items.length; mark(); e.preventDefault(); }
  else if (e.key === "ArrowUp") { sel = (sel - 1 + items.length) % items.length; mark(); e.preventDefault(); }
  else if (e.key === "Enter" || e.key === " ") { e.preventDefault(); choose(items[sel].dataset.a); }
  else if (/^[1-9]$/.test(e.key) && items[+e.key - 1]) choose(items[+e.key - 1].dataset.a);
});
// Clicking elsewhere dismisses the menu, like any pop-up menu.
let focused = false;
window.addEventListener("focus", () => (focused = true));
window.addEventListener("blur", () => { if (focused) cancel(); });
mark();
