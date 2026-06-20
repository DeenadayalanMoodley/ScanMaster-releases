; ScanMaster Inno Setup Installer Script
; Requires Inno Setup 6.2+
;
; Build:  iscc installer\ScanMaster.iss
; Input:  dist\ScanMaster\  (produced by build-release.ps1)
; Output: installer\Output\ScanMasterSetup-2.13.0.exe
;
; PREREQUISITE: Run installer\stage-tessdata.ps1 to download all Tesseract
; language packs into dist\ScanMaster\tools\tesseract\tessdata\ before
; building the installer.  Only eng.traineddata and osd.traineddata ship
; with the default build-release.ps1 output.

#define MyAppName "ScanMaster"
#define MyAppVersion "2.13.0"
#define MyAppPublisher "Deenadayalan Moodley"
#define MyAppURL "https://github.com/DeenadayalanMoodley/ScanMaster-releases"
#define MyAppExeName "ScanMaster.exe"
#define DistDir "..\dist\ScanMaster"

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
CloseApplications=yes
RestartApplications=no
MinVersion=10.0
VersionInfoVersion={#MyAppVersion}.0
VersionInfoProductVersion={#MyAppVersion}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup
VersionInfoProductName={#MyAppName}
WizardImageFile=compiler:WizModernImage-IS.bmp
WizardSmallImageFile=compiler:WizModernSmallImage-IS.bmp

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

; -- Supertonic Neural TTS -------------------------------------------------
Name: "supertonic"; Description: "Supertonic Neural TTS - offline neural voices (~394 MB)"; Types: full
Name: "supertonic\models"; Description: "ONNX voice models"; Types: full; Flags: fixed
Name: "supertonic\styles"; Description: "Voice styles (5 female + 5 male)"; Types: full; Flags: fixed

; -- PaddleOCR (NuGet-based, models auto-download) -------------------------
Name: "paddleocr"; Description: "PaddleOCR Engine - high-accuracy OCR (models download on first use)"; Types: full standard

; -- Tesseract OCR ---------------------------------------------------------
Name: "tesseract"; Description: "Tesseract OCR Engine"; Types: full standard

; Tesseract language packs - grouped by region
; European - Western
Name: "tesseract\eng"; Description: "English"; Types: full standard; Flags: fixed
Name: "tesseract\deu"; Description: "German (deu)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\fra"; Description: "French (fra)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\spa"; Description: "Spanish (spa)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\por"; Description: "Portuguese (por)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ita"; Description: "Italian (ita)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\nld"; Description: "Dutch (nld)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\cat"; Description: "Catalan (cat)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\glg"; Description: "Galician (glg)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\eus"; Description: "Basque (eus)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\oci"; Description: "Occitan (oci)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\bre"; Description: "Breton (bre)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\cos"; Description: "Corsican (cos)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\fry"; Description: "Western Frisian (fry)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ltz"; Description: "Luxembourgish (ltz)"; Types: full; Flags: skipifsourcedoesntexist

; European - Northern
Name: "tesseract\dan"; Description: "Danish (dan)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\nor"; Description: "Norwegian (nor)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\swe"; Description: "Swedish (swe)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\fin"; Description: "Finnish (fin)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\isl"; Description: "Icelandic (isl)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\fao"; Description: "Faroese (fao)"; Types: full; Flags: skipifsourcedoesntexist

; European - Eastern
Name: "tesseract\pol"; Description: "Polish (pol)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ces"; Description: "Czech (ces)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\slk"; Description: "Slovak (slk)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\hun"; Description: "Hungarian (hun)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ron"; Description: "Romanian (ron)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\bul"; Description: "Bulgarian (bul)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\srp"; Description: "Serbian (srp)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\srp_latn"; Description: "Serbian Latin (srp_latn)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\hrv"; Description: "Croatian (hrv)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\slv"; Description: "Slovenian (slv)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\bos"; Description: "Bosnian (bos)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\sqi"; Description: "Albanian (sqi)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\mkd"; Description: "Macedonian (mkd)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\mlt"; Description: "Maltese (mlt)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\lit"; Description: "Lithuanian (lit)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\lav"; Description: "Latvian (lav)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\est"; Description: "Estonian (est)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\bel"; Description: "Belarusian (bel)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ukr"; Description: "Ukrainian (ukr)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\rus"; Description: "Russian (rus)"; Types: full; Flags: skipifsourcedoesntexist

; European - Other
Name: "tesseract\ell"; Description: "Greek (ell)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\gle"; Description: "Irish (gle)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\gla"; Description: "Scottish Gaelic (gla)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\cym"; Description: "Welsh (cym)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\lat"; Description: "Latin (lat)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\epo"; Description: "Esperanto (epo)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\enm"; Description: "English Middle (enm)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\frm"; Description: "French Middle (frm)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\frk"; Description: "Frankish (frk)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\grc"; Description: "Ancient Greek (grc)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ita_old"; Description: "Italian Old (ita_old)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\spa_old"; Description: "Spanish Old (spa_old)"; Types: full; Flags: skipifsourcedoesntexist

; Caucasus / Central Asia / Turkey
Name: "tesseract\tur"; Description: "Turkish (tur)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\aze"; Description: "Azerbaijani (aze)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\kat"; Description: "Georgian (kat)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\hye"; Description: "Armenian (hye)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\kaz"; Description: "Kazakh (kaz)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\kir"; Description: "Kyrgyz (kir)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\uzb"; Description: "Uzbek (uzb)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\tgk"; Description: "Tajik (tgk)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\tat"; Description: "Tatar (tat)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\mon"; Description: "Mongolian (mon)"; Types: full; Flags: skipifsourcedoesntexist

; Middle East / Arabic script
Name: "tesseract\ara"; Description: "Arabic (ara)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\heb"; Description: "Hebrew (heb)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\fas"; Description: "Persian (fas)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\urd"; Description: "Urdu (urd)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\pus"; Description: "Pashto (pus)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\div"; Description: "Dhivehi (div)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\syr"; Description: "Syriac (syr)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\kmr"; Description: "Kurdish Kurmanji (kmr)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\snd"; Description: "Sindhi (snd)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\uig"; Description: "Uyghur (uig)"; Types: full; Flags: skipifsourcedoesntexist

; South Asia
Name: "tesseract\hin"; Description: "Hindi (hin)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ben"; Description: "Bengali (ben)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\guj"; Description: "Gujarati (guj)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\pan"; Description: "Punjabi (pan)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\tam"; Description: "Tamil (tam)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\tel"; Description: "Telugu (tel)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\kan"; Description: "Kannada (kan)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\mal"; Description: "Malayalam (mal)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ori"; Description: "Odia (ori)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\mar"; Description: "Marathi (mar)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\nep"; Description: "Nepali (nep)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\sin"; Description: "Sinhala (sin)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\asm"; Description: "Assamese (asm)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\san"; Description: "Sanskrit (san)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\bod"; Description: "Tibetan (bod)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\dzo"; Description: "Dzongkha (dzo)"; Types: full; Flags: skipifsourcedoesntexist

; East Asia
Name: "tesseract\chi_sim"; Description: "Chinese Simplified (chi_sim)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\chi_tra"; Description: "Chinese Traditional (chi_tra)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\jpn"; Description: "Japanese (jpn)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\kor"; Description: "Korean (kor)"; Types: full; Flags: skipifsourcedoesntexist

; Southeast Asia
Name: "tesseract\tha"; Description: "Thai (tha)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\vie"; Description: "Vietnamese (vie)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\mya"; Description: "Burmese (mya)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\khm"; Description: "Khmer (khm)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\lao"; Description: "Lao (lao)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ind"; Description: "Indonesian (ind)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\msa"; Description: "Malay (msa)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\fil"; Description: "Filipino (fil)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\jav"; Description: "Javanese (jav)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\sun"; Description: "Sundanese (sun)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ceb"; Description: "Cebuano (ceb)"; Types: full; Flags: skipifsourcedoesntexist

; Africa
Name: "tesseract\afr"; Description: "Afrikaans (afr)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\amh"; Description: "Amharic (amh)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\swa"; Description: "Swahili (swa)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\yor"; Description: "Yoruba (yor)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\tir"; Description: "Tigrinya (tir)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\hat"; Description: "Haitian Creole (hat)"; Types: full; Flags: skipifsourcedoesntexist

; Pacific / Other
Name: "tesseract\mri"; Description: "Maori (mri)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\ton"; Description: "Tonga (ton)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\iku"; Description: "Inuktitut (iku)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\chr"; Description: "Cherokee (chr)"; Types: full; Flags: skipifsourcedoesntexist
Name: "tesseract\yid"; Description: "Yiddish (yid)"; Types: full; Flags: skipifsourcedoesntexist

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

; ===================================================================
; Custom wizard page: System vs Portable install
; ===================================================================
[Code]
var
  InstallModePage: TInputOptionWizardPage;
  IsPortable: Boolean;

procedure InitializeWizard;
begin
  InstallModePage := CreateInputOptionPage(wpSelectDir,
    'Installation Mode',
    'Choose how to install ScanMaster.',
    'Select whether to install ScanMaster as a system application or as a portable application.',
    True, False);
  InstallModePage.Add('System installation - creates Start Menu shortcuts, file associations, and uninstaller');
  InstallModePage.Add('Portable installation - no shortcuts, no registry entries, no uninstaller; runs from any folder');
  InstallModePage.SelectedValueIndex := 0;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = InstallModePage.ID then
  begin
    IsPortable := (InstallModePage.SelectedValueIndex = 1);
  end;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if (PageID = wpSelectProgramGroup) and IsPortable then
    Result := True;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and IsPortable then
  begin
    SaveStringToFile(ExpandConstant('{app}\portable.marker'), 'portable', False);
  end;
end;

function CreateUninstallRegKey: Boolean;
begin
  Result := not IsPortable;
end;

; ===================================================================
; Tasks - optional shortcuts and associations
; ===================================================================
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Check: not IsPortable
Name: "fileassoc_smdx"; Description: "Associate .smdx files with ScanMaster"; Check: not IsPortable
Name: "fileassoc_smf"; Description: "Associate .smf files with ScanMaster"; Check: not IsPortable

; ===================================================================
; Files
; ===================================================================
[Files]
; --- Launcher + .NET runtime (dist root) ---
Source: "{#DistDir}\ScanMaster.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\ScanMaster.dll"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\ScanMaster.deps.json"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\ScanMaster.runtimeconfig.json"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\*.dll"; DestDir: "{app}"; Components: core; Flags: ignoreversion; Excludes: "ScanMaster.dll"

; --- Main application (app\) ---
; Excludes Supertonic ONNX/styles (handled separately as optional component)
Source: "{#DistDir}\app\*"; DestDir: "{app}\app"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs; Excludes: "speech\supertonic\onnx\*,speech\supertonic\voice_styles\*"

; --- Help files ---
Source: "{#DistDir}\help\*"; DestDir: "{app}\help"; Components: core\help; Flags: ignoreversion recursesubdirs createallsubdirs

; --- Supertonic: native DLLs (always with supertonic) ---
Source: "{#DistDir}\app\speech\supertonic\native\*"; DestDir: "{app}\app\speech\supertonic\native"; Components: supertonic; Flags: ignoreversion

; --- Supertonic: ONNX models ---
Source: "{#DistDir}\app\speech\supertonic\onnx\*"; DestDir: "{app}\app\speech\supertonic\onnx"; Components: supertonic\models; Flags: ignoreversion

; --- Supertonic: Voice styles ---
Source: "{#DistDir}\app\speech\supertonic\voice_styles\*"; DestDir: "{app}\app\speech\supertonic\voice_styles"; Components: supertonic\styles; Flags: ignoreversion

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
Source: "{#DistDir}\tools\dictionaries\pt-BR\*"; DestDir: "{app}\tools\dictionaries\pt-BR"; Components: dictionaries\pt; Flags: ignoreversion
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

; --- PaddleOCR helper script ---
Source: "{#DistDir}\tools\paddleocr\*"; DestDir: "{app}\tools\paddleocr"; Components: paddleocr; Flags: ignoreversion recursesubdirs createallsubdirs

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
Root: HKCR; Subkey: ".smdx"; ValueType: string; ValueData: "ScanMaster.Document"; Flags: uninsdeletevalue; Tasks: fileassoc_smdx
Root: HKCR; Subkey: "ScanMaster.Document"; ValueType: string; ValueData: "ScanMaster Document"; Flags: uninsdeletekey; Tasks: fileassoc_smdx
Root: HKCR; Subkey: "ScanMaster.Document\DefaultIcon"; ValueType: string; ValueData: "{app}\app\ScanMaster.exe,0"; Tasks: fileassoc_smdx
Root: HKCR; Subkey: "ScanMaster.Document\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc_smdx

Root: HKCR; Subkey: ".smf"; ValueType: string; ValueData: "ScanMaster.LegacyDocument"; Flags: uninsdeletevalue; Tasks: fileassoc_smf
Root: HKCR; Subkey: "ScanMaster.LegacyDocument"; ValueType: string; ValueData: "ScanMaster Legacy Document"; Flags: uninsdeletekey; Tasks: fileassoc_smf
Root: HKCR; Subkey: "ScanMaster.LegacyDocument\DefaultIcon"; ValueType: string; ValueData: "{app}\app\ScanMaster.exe,0"; Tasks: fileassoc_smf
Root: HKCR; Subkey: "ScanMaster.LegacyDocument\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc_smf

; ===================================================================
; Run after install
; ===================================================================
[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
