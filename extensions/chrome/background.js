// Speak All for Chrome: a right-click menu that sends web text to the Speak All daemon
// through the native messaging host (the speak-all program itself).
const HOST = "com.speakall.host";

const ITEMS = [
  { id: "selection", title: "Speak selection", contexts: ["selection"] },
  { id: "here", title: "Speak from here", contexts: ["page", "selection", "link", "image", "video", "audio", "frame", "editable"] },
  { id: "page", title: "Speak whole page", contexts: ["page", "link", "image", "frame"] },
  { id: "sep", type: "separator", contexts: ["all"] },
  { id: "toggle", title: "Pause / resume", contexts: ["all"] },
  { id: "stop", title: "Stop reading", contexts: ["all"] },
  { id: "menu", title: "Speak menu…", contexts: ["all"] },
];

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    for (const it of ITEMS) chrome.contextMenus.create(it);
  });
});

function host(msg) {
  return new Promise((resolve) => {
    chrome.runtime.sendNativeMessage(HOST, msg, (resp) => {
      if (chrome.runtime.lastError) resolve({ ok: false, message: chrome.runtime.lastError.message });
      else resolve(resp || { ok: false, message: "No answer from Speak All" });
    });
  });
}

// Text from the page's content script (in the frame that was right-clicked).
async function fromPage(tab, frameId, kind) {
  try {
    return await chrome.tabs.sendMessage(tab.id, { kind }, { frameId: frameId ?? 0 });
  } catch (_) {
    // No content script (page opened before the extension was installed): inject it once.
    try {
      await chrome.scripting.executeScript({ target: { tabId: tab.id, frameIds: [frameId ?? 0] }, files: ["content.js"] });
      return await chrome.tabs.sendMessage(tab.id, { kind }, { frameId: frameId ?? 0 });
    } catch (_) {
      return null; // chrome:// pages, the Web Store, PDFs
    }
  }
}

function badge(tab, ok) {
  chrome.action?.setBadgeText?.({ tabId: tab?.id, text: ok ? "" : "!" });
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const id = info.menuItemId;
  let resp;
  if (id === "toggle" || id === "stop" || id === "menu") {
    resp = await host({ action: id });
  } else {
    const got = await fromPage(tab, info.frameId, id);
    // "Speak whole page" answers with the page's text and its HTML: Speak All reads the
    // article in it from its title, and the text when it finds no article.
    let text = typeof got === "object" && got ? got.text : got;
    const html = typeof got === "object" && got ? got.html || "" : "";
    if (!text && id === "selection") text = info.selectionText;
    if (!text || !text.trim()) {
      resp = { ok: false, message: "No text found here" };
    } else {
      resp = await host({ action: "say", text, html, incognito: !!tab?.incognito, url: tab?.url || "" });
    }
  }
  badge(tab, resp.ok);
  if (!resp.ok) console.warn("Speak All:", resp.message);
});
