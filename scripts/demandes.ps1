# Demandes envoyées depuis la page « Signaler » de Lueur.
#   scripts\demandes.ps1                liste celles qui sont ouvertes
#   scripts\demandes.ps1 -MotDePasse    nouveau mot de passe pour https://lueur.legeones.fr/demandes et le connecteur de Claude
# Le mot de passe est gardé dans %USERPROFILE%\.lueur ; le VPS n'en a que l'empreinte. Le changer déconnecte Claude et les navigateurs.
param([switch]$MotDePasse, [string]$Serveur = 'legeones-vps')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe"
$service = 'docker ps -q --filter label=com.docker.compose.service=demandes'
if (-not $MotDePasse) {
  & $ssh $Serveur "docker exec `$($service) node serveur.mjs liste"
  exit $LASTEXITCODE
}
# sans 0, 1, i, l ni o, qui se confondent ; 248 = 8 × 31, pour ne favoriser aucun signe
$signes = 'abcdefghjkmnpqrstuvwxyz23456789'
$hasard = [Security.Cryptography.RandomNumberGenerator]::Create()
$octet = New-Object byte[] 1
$mot = ''
while ($mot.Length -lt 23) {
  if ($mot.Length % 6 -eq 5) { $mot += '-'; continue }
  $hasard.GetBytes($octet)
  if ($octet[0] -lt 248) { $mot += $signes[$octet[0] % 31] }
}
$mot | & $ssh $Serveur "docker exec -i `$($service) node serveur.mjs mot-de-passe"
if ($LASTEXITCODE) { throw 'mot de passe inchangé' }
$fichier = "$env:USERPROFILE\.lueur\demandes-mot-de-passe.txt"
New-Item -ItemType Directory -Force (Split-Path $fichier) | Out-Null
[IO.File]::WriteAllText($fichier, $mot)
& $ssh $Serveur "docker restart `$($service)" | Out-Null
if ($LASTEXITCODE) { throw 'mot de passe enregistré, mais le service ne redémarre pas' }
Write-Host "Mot de passe dans $fichier"
