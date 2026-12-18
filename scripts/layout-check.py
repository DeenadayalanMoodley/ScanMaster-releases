#!/usr/bin/env python3
"""Checks that the main window and every dialog of ScanMaster can be seen in full.

Starts an isolated portable copy of a build (never the user's own copy or settings), opens each dialog
with posted messages to that copy's own windows (no keyboard or mouse input), and for every window:
  - controls outside the client area, or hidden under another control;
  - labels, buttons, check boxes, combo and list entries whose text is cut off;
  - a window that is bigger than the screen, or partly off it, with no scroll bar to reach the rest;
and saves a picture of it (PrintWindow) to look at.

Screen size, display scaling and the Windows "text size" setting are simulated through the environment
variables SCANMASTER_TEST_WORKAREA, SCANMASTER_TEST_DPI and SCANMASTER_TEST_TEXT_SCALE, so nothing on
this computer is changed. Windows' own title bars, menu bar and common controls' metrics stay at the
real scaling.

    python scripts/layout-check.py --out C:/Temp/layout
    python scripts/layout-check.py --dpi 200 --screen 1366x768 --only Preferences
Exit code: the number of windows with problems (0 = all clear).
"""
import argparse
import ctypes
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes

from PIL import Image

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
except Exception:  # older Windows
    pass


def api(dll, name, res, *args):
    f = getattr(dll, name)
    f.restype = res
    f.argtypes = list(args)
    return f


H = wintypes.HANDLE
HWND = wintypes.HWND
RECT = wintypes.RECT
EnumProc = ctypes.WINFUNCTYPE(wintypes.BOOL, HWND, wintypes.LPARAM)
EnumWindows = api(user32, "EnumWindows", wintypes.BOOL, EnumProc, wintypes.LPARAM)
EnumChildWindows = api(user32, "EnumChildWindows", wintypes.BOOL, HWND, EnumProc, wintypes.LPARAM)
GetWindowThreadProcessId = api(user32, "GetWindowThreadProcessId", wintypes.DWORD, HWND, ctypes.POINTER(wintypes.DWORD))
GetClassNameW = api(user32, "GetClassNameW", ctypes.c_int, HWND, wintypes.LPWSTR, ctypes.c_int)
IsWindowVisible = api(user32, "IsWindowVisible", wintypes.BOOL, HWND)
IsWindow = api(user32, "IsWindow", wintypes.BOOL, HWND)
GetParent = api(user32, "GetParent", HWND, HWND)
GetWindowRect = api(user32, "GetWindowRect", wintypes.BOOL, HWND, ctypes.POINTER(RECT))
GetClientRect = api(user32, "GetClientRect", wintypes.BOOL, HWND, ctypes.POINTER(RECT))
ClientToScreen = api(user32, "ClientToScreen", wintypes.BOOL, HWND, ctypes.POINTER(wintypes.POINT))
GetWindowLongW = api(user32, "GetWindowLongW", wintypes.LONG, HWND, ctypes.c_int)
SendMessageTimeoutW = api(user32, "SendMessageTimeoutW", ctypes.c_ssize_t, HWND, wintypes.UINT, wintypes.WPARAM,
                          ctypes.c_void_p, wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t))
PostMessageW = api(user32, "PostMessageW", wintypes.BOOL, HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)
ShowWindow = api(user32, "ShowWindow", wintypes.BOOL, HWND, ctypes.c_int)
SetWindowPos = api(user32, "SetWindowPos", wintypes.BOOL, HWND, HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.UINT)
GetMenu = api(user32, "GetMenu", H, HWND)
GetMenuItemCount = api(user32, "GetMenuItemCount", ctypes.c_int, H)
GetMenuItemID = api(user32, "GetMenuItemID", wintypes.UINT, H, ctypes.c_int)
GetSubMenu = api(user32, "GetSubMenu", H, H, ctypes.c_int)
GetMenuStringW = api(user32, "GetMenuStringW", ctypes.c_int, H, wintypes.UINT, wintypes.LPWSTR, ctypes.c_int, wintypes.UINT)
PrintWindow = api(user32, "PrintWindow", wintypes.BOOL, HWND, H, wintypes.UINT)
GetDC = api(user32, "GetDC", H, HWND)
ReleaseDC = api(user32, "ReleaseDC", ctypes.c_int, HWND, H)
DrawTextW = api(user32, "DrawTextW", ctypes.c_int, H, wintypes.LPCWSTR, ctypes.c_int, ctypes.POINTER(RECT), wintypes.UINT)
CreateCompatibleDC = api(gdi32, "CreateCompatibleDC", H, H)
CreateCompatibleBitmap = api(gdi32, "CreateCompatibleBitmap", H, H, ctypes.c_int, ctypes.c_int)
SelectObject = api(gdi32, "SelectObject", H, H, H)
DeleteObject = api(gdi32, "DeleteObject", wintypes.BOOL, H)
DeleteDC = api(gdi32, "DeleteDC", wintypes.BOOL, H)
GetObjectW = api(gdi32, "GetObjectW", ctypes.c_int, H, ctypes.c_int, ctypes.c_void_p)
CreateFontIndirectW = api(gdi32, "CreateFontIndirectW", H, ctypes.c_void_p)


