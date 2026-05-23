# PyInstaller spec for ArcScan — single-directory (onedir) build
#
# tools/ and help/ are NOT bundled inside the archive; they are copied
# next to the executable by the post-build step in build.py (or manually).
#
# Usage:
#   python build.py          -- build + copy tools/ and help/
#   pyinstaller arcscan.spec -- build only (tools/ must be copied manually)

import sys
from pathlib import Path

ROOT = Path(SPECPATH)

block_cipher = None

a = Analysis(
    [str(ROOT / 'main.py')],
    pathex=[str(ROOT)],
    binaries=[],
    datas=[
        # Help HTML files — bundled inside the exe directory
        (str(ROOT / 'help'), 'help'),
    ],
    hiddenimports=[
        'wx',
        'wx.html',
        'wx.adv',
        'wx.aui',
        'wx.lib',
        'win32com.client',
        'win32com.server',
        'pywintypes',
        'win32api',
        'PIL',
        'PIL.Image',
        'cv2',
        'numpy',
        'pytesseract',
        'pypandoc',
        'fitz',
        'enchant',
        # Windows.Media.Ocr via WinRT (optional — gracefully absent if winrt not installed)
        'winrt.windows.foundation',
        'winrt.windows.foundation.collections',
        'winrt.windows.globalization',
        'winrt.windows.graphics.imaging',
        'winrt.windows.media.ocr',
        'winrt.windows.storage.streams',
        'winrt._winrt',
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        'tkinter',
        'matplotlib',
        'scipy',
        'test',
    ],
    win_no_prefer_redirects=False,
    win_private_assemblies=False,
    cipher=block_cipher,
    noarchive=False,
)

pyz = PYZ(a.pure, a.zipped_data, cipher=block_cipher)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name='ArcScan',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)

coll = COLLECT(
    exe,
    a.binaries,
    a.zipfiles,
    a.datas,
    strip=False,
    upx=False,
    upx_exclude=[],
    name='ArcScan',
)
