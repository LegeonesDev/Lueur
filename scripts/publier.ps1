# Publie la version de Cargo.toml : tests, compilation, installeur, signature, envoi sur le VPS, déploiement du site, vérification.
#   scripts\publier.ps1 -SansEnvoi   prépare tout dans target\version, sans rien mettre en ligne
#   scripts\publier.ps1              prépare puis met en ligne
# Avant : changer « version » dans Cargo.toml, écrire la section de CHANGELOG.md et de CHANGELOG.en.md, tout enregistrer dans git.
param(
  [switch]$SansEnvoi,
  [string]$Cle = "$env:USERPROFILE\.lueur\publication.cle", # secrète, hors du dépôt : à sauvegarder
  [string]$Serveur = 'legeones-vps',
  [string]$Site = 'https://lueur.legeones.fr'
)
$ErrorActionPreference = 'Stop'
$racine = Split-Path $PSScriptRoot
Set-Location $racine
$env:PATH += ";$env:USERPROFILE\.cargo\bin"
$ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe" # celui de Windows : la clé est dans son agent
$scp = "$env:SystemRoot\System32\OpenSSH\scp.exe"
$curl = "$env:SystemRoot\System32\curl.exe"
$utf8 = New-Object Text.UTF8Encoding $false
function Assert-Ok($quoi) { if ($LASTEXITCODE) { throw "$quoi : échec ($LASTEXITCODE)" } }
function Read-Text($f) { [IO.File]::ReadAllText("$racine\$f") }

# --- vérifications rapides
$version = [regex]::Match((Read-Text 'Cargo.toml'), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'version introuvable dans Cargo.toml' }
function Read-Notes($f) {
  $section = [regex]::Match((Read-Text $f).Replace("`r", ''), "(?ms)^## $([regex]::Escape($version))\b[^\n]*\n(.*?)(?=^## |\z)").Groups[1].Value
  $lignes = @([regex]::Matches($section, '(?m)^- (.+)$') | ForEach-Object { $_.Groups[1].Value.Trim() })
  if (-not $lignes) { throw "$f : pas de section « ## $version » avec des lignes « - »" }
  $lignes
}
$notes = @(Read-Notes 'CHANGELOG.md')
$notesEn = @(Read-Notes 'CHANGELOG.en.md')
if (-not (Test-Path $Cle)) { throw "clé de publication absente ($Cle)" }
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup absent : winget install JRSoftware.InnoSetup --scope user' }
if (-not $SansEnvoi) {
  if (git status --porcelain) { throw 'des changements ne sont pas enregistrés dans git' }
  if (git tag --list "v$version") { throw "la version $version est déjà publiée : change-la dans Cargo.toml" }
}

