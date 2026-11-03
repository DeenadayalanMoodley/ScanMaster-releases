; ScanMaster Inno Setup Installer Script
; Requires Inno Setup 7+
;
; Build:  iscc installer\ScanMaster.iss
; Input:  dist\ScanMaster\  (produced by legacy\build-release.ps1 [C#] or
;         build-release-rust.ps1 -DistDir dist\ScanMaster [Rust rewrite])
; Output: installer\Output\ScanMasterSetup-2.15.9.exe
;
; PREREQUISITES (run before building the installer):
;   installer\stage-tessdata.ps1        - downloads all Tesseract language packs
;   installer\stage-paddle-models.ps1   - downloads all PaddleOCR language models
; Both stage into dist\ScanMaster\tools\... so the [Files] section below can
; bundle them. Only eng.traineddata + osd.traineddata ship with the default
; legacy\build-release.ps1 output; PaddleOCR ships no models by default.
;
; C#-vs-Rust build note: this script is deliberately build-agnostic. Both
; legacy\build-release.ps1 (C#, dotnet publish) and build-release-rust.ps1 (Rust
; rewrite, cargo build --release) produce byte-identical dist\ScanMaster\
; layouts and file names (ScanMaster.exe at root and under app\,
; ScanMaster.UpdateHelper.exe at root, help\, tools\) - see
; build-release-rust.ps1's own header comment for the staging/renaming
; logic that keeps this true. No [Files]/[Icons]/[Registry] path changes
; are needed to target either build; only [InstallDelete] below is
; specifically a C#-only-artifact cleanup, now vestigial-but-harmless for
; a from-scratch Rust install (see that section's own comment).

; Every #define below is guarded with #ifndef so `ISCC /DName=Value` on the
; command line can actually override it. A plain #define unconditionally
; clobbers a same-named /D value once the preprocessor reaches this line
; (Inno Setup does NOT treat /D as merely a "default" - the script's own
; #define always wins if it isn't guarded) - discovered the hard way when an
; /DDistDir override silently compiled dist\ScanMaster (C#) instead of the
; intended dist\ScanMaster-rust, with no error or warning.
#define MyAppName "ScanMaster"
#ifndef MyAppVersion
  #define MyAppVersion "2.21.6"
#endif
; Windows' VERSIONINFO resource (VersionInfoVersion/VersionInfoProductVersion)
; only accepts a strictly-numeric major.minor.rev.build format - it can't hold
; a prerelease suffix like "-beta.1". Kept as a separate define, defaulting to
; MyAppVersion + ".0", so a build with a non-numeric MyAppVersion (e.g. a Rust
; beta passed via /DMyAppVersion=1.0.0-beta.1 /DMyAppVersionInfo=1.0.0.1) can
; override just this one without needing two unrelated numeric guesses.
#ifndef MyAppVersionInfo
  #define MyAppVersionInfo "2.21.6.0"
#endif
#define MyAppPublisher "Deenadayalan Moodley"
#define MyAppURL "https://github.com/DeenadayalanMoodley/ScanMaster-releases"
#define MyAppExeName "ScanMaster.exe"
#ifndef DistDir
  #define DistDir "..\dist\ScanMaster"
#endif

[Setup]
AppId={{B3F7A2E1-9C4D-4F8B-A1D6-7E2C5B8F3A90}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=Output
OutputBaseFilename=ScanMasterSetup-{#MyAppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\app\ScanMaster.exe
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog
UsePreviousAppDir=yes
; Always show the Select-Destination-Folder page, even when a previous install
; is detected. Without this, Inno's auto mode silently reuses the previous
; install dir and the user sees the dir page skipped after the install-mode
; page, which is confusing.
DisableDirPage=no
CloseApplications=yes
RestartApplications=no
MinVersion=10.0
VersionInfoVersion={#MyAppVersionInfo}
VersionInfoProductVersion={#MyAppVersionInfo}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup
VersionInfoProductName={#MyAppName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

; ===================================================================
; Installation types
; ===================================================================
[Types]
Name: "full"; Description: "Full installation (all components and languages)"
Name: "standard"; Description: "Standard (core + Tesseract English + dictionaries)"
Name: "compact"; Description: "Compact (core application only)"
Name: "custom"; Description: "Custom installation"; Flags: iscustom

; ===================================================================
; Components - user picks what to install via checkboxes
; ===================================================================
[Components]
; -- Core application (always installed) -----------------------------------
Name: "core"; Description: "ScanMaster Application (required)"; Types: full standard compact custom; Flags: fixed
Name: "core\help"; Description: "Help Files"; Types: full standard compact custom; Flags: fixed

; -- Supertonic Neural TTS is no longer an installer component. It's a
;    ~415 MB Plugin Manager download (Tools > Plugin Manager) as of v2.16.0
;    — see AddonCatalog.cs. The native ORT runtime DLL is still bundled via
;    the "core" component ([Files] section) so the engine works as soon as
;    a Plugin Manager download completes, with no separate runtime install.

; -- PaddleOCR (NuGet-based, models auto-download) -------------------------
Name: "paddleocr"; Description: "PaddleOCR Engine - high-accuracy OCR (all language models bundled, ~500 MB)"; Types: full

; -- Tesseract OCR ---------------------------------------------------------
Name: "tesseract"; Description: "Tesseract OCR Engine"; Types: full standard

; Tesseract language packs - grouped by region
; European - Western
Name: "tesseract\eng"; Description: "English"; Types: full standard; Flags: fixed
Name: "tesseract\deu"; Description: "German (deu)"; Types: full
Name: "tesseract\fra"; Description: "French (fra)"; Types: full
Name: "tesseract\spa"; Description: "Spanish (spa)"; Types: full
Name: "tesseract\por"; Description: "Portuguese (por)"; Types: full
Name: "tesseract\ita"; Description: "Italian (ita)"; Types: full
Name: "tesseract\nld"; Description: "Dutch (nld)"; Types: full
Name: "tesseract\cat"; Description: "Catalan (cat)"; Types: full
Name: "tesseract\glg"; Description: "Galician (glg)"; Types: full
Name: "tesseract\eus"; Description: "Basque (eus)"; Types: full
Name: "tesseract\oci"; Description: "Occitan (oci)"; Types: full
Name: "tesseract\bre"; Description: "Breton (bre)"; Types: full
Name: "tesseract\cos"; Description: "Corsican (cos)"; Types: full
Name: "tesseract\fry"; Description: "Western Frisian (fry)"; Types: full
Name: "tesseract\ltz"; Description: "Luxembourgish (ltz)"; Types: full
; European - Northern
Name: "tesseract\dan"; Description: "Danish (dan)"; Types: full
Name: "tesseract\nor"; Description: "Norwegian (nor)"; Types: full
Name: "tesseract\swe"; Description: "Swedish (swe)"; Types: full
Name: "tesseract\fin"; Description: "Finnish (fin)"; Types: full
Name: "tesseract\isl"; Description: "Icelandic (isl)"; Types: full
Name: "tesseract\fao"; Description: "Faroese (fao)"; Types: full
; European - Eastern
Name: "tesseract\pol"; Description: "Polish (pol)"; Types: full
Name: "tesseract\ces"; Description: "Czech (ces)"; Types: full
Name: "tesseract\slk"; Description: "Slovak (slk)"; Types: full
Name: "tesseract\hun"; Description: "Hungarian (hun)"; Types: full
Name: "tesseract\ron"; Description: "Romanian (ron)"; Types: full
Name: "tesseract\bul"; Description: "Bulgarian (bul)"; Types: full
Name: "tesseract\srp"; Description: "Serbian (srp)"; Types: full
Name: "tesseract\srp_latn"; Description: "Serbian Latin (srp_latn)"; Types: full
Name: "tesseract\hrv"; Description: "Croatian (hrv)"; Types: full
Name: "tesseract\slv"; Description: "Slovenian (slv)"; Types: full
Name: "tesseract\bos"; Description: "Bosnian (bos)"; Types: full
Name: "tesseract\sqi"; Description: "Albanian (sqi)"; Types: full
Name: "tesseract\mkd"; Description: "Macedonian (mkd)"; Types: full
Name: "tesseract\mlt"; Description: "Maltese (mlt)"; Types: full
Name: "tesseract\lit"; Description: "Lithuanian (lit)"; Types: full
Name: "tesseract\lav"; Description: "Latvian (lav)"; Types: full
Name: "tesseract\est"; Description: "Estonian (est)"; Types: full
Name: "tesseract\bel"; Description: "Belarusian (bel)"; Types: full
Name: "tesseract\ukr"; Description: "Ukrainian (ukr)"; Types: full
Name: "tesseract\rus"; Description: "Russian (rus)"; Types: full
; European - Other
Name: "tesseract\ell"; Description: "Greek (ell)"; Types: full
Name: "tesseract\gle"; Description: "Irish (gle)"; Types: full
Name: "tesseract\gla"; Description: "Scottish Gaelic (gla)"; Types: full
Name: "tesseract\cym"; Description: "Welsh (cym)"; Types: full
Name: "tesseract\lat"; Description: "Latin (lat)"; Types: full
Name: "tesseract\epo"; Description: "Esperanto (epo)"; Types: full
Name: "tesseract\enm"; Description: "English Middle (enm)"; Types: full
Name: "tesseract\frm"; Description: "French Middle (frm)"; Types: full
Name: "tesseract\frk"; Description: "Frankish (frk)"; Types: full
Name: "tesseract\grc"; Description: "Ancient Greek (grc)"; Types: full
Name: "tesseract\ita_old"; Description: "Italian Old (ita_old)"; Types: full
Name: "tesseract\spa_old"; Description: "Spanish Old (spa_old)"; Types: full
; Caucasus / Central Asia / Turkey
Name: "tesseract\tur"; Description: "Turkish (tur)"; Types: full
Name: "tesseract\aze"; Description: "Azerbaijani (aze)"; Types: full
Name: "tesseract\kat"; Description: "Georgian (kat)"; Types: full
Name: "tesseract\hye"; Description: "Armenian (hye)"; Types: full
Name: "tesseract\kaz"; Description: "Kazakh (kaz)"; Types: full
Name: "tesseract\kir"; Description: "Kyrgyz (kir)"; Types: full
Name: "tesseract\uzb"; Description: "Uzbek (uzb)"; Types: full
Name: "tesseract\tgk"; Description: "Tajik (tgk)"; Types: full
Name: "tesseract\tat"; Description: "Tatar (tat)"; Types: full
Name: "tesseract\mon"; Description: "Mongolian (mon)"; Types: full
; Middle East / Arabic script
Name: "tesseract\ara"; Description: "Arabic (ara)"; Types: full
Name: "tesseract\heb"; Description: "Hebrew (heb)"; Types: full
Name: "tesseract\fas"; Description: "Persian (fas)"; Types: full
Name: "tesseract\urd"; Description: "Urdu (urd)"; Types: full
Name: "tesseract\pus"; Description: "Pashto (pus)"; Types: full
Name: "tesseract\div"; Description: "Dhivehi (div)"; Types: full
Name: "tesseract\syr"; Description: "Syriac (syr)"; Types: full
Name: "tesseract\kmr"; Description: "Kurdish Kurmanji (kmr)"; Types: full
Name: "tesseract\snd"; Description: "Sindhi (snd)"; Types: full
Name: "tesseract\uig"; Description: "Uyghur (uig)"; Types: full
; South Asia
Name: "tesseract\hin"; Description: "Hindi (hin)"; Types: full
Name: "tesseract\ben"; Description: "Bengali (ben)"; Types: full
Name: "tesseract\guj"; Description: "Gujarati (guj)"; Types: full
Name: "tesseract\pan"; Description: "Punjabi (pan)"; Types: full
Name: "tesseract\tam"; Description: "Tamil (tam)"; Types: full
Name: "tesseract\tel"; Description: "Telugu (tel)"; Types: full
Name: "tesseract\kan"; Description: "Kannada (kan)"; Types: full
Name: "tesseract\mal"; Description: "Malayalam (mal)"; Types: full
Name: "tesseract\ori"; Description: "Odia (ori)"; Types: full
Name: "tesseract\mar"; Description: "Marathi (mar)"; Types: full
Name: "tesseract\nep"; Description: "Nepali (nep)"; Types: full
Name: "tesseract\sin"; Description: "Sinhala (sin)"; Types: full
Name: "tesseract\asm"; Description: "Assamese (asm)"; Types: full
Name: "tesseract\san"; Description: "Sanskrit (san)"; Types: full
Name: "tesseract\bod"; Description: "Tibetan (bod)"; Types: full
Name: "tesseract\dzo"; Description: "Dzongkha (dzo)"; Types: full
; East Asia
Name: "tesseract\chi_sim"; Description: "Chinese Simplified (chi_sim)"; Types: full
Name: "tesseract\chi_tra"; Description: "Chinese Traditional (chi_tra)"; Types: full
Name: "tesseract\jpn"; Description: "Japanese (jpn)"; Types: full
Name: "tesseract\kor"; Description: "Korean (kor)"; Types: full
; Southeast Asia
Name: "tesseract\tha"; Description: "Thai (tha)"; Types: full
Name: "tesseract\vie"; Description: "Vietnamese (vie)"; Types: full
Name: "tesseract\mya"; Description: "Burmese (mya)"; Types: full
Name: "tesseract\khm"; Description: "Khmer (khm)"; Types: full
Name: "tesseract\lao"; Description: "Lao (lao)"; Types: full
Name: "tesseract\ind"; Description: "Indonesian (ind)"; Types: full
Name: "tesseract\msa"; Description: "Malay (msa)"; Types: full
Name: "tesseract\fil"; Description: "Filipino (fil)"; Types: full
Name: "tesseract\jav"; Description: "Javanese (jav)"; Types: full
Name: "tesseract\sun"; Description: "Sundanese (sun)"; Types: full
Name: "tesseract\ceb"; Description: "Cebuano (ceb)"; Types: full
; Africa
Name: "tesseract\afr"; Description: "Afrikaans (afr)"; Types: full
Name: "tesseract\amh"; Description: "Amharic (amh)"; Types: full
Name: "tesseract\swa"; Description: "Swahili (swa)"; Types: full
Name: "tesseract\yor"; Description: "Yoruba (yor)"; Types: full
Name: "tesseract\tir"; Description: "Tigrinya (tir)"; Types: full
Name: "tesseract\hat"; Description: "Haitian Creole (hat)"; Types: full
; Pacific / Other
Name: "tesseract\mri"; Description: "Maori (mri)"; Types: full
Name: "tesseract\ton"; Description: "Tonga (ton)"; Types: full
Name: "tesseract\iku"; Description: "Inuktitut (iku)"; Types: full
Name: "tesseract\chr"; Description: "Cherokee (chr)"; Types: full
Name: "tesseract\yid"; Description: "Yiddish (yid)"; Types: full
; -- ffmpeg for audio export ------------------------------------------------
Name: "ffmpeg"; Description: "ffmpeg - audio export to MP3, M4A, M4B, FLAC, OGG (~195 MB)"; Types: full

; -- Pandoc for DOC/ODT import ----------------------------------------------
Name: "pandoc"; Description: "Pandoc - DOC and ODT document import"; Types: full standard

; -- Spell check dictionaries -----------------------------------------------
Name: "dictionaries"; Description: "Spell Check Dictionaries (17 locales, ~37 MB)"; Types: full standard
Name: "dictionaries\en"; Description: "English (AU, CA, GB, US)"; Types: full standard
Name: "dictionaries\de"; Description: "German (de-DE)"; Types: full
Name: "dictionaries\fr"; Description: "French (fr-FR)"; Types: full
Name: "dictionaries\es"; Description: "Spanish (es-ES)"; Types: full
Name: "dictionaries\it"; Description: "Italian (it-IT)"; Types: full
Name: "dictionaries\pt"; Description: "Portuguese (BR, PT)"; Types: full
Name: "dictionaries\nl"; Description: "Dutch (nl-NL)"; Types: full
Name: "dictionaries\ru"; Description: "Russian (ru-RU)"; Types: full
Name: "dictionaries\pl"; Description: "Polish (pl-PL)"; Types: full
Name: "dictionaries\cs"; Description: "Czech (cs-CZ)"; Types: full
Name: "dictionaries\da"; Description: "Danish (da-DK)"; Types: full
Name: "dictionaries\nb"; Description: "Norwegian Bokmal (nb-NO)"; Types: full
Name: "dictionaries\sv"; Description: "Swedish (sv-SE)"; Types: full

; -- WordNet ----------------------------------------------------------------
Name: "wordnet"; Description: "WordNet - offline word definitions for spell check (~53 MB)"; Types: full standard

; -- LanguageTool + JRE -----------------------------------------------------
Name: "languagetool"; Description: "LanguageTool + JRE - offline grammar checking (~511 MB)"; Types: full
Name: "languagetool\engine"; Description: "LanguageTool server"; Types: full; Flags: fixed
Name: "languagetool\jre"; Description: "Bundled Java Runtime (Temurin 17)"; Types: full; Flags: fixed
Name: "epubcheck"; Description: "EPUBCheck - checks EPUB talking books made by Save as Audio (uses the Java runtime above, ~35 MB)"; Types: full

[Code]
var
  InstallModePage: TInputOptionWizardPage;
  PortableMode: Boolean;

function IsPortable: Boolean;
begin
  Result := PortableMode;
end;

// True when an in-app update started this setup: ScanMaster passes
// /RESTARTAPP=1 (older versions passed /RESTARTAPPLICATIONS, which does
// nothing for an app that isn't registered with Restart Manager).
function RestartAfterUpdate: Boolean;
var
  I: Integer;
begin
  Result := ExpandConstant('{param:RESTARTAPP|0}') = '1';
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/RESTARTAPPLICATIONS') = 0 then
      Result := True;
end;

procedure InitializeWizard;
begin
  // Place the Installation Mode page BEFORE the directory page (wpSelectDir)
  // so the user picks system vs portable first, and the directory page can
  // suggest an appropriate default based on that choice.
  InstallModePage := CreateInputOptionPage(wpLicense,
    'Installation Mode',
    'Choose how to install ScanMaster.',
    'Select whether to install ScanMaster as a system application or as a portable application. The next page will let you choose the install folder.',
    True, False);
  InstallModePage.Add('System installation - installs to Program Files; creates Start Menu shortcuts, file associations, and an uninstaller (requires administrator privileges)');
  InstallModePage.Add('Portable installation - installs to any folder you choose (e.g. a USB drive); no shortcuts, no registry entries, no uninstaller; runs from the install folder');
  InstallModePage.SelectedValueIndex := 0;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = InstallModePage.ID then
  begin
    PortableMode := (InstallModePage.SelectedValueIndex = 1);
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  // When the user arrives at the directory page, swap the default install
  // folder based on the installation mode they just picked. Program Files
  // for system installs; their Documents folder for portable (a safer
  // writeable default than Program Files, and easy to point at a USB drive).
  if CurPageID = wpSelectDir then
  begin
    if PortableMode then
    begin
      WizardForm.DirEdit.Text := ExpandConstant('{userdocs}\{#MyAppName}');
      WizardForm.PageNameLabel.Caption := 'Select Portable Install Folder';
      WizardForm.PageDescriptionLabel.Caption :=
        'Choose where to install the portable copy of ScanMaster. Pick any folder you have write access to, including a USB drive.';
    end
    else
    begin
      WizardForm.DirEdit.Text := ExpandConstant('{autopf}\{#MyAppName}');
      WizardForm.PageNameLabel.Caption := 'Select System Install Folder';
      WizardForm.PageDescriptionLabel.Caption :=
        'Choose where to install ScanMaster. The default is Program Files.';
    end;
  end;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if (PageID = wpSelectProgramGroup) and PortableMode then
    Result := True;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and PortableMode then
  begin
    SaveStringToFile(ExpandConstant('{app}\portable.marker'), 'portable', False);
  end;
end;

function CreateUninstallRegKey: Boolean;
begin
  Result := not PortableMode;
end;

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Check: not IsPortable
Name: "fileassoc_smdx"; Description: "Associate .smdx files with ScanMaster"; Check: not IsPortable
Name: "fileassoc_smf"; Description: "Associate .smf files with ScanMaster"; Check: not IsPortable
Name: "contextmenu"; Description: "Add a ScanMaster submenu to the right-click menu of the files it opens"; Check: not IsPortable

; ===================================================================
; InstallDelete — clean orphans before copying the new files
; ===================================================================
; v2.15.22-v2.15.24 published the launcher as bare self-contained, which
; left ~30 loose runtime DLLs (coreclr.dll, hostfxr.dll,
; System.Private.CoreLib.dll, …) plus ScanMaster.dll/.deps.json/.runtimeconfig.json
; at the install root. v2.15.25 onward bundles everything inside
; ScanMaster.exe; the install root should contain only the two exes.
;
; Without this cleanup an upgrade leaves the old loose DLLs behind, and
; the new single-file launcher's bundled .NET host picks up the stale
; hostfxr.dll from the install directory and fails to start.
;
; Rust-rewrite note: none of these files are ever produced by a Rust build
; (a Rust binary is a true single native exe with no CLR host/loose runtime
; DLLs at all) - this section stays purely for upgrade-compatibility with
; installs from old C# releases and is a harmless no-op (Type: files
; silently matches nothing) on a fresh Rust install or a Rust-to-Rust
; upgrade. Not removed, since real users upgrading from a pre-v2.15.25 C#
; install still need it.
[InstallDelete]
Type: files; Name: "{app}\*.dll"
Type: files; Name: "{app}\ScanMaster.deps.json"
Type: files; Name: "{app}\ScanMaster.runtimeconfig.json"
Type: files; Name: "{app}\createdump.exe"

; ===================================================================
; Files
; ===================================================================
[Files]
; --- Launcher + update helper (dist root) ---
; As of v2.15.25 the launcher is a single-file self-extracting bundle —
; the .NET runtime is packed *inside* ScanMaster.exe, not dropped as loose
; DLLs at the dist root. That stops the runtime from colliding with the
; helper's own bundled runtime (which previously caused
; MissingMethodException: TextWriter.WriteLine(object) when the portable
; auto-updater ran the helper).
Source: "{#DistDir}\ScanMaster.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\LICENSE.txt"; DestDir: "{app}"; Components: core; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Components: core; Flags: ignoreversion skipifsourcedoesntexist
; Auto-update helper exe (single-file publish; bundled so portable installs can
; swap files atomically on a /Help/Check-for-updates flow).
Source: "{#DistDir}\ScanMaster.UpdateHelper.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion skipifsourcedoesntexist

; --- Main application (app\) ---
; Supertonic's ONNX models/voice styles (~415 MB) are never bundled — as of
; v2.16.0 Supertonic is a Plugin Manager download (Tools > Plugin Manager),
; not an installer component. The small native ORT runtime DLL (~12 MB) is
; still bundled unconditionally below since it has no download URL of its
; own (it's a build output, not a Hugging Face asset) and the engine needs
; it present before a Plugin Manager download can even run.
Source: "{#DistDir}\app\*"; DestDir: "{app}\app"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs; Excludes: "speech\supertonic\onnx\*,speech\supertonic\voice_styles\*,*.log"

; --- TWAIN scanning (DTWAIN, Apache-2.0) ---
; The Rust app loads tools\dtwain\dtwain64u.dll for TWAIN scanners.
Source: "{#DistDir}\tools\dtwain\dtwain64u.dll"; DestDir: "{app}\tools\dtwain"; Components: core; Flags: ignoreversion skipifsourcedoesntexist

; --- Help files ---
Source: "{#DistDir}\help\*"; DestDir: "{app}\help"; Components: core\help; Flags: ignoreversion recursesubdirs createallsubdirs

; --- Supertonic: native ORT runtime DLL (always bundled, see note above) ---
Source: "{#DistDir}\app\speech\supertonic\native\*"; DestDir: "{app}\app\speech\supertonic\native"; Components: core; Flags: ignoreversion skipifsourcedoesntexist

; --- Tesseract OCR (engine binaries + config) ---
Source: "{#DistDir}\tools\tesseract\tesseract.exe"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\*.dll"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\*.exe"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion; Excludes: "tesseract.exe"
Source: "{#DistDir}\tools\tesseract\*.html"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\tessdata\configs\*"; DestDir: "{app}\tools\tesseract\tessdata\configs"; Components: tesseract; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#DistDir}\tools\tesseract\tessdata\tessconfigs\*"; DestDir: "{app}\tools\tesseract\tessdata\tessconfigs"; Components: tesseract; Flags: ignoreversion recursesubdirs createallsubdirs

; --- Tesseract: OSD (always with Tesseract) ---
Source: "{#DistDir}\tools\tesseract\tessdata\osd.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract; Flags: ignoreversion

; --- Tesseract language packs (one file per language) ---
; Each uses skipifsourcedoesntexist so the installer builds even if only some
; languages have been staged.  Run stage-tessdata.ps1 to download all of them.
Source: "{#DistDir}\tools\tesseract\tessdata\eng.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\eng; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\tessdata\afr.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\afr; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\amh.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\amh; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ara.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ara; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\asm.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\asm; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\aze.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\aze; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\bel.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\bel; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ben.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ben; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\bod.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\bod; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\bos.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\bos; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\bre.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\bre; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\bul.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\bul; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\cat.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\cat; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ceb.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ceb; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ces.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ces; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\chi_sim.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\chi_sim; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\chi_tra.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\chi_tra; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\chr.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\chr; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\cos.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\cos; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\cym.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\cym; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\dan.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\dan; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\deu.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\deu; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\div.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\div; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\dzo.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\dzo; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ell.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ell; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\enm.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\enm; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\epo.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\epo; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\est.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\est; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\eus.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\eus; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\fao.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\fao; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\fas.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\fas; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\fil.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\fil; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\fin.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\fin; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\fra.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\fra; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\frk.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\frk; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\frm.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\frm; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\fry.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\fry; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\gla.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\gla; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\gle.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\gle; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\glg.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\glg; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\grc.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\grc; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\guj.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\guj; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\hat.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\hat; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\heb.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\heb; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\hin.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\hin; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\hrv.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\hrv; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\hun.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\hun; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\hye.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\hye; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\iku.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\iku; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ind.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ind; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\isl.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\isl; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ita.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ita; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ita_old.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ita_old; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\jav.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\jav; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\jpn.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\jpn; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\kan.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\kan; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\kat.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\kat; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\kaz.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\kaz; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\khm.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\khm; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\kir.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\kir; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\kmr.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\kmr; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\kor.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\kor; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\lao.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\lao; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\lat.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\lat; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\lav.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\lav; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\lit.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\lit; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ltz.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ltz; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mal.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mal; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mar.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mar; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mkd.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mkd; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mlt.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mlt; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mon.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mon; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mri.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mri; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\msa.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\msa; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\mya.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\mya; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\nep.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\nep; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\nld.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\nld; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\nor.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\nor; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\oci.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\oci; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ori.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ori; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\pan.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\pan; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\pol.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\pol; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\por.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\por; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\pus.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\pus; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ron.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ron; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\rus.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\rus; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\san.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\san; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\sin.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\sin; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\slk.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\slk; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\slv.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\slv; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\snd.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\snd; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\spa.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\spa; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\spa_old.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\spa_old; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\sqi.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\sqi; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\srp.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\srp; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\srp_latn.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\srp_latn; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\sun.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\sun; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\swa.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\swa; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\swe.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\swe; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\syr.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\syr; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tam.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tam; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tat.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tat; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tel.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tel; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tgk.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tgk; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tha.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tha; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tir.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tir; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ton.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ton; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\tur.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\tur; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\uig.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\uig; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\ukr.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\ukr; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\urd.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\urd; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\uzb.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\uzb; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\vie.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\vie; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\yid.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\yid; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\tesseract\tessdata\yor.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\yor; Flags: ignoreversion skipifsourcedoesntexist

; --- ffmpeg ---
Source: "{#DistDir}\tools\ffmpeg\*"; DestDir: "{app}\tools\ffmpeg"; Components: ffmpeg; Flags: ignoreversion recursesubdirs createallsubdirs

; --- Pandoc ---
Source: "{#DistDir}\tools\pandoc.exe"; DestDir: "{app}\tools"; Components: pandoc; Flags: ignoreversion

; --- Spell check dictionaries ---
Source: "{#DistDir}\tools\dictionaries\en-AU\*"; DestDir: "{app}\tools\dictionaries\en-AU"; Components: dictionaries\en; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\en-CA\*"; DestDir: "{app}\tools\dictionaries\en-CA"; Components: dictionaries\en; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\en-GB\*"; DestDir: "{app}\tools\dictionaries\en-GB"; Components: dictionaries\en; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\en-US\*"; DestDir: "{app}\tools\dictionaries\en-US"; Components: dictionaries\en; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\de-DE\*"; DestDir: "{app}\tools\dictionaries\de-DE"; Components: dictionaries\de; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\fr-FR\*"; DestDir: "{app}\tools\dictionaries\fr-FR"; Components: dictionaries\fr; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\es-ES\*"; DestDir: "{app}\tools\dictionaries\es-ES"; Components: dictionaries\es; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\it-IT\*"; DestDir: "{app}\tools\dictionaries\it-IT"; Components: dictionaries\it; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\pt-BR\*"; DestDir: "{app}\tools\dictionaries\pt-BR"; Components: dictionaries\pt; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#DistDir}\tools\dictionaries\pt-PT\*"; DestDir: "{app}\tools\dictionaries\pt-PT"; Components: dictionaries\pt; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\nl-NL\*"; DestDir: "{app}\tools\dictionaries\nl-NL"; Components: dictionaries\nl; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\ru-RU\*"; DestDir: "{app}\tools\dictionaries\ru-RU"; Components: dictionaries\ru; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\pl-PL\*"; DestDir: "{app}\tools\dictionaries\pl-PL"; Components: dictionaries\pl; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\cs-CZ\*"; DestDir: "{app}\tools\dictionaries\cs-CZ"; Components: dictionaries\cs; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\da-DK\*"; DestDir: "{app}\tools\dictionaries\da-DK"; Components: dictionaries\da; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\nb-NO\*"; DestDir: "{app}\tools\dictionaries\nb-NO"; Components: dictionaries\nb; Flags: ignoreversion
Source: "{#DistDir}\tools\dictionaries\sv-SE\*"; DestDir: "{app}\tools\dictionaries\sv-SE"; Components: dictionaries\sv; Flags: ignoreversion

; --- WordNet ---
Source: "{#DistDir}\tools\wordnet\*"; DestDir: "{app}\tools\wordnet"; Components: wordnet; Flags: ignoreversion recursesubdirs createallsubdirs

; --- LanguageTool ---
Source: "{#DistDir}\tools\languagetool\*"; DestDir: "{app}\tools\languagetool"; Components: languagetool\engine; Flags: ignoreversion recursesubdirs createallsubdirs

; --- JRE (for LanguageTool) ---
Source: "{#DistDir}\tools\jre\*"; DestDir: "{app}\tools\jre"; Components: languagetool\jre; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#DistDir}\tools\epubcheck\*"; DestDir: "{app}\tools\epubcheck"; Components: epubcheck; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

; --- PaddleOCR helper script ---
Source: "{#DistDir}\tools\paddleocr\*"; DestDir: "{app}\tools\paddleocr"; Components: paddleocr; Flags: ignoreversion recursesubdirs createallsubdirs

; ===================================================================
; Writable data folder (system install only)
; The app stores prefs DB, logs, caches, and downloaded tessdata under
; %LocalAppData%\ScanMaster\ when running from a UAC-protected install dir.
; Pre-create the folder so first launch never sees an EPERM on Open().
; ===================================================================
[Dirs]
Name: "{localappdata}\ScanMaster"; Flags: uninsneveruninstall; Check: not IsPortable

; ===================================================================
; Bundle the CHANGELOG so the Release Notes dialog has a baseline to read.
; ===================================================================
[Files]
Source: "..\CHANGELOG.md"; DestDir: "{app}\help"; Components: core\help; Flags: ignoreversion

; ===================================================================
; Shortcuts (system install only)
; ===================================================================
[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Comment: "Launch ScanMaster"; Check: not IsPortable
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"; Check: not IsPortable
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; Comment: "Launch ScanMaster"

; ===================================================================
; File associations (system install only)
; ===================================================================
[Registry]
Root: HKA; Subkey: "Software\Classes\.smdx"; ValueType: string; ValueData: "ScanMaster.Document"; Flags: uninsdeletevalue; Tasks: fileassoc_smdx
Root: HKA; Subkey: "Software\Classes\ScanMaster.Document"; ValueType: string; ValueData: "ScanMaster Document"; Flags: uninsdeletekey; Tasks: fileassoc_smdx
Root: HKA; Subkey: "Software\Classes\ScanMaster.Document\DefaultIcon"; ValueType: string; ValueData: "{app}\app\ScanMaster.exe,0"; Tasks: fileassoc_smdx
Root: HKA; Subkey: "Software\Classes\ScanMaster.Document\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc_smdx

Root: HKA; Subkey: "Software\Classes\.smf"; ValueType: string; ValueData: "ScanMaster.LegacyDocument"; Flags: uninsdeletevalue; Tasks: fileassoc_smf
Root: HKA; Subkey: "Software\Classes\ScanMaster.LegacyDocument"; ValueType: string; ValueData: "ScanMaster Legacy Document"; Flags: uninsdeletekey; Tasks: fileassoc_smf
Root: HKA; Subkey: "Software\Classes\ScanMaster.LegacyDocument\DefaultIcon"; ValueType: string; ValueData: "{app}\app\ScanMaster.exe,0"; Tasks: fileassoc_smf
Root: HKA; Subkey: "Software\Classes\ScanMaster.LegacyDocument\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc_smf

; The right-click ScanMaster submenu (generated by scripts\gen-context-menu.py).
#include "contextmenu.iss"

; ===================================================================
; Run after install
; ===================================================================
[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
; After an in-app update (silent), start ScanMaster again as the user.
Filename: "{app}\{#MyAppExeName}"; Flags: nowait runasoriginaluser skipifnotsilent; Check: RestartAfterUpdate

