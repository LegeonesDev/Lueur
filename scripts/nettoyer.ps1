# Retire de target les vieilles compilations de Lueur : à chaque changement de version, cargo repart de zéro et abandonne les anciens fichiers.
#   scripts\nettoyer.ps1         garde les bibliothèques compilées ; au-delà du plafond, retire toute la compilation
#   scripts\nettoyer.ps1 -Tout   retire toute la compilation
# Les installeurs de target\publication, target\version et target\pages restent. Ne pas lancer « cargo clean » seul : il efface tout target.
param([switch]$Tout, [double]$PlafondGo = 8)
$ErrorActionPreference = 'Stop'
$cible = "$(Split-Path $PSScriptRoot)\target"
if (-not (Test-Path $cible)) { return }
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
$compilations = 'debug', 'essai', 'release', 'publication\release' | ForEach-Object { "$cible\$_" }
function Measure-Compilation {
  $total = 0
  foreach ($d in $compilations) { if (Test-Path $d) { foreach ($f in ([IO.DirectoryInfo]$d).EnumerateFiles('*', 'AllDirectories')) { $total += $f.Length } } }
  $total / 1GB
}
$avant = Measure-Compilation
if (-not $Tout) {
  Push-Location (Split-Path $PSScriptRoot)
  $ErrorActionPreference = 'Continue'
  foreach ($o in @('--profile', 'dev'), @('--profile', 'essai'), @('--release'), @('--release', '--target-dir', "$cible\publication")) {
    & $cargo clean -q -p lueur @o
    if ($LASTEXITCODE) { Write-Warning "cargo clean $o : échec ($LASTEXITCODE)" }
  }
  $ErrorActionPreference = 'Stop'
  Pop-Location
}
if ($Tout -or (Measure-Compilation) -gt $PlafondGo) {
  foreach ($d in $compilations) { if (Test-Path $d) { Remove-Item -LiteralPath $d -Recurse -Force } }
}
Write-Host ('Compilation : {0:N1} Go avant, {1:N1} Go après' -f $avant, (Measure-Compilation))
