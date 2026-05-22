# PyInstaller spec for ArcScan — single-directory (onedir) build
# Usage:
#   pip install pyinstaller
#   pyinstaller arcscan.spec
#
# Output:  dist/ArcScan/ArcScan.exe  (portable; run from USB or any folder)

import sys
from pathlib import Path

ROOT = Path(SPECPATH)

block_cipher = None

a = Analysis(
    [str(ROOT / 'main.py')],
    pathex=[str(ROOT)],
    binaries=[],
    datas=[
        # Bundled Tesseract binary + language data
        (str(ROOT / 'tools' / 'tesseract'), 'tools/tesseract'),
        # Bundled Pandoc binary (if present)
        *([
            (str(ROOT / 'tools' / 'pandoc.exe'), 'tools'),
        ] if (ROOT / 'tools' / 'pandoc.exe').exists() else []),
        # HTML help files
        (str(ROOT / 'help'), 'help'),
    ],
    hiddenimports=[
        'wx',
        'wx.html',
        'wx.adv',
        'wx.aui',
        'wx.lib.agw',
        'win32com.client',
        'win32com.server',
        'pywintypes',
        'PIL',
        'PIL.Image',
        'cv2',
        'numpy',
        'pytesseract',
        'pypandoc',
        'fitz',           # PyMuPDF
        'enchant',
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        'tkinter',
        'matplotlib',
        'scipy',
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
    upx=True,
    console=False,          # no console window
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    icon=str(ROOT / 'arcscan' / 'resources' / 'arcscan.ico') if (
        ROOT / 'arcscan' / 'resources' / 'arcscan.ico'
    ).exists() else None,
)

coll = COLLECT(
    exe,
    a.binaries,
    a.zipfiles,
    a.datas,
    strip=False,
    upx=True,
    upx_exclude=[],
    name='ArcScan',
)
