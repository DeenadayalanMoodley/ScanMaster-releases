# NVDA appModule for ScanMaster.
#
# Why this exists: ScanMaster's document editor hosts a native RichEdit
# control (window class "RICHEDIT50W") with its own custom, server-side UIA
# provider that exposes real heading-level (UIA_StyleIdAttributeId),
# named-style (UIA_StyleNameAttributeId), and language (UIA_CultureAttributeId)
# information -- none of which classic RichEdit/TOM exposes on its own.
#
# NVDA has a hardcoded rule (source/NVDAObjects/window/__init__.py) that
# ANY window with class name "RICHEDIT50W" gets wrapped in NVDA's own
# built-in RichEdit50 object class, regardless of whether that window also
# answers WM_GETOBJECT with a real, richer custom UIA provider. RichEdit50's
# TextInfo (NVDAObjects/window/edit.py's ITextDocumentTextInfo) reads
# formatting straight from the classic Text Object Model (TOM) via
# ITextDocument, and its formatting extraction has no concept of heading
# level or named paragraph style at all -- confirmed by reading NVDA's own
# source. This means NVDA never even asks ScanMaster's custom UIA provider
# these questions during normal reading (Say-All, arrow-key navigation),
# regardless of how completely that provider answers them.
#
# A second, more fundamental obstacle (found via a real, failed first
# attempt at this appModule, not guessed): "RICHEDIT50W" is hardcoded into
# NVDA's own UIAHandler.badUIAWindowClassNames list
# (source/UIAHandler/__init__.py), which makes NVDA's isUIAWindow() refuse
# to build a UIA object for the window AT ALL -- so NVDA's own
# NVDAObjects.UIA.UIA class never even enters the picture, and a
# chooseNVDAObjectOverlayClasses-only fix (an earlier version of this file)
# had nothing to remove RichEdit50 in favor OF. NVDA provides a real,
# documented override for exactly this situation:
# appModule.isGoodUIAWindow(hwnd), checked BEFORE badUIAWindowClassNames and
# explicitly documented as taking precedence over it
# ("An appModule should be able to override bad UIA class names as
# prescribed by core").
#
# With isGoodUIAWindow() making isUIAWindow() return True for our editor's
# RICHEDIT50W window, NVDA's UIA object class enters clsList in the first
# place; chooseNVDAObjectOverlayClasses then removes RichEdit50 from that
# list so NVDA's UIA-based TextInfo (which queries ScanMaster's custom
# GetAttributeValue implementation for heading level, style name, and
# language) wins instead of RichEdit50's classic TOM-based one.
import appModuleHandler
from NVDAObjects.window.edit import RichEdit50
from NVDAObjects.UIA import UIA


class AppModule(appModuleHandler.AppModule):
	def isGoodUIAWindow(self, hwnd):
		# Warning (per NVDA's own docstring for this method): this may be
		# called outside NVDA's main thread, so only check window class
		# names here -- do not construct NVDAObjects or touch anything else.
		import winUser
		from NVDAObjects.window import Window

		windowClass = Window.normalizeWindowClassName(winUser.getClassName(hwnd))
		return windowClass == "RICHEDIT50W"

	def chooseNVDAObjectOverlayClasses(self, obj, clsList):
		if RichEdit50 in clsList and UIA in clsList:
			clsList.remove(RichEdit50)
