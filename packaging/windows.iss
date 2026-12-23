[Setup]
AppId=io.github.syl20bnr.GachaScribe
AppName=GachaScribe
AppVersion={#AppVersion}
AppPublisher=Sylvain Benner
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
DefaultDirName={autopf}\GachaScribe
DisableProgramGroupPage=yes
SetupIconFile=..\assets\brand\gachascribe.ico
UninstallDisplayName=GachaScribe
UninstallDisplayIcon={app}\gachascribe.exe
OutputDir=..\dist
OutputBaseFilename=GachaScribe-windows-x86_64-setup
#ifdef SignGachaScribe
SignTool=GachaScribeSigner
SignedUninstaller=yes
#define Programs "ignoreversion sign"
#else
#define Programs "ignoreversion"
#endif

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\dist\GachaScribe\*.exe"; DestDir: "{app}"; Flags: {#Programs}
Source: "..\dist\GachaScribe\web\*"; DestDir: "{app}\web"; Flags: ignoreversion
Source: "..\dist\GachaScribe\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\GachaScribe"; Filename: "{app}\gachascribe.exe"

[Run]
Filename: "{app}\gachascribe.exe"; Description: "{cm:LaunchProgram,GachaScribe}"; Flags: nowait postinstall skipifsilent
