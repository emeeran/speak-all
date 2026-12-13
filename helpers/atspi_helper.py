#!/usr/bin/env python3
"""AT-SPI capture helper for Speak All (PRD §7.2 strategy 4, §7.3).

Usage: atspi_helper.py selection|cursor|focus
Prints one JSON object: {"ok": bool, "app": str, "role": str, "text": str, "error": str}

Read-only: it never performs actions or changes text in other applications (PRD §10.3).
"""
import json
import sys

MAX_CHARS = 200_000
MAX_NODES = 6000
OBJ = "￼"  # embedded-object character


def out(**kw):
    kw.setdefault("ok", False)
    kw.setdefault("app", "")
    kw.setdefault("role", "")
    kw.setdefault("text", "")
    print(json.dumps(kw))
    sys.exit(0)


try:
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi
except Exception as e:  # pragma: no cover
    out(error=f"atspi unavailable: {e}")

S = Atspi.StateType


def states(o):
    try:
        return o.get_state_set()
    except Exception:
        return None


def children(o, cap=800):
    try:
        n = min(o.get_child_count(), cap)
    except Exception:
        return []
    res = []
    for i in range(n):
        try:
            c = o.get_child_at_index(i)
        except Exception:
            c = None
        if c is not None:
            res.append(c)
    return res


def text_iface(o):
    try:
        return o.get_text_iface()
    except Exception:
        return None


def active_window():
    desktop = Atspi.get_desktop(0)
    for app in children(desktop):
        for w in children(app, 50):
            st = states(w)
            if st is not None and st.contains(S.ACTIVE):
                return app, w
    return None, None


def is_webkit_app(app):
    """WebKitGTK apps (Tauri apps such as LifeLogr, GNOME Web, Evolution...). WebKitGTK 2.52's
    page process aborts when its accessibility tree is walked, blanking the app, so their
    pages must not be queried at all. Checked from /proc, without asking the app anything."""
    try:
        pid = app.get_process_id()
        with open(f"/proc/{pid}/maps") as f:
            maps = f.read()
    except Exception:
        return False
    return "libwebkit2gtk-" in maps or "libwebkitgtk-" in maps


def walk(root):
    """Depth-first, document order, bounded."""
    stack = [root]
    n = 0
    while stack and n < MAX_NODES:
        o = stack.pop()
        n += 1
        yield o
        stack.extend(reversed(children(o)))


def find_focused(win):
    for o in walk(win):
        st = states(o)
        if st is not None and st.contains(S.FOCUSED):
            return o
    return None


# Roles that flow inside a line of text; everything else is a block and gets its own line,
# so "News" + "Account" read as two words, not "NewsAccount".
INLINE = {"link", "static", "text", "image", "label", "emphasis", "strong", "superscript", "subscript",
          "mark", "code", "content insertion", "content deletion", "math", "abbreviation", "time"}


def full_text(o, depth=0, end=None):
    """Text of an object with embedded objects (links etc.) replaced by their own text.
    With `end`, only the raw range [0, end) is expanded (used to map a caret offset)."""
    t = text_iface(o)
    if t is None or depth > 30:
        return ""
    try:
        n = Atspi.Text.get_character_count(o)
        s = Atspi.Text.get_text(o, 0, n if end is None else min(end, n))
    except Exception:
        return ""
    if OBJ not in s:
        return s
    kids = children(o)
    res, k = [], 0
    for ch in s:
        if ch == OBJ:
            if k < len(kids):
                inner = full_text(kids[k], depth + 1)
                kr = role(kids[k])
                if kr not in INLINE:
                    inner = "\n" + inner + "\n"
                elif kr == "link" and res and res[-1][-1:].isalnum() and inner[:1].isalnum():
                    inner = " " + inner  # adjacent links in a menu: "About Us" "Contact"
                res.append(inner)
            k += 1
        else:
            res.append(ch)
    return "".join(res)


def caret_of(o):
    try:
        return Atspi.Text.get_caret_offset(o)
    except Exception:
        return -1


def descend_to_caret(o):
    """Browsers report the caret on a container as the offset of the embedded child that holds
    it. Follow that chain down to the node the user actually clicked in."""
    for _ in range(60):
        c = caret_of(o)
        if c < 0:
            break
        try:
            raw = Atspi.Text.get_text(o, 0, c + 1)
        except Exception:
            break
        if len(raw) <= c or raw[c] != OBJ:
            break
        kids = children(o)
        i = raw[:c].count(OBJ)
        if i >= len(kids) or text_iface(kids[i]) is None:
            break
        o = kids[i]
    return o


def selection_in(o):
    if text_iface(o) is None:
        return ""
    try:
        if Atspi.Text.get_n_selections(o) > 0:
            r = Atspi.Text.get_selection(o, 0)
            if r.end_offset > r.start_offset:
                s = Atspi.Text.get_text(o, r.start_offset, r.end_offset)
                return s.replace(OBJ, "")
    except Exception:
        pass
    return ""


def role(o):
    try:
        return o.get_role_name()
    except Exception:
        return ""


def app_name(app):
    try:
        return app.get_name() or ""
    except Exception:
        return ""


def win_title(win):
    try:
        return win.get_name() or ""
    except Exception:
        return ""


