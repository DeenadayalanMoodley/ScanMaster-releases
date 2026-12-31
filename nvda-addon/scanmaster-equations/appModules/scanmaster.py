# ScanMaster equations (trial): NVDA reads the equations in ScanMaster's editor in maths terms, symbol by symbol on
# the arrow keys and part by part on Ctrl+arrows, and NVDA+Alt+M explores the equation with MathCAT.
#
# ScanMaster's editor shows an equation as readable text ("x = (-b ± √(b² - 4ac))/(2a)"). When the caret is in or
# at the edge of one, the editor writes nvda-equation.json in its data folder (before NVDA's own caret event
# arrives): where the caret is, the equation's text and MathML, and what the last move passed over. This module reads
# that file and says the symbol or part in words instead of the raw characters NVDA would say. It does not pose as
# Word and does not touch anything else in NVDA.

import json
import os
import unicodedata

import appModuleHandler
import core
import scriptHandler
import speech
import ui
from logHandler import log

DELAY_MS = 120

_SYMBOLS = {
	"=": "equals", "+": "plus", "\u2212": "minus", "-": "minus", "\u00b1": "plus or minus", "\u2213": "minus or plus",
	"\u00d7": "times", "\u00f7": "divided by", "\u22c5": "times", "\u00b7": "times", "*": "times", "/": "over",
	"\u221a": "square root", "\u221b": "cube root", "\u221c": "fourth root", "\u2211": "sum", "\u220f": "product",
	"\u222b": "integral", "\u222c": "double integral", "\u222e": "contour integral", "\u221e": "infinity",
	"\u2264": "less than or equal to", "\u2265": "greater than or equal to", "\u2260": "not equal to",
	"\u2248": "approximately equal to", "\u2261": "identical to", "<": "less than", ">": "greater than",
	"\u2192": "arrow", "\u2190": "left arrow", "\u21d2": "implies", "\u21d4": "if and only if", "\u2208": "element of",
	"\u2209": "not an element of", "\u2282": "subset of", "\u2286": "subset of or equal to", "\u222a": "union",
	"\u2229": "intersection", "\u2202": "partial", "\u2207": "nabla", "\u2218": "composed with", "!": "factorial",
	",": "comma", ";": "semicolon", ":": "colon", ".": "point", "|": "bar", "%": "percent", "\u2032": "prime",
	"\u2033": "double prime", "\u00b0": "degrees", "\u2026": "dot dot dot", "\u22ef": "dot dot dot", "\u00ac": "not",
	"\u2227": "and", "\u2228": "or", "\u2200": "for all", "\u2203": "there exists", "\u221d": "proportional to",
	"\u2220": "angle", "\u22a5": "perpendicular to", "\u2225": "parallel to", "\u2016": "double bar",
	"[": "open bracket", "]": "close bracket", "{": "open brace", "}": "close brace",
	"\u2308": "left ceiling", "\u2309": "right ceiling", "\u230a": "left floor", "\u230b": "right floor",
	"\u27e8": "left angle bracket", "\u27e9": "right angle bracket", " ": "space",
}
_SUPER = dict(zip("\u2070\u00b9\u00b2\u00b3\u2074\u2075\u2076\u2077\u2078\u2079\u207a\u207b\u207c\u207d\u207e\u207f\u2071", "0123456789+\u2212=()ni"))
_SUB = dict(zip("\u2080\u2081\u2082\u2083\u2084\u2085\u2086\u2087\u2088\u2089\u208a\u208b\u208c\u208d\u208e\u2090\u2091\u2092\u2093", "0123456789+\u2212=()aeox"))


def paren_roles(text):
	"""For every bracket in `text` its part in a fraction or root, from how ScanMaster writes them: a bracket after a
	root sign holds the radicand, one before a '/' the numerator, one after a '/' the denominator."""
	roles = {}
	stack = []
	for i, c in enumerate(text):
		if c == "(":
			stack.append(i)
		elif c == ")" and stack:
			o = stack.pop()
			if o > 0 and text[o - 1] in "\u221a\u221b\u221c":
				role = "root"
			elif o > 0 and text[o - 1] == "/":
				role = "denominator"
			elif i + 1 < len(text) and text[i + 1] == "/":
				role = "numerator"
			else:
				role = None
			roles[o] = ("open", role)
			roles[i] = ("close", role)
	return roles


def _letter(c):
	if c.isalpha() and ord(c) < 0x250 or c.isdigit():
		return ("capital " + c) if c.isupper() else c
	try:
		name = unicodedata.name(c)
	except ValueError:
		return c
	if "GREEK" in name or "MATHEMATICAL" in name:
		words = name.lower().split()
		kind = "capital " if "capital" in words else ""
		return kind + words[-1]
	return name.lower()


def describe_char(text, i, roles=None):
	"""One symbol of an equation's text, in words."""
	c = text[i]
	roles = paren_roles(text) if roles is None else roles
	if c in "()" and i in roles:
		kind, role = roles[i]
		if role:
			return ("start of " if kind == "open" else "end of ") + role
		return "open paren" if kind == "open" else "close paren"
	if c == "(":
		return "open paren"
	if c == ")":
		return "close paren"
	if c == "\u00b2":
		return "squared"
	if c == "\u00b3":
		return "cubed"
	if c in _SUPER:
		return "superscript " + describe_char(_SUPER[c], 0, {})
	if c in _SUB:
		return "subscript " + describe_char(_SUB[c], 0, {})
	if c in _SYMBOLS:
		return _SYMBOLS[c]
	return _letter(c)


