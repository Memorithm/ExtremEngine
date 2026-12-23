[Setup]
AppId={{49C26ED3-37E1-4196-8707-6263FC290473}
AppName=Extrem Studio
AppVersion={#StudioVersion}
AppPublisher=Memorithm
AppPublisherURL=https://github.com/Memorithm/ExtremEngine
DefaultDirName={localappdata}\Programs\Extrem Studio
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\studio.exe
OutputBaseFilename=ExtremStudio-Setup-x64
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Files]
Source: "{#StudioDir}\studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StudioDir}\FONT-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ProjectDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ProjectDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ProjectDir}\crates\extrem_engine\forge\atelier_objet.py"; DestDir: "{app}\forge"; Flags: ignoreversion
Source: "{#ProjectDir}\crates\extrem_engine\forge\LICENSE-GPL-3.0.txt"; DestDir: "{app}\forge"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Extrem Studio"; Filename: "{app}\studio.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\studio.exe"; Description: "{cm:LaunchProgram,Extrem Studio}"; Flags: nowait postinstall skipifsilent unchecked
