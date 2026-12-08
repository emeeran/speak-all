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


def full_text(o, depth=0):
    """Text of an object with embedded objects (links etc.) replaced by their own text."""
    t = text_iface(o)
    if t is None or depth > 30:
        return ""
    try:
        s = Atspi.Text.get_text(o, 0, Atspi.Text.get_character_count(o))
    except Exception:
        return ""
    if OBJ not in s:
        return s
    kids = children(o)
    res, k = [], 0
    for ch in s:
        if ch == OBJ:
            if k < len(kids):
                res.append(full_text(kids[k], depth + 1))
            k += 1
        else:
            res.append(ch)
    return "".join(res)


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


def cmd_selection():
    app, win = active_window()
    if win is None:
        out(error="no active window")
    focused = find_focused(win)
    if focused is not None:
        s = selection_in(focused)
        if s.strip():
            out(ok=True, app=app_name(app), role=role(focused), text=s)
    # Browsers and documents: the selection may live in a non-focused node.
    for o in walk(win):
        s = selection_in(o)
        if s.strip():
            out(ok=True, app=app_name(app), role=role(o), text=s)
    out(ok=False, app=app_name(app), role=role(focused) if focused else "", error="no selection")


def cmd_cursor():
    app, win = active_window()
    if win is None:
        out(error="no active window")
    focused = find_focused(win)
    if focused is None or text_iface(focused) is None:
        out(app=app_name(app), error="no focused text")
    try:
        caret = Atspi.Text.get_caret_offset(focused)
        count = Atspi.Text.get_character_count(focused)
    except Exception as e:
        out(app=app_name(app), error=str(e))
    if caret < 0:
        caret = 0
    whole = full_text(focused)
    # Map caret (in raw offsets) onto the expanded text by expanding the prefix the same way.
    try:
        raw_prefix = Atspi.Text.get_text(focused, 0, caret)
    except Exception:
        raw_prefix = ""
    prefix_objs = raw_prefix.count(OBJ)
    kids = children(focused)
    expanded_prefix_len = len(raw_prefix) - prefix_objs + sum(len(full_text(k)) for k in kids[:prefix_objs])
    parts = [whole[expanded_prefix_len:]]
    total = len(parts[0])
    r = role(focused)
    if r == "terminal":
        out(ok=bool(parts[0].strip()), app=app_name(app), role=r, text=parts[0])
    # Continue with following content in document order (PRD C-1).
    node = focused
    while total < MAX_CHARS:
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
        for s in sibs[idx + 1 :] if idx >= 0 else []:
            t = full_text(s) if text_iface(s) is not None else "\n".join(
                full_text(o) for o in walk(s) if text_iface(o) is not None and text_iface(o.get_parent()) is None
            )
            if t.strip():
                parts.append(t)
                total += len(t)
                if total >= MAX_CHARS:
                    break
        if role(parent).startswith("document"):
            break
        node = parent
    text = "\n\n".join(p.strip("\n") for p in parts if p.strip())
    out(ok=bool(text.strip()), app=app_name(app), role=r, text=text[:MAX_CHARS])


def cmd_focus():
    app, win = active_window()
    if win is None:
        out(error="no active window")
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
