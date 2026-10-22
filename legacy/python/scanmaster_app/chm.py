"""CHM (Compiled HTML Help) import - Python port of `ChmImporter.cs`/
`chm.rs`. LibreOffice has no CHM support in either direction, so this
stays part of ScanMaster's own pipeline.

Strategy, identical to the C#/Rust originals: decompile the `.chm` to a
temp folder using Windows' own built-in `hh.exe` (ships with every
Windows install), then parse the resulting `.hhc` Table-of-Contents file
to build the page list and TOC hierarchy, importing each extracted HTML
page through `scanmaster_core.html_import.import_html` - the same
"spine items + nav structure" treatment as the EPUB importer.

This is real, Windows-only, external-process-dependent logic (shells out
to `hh.exe`, manages a temp directory), so it lives in `scanmaster_app`
(the Windows-specific layer) rather than the OS-independent
`scanmaster_core` package - matching the Rust version's own module
placement rationale.

Deliberate, flagged simplifications vs. the Rust/C# originals, carried
forward: `.hhc` files are decoded as UTF-8 with errors replaced, not the
system's default ANSI code page - a legacy non-English `.hhc` in a local
ANSI codepage is the narrow real gap this leaves. The decompile timeout
kills only the immediate `hh.exe` process, not a full process tree -
`hh.exe` doesn't spawn children in practice.

**Real simplification confirmed by this port**: `build_toc_hierarchy`
needed a flat arena (`Vec<MutableToc>` + index-based parent/child links)
in Rust specifically because the borrow checker won't allow holding a
mutable reference to both an ancestor and its just-created child at the
same time. Python has no such constraint - building the real nested
`TocEntry` tree directly, with an ordinary list-of-ancestors stack, is
both correct and simpler."""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Dict, List, Optional

from scanmaster_core.dom import Block, BlockType, Document, DocumentMetadata, Page, TocEntry
from scanmaster_core.html_import import import_html

HH_EXE_PATH = Path(r"C:\Windows\hh.exe")
DECOMPILE_TIMEOUT_SECONDS = 30.0


class ChmImportError(Exception):
    pass


@dataclass
class _TocPageEntry:
    title: str
    file_path: str
    anchor: Optional[str]
    level: int


def import_chm(chm_path: Path, title: str) -> Document:
    if not HH_EXE_PATH.is_file():
        raise ChmImportError(
            "Windows Help viewer (hh.exe) was not found. Ensure you are running Windows with Windows Help installed."
        )

    temp_dir = Path(tempfile.gettempdir()) / f"sm_chm_{_random_hex()}"
    temp_dir.mkdir(parents=True, exist_ok=True)
    try:
        _decompile_chm(chm_path, temp_dir)
        return _build_document(chm_path, temp_dir, title)
    finally:
        shutil.rmtree(temp_dir, ignore_errors=True)


def _random_hex() -> str:
    seed = f"{time.time_ns()}{os.getpid()}".encode()
    return hashlib.sha1(seed).hexdigest()[:16]


# ---------------------------------------------------------------------------
# Decompile step - runs `hh.exe -decompile <outDir> <chmFile>`
# ---------------------------------------------------------------------------

def _decompile_chm(chm_path: Path, output_dir: Path) -> None:
    # Files downloaded from the internet carry a Zone.Identifier alternate
    # data stream that Windows sets to "internet zone"; hh.exe checks this
    # stream and silently produces no output for blocked files. Reading
    # the bytes and writing them out fresh (not a raw filesystem copy,
    # which on Windows may itself preserve alternate streams) strips it,
    # unblocking the file for hh.exe without modifying the original.
    data = chm_path.read_bytes()
    temp_chm = Path(tempfile.gettempdir()) / f"sm_{_random_hex()}.chm"
    temp_chm.write_bytes(data)
    try:
        _run_hh_decompile(temp_chm, output_dir)
    finally:
        temp_chm.unlink(missing_ok=True)


