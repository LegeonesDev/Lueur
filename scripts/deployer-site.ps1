# Met en ligne le site tel qu'il est sur GitHub (branche main), avec Coolify : projet « Lueur ».
# Le déploiement et son journal se voient dans Coolify, comme avec son bouton « Redeploy ».
param([string]$Serveur = 'legeones-vps')
$ErrorActionPreference = 'Stop'
Get-Content "$PSScriptRoot\deployer-site.php" -Raw | & "$env:SystemRoot\System32\OpenSSH\ssh.exe" $Serveur 'docker exec -i -u www-data coolify php'
if ($LASTEXITCODE) { throw 'déploiement du site : échec' }
