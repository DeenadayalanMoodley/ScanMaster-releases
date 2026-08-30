"""Builds `scanmaster_bridge.oxt` from `scanmaster_bridge_ext/` - a real,
reusable build step instead of the spike's one-off hand-run PowerShell
`Compress-Archive`. Usage: `python build.py [output_path]`.
"""

import sys
import zipfile
from pathlib import Path

SRC = Path(__file__).parent / "scanmaster_bridge_ext"


def build(output_path: Path) -> Path:
    output_path.parent.mkdir(parents=True, exist_ok=True)
    if output_path.exists():
        output_path.unlink()

    with zipfile.ZipFile(output_path, "w", zipfile.ZIP_DEFLATED) as zf:
        for path in sorted(SRC.rglob("*")):
            if path.is_file():
                zf.write(path, path.relative_to(SRC).as_posix())

    return output_path


if __name__ == "__main__":
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent / "scanmaster_bridge.oxt"
    result = build(out)
    print(f"Built {result} ({result.stat().st_size} bytes)")
