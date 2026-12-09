// Speak All content script: remembers where the page was right-clicked and extracts the
// text the menu item asks for (selection, from the click point to the end, or the page).
(() => {
  if (window.__speakAll) return;
  window.__speakAll = true;

  let point = null;
  document.addEventListener("contextmenu", (e) => { point = { x: e.clientX, y: e.clientY }; }, true);

  const MAX = 200000;
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "CANVAS", "IFRAME", "BUTTON", "SELECT", "OPTION"]);
  const INLINE = new Set(["inline", "inline-block", "contents"]);

  function blockOf(node) {
    for (let el = node.parentElement; el; el = el.parentElement) {
      if (!INLINE.has(getComputedStyle(el).display)) return el;
    }
    return document.body;
  }

  function visible(el) {
    if (!el) return false;
    if (el.checkVisibility) return el.checkVisibility({ visibilityProperty: true, opacityProperty: true });
    return el.offsetParent !== null || getComputedStyle(el).position === "fixed";
  }

  // Visible text from (node, offset) to the end of the document, with a line break between blocks.
  function textFrom(node, offset) {
    const root = document.body || document.documentElement;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode(n) {
        for (let el = n.parentElement; el && el !== root; el = el.parentElement) {
          if (SKIP.has(el.tagName.toUpperCase()) || el.getAttribute("aria-hidden") === "true") return NodeFilter.FILTER_REJECT;
        }
        return visible(n.parentElement) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
      },
    });
    let out = "", lastBlock = null, started = false;
    // Start at the text node holding the start point, or the first one after it.
    if (node.nodeType !== Node.TEXT_NODE) {
      const child = node.childNodes[offset];
      walker.currentNode = child || node;
      offset = 0;
      if (child && child.nodeType === Node.TEXT_NODE && walker.filter.acceptNode(child) === NodeFilter.FILTER_ACCEPT) {
        node = child;
      } else {
        node = walker.nextNode();
      }
    } else {
      walker.currentNode = node;
    }
    for (let n = node; n && out.length < MAX; n = walker.nextNode()) {
      let t = n.nodeValue;
      if (!started) { t = t.slice(offset); started = true; }
      const b = blockOf(n);
      if (lastBlock && b !== lastBlock) out += "\n";
      lastBlock = b;
      out += t.replace(/\s+/g, " ");
    }
    return out.replace(/ *\n */g, "\n").replace(/\n{3,}/g, "\n\n").trim();
  }

  function fromHere() {
    const sel = getSelection();
    if (sel && !sel.isCollapsed && sel.rangeCount) {
      const r = sel.getRangeAt(0);
      return textFrom(r.startContainer, r.startOffset);
    }
    if (point) {
      const pos = document.caretPositionFromPoint?.(point.x, point.y);
      if (pos) return textFrom(pos.offsetNode, pos.offset);
      const r = document.caretRangeFromPoint?.(point.x, point.y);
      if (r) return textFrom(r.startContainer, r.startOffset);
    }
    return page();
  }

  function page() {
    const main = document.querySelector("article, main, [role=main]");
    return ((main && main.innerText.trim().length > 200 ? main : document.body)?.innerText || "").slice(0, MAX);
  }

  chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
    if (msg.kind === "selection") reply(getSelection()?.toString() || "");
    else if (msg.kind === "here") reply(fromHere());
    else if (msg.kind === "page") reply(page());
  });
})();