class LOGFONTW(ctypes.Structure):
    _fields_ = [("lfHeight", wintypes.LONG), ("lfWidth", wintypes.LONG), ("lfEscapement", wintypes.LONG),
                ("lfOrientation", wintypes.LONG), ("lfWeight", wintypes.LONG), ("lfItalic", wintypes.BYTE),
                ("lfUnderline", wintypes.BYTE), ("lfStrikeOut", wintypes.BYTE), ("lfCharSet", wintypes.BYTE),
                ("lfOutPrecision", wintypes.BYTE), ("lfClipPrecision", wintypes.BYTE), ("lfQuality", wintypes.BYTE),
                ("lfPitchAndFamily", wintypes.BYTE), ("lfFaceName", wintypes.WCHAR * 32)]


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG), ("biHeight", wintypes.LONG),
                ("biPlanes", wintypes.WORD), ("biBitCount", wintypes.WORD), ("biCompression", wintypes.DWORD),
                ("biSizeImage", wintypes.DWORD), ("biXPelsPerMeter", wintypes.LONG), ("biYPelsPerMeter", wintypes.LONG),
                ("biClrUsed", wintypes.DWORD), ("biClrImportant", wintypes.DWORD)]


GetDIBits = api(gdi32, "GetDIBits", ctypes.c_int, H, H, wintypes.UINT, wintypes.UINT, ctypes.c_void_p, ctypes.c_void_p, wintypes.UINT)

GWL_STYLE = -16
WS_VSCROLL, WS_HSCROLL, WS_VISIBLE = 0x00200000, 0x00100000, 0x10000000
WM_CLOSE, WM_COMMAND, WM_GETTEXT, WM_GETTEXTLENGTH, WM_GETFONT = 0x10, 0x111, 0x0D, 0x0E, 0x31
BM_CLICK = 0xF5


def send(hwnd, msg, wparam=0, lparam=0, timeout=3000):
    out = ctypes.c_size_t()
    if not SendMessageTimeoutW(hwnd, msg, wparam, lparam, 0x2, timeout, ctypes.byref(out)):
        return 0
    value = out.value
    return value - (1 << 64) if value >= 1 << 63 else value


def text_of(hwnd):
    n = send(hwnd, WM_GETTEXTLENGTH)
    if n <= 0:
        return ""
    buf = ctypes.create_unicode_buffer(n + 2)
    send(hwnd, WM_GETTEXT, n + 1, ctypes.addressof(buf))
    return buf.value


def class_of(hwnd):
    buf = ctypes.create_unicode_buffer(128)
    GetClassNameW(hwnd, buf, 128)
    return buf.value


def window_rect(hwnd):
    r = RECT()
    GetWindowRect(hwnd, ctypes.byref(r))
    return (r.left, r.top, r.right, r.bottom)


def client_rect(hwnd):
    r = RECT()
    GetClientRect(hwnd, ctypes.byref(r))
    p = wintypes.POINT(0, 0)
    ClientToScreen(hwnd, ctypes.byref(p))
    return (p.x, p.y, p.x + r.right, p.y + r.bottom)


def top_windows(pid):
    found = []

    def cb(h, _):
        owner = wintypes.DWORD()
        GetWindowThreadProcessId(h, ctypes.byref(owner))
        if owner.value == pid and IsWindowVisible(h):
            r = window_rect(h)
            if r[2] - r[0] > 20 and r[3] - r[1] > 20:
                found.append(h)
        return True

    EnumWindows(EnumProc(cb), 0)
    return found


def children(hwnd):
    """Direct children, in creation (tab) order."""
    found = []

    def cb(h, _):
        if GetParent(h) == hwnd:
            found.append(h)
        return True

    EnumChildWindows(hwnd, EnumProc(cb), 0)
    return found


