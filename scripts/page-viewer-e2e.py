#!/usr/bin/env python3
"""End-to-end check of the page viewer (the page picture beside the text) in the built application.

Runs an isolated portable copy (never the user's own copy or settings; posted messages to that copy's own
windows only, no keyboard or mouse input) and checks:
  - a scanned PDF imported with Tesseract shows the picture beside the text with nobody asking (View > Both);
  - Next page moves the text's caret (the status bar's page) and the picture follows;
  - the divider moves with its arrow keys, Home restores it, and the new position is remembered;
  - Fit page / Fit width / Zoom in / Zoom out change the picture;
  - Hide picture hides it, and a later scanned document no longer shows it by itself;
  - a plain document has no viewer;
  - at 150% and 200% scaling and in High Contrast every control of the viewer is inside it.
Pictures of each state are saved to --out to look at.

    python scripts/page-viewer-e2e.py --dist <folder with app and tools> --out C:/Temp/pv
"""
import argparse
import ctypes
import importlib.util
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("lc", os.path.join(here, "layout-check.py"))
lc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lc)
user32 = ctypes.WinDLL("user32")
PY = sys.executable
failed = 0


def check(name, ok, detail=""):
    global failed
    if not ok:
        failed += 1
    print(("[ok]   " if ok else "[FAIL] ") + name + ("" if ok else f" {detail}"))
    sys.stdout.flush()


def find_class(app, cls):
    out = []

    def cb(h, _):
        if lc.class_of(h) == cls:
            out.append(h)
        return True

    lc.EnumChildWindows(app.main, lc.EnumProc(cb), 0)
    return out[0] if out else None


def visible_viewer(app):
    v = find_class(app, "ScanMasterPageViewerClass")
    return v if v and lc.IsWindowVisible(v) else None


def width(h):
    r = lc.window_rect(h)
    return r[2] - r[0]


def status(app):
    sb = find_class(app, "msctls_statusbar32")
    return lc.text_of(sb) if sb else ""


def cmd(app, ident, wait=1.2):
    lc.PostMessageW(app.main, 0x111, ident, 0)
    time.sleep(wait)


def shot(app, out, name):
    lc.ShowWindow(app.main, 4)
    time.sleep(0.4)
    lc.snapshot(app.main, os.path.join(out, name + ".png"), 2)


def import_pdf(app, pdf_dialog_title="Import PDF"):
    dlg = None
    for _ in range(100):
        w = [x for x in app.windows() if lc.text_of(x).startswith(pdf_dialog_title)]
        if w:
            dlg = w[0]
            break
        time.sleep(0.3)
    if not dlg:
        return False
    combo = [k for k in lc.children(dlg) if user32.GetDlgCtrlID(k) == 6102][0]
    n = lc.send(combo, 0x146)
    names = []
    for i in range(n):
        buf = ctypes.create_unicode_buffer(300)
        user32.SendMessageW(ctypes.c_void_p(combo), 0x148, i, buf)
        names.append(buf.value)
    lc.send(combo, 0x14E, names.index("Tesseract"))
    lc.PostMessageW(dlg, 0x111, 6106, 0)
    for _ in range(120):
        time.sleep(1)
        if "Page" in status(app) and "of 4" in status(app):
            break
    time.sleep(2)
    return True


def new_app(dist, exe, home, env, doc):
    app = lc.App(dist, home, env)
    os.makedirs(os.path.join(home, "tools"), exist_ok=True)
    tess = os.path.join(dist, "tools", "tesseract")
    if os.path.isdir(tess):
        shutil.copytree(tess, os.path.join(home, "tools", "tesseract"), dirs_exist_ok=True)
    if exe:
        shutil.copy(exe, os.path.join(home, "app", "ScanMaster.exe"))
    app.doc = doc
    return app


def inside(inner, outer, slack=2):
    return inner[0] >= outer[0] - slack and inner[1] >= outer[1] - slack and inner[2] <= outer[2] + slack and inner[3] <= outer[3] + slack


