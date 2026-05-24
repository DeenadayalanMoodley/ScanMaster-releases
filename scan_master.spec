# PyInstaller spec for Scan Master — single-directory (onedir) build
#
# tools/ and help/ are NOT bundled inside the archive; they are copied
# next to the executable by the post-build step in build.py (or manually).
#
# Usage:
#   python build.py          -- build + copy tools/ and help/
#   pyinstaller scan_master.spec -- build only (tools/ must be copied manually)

import sys
from pathlib import Path
from PyInstaller.utils.hooks import collect_all

ROOT = Path(SPECPATH)

block_cipher = None

# Collect all winrt namespace packages (binaries + datas + hiddenimports)
# The winrt .pyd files live directly in site-packages/winrt/ and must be
# bundled explicitly — hiddenimports alone does not pick up .pyd extensions
# that are not top-level modules.
winrt_datas, winrt_binaries, winrt_hiddenimports = collect_all('winrt')

a = Analysis(
    [str(ROOT / 'main.py')],
    pathex=[str(ROOT)],
    binaries=winrt_binaries,
    datas=[
        # Help HTML files
        (str(ROOT / 'help'), 'help'),
        # Accessibility templates (XSLT stylesheets)
        (str(ROOT / 'scan_master' / 'templates'), 'scan_master/templates'),
    ] + winrt_datas,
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
        # Windows.Media.Ocr + SpeechSynthesis via WinRT (optional)
        'winrt.windows.foundation',
        'winrt.windows.foundation.collections',
        'winrt.windows.globalization',
        'winrt.windows.graphics.imaging',
        'winrt.windows.media',
        'winrt.windows.media.ocr',
        'winrt.windows.storage',
        'winrt._winrt',
        'winrt._winrt_windows_foundation',
        'winrt._winrt_windows_foundation_collections',
        'winrt._winrt_windows_globalization',
        'winrt._winrt_windows_graphics_imaging',
        'winrt._winrt_windows_media_ocr',
        'winrt._winrt_windows_storage_streams',
        # Importer / exporter optional deps
        'zipfile',
        'xml.etree.ElementTree',
        'scan_master.dom',
        'scan_master.importer',
        'scan_master.exporter',
        'scan_master.splash',
    ] + winrt_hiddenimports,
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        'tkinter',
        'matplotlib',
        'scipy',
        'test',

        # ----------------------------------------------------------------
        # PaddleOCR + PyTorch stack — crash PyInstaller analysis.
        # PaddleOCR is an optional runtime feature; users who need it run
        # from source.  Tesseract + Windows OCR cover the bundled exe.
        # ----------------------------------------------------------------
        'paddle',
        'paddleocr',
        'paddlepaddle',
        'torch',
        'torchvision',
        'torchaudio',
        'tensorflow',
        'transformers',
        'modelscope',
        'baidubce',
        'onnx',
        'onnxruntime',
        'cairosvg',

        # ----------------------------------------------------------------
        # Numba / LLVM / pandas — NOT used by Scan Master.
        # pandas is sometimes installed globally as a transitive dep of
        # other tools; it pulls in numba → llvmlite → tbb12.dll (missing).
        # Excluding all three eliminates the "Library not found: tbb12.dll"
        # warning and removes ~200 MB of unneeded binaries.
        # ----------------------------------------------------------------
        'numba',
        'llvmlite',
        'pandas',
        'numexpr',

        # ----------------------------------------------------------------
        # chardet — conflicts with requests when chardet >=7 is installed.
        # Scan Master uses charset-normalizer (via requests) instead.
        # ----------------------------------------------------------------
        'chardet',

        # ----------------------------------------------------------------
        # charset-normalizer optional mypyc C-accelerators.
        # These compiled modules are only present on certain platforms/
        # wheels; the PyInstaller hook looks for them and emits a WARNING
        # for each one not found.  Excluding them suppresses the noise.
        # ----------------------------------------------------------------
        'ascii__mypyc',
        'confusion__mypyc',
        'escape__mypyc',
        'magic__mypyc',
        'orchestrator__mypyc',
        'statistical__mypyc',
        'structural__mypyc',
        'utf1632__mypyc',
        'utf8__mypyc',
        'validity__mypyc',

        # ----------------------------------------------------------------
        # Other optional transitive deps not needed in the bundled exe.
        # ----------------------------------------------------------------
        'IPython',
        'pyarrow',
        'openpyxl',
        'xlrd',
        'xlsxwriter',
        'sqlalchemy',
        'pytest',
        'hypothesis',
        'mypy',
        'uvloop',
        'trio',
        'distributed',
        'dask',
        'fsspec',
        'boto3',
        'botocore',
        'google',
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
    name='ScanMaster',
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
    name='ScanMaster',
)
