# Modèles signalés par les utilisateurs de Lueur, les plus fréquents d'abord : les prochains pilotes à écrire.
#   scripts\appareils.ps1          liste lisible
#   scripts\appareils.ps1 -Json    tout le détail (zones, LED, modes)
param([switch]$Json, [string]$Serveur = 'legeones-vps')
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$format = if ($Json) { 'json' } else { '' }
& "$env:SystemRoot\System32\OpenSSH\ssh.exe" $Serveur "docker exec `$(docker ps -q --filter label=com.docker.compose.service=collecte) python -I /app/serveur.py liste $format"
exit $LASTEXITCODE