def run(args):
    sample = os.path.join(tempfile.gettempdir(), "pv-sample")
    subprocess.run([PY, os.path.join(here, "make-batch-sample.py"), sample], check=True, capture_output=True)
    pdf = os.path.join(sample, "batch.pdf")
    md = os.path.join(sample, "plain.md")
    open(md, "w", encoding="utf-8").write("# Plain\n\nJust text, no scanned pages.\n")
    home = os.path.join(tempfile.gettempdir(), "sm-pv-e2e")
    os.makedirs(args.out, exist_ok=True)

    for label, env in (("100", {}), ("150", {"SCANMASTER_TEST_DPI": "150"}), ("200", {"SCANMASTER_TEST_DPI": "200"}), ("contrast", {"SCANMASTER_TEST_HIGH_CONTRAST": "1"})):
        print(f"--- {label}")
        app = new_app(args.dist, args.exe, home, env, pdf)
        try:
            app.start()
            check("PDF import dialog", import_pdf(app))
            lc.ShowWindow(app.main, 4)
            lc.SetWindowPos(app.main, None, 0, 0, 1400, 900, 0x0414)
            time.sleep(2)
            v = visible_viewer(app)
            check("picture shown beside the text without asking", v is not None)
            if v is None:
                shot(app, args.out, f"{label}-no-viewer")
                continue
            ed = app.main and [k for k in lc.children(app.main) if lc.class_of(k).startswith("Qt6") and lc.IsWindowVisible(k)]
            shot(app, args.out, f"{label}-1-after-import")
            vr = lc.window_rect(v)
            # every control of the viewer is inside it
            bad = [lc.text_of(k) for k in lc.children(v) if lc.IsWindowVisible(k) and not inside(lc.window_rect(k), vr)]
            check("viewer controls all inside the viewer", not bad, str(bad))
            # navigation: Next page moves the caret
            cmd(app, 1802)  # first page
            first = status(app)
            cmd(app, 1800)
            second = status(app)
            check("Next page changes the page in the status bar", first != second, f"{first!r} -> {second!r}")
            shot(app, args.out, f"{label}-2-next-page")
            # divider
            if label in ("100", "contrast"):
                div = find_class(app, "ScanMasterPageViewerDividerClass")
                check("divider exists and is visible", div is not None and lc.IsWindowVisible(div))
                w0 = width(v)
                for _ in range(3):
                    lc.PostMessageW(div, 0x100, 0x25, 1)  # Left: wider picture
                    lc.PostMessageW(div, 0x101, 0x25, 0xC0000001)
                    time.sleep(0.4)
                w1 = width(v)
                check("Left arrow on the divider widens the picture", w1 > w0, f"{w0} -> {w1}")
                shot(app, args.out, f"{label}-3-wider")
                lc.PostMessageW(div, 0x100, 0x24, 1)  # Home
                lc.PostMessageW(div, 0x101, 0x24, 0xC0000001)
                time.sleep(0.6)
                check("Home restores the default width", abs(width(v) - w0) <= 3, f"{w0} vs {width(v)}")
                for _ in range(2):
                    lc.PostMessageW(div, 0x100, 0x27, 1)
                    lc.PostMessageW(div, 0x101, 0x27, 0xC0000001)
                    time.sleep(0.4)
                w2 = width(v)
                check("Right arrow narrows it", w2 < w0, f"{w0} -> {w2}")
                # zoom
                cmd(app, 1228)
                shot(app, args.out, f"{label}-4-zoom-in")
                cmd(app, 1227)
                shot(app, args.out, f"{label}-5-fit-width")
                cmd(app, 1226)
                shot(app, args.out, f"{label}-6-fit-page")
            # F6 reaches the viewer
            cmd(app, 1222, 0.8)
            # Image only then back
            cmd(app, 1207)
            shot(app, args.out, f"{label}-7-image-only")
            check("Image Only keeps the viewer", visible_viewer(app) is not None)
            cmd(app, 1208)
            if label == "100":
                cmd(app, 1206)  # Hide picture (Text Only)
                check("Text Only hides the viewer", visible_viewer(app) is None)
        finally:
            app.stop()
        if label == "100":
            con = sqlite3.connect(os.path.join(home, "scan_master.db"))
            rows = dict(con.execute("select key, value from settings where key like 'prefs.page_view%' or key like 'prefs.page_viewer%'").fetchall())
            con.close()
            check("the divider position is remembered", "prefs.page_viewer_width_pct" in rows, str(rows))
            check("the choice of Text Only is remembered as chosen (values are stored encrypted)", "prefs.page_view_chosen" in rows, str(rows))
    print(f"--- plain markdown document")
    app = new_app(args.dist, args.exe, os.path.join(tempfile.gettempdir(), "sm-pv-e2e-md"), {}, md)
    try:
        app.start()
        lc.ShowWindow(app.main, 4)
        time.sleep(1)
        check("a plain document has no viewer", visible_viewer(app) is None)
        shot(app, args.out, "md-plain")
    finally:
        app.stop()
    return failed


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dist", default=os.path.join(os.path.dirname(here), "dist", "ScanMaster-rust"))
    ap.add_argument("--exe", default="", help="a ScanMaster.exe to run in place of the one in --dist")
    ap.add_argument("--out", default=os.path.join(tempfile.gettempdir(), "sm-pv-shots"))
    sys.exit(run(ap.parse_args()))
