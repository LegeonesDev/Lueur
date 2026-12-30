# Versions

Chaque version publiée a sa section : `scripts/publier.ps1` en tire les notes affichées dans Lueur et sur le site.

## 0.7.0

- DPI de la souris G502 X Plus par profil. Ton DPI d'origine revient quand le profil change ou quand Lueur se ferme.
- À l'essai, désactivé au départ : les lumières des appareils compatibles avec l'éclairage dynamique de Windows, toutes marques, sans OpenRGB (Appareils).

## 0.6.0

- Lueur existe en anglais. Il suit Windows, ou ton choix dans Réglages.
- Le flux d'air donne des conseils : ventilateur à contre-sens, entrée ou sortie manquante, pression déséquilibrée, avec un bouton quand un écart suffit.
- Le code de Lueur est public, sur GitHub.

## 0.5.0

- Mode Cible : tu choisis la température du liquide et de la carte graphique, Lueur cherche la vitesse la plus basse qui la tient.
- Calibrage des ventilateurs : vitesse réelle de chacun, et plages bruyantes à éviter.
- Suivi de l'encrassement : Lueur prévient si le PC chauffe plus qu'avant à effort égal, ou si un ventilateur ralentit.
- La fenêtre se rouvre là où tu l'as laissée, sur le bon écran.

## 0.4.0

- Alertes Windows si la pompe ou un ventilateur s'arrête, si le liquide chauffe trop ou si le H115i ne répond plus.
- Batterie de la souris visible dans la fenêtre et au survol de l'icône, avec un avis quand elle baisse.
- Historique des températures sur 24 heures et 30 jours, gardé quand Lueur se ferme.
- Un profil différent par jeu ou par logiciel, et des profils à heures fixes.
- Commande `lueur --profil` pour un Stream Deck ou un script.

## 0.3.0

- Autres marques : Lueur peut piloter les appareils qu'il ne connaît pas en passant par OpenRGB (Appareils, désactivé au départ).
- Si tu l'acceptes, Lueur signale ces modèles pour qu'ils soient gérés directement dans une prochaine version. Tout ce qui part est affiché.

## 0.2.0

- Installeur, et mises à jour depuis Lueur (Réglages).
- Profil automatique pendant un jeu, extinction quand le PC est verrouillé ou inactif, raccourcis clavier.
- Courbe de ventilation personnalisée, historique des températures, température du processeur.
- Lueur ne se ferme plus tout seul, et tient un journal.

## 0.1.0

- Éclairage, profils, disposition, refroidissement et flux d'air. Version non publiée.
