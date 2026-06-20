; ScanMaster Inno Setup Installer Script
; Requires Inno Setup 6.2+
;
; Build:  iscc installer\ScanMaster.iss
; Input:  dist\ScanMaster\  (produced by build-release.ps1)
; Output: installer\Output\ScanMasterSetup-2.13.0.exe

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
; Allow non-admin to install to a user directory (portable use)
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

; ---------------------------------------------------------------------------
; Installation types
; ---------------------------------------------------------------------------
[Types]
Name: "full"; Description: "Full installation (all components)"
Name: "standard"; Description: "Standard installation (core + OCR + speech dictionaries)"
Name: "compact"; Description: "Compact installation (core application only)"
Name: "custom"; Description: "Custom installation"; Flags: iscustom

; ---------------------------------------------------------------------------
; Components -user picks what to install via checkboxes
; ---------------------------------------------------------------------------
[Components]
; Core application (always installed)
Name: "core"; Description: "ScanMaster Application (required)"; Types: full standard compact custom; Flags: fixed
Name: "core\help"; Description: "Help Files"; Types: full standard compact custom; Flags: fixed

; Supertonic Neural TTS
Name: "supertonic"; Description: "Supertonic Neural TTS -offline neural voices (~394 MB)"; Types: full
Name: "supertonic\models"; Description: "ONNX voice models (duration predictor, text encoder, vocoder)"; Types: full; Flags: fixed
Name: "supertonic\styles"; Description: "Voice styles (5 female + 5 male)"; Types: full; Flags: fixed

; Tesseract OCR
Name: "tesseract"; Description: "Tesseract OCR Engine (~228 MB)"; Types: full standard
Name: "tesseract\eng"; Description: "English language pack (required)"; Types: full standard; Flags: fixed

; ffmpeg for audio export
Name: "ffmpeg"; Description: "ffmpeg -audio export to MP3, M4A, M4B, FLAC, OGG (~195 MB)"; Types: full

; Pandoc for DOC/ODT import
Name: "pandoc"; Description: "Pandoc -DOC and ODT document import"; Types: full standard

; Spell check dictionaries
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

; WordNet
Name: "wordnet"; Description: "WordNet -offline word definitions for spell check (~53 MB)"; Types: full standard

; LanguageTool + JRE
Name: "languagetool"; Description: "LanguageTool + JRE -offline grammar checking (~511 MB)"; Types: full
Name: "languagetool\engine"; Description: "LanguageTool server"; Types: full; Flags: fixed
Name: "languagetool\jre"; Description: "Bundled Java Runtime (Temurin 17)"; Types: full; Flags: fixed

