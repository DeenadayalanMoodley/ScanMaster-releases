"""Builds `scanmaster_bridge.oxt` from `scanmaster_bridge_ext/` - a real,
reusable build step instead of the spike's one-off hand-run PowerShell
`Compress-Archive`. Usage: `python build.py [output_path]`.

Also bundles the `scanmaster_core`/`scanmaster_app` packages directly
into the .oxt (as sibling top-level packages next to
`scanmaster_bridge.py`) - the extension runs entirely in-process inside
`soffice.exe`'s own bundled Python (per the architecture decision to
install ScanMaster's real dependencies into that Python rather than run
a separate app process), so it needs these packages importable from
wherever unopkg actually extracts/runs the extension, not just from
this repo's own dev `.venv`.
"""

import sys
import zipfile
from pathlib import Path

EXT_ROOT = Path(__file__).parent
SRC = EXT_ROOT / "scanmaster_bridge_ext"
PYTHON_ROOT = EXT_ROOT.parent

# Packages bundled into the .oxt so the in-process extension code can
# `import scanmaster_core...`/`import scanmaster_app...` regardless of
# where unopkg extracts the package - test directories and caches are
# real dev-only artifacts, not part of the shipped extension.
_BUNDLED_PACKAGES = ("scanmaster_core", "scanmaster_app")
_EXCLUDED_DIR_NAMES = {"tests", "__pycache__"}


def _iter_bundled_package_files():
    for package_name in _BUNDLED_PACKAGES:
        package_dir = PYTHON_ROOT / package_name
        # `.ps1` too, not just `.py`: `ocr_windows.py` ships a real
        # bundled PowerShell script (`ocr_windows.ps1`) alongside it -
        # see its own doc comment for why Windows OCR is invoked that
        # way instead of a plain Python WinRT binding.
        for path in sorted(package_dir.rglob("*.py")) + sorted(package_dir.rglob("*.ps1")):
            if any(part in _EXCLUDED_DIR_NAMES for part in path.relative_to(package_dir).parts):
                continue
            yield path, Path(package_name) / path.relative_to(package_dir)


def build(output_path: Path) -> Path:
    output_path.parent.mkdir(parents=True, exist_ok=True)
    if output_path.exists():
        output_path.unlink()

    with zipfile.ZipFile(output_path, "w", zipfile.ZIP_DEFLATED) as zf:
        for path in sorted(SRC.rglob("*")):
            if not path.is_file():
                continue
            # Real, live-discovered bug this guards against: a stray
            # `__pycache__` directory (created simply by byte-compiling
            # these .py files for a syntax check, or by unopkg's own
            # prior install run) got swept into a real .oxt build by a
            # naive `rglob("*")` and made the WHOLE package fail to
            # install with a real, confusing UNO I/O error pointing at
            # a `.pyc` file, not a Python error at all.
            if any(part in _EXCLUDED_DIR_NAMES for part in path.relative_to(SRC).parts):
                continue
            zf.write(path, path.relative_to(SRC).as_posix())
        for path, arcname in _iter_bundled_package_files():
            zf.write(path, arcname.as_posix())

    return output_path


if __name__ == "__main__":
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent / "scanmaster_bridge.oxt"
    result = build(out)
    print(f"Built {result} ({result.stat().st_size} bytes)")
