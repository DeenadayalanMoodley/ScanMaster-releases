"""Builds Scan Master's help (help\\*.html) into a finished, linked set of pages.

    python scripts/build-help.py          (rewrites help\\ in place; safe to run again)
    python scripts/build-help.py --check  (exit 1 if a page would change: the help is out of date)

For every topic page, in reading order, it:
  - gives the page a standard head: the shared style sheet (help.css), the display settings
    (help.js: colours, text size, font, spacing for different needs), viewport, title;
  - gives every section heading (h2, h3) an id, so it can be linked to;
  - adds a "Skip to main content" link and a header with Contents, previous and next topic;
  - adds an "On this page" list of links to the page's sections (pages with 3 or more);
  - wraps the topic in <main>, and adds a footer with previous / next topic, Contents,
    Back to top and the copyright line.
It also writes contents.html: every topic with all of its sections, as links.

Generated parts sit between <!-- help:begin NAME --> and <!-- help:end NAME --> markers and
are replaced on each run; everything else on a page is the hand-written topic, left as it is.
"""
import html
import os
import re
import sys

HELP = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "help")

# Reading order (also the previous/next order). The first is the welcome page.
ORDER = [
    "index", "getting_started", "formatting", "scanning_ocr", "page_management",
    "speech_navigation", "comments_and_review", "ai_features", "library", "preferences",
    "keyboard_manager", "keyboard_shortcuts", "system_requirements",
]
COPYRIGHT = "&copy; 2026 Deenadayalan Moodley. All rights reserved."
TOC_MIN_SECTIONS = 3


def text_of(fragment):
    """Plain text of an HTML fragment."""
    return " ".join(html.unescape(re.sub(r"<[^>]+>", "", fragment)).split())


def slug(text, used):
    s = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-") or "section"
    s = s[:60].rstrip("-")
    base, n = s, 2
    while s in used:
        s = f"{base}-{n}"
        n += 1
    used.add(s)
    return s


def strip_generated(body):
    body = re.sub(r"\s*<!-- help:begin (\w+) -->.*?<!-- help:end \1 -->\s*", "\n", body, flags=re.S)
    # The old hand-written "Next:" lines and footers (the footer is generated now).
    body = re.sub(r"\s*<p><strong>Next:</strong>.*?</p>\s*", "\n", body, flags=re.S)
    body = re.sub(r"\s*<footer>.*?</footer>\s*", "\n", body, flags=re.S)
    return body.strip() + "\n"


def add_ids(body):
    """Ids on every h2/h3 that lacks one; returns (body, sections) with sections as
    (level, id, text)."""
    used = set(re.findall(r'\sid="([^"]+)"', body))
    sections = []

    def fix(m):
        level, attrs, inner = m.group(1), m.group(2) or "", m.group(3)
        found = re.search(r'\sid="([^"]+)"', attrs)
        if found:
            ident = found.group(1)
        else:
            ident = slug(text_of(inner), used)
            attrs = f' id="{ident}"' + attrs
        sections.append((int(level), ident, text_of(inner)))
        return f"<h{level}{attrs}>{inner}</h{level}>"

    body = re.sub(r"<h([23])(\s[^>]*)?>(.*?)</h\1>", fix, body, flags=re.S)
    return body, sections


def section_list(sections, href_prefix=""):
    """Nested list: h2 items, with their h3s under them. Unnumbered: some pages number
    their own headings ("1. Open Scan Master"), which a numbered list would number again."""
    out = ["<ul>"]
    open_sub = False
    for i, (level, ident, text) in enumerate(sections):
        link = f'<a href="{href_prefix}#{ident}">{html.escape(text)}</a>'
        if level == 2:
            if open_sub:
                out.append("</ul></li>")
                open_sub = False
            nxt = sections[i + 1][0] if i + 1 < len(sections) else 2
            if nxt == 3:
                out.append(f"<li>{link}<ul>")
                open_sub = True
            else:
                out.append(f"<li>{link}</li>")
        else:
            if not open_sub:  # an h3 before any h2
                out.append("<li><ul>")
                open_sub = True
            out.append(f"<li>{link}</li>")
    if open_sub:
        out.append("</ul></li>")
    out.append("</ul>")
    return "\n".join(out)


def head(title):
    return (
        '<!DOCTYPE html>\n<html lang="en">\n<head>\n<meta charset="UTF-8">\n'
        '<meta name="viewport" content="width=device-width, initial-scale=1">\n'
        '<meta name="color-scheme" content="light dark">\n'
        f"<title>{title}</title>\n"
        '<link rel="stylesheet" href="help.css">\n'
        # Display settings (colours, text size, font, spacing), applied before the page is drawn.
        '<script src="help.js"></script>\n</head>\n'
    )