; ---------------------------------------------------------------------------
; Custom wizard page: System vs Portable install
; ---------------------------------------------------------------------------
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
  InstallModePage.Add('System installation -creates Start Menu shortcuts, file associations, and uninstaller');
  InstallModePage.Add('Portable installation -no shortcuts, no registry entries, no uninstaller; runs from any folder');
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
  { Skip the program group page for portable installs }
  if (PageID = wpSelectProgramGroup) and IsPortable then
    Result := True;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  { For portable installs, create a marker file so the app knows it's portable }
  if (CurStep = ssPostInstall) and IsPortable then
  begin
    SaveStringToFile(ExpandConstant('{app}\portable.marker'), 'portable', False);
  end;
end;

function CreateUninstallRegKey: Boolean;
begin
  { Skip uninstall registry for portable installs }
  Result := not IsPortable;
end;

; ---------------------------------------------------------------------------
; Tasks -optional shortcuts and associations
; ---------------------------------------------------------------------------
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Check: not IsPortable
Name: "fileassoc_smdx"; Description: "Associate .smdx files with ScanMaster"; Check: not IsPortable
Name: "fileassoc_smf"; Description: "Associate .smf files with ScanMaster"; Check: not IsPortable

; ---------------------------------------------------------------------------
; Files
; ---------------------------------------------------------------------------
[Files]
; --- Launcher + .NET runtime (dist root) ---
Source: "{#DistDir}\ScanMaster.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\ScanMaster.dll"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\ScanMaster.deps.json"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\ScanMaster.runtimeconfig.json"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "{#DistDir}\*.dll"; DestDir: "{app}"; Components: core; Flags: ignoreversion; Excludes: "ScanMaster.dll"

; --- Main application (app\) ---
Source: "{#DistDir}\app\*"; DestDir: "{app}\app"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs; Excludes: "speech\supertonic\onnx\*,speech\supertonic\voice_styles\*"

; --- Help files ---
Source: "{#DistDir}\help\*"; DestDir: "{app}\help"; Components: core\help; Flags: ignoreversion recursesubdirs createallsubdirs

; --- Supertonic: native DLLs (always included with supertonic) ---
Source: "{#DistDir}\app\speech\supertonic\native\*"; DestDir: "{app}\app\speech\supertonic\native"; Components: supertonic; Flags: ignoreversion

; --- Supertonic: ONNX models ---
Source: "{#DistDir}\app\speech\supertonic\onnx\*"; DestDir: "{app}\app\speech\supertonic\onnx"; Components: supertonic\models; Flags: ignoreversion

; --- Supertonic: Voice styles ---
Source: "{#DistDir}\app\speech\supertonic\voice_styles\*"; DestDir: "{app}\app\speech\supertonic\voice_styles"; Components: supertonic\styles; Flags: ignoreversion

; --- Tesseract OCR ---
Source: "{#DistDir}\tools\tesseract\tesseract.exe"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\*.dll"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\*.exe"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion; Excludes: "tesseract.exe"
Source: "{#DistDir}\tools\tesseract\*.html"; DestDir: "{app}\tools\tesseract"; Components: tesseract; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\tessdata\configs\*"; DestDir: "{app}\tools\tesseract\tessdata\configs"; Components: tesseract; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#DistDir}\tools\tesseract\tessdata\tessconfigs\*"; DestDir: "{app}\tools\tesseract\tessdata\tessconfigs"; Components: tesseract; Flags: ignoreversion recursesubdirs createallsubdirs
; Tesseract English language pack
Source: "{#DistDir}\tools\tesseract\tessdata\eng.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\eng; Flags: ignoreversion
Source: "{#DistDir}\tools\tesseract\tessdata\osd.traineddata"; DestDir: "{app}\tools\tesseract\tessdata"; Components: tesseract\eng; Flags: ignoreversion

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
Source: "{#DistDir}\tools\paddleocr\*"; DestDir: "{app}\tools\paddleocr"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs

; ---------------------------------------------------------------------------
; Shortcuts (system install only)
; ---------------------------------------------------------------------------
[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Comment: "Launch ScanMaster"; Check: not IsPortable
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"; Check: not IsPortable
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; Comment: "Launch ScanMaster"

; ---------------------------------------------------------------------------
; File associations (system install only)
; ---------------------------------------------------------------------------
[Registry]
; .smdx association
Root: HKCR; Subkey: ".smdx"; ValueType: string; ValueData: "ScanMaster.Document"; Flags: uninsdeletevalue; Tasks: fileassoc_smdx
Root: HKCR; Subkey: "ScanMaster.Document"; ValueType: string; ValueData: "ScanMaster Document"; Flags: uninsdeletekey; Tasks: fileassoc_smdx
Root: HKCR; Subkey: "ScanMaster.Document\DefaultIcon"; ValueType: string; ValueData: "{app}\app\ScanMaster.exe,0"; Tasks: fileassoc_smdx
Root: HKCR; Subkey: "ScanMaster.Document\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc_smdx

; .smf association
Root: HKCR; Subkey: ".smf"; ValueType: string; ValueData: "ScanMaster.LegacyDocument"; Flags: uninsdeletevalue; Tasks: fileassoc_smf
Root: HKCR; Subkey: "ScanMaster.LegacyDocument"; ValueType: string; ValueData: "ScanMaster Legacy Document"; Flags: uninsdeletekey; Tasks: fileassoc_smf
Root: HKCR; Subkey: "ScanMaster.LegacyDocument\DefaultIcon"; ValueType: string; ValueData: "{app}\app\ScanMaster.exe,0"; Tasks: fileassoc_smf
Root: HKCR; Subkey: "ScanMaster.LegacyDocument\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc_smf

; ---------------------------------------------------------------------------
; Run after install
; ---------------------------------------------------------------------------
[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
