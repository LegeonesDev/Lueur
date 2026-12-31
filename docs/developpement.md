# Développer Lueur

Notes techniques. Pour proposer un changement, voir [CONTRIBUTING.md](../CONTRIBUTING.md).

## Commandes

```
cargo test
cargo build --release      # target/release/lueur.exe
lueur --scan               # liste les appareils (Lueur fermé), sans changer les couleurs
lueur --reduit             # démarre dans la zone de notification
lueur --quitter            # ferme l'instance en cours
lueur --profil "Gaming"    # active un profil ; démarre Lueur s'il est fermé
lueur --lumieres on        # ou off, ou inverser
```

Réglages : `%APPDATA%\Lueur\config.json`. Journal des démarrages, veilles et fermetures : `journal.txt`, à côté.

Lancé depuis un terminal ou un éditeur qui ferme ses programmes avec lui, Lueur se relance à l'extérieur (`system::leave_job`).

## RAM

PawnIO n'accepte que les administrateurs. Un assistant séparé, `lueur-ram.exe`, est donc installé dans `Program Files\Lueur` et lancé par la tâche planifiée « Lueur RAM ». Il ne reçoit que des couleurs. Lueur lui-même reste sans privilège.

```
scripts\installer-ram.ps1   # en administrateur ; télécharge PawnIO si besoin et vérifie son empreinte
scripts\installer-ram.ps1 -Desinstaller
```

Toute modification de `src/bin/lueur-ram.rs`, `src/pawn.rs`, `src/cpu.rs`, `src/superio.rs`, `src/fan_link.rs` ou `src/ram_link.rs` demande de relancer ce script.

## Ventilateurs de la carte mère et flux d'air

`lueur-ram.exe --ventilateurs` (tâche « Lueur ventilateurs ») lit et pilote les prises SYS_FAN1 à 4 du NCT6797D : `src/superio.rs` côté administrateur, `src/case_fans.rs` côté Lueur, `src/fan_link.rs` pour le dialogue. `--ventilos <fichier>` fait un relevé sans rien changer.

- Seulement sur les cartes MSI MS-7B93 et MS-7C37 (`superio::BOARDS`) : ailleurs, une prise pourrait alimenter une pompe.
- Seuls les registres des quatre prises SYS_FAN sont écrits, jamais ceux de PUMP_FAN ni de CPU_FAN.
- 30 % au minimum ; arrêt d'une seule prise à la fois, 15 s au plus (repérage).
- Le BIOS reprend la main dès que Lueur se ferme ou se tait 5 s. Ses réglages sont gardés dans `Program Files\Lueur\ventilateurs.txt` tant qu'une prise est pilotée.
- Essayé sur le matériel le 2026-12-29 : pilotage (57 -> 30 %) et retour au BIOS à la fermeture.
- `CoolingConfig.trims` : écart de ±30 points (radiateur, puis SYS_FAN1 à 4), propre à chaque profil ; voir `cooling::trimmed`.
- Vitesse : le plus exigeant de la carte graphique, du processeur et du liquide (`CoolingConfig::case_duty`). La courbe « Perso » se dessine dans Refroidissement.
- L'assistant annonce sa version (`OK;2`). Un assistant plus ancien reste utilisable, sans température du processeur.
- Processeur : `src/cpu.rs` lit une seule adresse (0x59800) et n'écrit rien.

## Cible, calibrage et suivi

- Mode « Cible » (`cooling::TARGET`, `src/target.rs`) : une boucle par température, liquide -> radiateur, carte graphique -> boîtier. Jamais plus fort que « Performance » à la même température ; au-delà de la cible, `CoolingConfig::case_goal` reprend la main.
- Le radiateur reçoit une courbe plate jusqu'à la cible + 2 °C, puis une montée jusqu'au maximum (`cooling::held`) : si Lueur s'arrête, le H115i refroidit quand même.
- Calibrage (`src/calibrate.rs`) : tous les ventilateurs de 100 à 30 %, deux minutes environ. Refusé pendant un jeu ou si le PC chauffe. Résultat dans `airflow.speeds` ; un ventilateur qui cale reçoit un minimum plus haut.
- `airflow.avoid` : plage bruyante choisie à l'oreille, sautée vers le haut. Prises SYS_FAN seulement, car la courbe du radiateur est exécutée par le H115i.
- Suivi (`src/care.rs`, `suivi.json`) : écarts processeur - liquide, carte graphique - liquide, et liquide - carte graphique au repos. On ne compare que des minutes stables et semblables (charge, watts, pompe, ventilation). Référence : les deux premières semaines, puis les deux dernières. Seuils : 5, 6 et 3 °C, choisis sans recul, à revoir avec de vraies mesures.
- La consommation de la carte graphique vient de NVML (`src/devices/nvml.rs`).

