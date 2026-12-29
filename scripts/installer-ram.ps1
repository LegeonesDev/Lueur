# Installe l'accès à la RAM et aux ventilateurs de la carte mère : pilote PawnIO signé, assistant dans Program Files et
# deux tâches planifiées qui le lancent sans nouvelle demande. À exécuter en administrateur.
param(
  [string]$Assistant = "$PSScriptRoot\..\target\release\lueur-ram.exe",
  [string]$PawnIO,
  [string]$Utilisateur = "$env:USERDOMAIN\$env:USERNAME",
  [string]$Journal = "$env:TEMP\lueur-ram.log",
  [switch]$Desinstaller
)
$ErrorActionPreference = 'Stop'
$programmes = $env:ProgramW6432 # le vrai dossier, même lancé en 32 bits par le désinstalleur
$dossier = "$programmes\Lueur"
$taches = @{ 'Lueur RAM' = ''; 'Lueur ventilateurs' = '--ventilateurs' }
$empreinte = '1F519A22E47187F70A1379A48CA604981C4FCF694F4E65B734AAA74A9FBA3032' # PawnIO 2.2.0
$adresse = 'https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe'
Start-Transcript $Journal | Out-Null
try {
  # Lueur vient peut-être de se fermer : l'assistant rend alors les ventilateurs au BIOS
  if ($Desinstaller) { Wait-Process lueur-ram -Timeout 8 -ErrorAction SilentlyContinue }
  Get-Process lueur-ram -ErrorAction SilentlyContinue | Stop-Process -Force
  if ($Desinstaller) {
    $taches.Keys | ForEach-Object { Unregister-ScheduledTask -TaskName $_ -Confirm:$false -ErrorAction SilentlyContinue }
    if (Test-Path "$dossier\lueur-ram.exe") { Remove-Item "$dossier\lueur-ram.exe" -Force; Remove-Item $dossier -ErrorAction SilentlyContinue }
    "Assistant retiré. PawnIO se désinstalle depuis les Paramètres de Windows."
    return
  }
  if (-not (Test-Path "$programmes\PawnIO\PawnIOLib.dll")) {
    New-Item -ItemType Directory -Force $dossier | Out-Null
    $copie = "$dossier\PawnIO_setup.exe" # vérifié puis lancé depuis un dossier protégé
    if ($PawnIO) { Copy-Item $PawnIO $copie -Force }
    else { & "$env:SystemRoot\System32\curl.exe" -q --silent --show-error --fail --location --proto '=https' --max-time 120 --output $copie $adresse
      if ($LASTEXITCODE) { throw 'téléchargement de PawnIO impossible' } }
    if ((Get-FileHash $copie -Algorithm SHA256).Hash -ne $empreinte) { Remove-Item $copie; throw 'PawnIO_setup.exe : empreinte inattendue' }
    $p = Start-Process $copie '-install -silent' -Wait -PassThru
    Remove-Item $copie -Force
    "PawnIO : code $($p.ExitCode)"
    if ($p.ExitCode -notin 0, 3010) { throw 'installation de PawnIO échouée' }
  }
  New-Item -ItemType Directory -Force $dossier | Out-Null
  Copy-Item $Assistant "$dossier\lueur-ram.exe" -Force
  $q = New-ScheduledTaskPrincipal -UserId $Utilisateur -LogonType Interactive -RunLevel Highest
  $r = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
  foreach ($t in $taches.Keys) {
    $a = if ($taches[$t]) { New-ScheduledTaskAction -Execute "$dossier\lueur-ram.exe" -Argument $taches[$t] } else { New-ScheduledTaskAction -Execute "$dossier\lueur-ram.exe" }
    Register-ScheduledTask -TaskName $t -Action $a -Principal $q -Settings $r -Force | Out-Null
  }
  $rapport = "$dossier\rapport.txt"
  Start-Process "$dossier\lueur-ram.exe" "--rapport `"$rapport`"" -Wait
  '--- RAM'; Get-Content $rapport -Encoding UTF8
  Start-Process "$dossier\lueur-ram.exe" "--ventilos `"$rapport`"" -Wait
  '--- ventilateurs'; Get-Content $rapport -Encoding UTF8; Remove-Item $rapport
  'INSTALLÉ'
} catch { "ÉCHEC : $_" } finally { Stop-Transcript | Out-Null }