def describe(text, start, end):
	"""text[start:end] in words: a run of raised or lowered characters as one ("b squared" is 'b', 'squared'; "x to
	the n plus 1" is 'x', 'superscript n plus 1'), the rest symbol by symbol (spaces between parts are not said)."""
	piece = text[start:end]
	if not piece:
		return ""
	roles = paren_roles(text)
	if len(piece) > 1 and all(c in _SUPER for c in piece) and piece not in ("\u00b2", "\u00b3"):
		return "superscript " + " ".join(describe_char(_SUPER[c], 0, {}) for c in piece)
	if len(piece) > 1 and all(c in _SUB for c in piece):
		return "subscript " + " ".join(describe_char(_SUB[c], 0, {}) for c in piece)
	words = []
	for i in range(start, end):
		if text[i] == " " and len(piece) > 1:
			continue
		words.append(describe_char(text, i, roles))
	return " ".join(words)


def what_to_say(data, was_inside=None):
	"""The words for one move, from the editor's file: a list of strings, or None to leave NVDA's own speech."""
	if not data.get("inside"):
		return None
	text = data.get("text") or ""
	caret = int(data.get("caret", 0))
	words = []
	if not data.get("wasInside"):
		words.append("Equation")
	moved = data.get("moved") or ""
	if data.get("selecting") and moved:
		a = int(data.get("movedFrom", caret))
		words.append(describe(text, a, a + len(moved)))
		words.append("selected" if data.get("grew") else "unselected")
	elif data.get("unit") == "part":
		words.append(describe(text, int(data.get("partStart", caret)), int(data.get("partEnd", caret + 1))))
	else:
		words.append(describe(text, caret, min(caret + 1, len(text))))
	return [w for w in words if w]


def dataFolder(appPath):
	"""The folder ScanMaster keeps its data in, as ScanMaster works it out: the folder above the program's own folder
	when that is an installation (it holds tools, help or a ScanMaster.bat or the portable marker), else the program's
	folder; for a portable copy that folder, for an installed one %LOCALAPPDATA%\\ScanMaster."""
	here = os.path.dirname(appPath)
	home = here
	parent = os.path.dirname(here)
	if parent and (
		os.path.isdir(os.path.join(parent, "tools"))
		or os.path.isdir(os.path.join(parent, "help"))
		or os.path.isfile(os.path.join(parent, "ScanMaster.bat"))
		or os.path.isfile(os.path.join(parent, "portable.marker"))
	):
		home = parent
	if os.path.isfile(os.path.join(home, "portable.marker")):
		return home
	local = os.environ.get("LOCALAPPDATA")
	return os.path.join(local, "ScanMaster") if local else home


class AppModule(appModuleHandler.AppModule):
	def __init__(self, *args, **kwargs):
		super().__init__(*args, **kwargs)
		self._seq = None
		self._data = None
		self._timer = None
		self._folder = None
		self._announce()

	def terminate(self):
		self._cancelTimer()
		try:
			if self._folder:
				os.remove(os.path.join(self._folder, "nvda-addon-%d.json" % self.processID))
		except OSError:
			pass
		super().terminate()

	def _announce(self):
		"""Tells this ScanMaster that the add-on is looking at it (so that it leaves equations to the add-on)."""
		try:
			self._folder = dataFolder(self.appPath)
			os.makedirs(self._folder, exist_ok=True)
			with open(os.path.join(self._folder, "nvda-addon-%d.json" % self.processID), "w", encoding="utf-8") as f:
				json.dump({"pid": self.processID, "addon": "scanmasterEquations"}, f)
		except Exception:
			log.debugWarning("ScanMaster equations: cannot announce the add-on", exc_info=True)

	def _cancelTimer(self):
		if self._timer is not None:
			try:
				self._timer.Stop()
			except Exception:
				pass
			self._timer = None

	def _read(self):
		"""This ScanMaster's equation file, as a dict, or None (each running ScanMaster has its own file)."""
		if not self._folder:
			return None
		path = os.path.join(self._folder, "nvda-equation-%d.json" % self.processID)
		try:
			with open(path, "r", encoding="utf-8") as f:
				data = json.load(f)
			if int(data.get("pid", 0)) != self.processID:
				return None
			return data
		except (OSError, ValueError):
			return None

	def _speak(self, data):
		words = what_to_say(data)
		if words is None:
			if data.get("wasInside"):
				speech.speak(["Out of equation"])
			return
		speech.cancelSpeech()
		speech.speak(words)

	def _new(self):
		"""The file's content if it is new since the last look, else None."""
		data = self._read()
		if data is None or data.get("seq") == self._seq:
			return None
		self._seq = data.get("seq")
		self._data = data
		return data

	def event_gainFocus(self, obj, nextHandler):
		nextHandler()
		if not self._folder or not os.path.isfile(os.path.join(self._folder, "nvda-addon-%d.json" % self.processID)):
			self._announce()

	def event_caret(self, obj, nextHandler):
		# The editor wrote the file before this event; look now, so what NVDA says for the move can be replaced.
		data = self._new()
		nextHandler()
		if data is not None:
			self._speak(data)
		else:
			self._cancelTimer()
			self._timer = core.callLater(DELAY_MS, self._late)

	def _late(self):
		# The file arrived after the event: say it now.
		self._timer = None
		data = self._new()
		if data is not None:
			self._speak(data)

	@scriptHandler.script(
		description="Explores the equation at ScanMaster's caret with MathCAT",
		gesture="kb:NVDA+alt+m",
	)
	def script_interactWithEquation(self, gesture):
		import mathPres

		data = self._read() or {}
		mathMl = data.get("mathml") or ""
		if not mathMl or data.get("caret", -1) < 0:
			ui.message("Not on an equation. Move onto one, or into it.")
			return
		mathPres.interactWithMathMl(mathMl)