## Automatismes

- `src/auto.rs` : profil activé quand un jeu (reconnu par Windows, par son dossier ou par la liste de l'utilisateur) ou un logiciel de `auto.rules` passe au premier plan, jusqu'à sa fermeture. Le dernier lancé décide.
- Horaires (`auto.slots`), tous les jours ; une fin avant le début tombe le lendemain.
- Les deux passent par `Config::borrow` : les réglages d'avant sont gardés dans `auto.before` (programme) et `auto.night` (horaire), survivent à un redémarrage et reviennent ensuite, sauf si un autre profil a été choisi entre-temps. Un horaire qui commence ou finit pendant un jeu change ce que l'on retrouve après.
- `src/command.rs` : la commande passe par `commande.json` et un signal. Code de sortie 1 si le profil n'existe pas.
- Lumières éteintes quand la session est verrouillée ou inactive (`Engine.away`), sans toucher aux réglages.
- `src/hotkeys.rs` : raccourcis globaux. Ctrl + Alt + lettre ou chiffre est refusé, car c'est AltGr.
- Sauvegarde et import dans Réglages ; l'import garde les anciens réglages dans `config.avant-import.json`.

## Zones du clavier

- `src/keys.rs` : plan des touches dans l'ordre des LED, groupes et modèles. Une touche est désignée par son code de balayage ; les lettres affichées viennent de la langue du clavier dans Windows. `src/keys_ui.rs` : la page « Clavier ».
- `Profile::keys` se range avec l'effet : un profil aux lumières éteintes n'y touche pas.
- Le firmware du Keychron ignore la luminosité par touche. Pour éteindre une touche, `keychron.rs` utilise son mode à deux zones (effet 24) : zone 0, couleur par touche ; zone 1, effet « à la frappe », noir au repos. Les zones et effets d'origine sont lus au départ et rendus à la fermeture. Commandes A8 : 0x0C lit les zones, 0x0D les écrit, 0x0E lit les effets, 0x0F les écrit ; jamais 0x02, qui enregistre.
- Une image avec des touches noires éteint donc vraiment ces touches, quel que soit l'effet.

## Mode provisoire

`Engine::set_timed` pose un refroidissement par-dessus les réglages (`Engine::live`), sans les modifier. Il s'arrête à l'heure dite, ou dès que l'utilisateur choisit un profil, une courbe ou une pompe. Un profil automatique ne l'arrête pas.

## Bilan de partie et petite vue

- `src/usage.rs` : mesures toutes les 2 s, sans droit administrateur. Un seul appel (`NtQuerySystemInformation`, classe 5) donne le temps de processeur, la mémoire et les fils de tous les programmes : **le jeu n'est jamais ouvert**, à cause des anti-triches. Disque : compteurs du volume du jeu (`IOCTL_DISK_PERFORMANCE`), ouvert sans droit de lecture. Carte graphique : NVML, donc NVIDIA seulement.
- `src/play.rs` : une mesure ne compte que si le jeu est au premier plan. Limite de l'instant, dans l'ordre : mémoire ≥ 94 %, carte ≥ 95 %, disque ≥ 90 %, puis fil le plus chargé ≥ 90 % ou processeur ≥ 92 %. Seuils choisis sans recul. Lueur ne mesure pas les images par seconde : il faudrait des droits administrateur.
- Bilans gardés à partir de trois minutes, 40 au plus, dans `parties.json`, aussi écrit toutes les deux minutes pendant la partie.
- Petite vue (`src/play_ui.rs`) : créée d'avance et cachée, puis montrée par Windows sans activation (`WS_EX_NOACTIVATE`, `SWP_NOACTIVATE`). La montrer avec Slint lui donnerait la main et réduirait un jeu en plein écran. Ouverte par un jeu, elle ne se pose jamais sur l'écran principal.

## H115i : réponses décalées

Tous les 2000 échanges environ (une minute avec un effet animé), les réponses se décalent de quatre octets et le contrôle échoue. Elles restent décalées tant qu'on insiste, et se recalent après un court silence : `Hydro::send` attend 20, 60, 150, 300 puis 600 ms.

## Alertes et historique

- `src/alerts.rs` : pompe sous 300 tr/min pendant 10 s, ventilateur arrêté 20 s, H115i muet 2 min, liquide trop chaud. Un ventilateur ne compte que s'il a déjà tourné (`alerts.turning`) et si on lui demande au moins 25 %.
- Une panne prévient une fois, et reste affichée en haut de la fenêtre tant qu'elle dure. Les pannes graves jouent aussi un son, car Windows ne montre pas les notifications pendant un jeu.
- Les pannes graves mettent aussi les lumières au rouge (`Engine::alarm`), par-dessus tout le reste, tant qu'elles durent.
- Batterie de la souris : un avis au niveau choisi (après le jeu en cours), un autre à 10 %.
- `src/history.rs` : 720 cases par durée (5 s, 2 min, 1 h), moyenne et maximum, dans `historique.json`, écrit toutes les 10 min et à la fermeture.

`src/airflow.rs` estime le flux (écoulement potentiel 2D) ; `src/tray.rs` gère l'icône et le panneau rapide.

`cargo build --profile essai` compile plus vite pour les essais.

`scripts\nettoyer.ps1` retire de `target` les compilations des anciennes versions (`publier.ps1` le lance à la fin). Pas `cargo clean` seul : il efface aussi les installeurs.

## Autres marques, avec OpenRGB

- En option (Appareils), désactivé au départ. `src/devices/openrgb.rs` parle à OpenRGB (port 6742) et le lance sans fenêtre s'il est installé et fermé. Il le referme s'il l'a lancé.
- Seulement les appareils qui ont un mode « Direct » sans enregistrement automatique. Rien n'est jamais enregistré dans l'appareil.
- `native()` écarte ce que Lueur pilote lui-même : les deux ne doivent pas écrire en même temps.
- À l'arrêt, ces appareils gardent la dernière image : OpenRGB ne sait pas rendre la main au firmware.
- Essai : `LUEUR_OPENRGB=127.0.0.1:port` et, pour qu'il soit lancé par Lueur, `LUEUR_OPENRGB_EXE=chemin`, avec les appareils virtuels d'OpenRGB (`DebugDevices`).

### Signalement des modèles et nouveaux pilotes

Avec l'accord de l'utilisateur (second interrupteur), `src/share.rs` envoie une fois chaque modèle non géré à `https://lueur.legeones.fr/api/appareils` : nom, marque, type, identifiants USB ou adresse I2C, zones, modes. Jamais de numéro de série ni de nom d'utilisateur, et rien pour les lampes réseau. `site/collecte/serveur.py` les compte dans `~/lueur/donnees` sur le VPS, sans adresse IP. L'adresse est publique : un compte se falsifie, c'est une indication.

Pour couvrir un modèle signalé :

1. `scripts\appareils.ps1` : les modèles, les plus fréquents d'abord (`-Json` pour les zones et les LED).
2. Écrire `src/devices/<modèle>.rs` d'après le contrôleur d'OpenRGB (même licence), limité à ses identifiants exacts, et le déclarer dans `DRIVERS`.
3. Ajouter ses identifiants dans `openrgb::native` : la passerelle le laisse alors au nouveau pilote.
4. Le faire essayer à quelqu'un qui a l'appareil, puis publier.

## Éclairage dynamique et DPI

- `devices/lamparray.rs` suit la norme HID LampArray (page 0x59) : il lit le descripteur de l'appareil, donc les numéros et tailles de rapports peuvent varier d'une marque à l'autre. Les tests utilisent un vrai descripteur, mais aucun vrai appareil n'a encore été essayé : désactivé au départ. L'appareil virtuel de G HUB (046D:4099) est ignoré, car il double la souris.
- `Profile::dpi` suit le dernier profil choisi (`Config::dpi`). La souris le reçoit par HID++ 0x2201, sans toucher à son profil interne. Le DPI de l'utilisateur est gardé dans `souris-dpi.txt` jusqu'à ce qu'il soit rendu.
- Les boutons de la souris ne se changent qu'en écrivant dans sa mémoire permanente : Lueur ne le fait pas.

## Langues

- Le français est dans le code. L'anglais des textes de `ui/app.slint` (les pages) et `ui/widgets.slint` (les composants communs) est dans `lang/en/LC_MESSAGES/lueur.po`, celui du code Rust à côté du français : `t!("…", "…")` ou `pick("…", "…")`.
- Les messages gardés en mémoire (appareils, assistant, calibrage) restent en français et sont traduits à l'affichage par `lang::show`, morceau par morceau. Un test échoue si un morceau n'existe plus dans le code. Le journal reste en français.
- Un nouveau texte de `ui/` s'écrit `@tr("…")`, avec sa ligne dans le fichier `.po` : un test refuse les textes sans traduction et les traductions inutiles.
- Dans l'interface, `Pill { active }` est l'action principale, `chosen` un choix en cours et `Segments` un choix parmi plusieurs. `Bar` et `NumberField` remplacent le curseur de Slint : la valeur se tape, et un écart part du milieu.
- Les notes de version s'écrivent dans `CHANGELOG.md` et `CHANGELOG.en.md`  ; les textes du site sont dans `site/page.html`, sous la forme `[[français||anglais]]`.

## Conseils du flux d'air

`airflow::advice` regarde le sens des ventilateurs, puis la pression estimée. Il ne propose un écart que si Lueur pilote les prises et si toutes sont repérées. C'est une estimation géométrique, pas une mesure de débit.

## Installeur, site et mises à jour

- `installer/lueur.iss` (Inno Setup) : installe dans `%LOCALAPPDATA%\Programs\Lueur`, sans droits administrateur. `lueur-ram.exe` et `installer-ram.ps1` vont dans son dossier `assistant` (bouton « Autoriser l'accès »).
- `src/update.rs` : lit `https://lueur.legeones.fr/version.json` une fois par jour, télécharge l'installeur, vérifie sa signature (`src/signed.rs`), le lance sans fenêtre puis se ferme ; l'installeur relance Lueur, même en cas d'échec.
- La signature Ed25519 couvre la version et le fichier. Clé publique : `assets/publication.pub`. Clé secrète : `%USERPROFILE%\.lueur\publication.cle`, jamais dans le dépôt. **Sans elle, les Lueur déjà installés refusent toute nouvelle version** : elle doit être sauvegardée ailleurs.
- `site/` : voir « Le site » plus bas.
- La licence GPL impose de proposer le code source avec le programme : chaque version est publiée avec son zip.

Publier une version :

1. Changer `version` dans `Cargo.toml`, écrire la section de `CHANGELOG.md`, enregistrer dans git.
2. `scripts\publier.ps1` (avec `-SansEnvoi` pour tout préparer dans `target\version` sans mettre en ligne).

Le script envoie l'installeur et `version.json` sur le VPS, vérifie le téléchargement, pousse sur GitHub, puis fait déployer le site par Coolify.

Essayer une mise à jour sans le site : `LUEUR_SITE=http://127.0.0.1:port` avant de lancer Lueur.

## Le site

Il est déployé par Coolify : projet « Lueur », branche `main` de ce dépôt, dossier `/site`, à partir de `docker-compose.yml`.

- Service `site` : Caddy, et les pages fabriquées pendant la construction de l'image par `construire.py`, à partir de `page.html` et de `public/`.
- Service `collecte` : `collecte/serveur.py`, qui compte les modèles signalés et les votes du sondage. Caddy lui passe `/api/`.
- Hors des images, sur le VPS : `~/lueur/publication` (`version.json` et `telecharger/`) et `~/lueur/donnees` (la base).
- Lueur lit `/version.json`, `/telecharger/` et `/api/appareils` : ces adresses ne doivent pas changer.

Changer une page : modifier `site/`, pousser sur `main`, puis `scripts\deployer-site.ps1` ou le bouton « Redeploy » de Coolify. L'interface de Coolify est privée, donc GitHub ne peut pas le prévenir : un push seul ne déploie rien.

La démonstration de la page reprend les formules de `src/effects.rs` dans `public/lueur.js` : les changer ensemble. Les réponses du sondage sont dans `lueur.js` et `serveur.py`. Les chiffres de Steam sont dans `construire.py` et la phrase qui les commente dans `page.html`.

## Règles à garder

- Modifier un profil (`Config::edit_profile`) ne touche aux réglages en cours que si ce profil est actif.
- `Config.hidden` : éléments non branchés, éteints et absents du plan. Un appareil déconnecté garde ses zones.
- Ne rien enregistrer dans la mémoire flash des appareils (octet 184 de la carte mère, registre 0x3F du GPU, commande 0x02 du Keychron).
- La courbe de ventilation est exécutée par le H115i lui-même ; toute courbe passe par `cooling::sanitize`.
- L'assistant RAM n'écrit qu'aux adresses 0x70-0x77, jamais au SPD (0x30-0x37, 0x50-0x57) ni la valeur 0xAA (enregistrement).
- Les couleurs sont converties pour les LED (`Rgb::to_led`) juste avant l'envoi ; l'aperçu reste en couleurs d'écran.
- `Driver.gain` compense les LED dont une couleur est plus faible (le bleu du H115i) ; l'utilisateur l'ajuste dans Appareils > Couleurs.
- `Focus` (élément mis en évidence, couleur de comparaison) n'est jamais enregistré.
- Un appareil = un fichier dans `src/devices/`, déclaré dans `DRIVERS`.

Licence GPL-3.0-or-later : protocoles repris d'OpenRGB et de liquidctl. Registre de température : LibreHardwareMonitor. `assets/SmbusPIIX4.bin`, `assets/LpcIO.bin` et `assets/AMDFamily17.bin` : PawnIO.Modules 0.2.12, LGPL-2.1.