def top(prev, nxt):
    links = ['<li><a href="contents.html">Contents</a></li>']
    if prev:
        links.append(f'<li><a href="{prev[0]}.html" rel="prev">Previous: {html.escape(prev[1])}</a></li>')
    if nxt:
        links.append(f'<li><a href="{nxt[0]}.html" rel="next">Next: {html.escape(nxt[1])}</a></li>')
    return (
        "<!-- help:begin top -->\n"
        '<a class="skip-link" href="#main">Skip to main content</a>\n'
        '<header class="site-header" id="top">\n<div class="bar">\n'
        '<a class="brand" href="index.html">Scan Master <span>Help</span></a>\n'
        '<nav aria-label="Help">\n<ul>\n' + "\n".join(links) + "\n</ul>\n</nav>\n</div>\n</header>\n"
        '<main id="main">\n'
        "<!-- help:end top -->\n"
    )


def bottom(prev, nxt):
    pager = []
    if prev:
        pager.append(f'<a class="prev" href="{prev[0]}.html" rel="prev"><span class="label">Previous</span> {html.escape(prev[1])}</a>')
    pager.append('<a class="contents" href="contents.html">Contents</a>')
    pager.append('<a class="to-top" href="#top">Back to top</a>')
    if nxt:
        pager.append(f'<a class="next" href="{nxt[0]}.html" rel="next"><span class="label">Next</span> {html.escape(nxt[1])}</a>')
    return (
        "<!-- help:begin bottom -->\n</main>\n"
        '<footer class="site-footer">\n<div class="inner">\n'
        '<nav class="pager" aria-label="Topics">\n' + "\n".join(pager) + "\n</nav>\n"
        f'<p class="copyright">{COPYRIGHT}</p>\n'
        "</div>\n</footer>\n<!-- help:end bottom -->\n"
    )


def page_toc(sections):
    return (
        "<!-- help:begin toc -->\n"
        '<nav class="page-toc" aria-labelledby="on-this-page">\n'
        '<h2 id="on-this-page">On this page</h2>\n' + section_list(sections) + "\n</nav>\n"
        "<!-- help:end toc -->\n"
    )


def build(check=False):
    pages = {}
    for name in ORDER:
        with open(os.path.join(HELP, name + ".html"), encoding="utf-8") as f:
            pages[name] = f.read()
    others = sorted(n[:-5] for n in os.listdir(HELP) if n.endswith(".html") and n[:-5] not in ORDER and n != "contents.html")
    if others:
        sys.exit(f"Pages not in the reading order (add them to ORDER in build-help.py): {others}")

    parsed = {}
    for name, source in pages.items():
        title = re.search(r"<title>(.*?)</title>", source, re.S).group(1).strip()
        body = re.search(r"<body[^>]*>(.*)</body>", source, re.S).group(1)
        body = strip_generated(body)
        body, sections = add_ids(body)
        sections = [s for s in sections if s[1] != "on-this-page"]
        h1 = text_of(re.search(r"<h1[^>]*>(.*?)</h1>", body, re.S).group(1))
        parsed[name] = (title, body, sections, "Welcome" if name == "index" else h1)

    out = {}
    for i, name in enumerate(ORDER):
        title, body, sections, label = parsed[name]
        prev = (ORDER[i - 1], parsed[ORDER[i - 1]][3]) if i > 0 else None
        nxt = (ORDER[i + 1], parsed[ORDER[i + 1]][3]) if i + 1 < len(ORDER) else None
        h1_end = re.search(r"</h1>\s*", body).end()
        toc = page_toc(sections) if len(sections) >= TOC_MIN_SECTIONS else ""
        body = body[:h1_end] + toc + body[h1_end:]
        out[name + ".html"] = head(title) + "<body>\n" + top(prev, nxt) + body + bottom(prev, nxt) + "</body>\n</html>\n"

    # The full contents.
    parts = [
        head("Contents &mdash; Scan Master Help"), "<body>\n", top(None, None),
        "<h1>Contents</h1>\n",
        '<p class="lead">Every topic in Scan Master Help, with all of its sections. Each topic is a heading '
        "(press <kbd>H</kbd> with NVDA or JAWS to move from one to the next); its sections are listed under it.</p>\n",
    ]
    for name in ORDER:
        _title, _body, sections, label = parsed[name]
        parts.append(f'<section class="topic" aria-labelledby="c-{name}">\n<h2 id="c-{name}"><a href="{name}.html">{html.escape(label)}</a></h2>\n')
        if sections:
            parts.append(section_list(sections, f"{name}.html") + "\n")
        parts.append("</section>\n")
    parts.append(bottom(None, None))
    parts.append("</body>\n</html>\n")
    out["contents.html"] = "".join(parts)

    changed = []
    for fname, content in out.items():
        path = os.path.join(HELP, fname)
        old = open(path, encoding="utf-8").read() if os.path.exists(path) else None
        if old != content:
            changed.append(fname)
            if not check:
                with open(path, "w", encoding="utf-8", newline="\n") as f:
                    f.write(content)
    if check:
        if changed:
            print("Help is out of date: " + ", ".join(changed) + " (run python scripts/build-help.py)")
            return 1
        print("Help is up to date.")
        return 0
    print(f"Help built: {len(out)} pages ({len(changed)} changed).")
    return 0


if __name__ == "__main__":
    sys.exit(build(check="--check" in sys.argv))
