; Installeur de Lueur (Inno Setup 6). Compilé par scripts/publier.ps1, qui donne :
;   /DVersion=0.2.0  /DBinaires=dossier des exe  /O dossier de sortie
; Il s'installe pour l'utilisateur seul, sans droits administrateur : les mises à jour
; se font donc sans demande de Windows. L'accès à la RAM et aux ventilateurs de la carte
; mère s'autorise ensuite dans Lueur (assistant/installer-ram.ps1).

#define Exe "lueur.exe"

[Setup]
AppId={{6D0A5E0B-5C0E-4C1B-9B57-1B7A0C6E4F21}
AppName=Lueur
AppVersion={#Version}
AppPublisher=LegeonesDev
AppPublisherURL=https://lueur.legeones.fr
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Lueur
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; curl est fourni avec Windows depuis cette version
MinVersion=10.0.17134
OutputBaseFilename=Lueur-Setup-{#Version}
SetupIconFile=..\assets\lueur.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName=Lueur
Compression=lzma2/max
SolidCompression=yes
; clair ou sombre, comme Windows
WizardStyle=modern dynamic
WizardSmallImageFile=..\site\public\icone.png
WizardImageFile=bandeau.png
WizardSmallImageFileDynamicDark=..\site\public\icone.png
WizardImageFileDynamicDark=bandeau.png
; Lueur est fermé proprement plus bas, pour rendre les ventilateurs au BIOS
CloseApplications=no

; la langue de Windows, sinon la première
ShowLanguageDialog=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Messages]
SelectTasksLabel2=
ClickFinish=
en.WizardSelectTasks=First settings
en.SelectTasksDesc=You can change them later in Lueur.
en.FinishedHeadingLabel=Lueur is installed
en.FinishedLabel=You will find it in the Start menu and in the notification area, next to the clock.
en.FinishedLabelNoIcons=You will find it in the Start menu and in the notification area, next to the clock.
fr.WizardSelectTasks=Réglages de départ
fr.SelectTasksDesc=Tu pourras les changer plus tard dans Lueur.
fr.FinishedHeadingLabel=Lueur est installé
fr.FinishedLabel=Tu le retrouveras dans le menu Démarrer et dans la zone de notification, à côté de l'heure.
fr.FinishedLabelNoIcons=Tu le retrouveras dans le menu Démarrer et dans la zone de notification, à côté de l'heure.

[CustomMessages]
en.Demarrage=Start Lueur with Windows, in the notification area
en.Bureau=Create a desktop shortcut
en.Lancer=Start Lueur
en.Ouvert=Lueur is still open. Close it (right-click its icon, “Quit”), then try again.
en.Effacer=Also delete your settings and profiles?
en.Pilote=The PawnIO driver, which other programs may use, is removed separately in Windows Settings.
fr.Demarrage=Démarrer Lueur avec Windows, dans la zone de notification
fr.Bureau=Créer un raccourci sur le bureau
fr.Lancer=Lancer Lueur
fr.Ouvert=Lueur est encore ouvert. Ferme-le (clic droit sur son icône, « Quitter »), puis recommence.
fr.Effacer=Supprimer aussi tes réglages et tes profils ?
fr.Pilote=Le pilote PawnIO, qui peut servir à d'autres logiciels, se retire à part dans les Paramètres de Windows.

[Tasks]
Name: "demarrage"; Description: "{cm:Demarrage}"; Check: FirstInstall
Name: "bureau"; Description: "{cm:Bureau}"; Flags: unchecked; Check: FirstInstall

[Files]
Source: "{#Binaires}\lueur-ram.exe"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\scripts\installer-ram.ps1"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}\licences"; DestName: "Lueur.txt"; Flags: ignoreversion
Source: "..\assets\PawnIO.Modules.COPYING"; DestDir: "{app}\licences"; DestName: "PawnIO.Modules.txt"; Flags: ignoreversion
; en dernier : si un autre fichier bloque, le programme en place reste intact
Source: "{#Binaires}\lueur.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Lueur"; Filename: "{app}\{#Exe}"
Name: "{autodesktop}\Lueur"; Filename: "{app}\{#Exe}"; Tasks: bureau

[Registry]
; même valeur que l'interrupteur de Lueur (system::set_autostart) ; une mise à jour n'y touche pas
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Lueur"; ValueData: """{app}\{#Exe}"" --reduit"; Tasks: demarrage

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:Lancer}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; dossiers d'une copie faite à la main avant l'installeur
Type: dirifempty; Name: "{app}\assistant"
Type: dirifempty; Name: "{app}"
Type: filesandordirs; Name: "{localappdata}\Lueur\maj"
Type: dirifempty; Name: "{localappdata}\Lueur"

[Code]
var
  WasInstalled, Installed: Boolean;

function InstalledExe: String;
begin
  Result := ExpandConstant('{localappdata}\Programs\Lueur\{#Exe}');
end;

{ Lancé par Lueur lui-même (src/update.rs) : il faut le relancer à la fin. }
function FromLueur: Boolean;
begin
  Result := ExpandConstant('{param:MAJ|0}') = '1';
end;

function FirstInstall: Boolean;
begin
  Result := not WasInstalled;
end;

{ Demande à Lueur de se fermer et attend qu'il ait fini. }
function StopLueur: Boolean;
var
  I, Code: Integer;
begin
  if CheckForMutexes('Local\Lueur.Instance') and FileExists(InstalledExe) then
    Exec(InstalledExe, '--quitter', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for I := 1 to 100 do
  begin
    if not CheckForMutexes('Local\Lueur.Instance') then Break;
    Sleep(200);
  end;
  Result := not CheckForMutexes('Local\Lueur.Instance');
  { le fichier reste verrouillé un court instant après la fin du programme }
  Sleep(300);
end;

function InitializeSetup: Boolean;
begin
  WasInstalled := FileExists(InstalledExe);
  Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not StopLueur then
    Result := CustomMessage('Ouvert');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then Installed := True;
end;

{ Même si l'installation échoue, Lueur repart : il pilote le refroidissement. }
procedure DeinitializeSetup;
var
  Arg: String;
  Code: Integer;
begin
  if not FromLueur then Exit;
  if Installed then Arg := '--mis-a-jour' else Arg := '--maj-echouee';
  Exec(InstalledExe, Arg, '', SW_SHOWNORMAL, ewNoWait, Code);
end;

function InitializeUninstall: Boolean;
begin
  Result := StopLueur;
  if not Result then
    SuppressibleMsgBox(CustomMessage('Ouvert'), mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
  Helper: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Lueur');
    if FileExists(ExpandConstant('{commonpf64}\Lueur\lueur-ram.exe')) then
    begin
      Helper := ExpandConstant('{app}\assistant\installer-ram.ps1');
      ShellExec('runas', ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
        '-NoProfile -ExecutionPolicy Bypass -File "' + Helper + '" -Desinstaller', '', SW_HIDE, ewWaitUntilTerminated, Code);
    end;
  end;
  if (CurUninstallStep = usPostUninstall) and DirExists(ExpandConstant('{userappdata}\Lueur')) then
    if SuppressibleMsgBox(CustomMessage('Effacer') + #13#10#13#10 + CustomMessage('Pilote'),
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(ExpandConstant('{userappdata}\Lueur'), True, True, True);
end;