class Measurer:
    def __init__(self):
        self.screen = GetDC(None)
        self.dc = CreateCompatibleDC(self.screen)
        self.fonts = {}

    def font(self, hwnd):
        handle = send(hwnd, WM_GETFONT)
        if not handle:
            return None
        if handle not in self.fonts:
            lf = LOGFONTW()
            # A font handle of another process can be described but not selected.
            self.fonts[handle] = CreateFontIndirectW(ctypes.byref(lf)) if GetObjectW(handle, ctypes.sizeof(lf), ctypes.byref(lf)) else None
        return self.fonts[handle]

    def size(self, hwnd, text, width=None, prefix=True):
        """(width, height) the text needs; with `width`, wrapped to it."""
        font = self.font(hwnd)
        old = SelectObject(self.dc, font) if font else None
        r = RECT(0, 0, width or 0, 0)
        flags = 0x400 | (0x10 if width else 0) | (0 if prefix else 0x800) | 0x40  # CALCRECT, WORDBREAK, NOPREFIX, EXPANDTABS
        DrawTextW(self.dc, text or " ", -1, ctypes.byref(r), flags)
        if old:
            SelectObject(self.dc, old)
        return r.right - r.left, r.bottom - r.top


def combo_items(hwnd, get_len, get_text, count_msg):
    count = send(hwnd, count_msg)
    items = []
    for i in range(max(0, min(count, 400))):
        n = send(hwnd, get_len, i)
        if n <= 0 or n > 2000:
            continue
        buf = ctypes.create_unicode_buffer(n + 2)
        send(hwnd, get_text, i, ctypes.addressof(buf))
        items.append(buf.value)
    return items


def check_text(measure, hwnd, cls, style, rect):
    width, height = rect[2] - rect[0], rect[3] - rect[1]
    cls = cls.lower()
    if cls == "static":
        kind = style & 0x1F
        if kind not in (0, 1, 2, 11, 12):
            return None
        if style & 0xC000:  # SS_ENDELLIPSIS / PATHELLIPSIS: shortened on purpose
            return None
        text = text_of(hwnd)
        if not text.strip():
            return None
        prefix = not style & 0x80
        if kind in (11, 12):
            w, h = measure.size(hwnd, text, prefix=prefix)
        else:
            w, h = measure.size(hwnd, text, width=width, prefix=prefix)
        if w > width + 1 or h > height + 3:
            return f"label cut off, needs {w}x{h}, has {width}x{height}: {text[:90]!r}"
    elif cls == "button":
        kind = style & 0xF
        text = text_of(hwnd)
        if not text or kind == 7:
            if kind == 7 and text:
                w, _ = measure.size(hwnd, text)
                if w + 16 > width:
                    return f"group title cut off: {text!r}"
            return None
        pad = 20 if kind in (2, 3, 4, 5, 6, 9) else 8
        if style & 0x2000:  # BS_MULTILINE
            w, h = measure.size(hwnd, text, width=width - pad)
            if w > width - pad or h > height + 2:
                return f"button text cut off: {text!r}"
        else:
            w, h = measure.size(hwnd, text)
            if w + pad > width + 1 or h > height + 2:
                return f"button text cut off, needs {w + pad}x{h}, has {width}x{height}: {text!r}"
    elif cls == "combobox":
        items = combo_items(hwnd, 0x149, 0x148, 0x146)
        if not items:
            return None
        current = send(hwnd, 0x147)
        dropped = send(hwnd, 0x15F)  # CB_GETDROPPEDWIDTH
        widest = max(measure.size(hwnd, s, prefix=False)[0] for s in items)
        if widest + 8 > max(dropped, width) + 1:
            return f"drop-down list cuts entries off: needs {widest + 8}, has {max(dropped, width)}"
        if 0 <= current < len(items):
            shown = measure.size(hwnd, items[current], prefix=False)[0]
            if shown + 26 > width and shown + 8 > dropped:
                return f"chosen entry cut off: {items[current][:90]!r}"
    elif cls == "listbox":
        items = combo_items(hwnd, 0x18A, 0x189, 0x18B)
        if not items:
            return None
        r = RECT()
        GetClientRect(hwnd, ctypes.byref(r))
        extent = send(hwnd, 0x193)  # LB_GETHORIZONTALEXTENT
        widest = max(measure.size(hwnd, s, prefix=False)[0] for s in items)
        if widest + 4 > r.right and extent < widest:
            return f"list cuts entries off: needs {widest + 4}, has {r.right}"
    return None


