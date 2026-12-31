# Versions

Chaque version publiée a sa section : `scripts/publier.ps1` en tire les notes affichées dans Lueur et sur le site.

## 0.10.0

- Parties : après chaque jeu, un bilan dit ce qui le limite (carte graphique, processeur, mémoire ou disque), ce qui est le plus chargé, les températures, et comment gagner des images. Il se compare à tes parties d'avant.
- Petite vue à garder sur un autre écran : températures, charge, mémoire et profil. Elle grandit avec sa fenêtre, et ne prend jamais la main au jeu. Elle peut s'ouvrir et se fermer avec lui (Réglages).
- Corrigé : avec un effet animé, les lumières du H115i se coupaient un instant, environ une fois par minute.

## 0.9.0

- Clavier : une couleur par touche ou par groupe (lettres, chiffres, F1 à F12, flèches…), les autres vraiment éteintes. Trois modèles prêts : Code, Nuit et Jeu. Avec le Keychron V6 Ultra.
- « N'allumer que le clavier » éteint le reste du PC, pour travailler la nuit. Tout se garde dans un profil.
- « Silence 1 h » et « À fond 15 min » depuis l'icône ou Refroidissement, puis retour automatique à tes réglages.
- Si la pompe s'arrête ou si le liquide surchauffe, toutes les lumières passent au rouge, même éteintes. Ça se coupe dans Réglages.

## 0.8.1

- Effets : plus de petite barre de défilement avec deux couleurs.
- Le site a changé : un PC à essayer sur la page, chaque fonction expliquée, et un sondage pour choisir les prochains appareils gérés.

## 0.8.0

- Interface revue : icônes, choix groupés, pages rangées autrement et mieux remplies.
- Un réglage modifié se garde dans son profil, ou s'annule, depuis n'importe quelle page.
- Un clic sur un profil l'active. Il se crée et se duplique aussi en un clic, et montre ses couleurs.
- Les profils automatiques (jeux, logiciels, horaires) sont dans Profils. Un programme se choisit avec « Parcourir… ».
- Chaque valeur se tape au clavier : clique sur le nombre. Les couleurs aussi, par exemple #FF8800.
- Disposition : noms affichés, alignement sur les voisins, flèches du clavier, et « Annuler », même après un retour à la disposition d'origine.
- Écarts des ventilateurs : le curseur part du milieu, un double-clic revient à zéro.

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