# --- compilation et tests en même temps ; les chemins du PC ne vont pas dans le programme
Write-Host "Lueur $version : tests et compilation"
$cargo = "$env:USERPROFILE\.cargo"
$options = '-C', 'target-feature=+crt-static', "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$racine=lueur"
$sortie = "$racine\target\publication"
$tests = Start-Job { param($d) Set-Location $d; $ErrorActionPreference = 'Continue'; $r = cargo test 2>&1 | ForEach-Object { "$_" }; if ($LASTEXITCODE) { throw ($r | Select-Object -Last 30 | Out-String) } } -ArgumentList $racine
try {
  $env:CARGO_ENCODED_RUSTFLAGS = $options -join [char]0x1f
  $ErrorActionPreference = 'Continue'
  cargo build --release --target-dir $sortie
  $ErrorActionPreference = 'Stop'
  Assert-Ok 'compilation'
} finally { Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS }
Receive-Job $tests -Wait -AutoRemoveJob
python -I "$racine\site\collecte\essai.py" | Out-Null
Assert-Ok 'essai de la collecte'
node --test "$racine\site\demandes\essais\demandes.test.mjs" | Out-Null
Assert-Ok 'essai des demandes'
python -I "$racine\site\construire.py" "$racine\target\pages"
Assert-Ok 'pages du site'
$exe = "$sortie\release"
$texte = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$exe\lueur.exe") + [IO.File]::ReadAllBytes("$exe\lueur-ram.exe"))
if ($texte.IndexOf("Users\$env:USERNAME", [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw 'le programme contient un chemin de ce PC' }

# --- installeur et signature
& $iscc /Qp "/DVersion=$version" "/DBinaires=$exe" "/O$sortie" "$racine\installer\lueur.iss"
Assert-Ok 'installeur'
$setup = "$sortie\Lueur-Setup-$version.exe"
$signature = cargo run -q --example signature -- signer $Cle $version $setup
Assert-Ok 'signature'

# --- fichiers de la version : le site lit version.json à chaque visite
$dossier = "$racine\target\version"
if (Test-Path $dossier) { Remove-Item $dossier -Recurse -Force }
New-Item -ItemType Directory -Force "$dossier\telecharger" | Out-Null
Copy-Item $setup "$dossier\telecharger"
git archive --format=zip "--prefix=lueur-$version/" -o "$dossier\telecharger\lueur-$version-sources.zip" HEAD
Assert-Ok 'sources'
$taille = (Get-Item $setup).Length
$infos = [ordered]@{ version = $version; size = $taille; signature = $signature; date = (Get-Date).ToString('yyyy-MM-dd'); notes = $notes; notes_en = $notesEn }
[IO.File]::WriteAllText("$dossier\version.json", ($infos | ConvertTo-Json), $utf8)
Write-Host "Prêt : $dossier ($([math]::Round($taille / 1MB, 1)) Mo)"
if ($SansEnvoi) { return }

# --- envoi : l'installeur d'abord, version.json seulement quand il est en place
Write-Host 'Envoi sur le VPS'
& $ssh $Serveur 'rm -rf ~/lueur/envoi && mkdir -p ~/lueur/envoi ~/lueur/publication/telecharger ~/lueur/donnees ~/lueur/demandes'
Assert-Ok 'connexion au VPS'
& $scp -q -r "$dossier\." "${Serveur}:lueur/envoi/"
Assert-Ok 'envoi'
& $ssh $Serveur 'cd ~/lueur && chmod -R a+rX envoi && mv envoi/telecharger/* publication/telecharger/ && mv envoi/version.json publication/ && rm -r envoi'
Assert-Ok 'mise en place'

# --- vérification depuis internet, comme le ferait Lueur
$recu = "$sortie\verification.exe"
& $curl -q --silent --show-error --fail --retry 20 --retry-delay 5 --retry-all-errors --output $recu "$Site/telecharger/Lueur-Setup-$version.exe"
Assert-Ok 'téléchargement de vérification'
if ((Get-FileHash $recu).Hash -ne (Get-FileHash $setup).Hash) { throw 'le fichier en ligne est différent' }
Remove-Item $recu
$enLigne = (& $curl -q --silent --show-error --fail "$Site/version.json" | Out-String | ConvertFrom-Json).version
if ($enLigne -ne $version) { throw "le site annonce la version $enLigne" }
git tag "v$version"
git push -q origin HEAD "v$version"
Assert-Ok 'git push'
Write-Host 'Déploiement du site par Coolify'
& "$PSScriptRoot\deployer-site.ps1" -Serveur $Serveur
# le site se coupe quelques secondes pendant le déploiement
if ((& $curl -q --silent --show-error --fail --retry 20 --retry-delay 3 --retry-all-errors "$Site/en.html" | Out-String) -notlike "*Lueur-Setup-$version.exe*") { throw "la page ne propose pas la version $version" }
# les mêmes fichiers sur GitHub ; un raté ici n'empêche pas les mises à jour, qui viennent du site
$texte = "$sortie\notes.md"
[IO.File]::WriteAllText($texte, ((@($notesEn) + '' + '## En français' + '' + $notes | ForEach-Object { if ($_ -and $_ -notlike '## *') { "- $_" } else { $_ } }) -join "`n"), $utf8)
gh release create "v$version" $setup --repo LegeonesDev/Lueur --verify-tag --title "Lueur $version" --notes-file $texte
if ($LASTEXITCODE) { Write-Warning "Version absente de GitHub : gh release create v$version" }
# un raté du ménage ne change rien à la version déjà en ligne
try { & "$PSScriptRoot\nettoyer.ps1" } catch { Write-Warning "ménage de target : $_" }
Write-Host "Lueur $version est en ligne : $Site"