def inside(inner, outer, slack=0):
    return inner[0] >= outer[0] - slack and inner[1] >= outer[1] - slack and inner[2] <= outer[2] + slack and inner[3] <= outer[3] + slack


def check_names(hwnd):
    """What a screen reader needs from a classic dialog: each input control is named by the text of the
    visible static label just before it in tab order, and Tab visits the controls in reading order."""
    problems = []
    inputs = {"edit", "combobox", "listbox", "syslistview32", "systreeview32", "msctls_trackbar32", "sysdatetimepick32", "comboboxex32"}
    skip = {"msctls_updown32", "msctls_statusbar32", "tooltips_class32"}
    previous = None  # the last visible sibling in tab order
    last_tab = None
    for child in children(hwnd):
        style = GetWindowLongW(child, GWL_STYLE) & 0xFFFFFFFF
        if not style & WS_VISIBLE:
            continue
        cls = class_of(child)
        low = cls.lower()
        if low in skip or low.startswith("richedit"):
            if low.startswith("richedit"):
                pass
            else:
                continue
        rect = window_rect(child)
        if rect[2] - rect[0] <= 0 or rect[3] - rect[1] <= 0:
            continue
        if low in inputs or low.startswith("richedit"):
            labelled = previous is not None and class_of(previous).lower() == "static" and text_of(previous).strip() != "" and (GetWindowLongW(previous, GWL_STYLE) & 0x1F) not in (3, 14)
            if not labelled:
                what = text_of(previous)[:30] if previous is not None else None
                problems.append(f"a11y: {cls} at {rect[:2]} has no label before it (before it: {class_of(previous) if previous is not None else 'nothing'} {what!r})")
        if style & 0x10000 and low != "static":  # WS_TABSTOP
            if last_tab is not None and rect[1] < last_tab[1] - 20 and rect[0] < last_tab[0] + 5:
                problems.append(f"a11y: Tab goes up from {class_of(last_tab_h)} {text_of(last_tab_h)[:25]!r} to {cls} {text_of(child)[:25]!r}")
            last_tab, last_tab_h = rect, child
        previous = child
    return problems


def check_window(measure, hwnd, work, dpi, skip_classes=()):
    problems = []
    style = GetWindowLongW(hwnd, GWL_STYLE) & 0xFFFFFFFF
    outer = window_rect(hwnd)
    client = client_rect(hwnd)
    scroll_v, scroll_h = bool(style & WS_VSCROLL), bool(style & WS_HSCROLL)
    if work:
        ww, wh = work
        if outer[2] - outer[0] > ww or outer[3] - outer[1] > wh:
            problems.append(f"window {outer[2] - outer[0]}x{outer[3] - outer[1]} is bigger than the screen's {ww}x{wh}")
        elif not inside(outer, (0, 0, ww, wh), 8):
            problems.append(f"window at {outer} is partly off the screen ({ww}x{wh})")
    kids = []
    for child in children(hwnd):
        cstyle = GetWindowLongW(child, GWL_STYLE) & 0xFFFFFFFF
        if not cstyle & WS_VISIBLE:
            continue
        rect = window_rect(child)
        cls = class_of(child)
        if cls.lower() == "combobox" and cstyle & 0x3 != 1:
            rect = (rect[0], rect[1], rect[2], min(rect[3], rect[1] + round(24 * dpi / 96)))
        if rect[2] - rect[0] <= 0 or rect[3] - rect[1] <= 0:
            continue
        kids.append((child, cls, cstyle, rect))
    for child, cls, cstyle, rect in kids:
        name = f"{cls} {text_of(child)[:40]!r}" if cls.lower() != "edit" else "Edit"
        if cls in skip_classes:
            continue
        # With a scroll bar, what is past the edge on that side can be scrolled to.
        out = []
        if rect[0] < client[0] and not scroll_h:
            out.append("left")
        if rect[1] < client[1] and not scroll_v:
            out.append("top")
        if rect[2] > client[2] and not scroll_h:
            out.append("right")
        if rect[3] > client[3] and not scroll_v:
            out.append("bottom")
        if out:
            problems.append(f"{name} goes past the {'/'.join(out)} edge")
        found = check_text(measure, child, cls, cstyle, rect)
        if found:
            problems.append(found)
    for i, (a, acls, astyle, ar) in enumerate(kids):
        for b, bcls, bstyle, br in kids[i + 1:]:
            w = min(ar[2], br[2]) - max(ar[0], br[0])
            h = min(ar[3], br[3]) - max(ar[1], br[1])
            if w <= 2 or h <= 2:
                continue
            container = lambda cls, st: cls.lower() == "button" and st & 0xF == 7 or cls in ("SysTabControl32",)
            if (container(acls, astyle) and inside(br, ar, 2)) or (container(bcls, bstyle) and inside(ar, br, 2)):
                continue
            problems.append(f"overlap {w}x{h}: {acls} {text_of(a)[:30]!r} and {bcls} {text_of(b)[:30]!r}")
    return problems


