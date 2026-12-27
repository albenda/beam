#define MyAppName "Beam"
#ifndef MyAppVersion
  #error Pass the version: ISCC /DMyAppVersion=1.2.3
#endif
#define MyAppPublisher "Alon Bendavid"
#define MyAppURL "https://github.com/albenda/beam"
#define MyAppExeName "beam-engine.exe"

[Setup]
AppId={{9F4C2A6E-7B3E-4D18-A9C4-5E2B81D0F210}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL=https://github.com/albenda/beam/issues
AppUpdatesURL=https://github.com/albenda/beam/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
; One button: Install. The other questions have good answers already, and /DIR= still works.
DisableWelcomePage=no
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
OutputDir=..\..\dist
OutputBaseFilename=Beam-Windows-Setup
SetupIconFile=..\..\assets\beam.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern dark hidebevels includetitlebar
WizardBackColor=#131211
WizardImageFile=art\side.png
WizardSmallImageFile=..\..\assets\beam-256.png
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=force

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "hebrew"; MessagesFile: "compiler:Languages\Hebrew.isl"

[Messages]
english.WelcomeLabel1=Beam
english.WelcomeLabel2=Files between your computers, straight over your own network.%n%nNo account. No cloud. Free.
english.FinishedHeadingLabel=Beam is ready
english.FinishedLabel=Open Beam on another computer too, and the two find each other.
english.ClickFinish=
hebrew.WelcomeLabel1=Beam
hebrew.WelcomeLabel2=קבצים בין המחשבים שלכם, ישר ברשת הביתית.%n%nבלי חשבון. בלי ענן. בחינם.
hebrew.FinishedHeadingLabel=Beam מוכנה
hebrew.FinishedLabel=פותחים את Beam גם במחשב השני, והם מוצאים אחד את השני.
hebrew.ClickFinish=

[Files]
Source: "..\..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\ui\*"; DestDir: "{app}\ui"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\assets\*"; DestDir: "{app}\assets"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--open-window"; WorkingDir: "{app}"; IconFilename: "{app}\assets\beam.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--open-window"; WorkingDir: "{app}"; IconFilename: "{app}\assets\beam.ico"

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--open-window"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
