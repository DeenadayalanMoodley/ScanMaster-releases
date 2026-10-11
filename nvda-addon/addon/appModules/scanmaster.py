# -*- coding: UTF-8 -*-
# ScanMaster NVDA add-on - appModule
# Copyright (C) 2026 Deenadayalan Moodley <264585864+DeenadayalanMoodley@users.noreply.github.com>
# Released under the terms of the GNU General Public License, version 2.

"""appModule for ScanMaster (rust/scanmaster-app).

ScanMaster's document editor hosts a native RichEdit control (window class
"RICHEDIT50W") with its own custom, server-side UIA provider that exposes
real heading-level (UIA_StyleIdAttributeId), named-style
(UIA_StyleNameAttributeId), and language (UIA_CultureAttributeId)
information - none of which classic RichEdit/TOM exposes on its own.

Two independent NVDA-side obstacles stop that provider from ever being
consulted, both confirmed by reading NVDA's own source (not guessed):

1. ``source/UIAHandler/__init__.py`` hardcodes "RICHEDIT50W" into
   ``UIAHandler.badUIAWindowClassNames``. ``UIAHandler._isUIAWindowHelper``
   checks that list and returns ``False`` for any matching window BEFORE
   NVDA's ``NVDAObjects.UIA.UIA`` class ever enters the picture - so NVDA
   never even asks ScanMaster's provider these questions during normal
   reading (Say-All, arrow-key navigation), no matter how completely that
   provider answers them. Instead NVDA falls back to its own built-in
   ``NVDAObjects.window.edit.RichEdit50`` object, whose TextInfo
   (``ITextDocumentTextInfo``) reads formatting straight from the classic
   Text Object Model (TOM) via ``ITextDocument`` and has no concept of
   heading level or named paragraph style at all.

2. Having two independent code paths both capable of reacting to the same
   caret movement - NVDA's legacy TOM-based ``RichEdit50`` object AND
   generic UIA-adjacent event plumbing that isn't gated by the same
   blacklist - is what produces NVDA's double-speaking of the same line.

``_isUIAWindowHelper`` checks ``appModule.isGoodUIAWindow(hwnd)`` BEFORE
consulting ``badUIAWindowClassNames``, and this is documented in NVDA's own
source as taking precedence over it: "An appModule should be able to
override bad UIA class names as prescribed by core." That is the real,
sanctioned override point this add-on uses - not a hack.

With ``isGoodUIAWindow()`` making ``isUIAWindow()`` return ``True`` for
ScanMaster's RICHEDIT50W window, NVDA's UIA object class enters ``clsList``
in the first place; ``chooseNVDAObjectOverlayClasses`` then removes
``RichEdit50`` from that list so NVDA's UIA-based TextInfo (which queries
ScanMaster's custom ``GetAttributeValue`` implementation for heading level,
style name, and language) wins instead of ``RichEdit50``'s classic
TOM-based one, and only one code path is ever reacting to a given caret
move.
"""

import appModuleHandler
import ui
import winUser
from keyboardHandler import KeyboardInputGesture
from NVDAObjects.window import Window
from NVDAObjects.window.edit import RichEdit50
from NVDAObjects.UIA import UIA
from scriptHandler import script

# ScanMaster's own shortcut for Insert > Hyperlinks List.
_HYPERLINKS_LIST_KEY = "control+shift+f7"


class AppModule(appModuleHandler.AppModule):
	@script(
		# Translators: Describes the command that lists the document's hyperlinks.
		description="Shows the list of hyperlinks in the ScanMaster document",
		category="ScanMaster",
		gesture="kb:NVDA+f7",
	)
	def script_hyperlinksList(self, gesture):
		# ScanMaster's editor is not a browse-mode document, so NVDA's own
		# Elements List cannot list its links. ScanMaster has its own
		# Hyperlinks List dialog; NVDA+F7 simply opens it.
		try:
			KeyboardInputGesture.fromName(_HYPERLINKS_LIST_KEY).send()
		except Exception:
			# Translators: Spoken when the hyperlinks list could not be opened.
			ui.message("Could not open the hyperlinks list")


	def isGoodUIAWindow(self, hwnd):
		# Called by UIAHandler._isUIAWindowHelper, which may run outside
		# NVDA's main thread (documented on the base AppModule method) - only
		# check the window class name here, never construct NVDAObjects or
		# touch anything else from this callback.
		windowClass = Window.normalizeWindowClassName(winUser.getClassName(hwnd))
		return windowClass == "RICHEDIT50W"

	def chooseNVDAObjectOverlayClasses(self, obj, clsList):
		if RichEdit50 in clsList and UIA in clsList:
			clsList.remove(RichEdit50)