def snapshot(hwnd, path, flags=0):
    left, top, right, bottom = window_rect(hwnd)
    w, h = max(1, right - left), max(1, bottom - top)
    screen = GetDC(None)
    dc = CreateCompatibleDC(screen)
    bmp = CreateCompatibleBitmap(screen, w, h)
    SelectObject(dc, bmp)
    PrintWindow(hwnd, dc, flags)
    head = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
    data = ctypes.create_string_buffer(w * h * 4)
    GetDIBits(dc, bmp, 0, h, data, ctypes.byref(head), 0)
    Image.frombuffer("RGB", (w, h), data, "raw", "BGRX", 0, 1).save(path)
    DeleteObject(bmp)
    DeleteDC(dc)
    ReleaseDC(None, screen)


kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
OpenProcess = api(kernel32, "OpenProcess", H, wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
VirtualAllocEx = api(kernel32, "VirtualAllocEx", ctypes.c_void_p, H, ctypes.c_void_p, ctypes.c_size_t, wintypes.DWORD, wintypes.DWORD)
ReadProcessMemory = api(kernel32, "ReadProcessMemory", wintypes.BOOL, H, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p)


def item_rects(pid, hwnd, count_msg, rect_msg):
    """The rectangles of a toolbar's buttons or a tab strip's tabs (read through the other process's memory)."""
    process = OpenProcess(0x38, False, pid)  # operate, read, write
    remote = VirtualAllocEx(process, None, 64, 0x3000, 4)
    rects = []
    for i in range(send(hwnd, count_msg)):
        r = RECT()
        send(hwnd, rect_msg, i, remote)
        ReadProcessMemory(process, remote, ctypes.byref(r), ctypes.sizeof(r), None)
        rects.append((r.left, r.top, r.right, r.bottom))
    return rects


def check_main(app, report, name, width, height):
    """The main window at a given size: every toolbar button, tab and pane inside it."""
    ShowWindow(app.main, 4)  # shown without being activated
    # Sizes are at 100% scaling: a user cannot make the window smaller than the scaled smallest size,
    # nor usefully bigger than the screen.
    scale = (report.args.dpi or 100) * (report.args.text or 100) / 10000
    width, height = round(width * scale), round(height * scale)
    if report.args.work:
        width, height = min(width, report.args.work[0]), min(height, report.args.work[1])
    SetWindowPos(app.main, None, 0, 0, width, height, 0x0414)  # no z-order, no activate, no size limits
    time.sleep(1.5)
    problems = []
    client = client_rect(app.main)
    bars = []
    for child in children(app.main):
        if not IsWindowVisible(child):
            continue
        cls = class_of(child)
        rect = window_rect(child)
        if rect[2] - rect[0] <= 0 or rect[3] - rect[1] <= 0:
            continue
        bars.append((cls, rect))
        if not inside(rect, client, 2):
            problems.append(f"{cls} {rect} goes outside the window's {client}")
        own = RECT()
        GetClientRect(child, ctypes.byref(own))
        items = []
        if cls == "ToolbarWindow32":
            items = item_rects(app.proc.pid, child, 0x418, 0x41D)
        elif cls == "SysTabControl32":
            items = item_rects(app.proc.pid, child, 0x1304, 0x130A)
        # A tab strip with more tabs than fit shows Windows' own arrows to reach them.
        if cls == "SysTabControl32" and any(class_of(c) == "msctls_updown32" for c in children(child)):
            items = []
        elif not items and cls != "msctls_statusbar32":
            for kid in children(child):
                if IsWindowVisible(kid) and not class_of(kid).startswith(("Qt6", "Sys", "msctls")):
                    if not inside(window_rect(kid), rect, 2):
                        problems.append(f"{cls}: {class_of(kid)} {text_of(kid)[:30]!r} goes outside its pane")
        cut = sum(1 for r in items if r[2] > own.right + 1 or r[3] > own.bottom + 3)
        if cut:
            problems.append(f"{cls}: {cut} of {len(items)} buttons or tabs cut off")
    for i, (a, ar) in enumerate(bars):
        for b, br in bars[i + 1:]:
            w, h = min(ar[2], br[2]) - max(ar[0], br[0]), min(ar[3], br[3]) - max(ar[1], br[1])
            if w > 2 and h > 2:
                problems.append(f"overlap {w}x{h}: {a} and {b}")
    shot = f"{safe_name(name)}.png"
    snapshot(app.main, os.path.join(report.args.out, shot), 2)
    report.entries.append({"name": name, "title": text_of(app.main), "size": window_rect(app.main), "problems": problems, "shot": shot})
    print(f"{'ok  ' if not problems else 'FAIL'} {name}")
    for p in problems:
        print("       " + p)
    ShowWindow(app.main, 0)


def check_main_window(app, report):
    command = lambda i: (PostMessageW(app.main, WM_COMMAND, i, 0), time.sleep(0.8))
    started = window_rect(app.main)
    work = report.args.work
    if work and (started[2] - started[0] > work[0] or started[3] - started[1] > work[1]):
        report.entries.append({"name": "main window at start", "problems": [f"starts bigger than the screen: {started}"], "shot": ""})
        print(f"FAIL main window at start: {started} on {work[0]}x{work[1]}")
    # 640x480 is the smallest size the window can be made.
    sizes = [work or (1280, 720), (800, 600), (640, 480)]
    for w, h in sizes:
        check_main(app, report, f"main window {w}x{h}", w, h)
    for pane in (1212, 1213):  # Navigation and Styles panes
        command(pane)
    check_main(app, report, "main window with panes 800x600", 800, 600)
    command(1208)  # View > Both: the page picture beside the text
    check_main(app, report, "main window page and text 800x600", 800, 600)
    check_main(app, report, "main window page and text 640x480", 640, 480)
    command(1206)  # Text Only
    for pane in (1212, 1213):
        command(pane)


def menu_commands(menu, path=""):
    for i in range(GetMenuItemCount(menu)):
        buf = ctypes.create_unicode_buffer(256)
        GetMenuStringW(menu, i, buf, 256, 0x400)
        label = buf.value.split("\t")[0].replace("&", "")
        sub = GetSubMenu(menu, i)
        if sub:
            yield from menu_commands(sub, f"{path}{label} > ")
        elif label:
            yield path + label, GetMenuItemID(menu, i)


# Menu items that open a window. Windows' own file, colour and print boxes are left out (they are not
# ours to lay out), as are items that only change the document or speak.
DIALOG_ITEMS = re.compile(r"\.\.\.$|…$|Batch|Split and Convert|Page Setup|Print Preview|Go to Page|Insert Object|Header and Footer|Date and Time"
    r"|Manage Bookmarks|Explore Equation|Save as Audio|Insert Clip|Word Count")
NOT_DIALOGS = re.compile(
    r"^File > (Open|Save|Save As|Import|Export|Print(?! Preview)|Exit|Open Recent|Library > (Open|Choose))"
    r"|^Insert > (Image|Picture|File|From File)"
    r"|(?i:check for updates)|User Manual|Quick Start|Keyboard Shortcuts|Text Colou?r|Highlight|Camera")


def safe_name(s):
    return re.sub(r"[^A-Za-z0-9]+", "-", s).strip("-")[:80]


SAMPLE = """<html><head><title>Layout check</title></head><body>
<h1>A heading long enough to need room in any list that shows headings of the document</h1>
<p>Some text with a <a href="https://example.com/a/very/long/address/that/goes/on/and/on/page.html">long link</a> in it.</p>
<table><caption>Ages</caption><thead><tr><th>Name</th><th>Age</th></tr></thead><tbody><tr><td>Ann</td><td>31</td></tr></tbody></table>
<p>"Hello," said Ann. "How are you?" asked Ben.</p></body></html>
"""


class App:
    def __init__(self, dist, home, env):
        if os.path.exists(home):
            shutil.rmtree(home)
        os.makedirs(home)
        for folder in ("app", "help"):
            if os.path.isdir(os.path.join(dist, folder)):
                shutil.copytree(os.path.join(dist, folder), os.path.join(home, folder))
        open(os.path.join(home, "portable.marker"), "w").write("portable")
        self.home = home
        self.doc = os.path.join(home, "A document with a rather long file name for testing how titles and labels cope.html")
        open(self.doc, "w", encoding="utf-8").write(SAMPLE)
        self.env = dict(os.environ, **env)
        self.proc = None
        self.main = None

    def start(self):
        self.proc = subprocess.Popen([os.path.join(self.home, "app", "ScanMaster.exe"), "--new-window", self.doc], env=self.env)
        for _ in range(200):
            mains = [w for w in top_windows(self.proc.pid) if class_of(w) == "ScanMasterRustSpikeWindowClass"]
            if mains:
                self.main = mains[0]
                break
            time.sleep(0.1)
        if not self.main:
            raise RuntimeError("no main window")
        # Out of the way, so that nothing the user types meanwhile reaches the test copy.
        ShowWindow(self.main, 6)
        ShowWindow(self.main, 0)
        time.sleep(7)

    def into_table(self):
        """Puts the editor's cursor in the sample table (posted keys to the copy's own editor window)."""
        editor = []

        def cb(h, _):
            if re.match(r"Qt6.*QWindowIcon", class_of(h)) and GetWindowLongW(h, GWL_STYLE) & WS_VISIBLE:
                editor.append(h)
            return True

        EnumChildWindows(self.main, EnumProc(cb), 0)
        if not editor:
            return
        # The document is heading, text, table: go to the top (Up repeated), then down into the table.
        for vk, count in ((0x26, 8), (0x28, 3)):
            for _ in range(count):
                PostMessageW(editor[0], 0x100, vk, 1)
                PostMessageW(editor[0], 0x101, vk, 0xC0000001)
        time.sleep(0.6)

    def alive(self):
        return self.proc and self.proc.poll() is None

    def stop(self):
        if self.alive():
            self.proc.kill()
            self.proc.wait(10)

    def windows(self):
        return [w for w in top_windows(self.proc.pid) if w != self.main and class_of(w) not in ("tooltips_class32", "SysShadow")
                and not class_of(w).startswith("Qt6")]

    def wait_new(self, before, seconds=8):
        end = time.time() + seconds
        while time.time() < end:
            new = [w for w in self.windows() if w not in before]
            if new:
                time.sleep(0.9)  # let it fill itself
                return [w for w in self.windows() if w not in before]
            time.sleep(0.15)
        return []

    def close(self, hwnd):
        PostMessageW(hwnd, WM_CLOSE, 0, 0)
        for _ in range(20):
            time.sleep(0.15)
            if not IsWindow(hwnd) or not IsWindowVisible(hwnd):
                return True
        PostMessageW(hwnd, WM_COMMAND, 2, 0)
        time.sleep(0.8)
        return not IsWindow(hwnd) or not IsWindowVisible(hwnd)


class Report:
    def __init__(self, args):
        self.args = args
        self.measure = Measurer()
        self.entries = []

    def add(self, hwnd, name):
        problems = check_window(self.measure, hwnd, self.args.work, self.args.dpi_value) + check_names(hwnd)
        shot = f"{safe_name(name)}.png"
        snapshot(hwnd, os.path.join(self.args.out, shot))
        entry = {"name": name, "title": text_of(hwnd), "size": window_rect(hwnd), "problems": problems, "shot": shot}
        self.entries.append(entry)
        print(f"{'ok  ' if not problems else 'FAIL'} {name} [{entry['title']}]")
        for p in problems:
            print("       " + p)
        sys.stdout.flush()


def pages_of(hwnd):
    """The category list of a paged dialog such as Preferences, if it has one."""
    for child in children(hwnd):
        if class_of(child).lower() == "listbox" and send(child, 0x18B) > 5 and "Preferences" in text_of(hwnd):
            return child
    return None


def visit(app, report, hwnd, name, buttons):
    listbox = pages_of(hwnd)
    if listbox:
        for i, page in enumerate(combo_items(listbox, 0x18A, 0x189, 0x18B)):
            send(listbox, 0x186, i)  # LB_SETCURSEL
            send(hwnd, WM_COMMAND, (1 << 16) | (user32.GetDlgCtrlID(listbox) & 0xFFFF), listbox)
            time.sleep(0.5)
            report.add(hwnd, f"{name} page {page}")
            press_buttons(app, report, hwnd, f"{name} page {page}", buttons)
        return
    report.add(hwnd, name)
    press_buttons(app, report, hwnd, name, buttons)


def press_buttons(app, report, hwnd, name, buttons):
    """Opens the dialogs that are reached from a button of this one."""
    for child in children(hwnd):
        if class_of(child).lower() != "button" or not IsWindowVisible(child):
            continue
        label = text_of(child).replace("&", "")
        if not any(re.search(pattern, name) and re.search(button, label) for pattern, button in buttons):
            continue
        before = app.windows()
        PostMessageW(child, BM_CLICK, 0, 0)
        for new in app.wait_new(before):
            report.add(new, f"{name} button {label}")
            app.close(new)


# (dialog, button) pairs whose button opens a further window of ours. Nothing here sends anything anywhere.
BUTTONS = [
    (r"page API Keys", r"^(Add|Edit)"),
    (r"page Cloud Voices|page Cloud", r"^(Add|Edit)"),
    (r"Keyboard Manager", r"^(Assign|Change|Add|Press)"),
    (r"Library", r"^Add"),
    (r"Speech Settings", r"^(Output Device|Voice Effects|Engine)"),
    (r"Plugin Manager", r"^(Settings|Engine)"),
    (r"Header", r"^$"),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    parser.add_argument("--dist", default=os.path.join(root, "dist", "ScanMaster-rust"))
    parser.add_argument("--out", default=os.path.join(tempfile.gettempdir(), "sm-layout"))
    parser.add_argument("--home", default=os.path.join(tempfile.gettempdir(), "sm-layout-home"))
    parser.add_argument("--dpi", type=int, default=0, help="display scaling in percent, simulated")
    parser.add_argument("--text", type=int, default=0, help="Windows text size in percent, simulated")
    parser.add_argument("--screen", default="1920x1040", help="WIDTHxHEIGHT of the work area, simulated, e.g. 1366x728")
    parser.add_argument("--contrast", action="store_true", help="simulate high contrast")
    parser.add_argument("--only", default="", help="regular expression on the menu path")
    parser.add_argument("--list", action="store_true", help="list the menu items that would be opened")
    args = parser.parse_args()
    os.makedirs(args.out, exist_ok=True)
    env = {}
    args.dpi_value = 96
    args.work = None
    if args.dpi:
        env["SCANMASTER_TEST_DPI"] = str(args.dpi)
        args.dpi_value = args.dpi * 96 // 100
    if args.text:
        env["SCANMASTER_TEST_TEXT_SCALE"] = str(args.text)
        args.dpi_value = args.dpi_value * args.text // 100
    if args.contrast:
        env["SCANMASTER_TEST_HIGH_CONTRAST"] = "1"
    if args.screen:
        env["SCANMASTER_TEST_WORKAREA"] = args.screen
        args.work = tuple(int(v) for v in args.screen.lower().split("x"))

    app = App(args.dist, args.home, env)
    report = Report(args)
    try:
        app.start()
        commands = list(menu_commands(GetMenu(app.main)))
        targets = [(p, i) for p, i in commands if DIALOG_ITEMS.search(p) and not NOT_DIALOGS.search(p) and i not in (0, 0xFFFFFFFF)]
        if not args.only or re.search(args.only, "main window", re.I):
            check_main_window(app, report)
        if args.only:
            targets = [(p, i) for p, i in targets if re.search(args.only, p, re.I)]
        if args.list:
            for p, i in targets:
                print(i, p)
            return 0
        for path, command in targets:
            if not app.alive():
                print("     (the test copy stopped; starting it again)")
                app.start()
            if path.startswith("Table > ") and "Insert Table" not in path:
                app.into_table()
            before = app.windows()
            PostMessageW(app.main, WM_COMMAND, command, 0)
            new = app.wait_new(before)
            if not new:
                print(f"none {path} (no window)")
                continue
            stuck = False
            for hwnd in new:
                if IsWindow(hwnd) and IsWindowVisible(hwnd):
                    visit(app, report, hwnd, path, BUTTONS)
                    stuck = not app.close(hwnd) or stuck
            if stuck or app.windows():
                app.stop()
                app.start()
    finally:
        app.stop()
    bad = [e for e in report.entries if e["problems"]]
    with open(os.path.join(args.out, "report.json"), "w", encoding="utf-8") as f:
        json.dump(report.entries, f, indent=1)
    print(f"\n{len(report.entries)} windows checked, {len(bad)} with problems; pictures and report.json in {args.out}")
    return len(bad)


if __name__ == "__main__":
    sys.exit(main())
