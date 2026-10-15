; JAWS script for Scan Master (experimental).
;
; Problem: after Enter at the end of a line, JAWS reads the line you just left, as it does in
; Notepad; it never says "blank" for the new empty line. Word is different because JAWS has its
; own code for Word. This script lets Enter through, then - if the new line really is blank -
; stops that reading and says "blank".
;
; Install: compile this file (scompile.exe), put ScanMaster.jss and ScanMaster.jsb in
; %APPDATA%\Freedom Scientific\JAWS\<version>\Scripts\enu, restart Scan Master.
;
; How long to wait before replacing JAWS's own reading, in tenths of a second. JAWS starts
; reading the line you left a moment after the key; this has to fire first. Raise it if you hear
; the start of the old line, lower it if "blank" comes late.

include "HJConst.jsh"
include "HJGlobal.jsh"
include "common.jsm"

const
	SMBlankDelay = 4

Script ScriptFileName ()
ScriptAndAppNames ("Scan Master")
EndScript

int function SMInEditor ()
; The document editor, not a button or a menu.
var
	int nType
if IsPCCursor () == 0 then
	return FALSE
endIf
let nType = GetObjectSubtypeCode ()
return (nType == WT_EDIT) || (nType == WT_MULTILINE_EDIT) || (nType == WT_DOCUMENT)
endFunction

void function SMSayBlankIfBlank ()
; Runs a moment after Enter. If the line the caret is now on has no text, cut off JAWS's reading
; of the line that was left and say "blank".
var
	string sLine
let sLine = GetLine ()
if StringIsBlank (sLine) then
	StopSpeech ()
	SayMessage (OT_USER_REQUESTED_INFORMATION, "blank")
endIf
endFunction

Script Enter ()
if !SMInEditor () then
	; Anything but the editor: exactly what JAWS does by default.
	SayCurrentScriptKeyLabel ()
	enterKey ()
	return
endIf
enterKey ()
ScheduleFunction ("SMSayBlankIfBlank", SMBlankDelay)
EndScript
