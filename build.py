"""Scan Master build helper.

Runs PyInstaller with scan_master.spec, then copies tools/ into the output
directory so the executable can find Tesseract and Pandoc at runtime.

Usage:
    python build.py
"""

import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).parent
DIST = ROOT / "dist" / "ScanMaster"


def main() -> None:
    print("=== Scan Master build ===")
    print(f"Root:   {ROOT}")
    print(f"Output: {DIST}")
    print()

    # 1. Run PyInstaller
    print("--- Running PyInstaller ---")
    result = subprocess.run(
        [sys.executable, "-m", "PyInstaller", "--clean", "-y", "scan_master.spec"],
        cwd=ROOT,
    )
    if result.returncode != 0:
        print("PyInstaller failed.", file=sys.stderr)
        sys.exit(result.returncode)
    print()

    # 2. Copy tools/ into dist/ScanMaster/
    src_tools = ROOT / "tools"
    dst_tools = DIST / "tools"
    if src_tools.exists():
        print(f"--- Copying tools/ to {dst_tools} ---")
        if dst_tools.exists():
            shutil.rmtree(dst_tools)
        shutil.copytree(src_tools, dst_tools)
        print(f"    Done ({_du(dst_tools)} MB)")
    else:
        print("tools/ not found — skipping (Tesseract and Pandoc won't be bundled)")

    print()
    print("=== Build complete ===")
    print(f"Executable: {DIST / 'ScanMaster.exe'}")
    print(f"Total size: {_du(DIST)} MB")


def _du(path: Path) -> int:
    total = 0
    for f in path.rglob("*"):
        if f.is_file():
            total += f.stat().st_size
    return total // 1024 // 1024


if __name__ == "__main__":
    main()
