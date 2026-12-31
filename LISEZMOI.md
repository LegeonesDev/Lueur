# Lueur

[English](README.md) · **[Télécharger](https://lueur.legeones.fr)**

Lueur pilote les lumières RGB **et** le refroidissement d'un PC Windows, dans une seule petite application (Rust + [Slint](https://slint.dev)). Sans compte, sans abonnement, sans mesure d'usage.

![La page Refroidissement](site/public/images/fr-refroidissement.webp)

- **Profils** : lumières, ventilateurs et pompe changent ensemble, depuis la zone de notification, un raccourci, une commande, un horaire, ou quand un jeu démarre.
- **Refroidissement** : courbes prêtes ou à dessiner, ou une température cible que Lueur tient avec la vitesse la plus basse possible.
- **Alertes** si la pompe ou un ventilateur s'arrête, si le liquide chauffe trop, ou si le PC chauffe plus qu'avant à effort égal.
- **Zones du clavier** : une couleur par touche ou par groupe, le reste éteint, et la possibilité de n'allumer que le clavier la nuit.
- **Bilan de partie** : ce qui limite chaque jeu, ce qu'il consomme et les températures, sans ouvrir ni modifier le jeu. Une petite vue peut rester sur un autre écran.
- **Flux d'air** : schéma du boîtier, avec des conseils quand un ventilateur travaille contre les autres.

L'interface est en français ou en anglais, selon Windows ou ton choix dans Réglages.

## Appareils

Lueur ne pilote lui-même que ces modèles exacts :

| Appareil | Quoi |
|---|---|
| Corsair H115i RGB Platinum | lumières, pompe, ventilateurs |
| Corsair Lighting Node CORE | jusqu'à six ventilateurs QL |
| MSI MPG X570 Gaming Pro Carbon WiFi | lumières, ventilateurs du boîtier (SYS_FAN1 à 4) |
| MSI RTX 3080 Gaming X Trio | lumières, température |
| G.Skill Trident Z RGB | lumières, sur plateforme AMD, avec [PawnIO](https://pawnio.eu) |
| Logitech G502 X Plus | lumières, batterie, DPI par profil |
| Keychron V6 Ultra 8K | lumières, une couleur par touche, en USB |

Les lumières de beaucoup d'autres appareils passent par [OpenRGB](https://openrgb.org), en option dans la page Appareils.

## Sécurité

Lueur change la vitesse des ventilateurs et parle aux bus du matériel. Il n'écrit jamais dans la mémoire flash des appareils ni dans le SPD des barrettes, garde les ventilateurs du boîtier à 30 % au moins, met tout au maximum si le liquide atteint 55 °C, et rend les ventilateurs au BIOS quand il se ferme. Le logiciel est fourni **sans aucune garantie** (voir la licence).

## Vie privée

Lueur cherche une mise à jour une fois par jour sur lueur.legeones.fr (désactivable). Si tu l'acceptes, il signale aussi le modèle des appareils pas encore gérés, affichés avant l'envoi. Rien d'autre ne sort du PC. Ni numéro de série, ni nom d'utilisateur, et le site ne garde pas d'adresse IP.

## Compiler et participer

`cargo test`, puis `cargo build --release`, avec Rust pour Windows (MSVC). La suite est dans [docs/developpement.md](docs/developpement.md) et [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

GPL-3.0-or-later. Protocoles repris d'[OpenRGB](https://openrgb.org) et de [liquidctl](https://github.com/liquidctl/liquidctl), un registre de température de LibreHardwareMonitor, et les fichiers `.bin` d'`assets` de PawnIO.Modules 0.2.12 (LGPL-2.1). Sans lien avec les marques citées.
