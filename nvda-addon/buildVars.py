# -*- coding: UTF-8 -*-
# Build customizations for the ScanMaster NVDA add-on.
# Mirrors nvaccess/addonTemplate's buildVars.py so this source tree can be
# built with the official `scons` pipeline (translations, readme.md ->
# readme.html conversion, manifest.ini generation) if that tooling is
# available; the shipped .nvda-addon in this folder was hand-packaged
# (scons wasn't installed in the dev environment) but matches the same
# output layout scons produces for a single-language, untranslated add-on.

addon_info = {
	"addon_name": "scanMaster",
	"addon_summary": "ScanMaster Accessibility",
	"addon_description": (
		"Makes NVDA use ScanMaster's real UIA text provider (heading level, "
		"named style, language) in its RichEdit-based editor instead of "
		"NVDA's built-in RICHEDIT50W handling, which has no concept of "
		"either and causes duplicate speech."
	),
	"addon_version": "1.0.0",
	"addon_author": "Deenadayalan Moodley <264585864+DeenadayalanMoodley@users.noreply.github.com>",
	"addon_url": None,
	"addon_sourceURL": None,
	"addon_docFileName": "readme.html",
	"addon_minimumNVDAVersion": "2023.1",
	"addon_lastTestedNVDAVersion": "2026.2",
	"addon_updateChannel": None,
	"addon_license": "GPL v2",
	"addon_licenseURL": "https://www.gnu.org/licenses/old-licenses/gpl-2.0.html",
}

pythonSources = ["addon/appModules/*.py"]

# No .mo compilation, no i18n - this add-on is English-only.
i18nSources = pythonSources + ["buildVars.py"]

excludedFiles = []