def _run_hh_decompile(chm_path: Path, output_dir: Path) -> None:
    # Trim a trailing separator - some hh.exe versions mishandle it when
    # followed by a quoted argument.
    output_dir_arg = str(output_dir).rstrip("\\/")

    process = subprocess.Popen(
        [str(HH_EXE_PATH), "-decompile", output_dir_arg, str(chm_path)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )

    try:
        _, stderr = process.communicate(timeout=DECOMPILE_TIMEOUT_SECONDS)
    except subprocess.TimeoutExpired:
        process.kill()
        process.communicate()
        raise ChmImportError("CHM decompile timed out after 30 seconds.")

    # hh.exe sometimes returns a non-zero exit code even on full success,
    # so only fail if no files actually appeared in the output directory.
    has_output = any(output_dir.iterdir()) if output_dir.is_dir() else False
    if not has_output:
        stderr_text = (stderr or b"").decode("utf-8", errors="replace")
        raise ChmImportError(
            "CHM decompile produced no output files. Try right-clicking the file -> "
            f"Properties -> Unblock if it was downloaded from the internet.\nhh.exe stderr: {stderr_text}"
        )


# ---------------------------------------------------------------------------
# Document builder
# ---------------------------------------------------------------------------

def _build_document(chm_path: Path, temp_dir: Path, title: str) -> Document:
    resolved_title = title if title else chm_path.stem or "Untitled"

    hhc_file = _find_hhc_file(temp_dir)
    toc_entries = _parse_hhc(hhc_file, temp_dir) if hhc_file is not None else _fallback_html_list(temp_dir)

    file_to_page_index: Dict[str, int] = {}
    pages: List[Page] = []

    for entry in toc_entries:
        if not entry.file_path:
            continue
        key = entry.file_path.lower()
        if key in file_to_page_index:
            continue

        page_blocks = _import_html_page(entry.file_path, resolved_title)
        if not page_blocks:
            continue

        if pages:
            pages[-1].blocks.append(Block(block_kind=BlockType.BREAK))

        page_index = len(pages)
        pages.append(Page(number=len(pages) + 1, blocks=page_blocks))
        file_to_page_index[key] = page_index

    if not pages:
        pages.append(Page(number=1))

    toc = _build_toc_hierarchy(toc_entries, file_to_page_index)

    return Document(
        metadata=DocumentMetadata(title=resolved_title),
        pages=pages,
        table_of_contents=toc if toc else None,
    )


def _import_html_page(html_path: str, title: str) -> List[Block]:
    try:
        data = Path(html_path).read_bytes()
    except OSError:
        return []
    html_text = data.decode("utf-8", errors="replace")
    page_doc = import_html(html_text, title)
    return page_doc.pages[0].blocks if page_doc.pages else []


def _find_hhc_file(temp_dir: Path) -> Optional[Path]:
    for path in temp_dir.rglob("*"):
        if path.is_file() and path.suffix.lower() == ".hhc":
            return path
    return None


# ---------------------------------------------------------------------------
# .hhc TOC parser - `.hhc` is not valid XML/HTML (unclosed `<param>` tags,
# no well-formedness guarantees), so this is a direct character-scan port
# of the C#/Rust originals rather than any XML parser.
# ---------------------------------------------------------------------------

def _parse_hhc(hhc_path: Path, temp_dir: Path) -> List[_TocPageEntry]:
    try:
        content = hhc_path.read_bytes().decode("utf-8", errors="replace")
    except OSError:
        return []

    result: List[_TocPageEntry] = []
    depth = 0
    pos = 0
    length = len(content)

    while pos < length:
        next_lt = content.find("<", pos)
        if next_lt == -1:
            break
        tag_end = _find_any(content, next_lt + 1, " \r\n\t>")
        if tag_end == -1:
            break
        tag = content[next_lt + 1:tag_end].strip().upper()

        if tag == "UL":
            depth += 1
            pos = tag_end + 1
            continue
        if tag == "/UL":
            if depth > 0:
                depth -= 1
            pos = tag_end + 1
            continue
        if tag.startswith("OBJECT"):
            close_rel = content.lower().find("</object>", next_lt)
            if close_rel != -1:
                block = content[next_lt:close_rel + len("</object>")]
                entry = _parse_object_block(block, depth, temp_dir)
                if entry is not None:
                    result.append(entry)
                pos = close_rel + len("</object>")
                continue
            pos = next_lt + 1
            continue
        pos = tag_end + 1

    return result


def _find_any(s: str, start: int, chars: str) -> int:
    for i in range(start, len(s)):
        if s[i] in chars:
            return i
    return -1


def _parse_object_block(block: str, depth: int, temp_dir: Path) -> Optional[_TocPageEntry]:
    name: Optional[str] = None
    local: Optional[str] = None

    search_from = 0
    lower = block.lower()
    while True:
        idx = lower.find("<param", search_from)
        if idx == -1:
            break
        tag_end = lower.find(">", idx)
        if tag_end == -1:
            break
        tag_text = block[idx:tag_end + 1]

        param_name = _extract_attr(tag_text, "name")
        if param_name is not None:
            if param_name.lower() == "name":
                name = _extract_attr(tag_text, "value")
            elif param_name.lower() == "local":
                local = _extract_attr(tag_text, "value")
        search_from = tag_end + 1

    if name is None or local is None:
        return None
    name = name.strip()
    local = local.strip()
    if not name or not local:
        return None

    if "#" in local:
        file_ref, anchor = local.split("#", 1)
    else:
        file_ref, anchor = local, None

    full_path = _resolve_html_path(file_ref, temp_dir)

    return _TocPageEntry(
        title=name,
        file_path=full_path or "",
        anchor=anchor if anchor else None,
        level=max(depth, 1),
    )


def _extract_attr(tag_text: str, attr_name: str) -> Optional[str]:
    lower = tag_text.lower()
    needle = f"{attr_name.lower()}="
    idx = lower.find(needle)
    if idx == -1:
        return None
    after = tag_text[idx + len(needle):]
    after_trimmed = after.lstrip()
    if not after_trimmed:
        return None
    quote = after_trimmed[0]
    if quote not in ("\"", "'"):
        return None
    rest = after_trimmed[1:]
    end = rest.find(quote)
    if end == -1:
        return None
    return rest[:end]


def _resolve_html_path(href: str, temp_dir: Path) -> Optional[str]:
    if not href:
        return None
    rel = href.replace("/", os.sep).lstrip(os.sep).lstrip("\\")

    direct = temp_dir / rel
    try:
        canon_direct = direct.resolve()
        canon_root = temp_dir.resolve()
        if str(canon_direct).startswith(str(canon_root)) and canon_direct.is_file():
            return str(canon_direct)
    except OSError:
        pass

    # Search by filename only (some CHMs use absolute paths in hrefs).
    file_name = Path(rel).name
    if not file_name:
        return None
    return _find_file_by_name(temp_dir, file_name)


def _find_file_by_name(directory: Path, file_name: str) -> Optional[str]:
    lower_name = file_name.lower()
    for path in directory.rglob("*"):
        if path.is_file() and path.name.lower() == lower_name:
            return str(path)
    return None


# ---------------------------------------------------------------------------
# Fallback - no .hhc found, import all HTML files alphabetically
# ---------------------------------------------------------------------------

def _fallback_html_list(temp_dir: Path) -> List[_TocPageEntry]:
    files = sorted(
        str(p) for p in temp_dir.rglob("*")
        if p.is_file() and p.suffix.lower().startswith(".htm")
    )
    return [_TocPageEntry(title=Path(f).stem, file_path=f, anchor=None, level=1) for f in files]


# ---------------------------------------------------------------------------
# Build TocEntry hierarchy from the flat, level-tagged entry list
# ---------------------------------------------------------------------------

def _build_toc_hierarchy(entries: List[_TocPageEntry], file_to_page_index: Dict[str, int]) -> List[TocEntry]:
    roots: List[TocEntry] = []
    stack: List[tuple] = []  # (level, TocEntry) ancestors of the entry currently being placed

    for entry in entries:
        if not entry.file_path:
            continue
        page_index = file_to_page_index.get(entry.file_path.lower())
        if page_index is None:
            continue

        node = TocEntry(
            title=entry.title,
            level=entry.level,
            page_index=page_index,
            heading_text=entry.anchor if entry.anchor else entry.title,
            children=None,
        )

        while stack and stack[-1][0] >= entry.level:
            stack.pop()

        if stack:
            parent = stack[-1][1]
            if parent.children is None:
                parent.children = []
            parent.children.append(node)
        else:
            roots.append(node)

        stack.append((entry.level, node))

    return roots
