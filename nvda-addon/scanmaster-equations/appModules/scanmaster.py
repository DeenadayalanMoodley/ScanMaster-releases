# ScanMaster equations (trial): speaks the equation under ScanMaster's caret with NVDA's own maths support
# (MathCAT) and lets NVDA+Alt+M explore it.
#
# ScanMaster's editor shows an equation as readable text. When the caret is on an equation (just before it) or the
# equation is selected whole, ScanMaster writes its MathML to nvda-equation.json in its data folder; this module
# reads that file. It does not pose as Word and does not touch anything else in NVDA.

import json
import os

import appModuleHandler
import core
import globalVars
import scriptHandler
import speech
import ui
from logHandler import log

FILE_NAME = "nvda-equation.json"
# After a caret event the editor needs a moment to write the file.
DELAY_MS = 120


def _candidateFolders(appPath):
	folders = []
	if appPath:
		here = os.path.dirname(appPath)
		folders.extend([here, os.path.dirname(here)])
	local = os.environ.get("LOCALAPPDATA")
	if local:
		folders.append(os.path.join(local, "ScanMaster"))
	return folders


class AppModule(appModuleHandler.AppModule):
	def __init__(self, *args, **kwargs):
		super().__init__(*args, **kwargs)
		self._seq = None
		self._mathMl = ""
		self._timer = None

	def terminate(self):
		self._cancelTimer()
		super().terminate()

	def _cancelTimer(self):
		if self._timer is not None:
			try:
				self._timer.Stop()
			except Exception:
				pass
			self._timer = None

	def _read(self):
		"""The newest nvda-equation.json of this ScanMaster, as a dict, or None."""
		best = None
		for folder in _candidateFolders(getattr(self, "appPath", None)):
			path = os.path.join(folder, FILE_NAME)
			try:
				stamp = os.path.getmtime(path)
			except OSError:
				continue
			if best is None or stamp > best[0]:
				best = (stamp, path)
		if best is None:
			return None
		try:
			with open(best[1], "r", encoding="utf-8") as f:
				data = json.load(f)
			if int(data.get("pid", 0)) != self.processID:
				return None
			return data
		except Exception:
			log.debugWarning("ScanMaster equations: cannot read the equation file", exc_info=True)
			return None

	def _speakEquation(self, mathMl):
		import mathPres

		provider = getattr(mathPres, "speechProvider", None)
		if provider is None:
			ui.message("Equation")
			return
		try:
			sequence = provider.getSpeechForMathMl(mathMl)
		except Exception:
			log.debugWarning("ScanMaster equations: no speech for the equation", exc_info=True)
			ui.message("Equation")
			return
		speech.cancelSpeech()
		speech.speak(["Equation"] + list(sequence))

	def _check(self):
		self._timer = None
		data = self._read()
		if data is None:
			return
		seq = data.get("seq")
		if seq == self._seq:
			return
		first = self._seq is None
		self._seq = seq
		was = bool(self._mathMl)
		self._mathMl = data.get("mathml") or ""
		if first:
			# A file left from before: nothing to say about it.
			return
		if self._mathMl:
			self._speakEquation(self._mathMl)
		elif was:
			ui.message("Out of equation")

	def _soon(self):
		self._cancelTimer()
		self._timer = core.callLater(DELAY_MS, self._check)

	def event_caret(self, obj, nextHandler):
		nextHandler()
		self._soon()

	def event_gainFocus(self, obj, nextHandler):
		nextHandler()
		self._soon()

	@scriptHandler.script(
		description="Explores the equation at ScanMaster's caret with MathCAT",
		gesture="kb:NVDA+alt+m",
	)
	def script_interactWithEquation(self, gesture):
		import mathPres

		data = self._read()
		mathMl = (data or {}).get("mathml") or ""
		if not mathMl:
			ui.message("Not on an equation. Move onto one, just before it, or select it.")
			return
		mathPres.interactWithMathMl(mathMl)