def cmd_selection():
    app, win = active_window()
    if win is None:
        out(error="no active window")
    # The title marks private browser windows ("… (Incognito)"): every answer carries it, so
    # text from those windows stays on this computer whichever capture path finds it.
    title = win_title(win)
    if is_webkit_app(app):
        # Not "no selection": the caller falls back to the PRIMARY selection.
        out(ok=False, app=app_name(app), role="", error="webkit-app", title=title)
    focused = find_focused(win)
    if focused is not None:
        s = selection_in(focused)
        if s.strip():
            out(ok=True, app=app_name(app), role=role(focused), text=s, title=title)
    # Browsers and documents: the selection may live in a non-focused node.
    for o in walk(win):
        s = selection_in(o)
        if s.strip():
            out(ok=True, app=app_name(app), role=role(o), text=s, title=title)
    # "no selection" is definite only when AT-SPI can see into the app: some element in it
    # has focus. A WebKit/Electron page whose content isn't exposed shows only the window
    # frame, and then the PRIMARY selection is the only way to see what is selected.
    # A focused placeholder with no text and no children (WebKitGTK's view when the page
    # isn't exposed) doesn't count: it can't show a selection either.
    if focused is None or (text_iface(focused) is None and not children(focused)):
        out(ok=False, app=app_name(app), role=role(focused) if focused is not None else "", error="a11y-disabled", title=title)
    out(ok=False, app=app_name(app), role=role(focused), error="no selection", title=title)


def a11y_enabled():
    """org.a11y.Status.IsEnabled: Chromium, Electron and Firefox expose text only when it is on."""
    try:
        from gi.repository import Gio, GLib

        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        v = bus.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Get",
                          GLib.Variant("(ss)", ("org.a11y.Status", "IsEnabled")), None, 0, 1000, None)
        return bool(v.unpack()[0])
    except Exception:
        return True


def cmd_cursor():
    app, win = active_window()
    if win is None:
        out(error="no active window")
    if is_webkit_app(app):
        out(app=app_name(app), error="page-hidden")
    focused = find_focused(win)
    if focused is None or text_iface(focused) is None:
        # A window with (almost) no accessible content: accessibility is off for this app
        # (Electron apps need --force-renderer-accessibility).
        empty = sum(1 for _ in zip(range(6), walk(win))) < 6
        if not empty and a11y_enabled() and focused is not None and not children(focused):
            # A web view whose page isn't exposed (WebKitGTK apps such as Tauri apps).
            out(app=app_name(app), role=role(focused), error="page-hidden")
        out(app=app_name(app), error="a11y-disabled" if empty or not a11y_enabled() else "no-focused-text")
    r = role(focused)
    node = descend_to_caret(focused)
    caret = max(caret_of(node), 0)
    # A selection is an explicit start point: read from its start. Terminals need one,
    # because their caret always sits at the prompt (PRD C-2: "selection anchor").
    anchored = False
    for o in (node, focused) if node is not focused else (focused,):
        try:
            if Atspi.Text.get_n_selections(o) > 0:
                sel = Atspi.Text.get_selection(o, 0)
                if sel.end_offset > sel.start_offset:
                    node, caret, anchored = o, sel.start_offset, True
                    break
        except Exception:
            pass
    if r == "terminal" and not anchored:
        out(app=app_name(app), role=r, error="terminal-needs-selection")
    whole = full_text(node)
    parts = [whole[len(full_text(node, end=caret)):]]
    total = len(parts[0])
    title = win_title(win)
    if r == "terminal":
        out(ok=bool(parts[0].strip()), app=app_name(app), role=r, text=parts[0], title=title)
    # In an editable text box (an editor, Obsidian's note, a form field) the end of the text
    # is the end of the box, not the side panels and status bar that follow it.
    fst = states(focused)
    boundary = focused if fst is not None and fst.contains(S.EDITABLE) else None
    if boundary is not None:
        node = boundary
    # Continue with following content in document order (PRD C-1), up to the document root.
    while boundary is None and total < MAX_CHARS and not role(node).startswith("document"):
        try:
            parent = node.get_parent()
        except Exception:
            parent = None
        if parent is None or parent == win:
            break
        sibs = children(parent)
        try:
            idx = node.get_index_in_parent()
        except Exception:
            idx = -1
        for sib in sibs[idx + 1 :] if idx >= 0 else []:
            t = full_text(sib) if text_iface(sib) is not None else "\n".join(
                full_text(o) for o in walk(sib) if text_iface(o) is not None and text_iface(o.get_parent()) is None
            )
            if t.strip():
                parts.append(t if role(sib) in INLINE else "\n" + t)
                total += len(t)
                if total >= MAX_CHARS:
                    break
        node = parent
    text = "".join(parts)
    text = "\n".join(line.strip() for line in text.splitlines())
    while "\n\n\n" in text:
        text = text.replace("\n\n\n", "\n\n")
    out(ok=bool(text.strip()), app=app_name(app), role=r, text=text.strip()[:MAX_CHARS], title=title)


def cmd_focus():
    app, win = active_window()
    if win is None:
        out(error="no active window")
    if is_webkit_app(app):
        out(ok=True, app=app_name(app), role="")
    f = find_focused(win)
    out(ok=True, app=app_name(app), role=role(f) if f else "")


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "selection"
    try:
        {"selection": cmd_selection, "cursor": cmd_cursor, "focus": cmd_focus}[cmd]()
    except SystemExit:
        raise
    except Exception as e:
        out(error=f"{type(e).__name__}: {e}")
