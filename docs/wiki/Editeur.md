# L'éditeur

L'éditeur de SimpleEngine (programme `editor`) est fait avec `egui`, dans le thème **Forge** : sombre, accent orange, panneaux arrondis détachables.

## L'écran d'accueil

Sans projet, l'éditeur s'ouvre sur l'écran d'accueil. On y revient par **Fichier → Nouveau projet ou ouvrir…**.

- **Nouveau projet** : un nom, un dossier et un modèle (jeu de plateforme 2D, aventure 3D, arène multijoueur). Chaque modèle est jouable dès sa création et ses scripts sont commentés.
- **Projets récents** : un clic rouvre le projet sur sa scène de départ.
- **Ouvrir un exemple** : l'exemple est copié dans tes projets, l'original reste intact.

Un fichier `.seproj` s'ouvre aussi d'un double-clic dans l'Explorateur, ou en le glissant sur l'éditeur.

## Les panneaux

| Panneau | Rôle |
|---|---|
| **Hiérarchie** | Les entités de la scène ; clic pour sélectionner, glisser pour réorganiser |
| **Viewport** | La scène ; outils sélection / déplacement / rotation / échelle ; Play, Pause, Step |
| **Inspecteur** | Les composants de l'entité sélectionnée, modifiables |
| **Console** | Les logs du moteur et des scripts (avec fichier et ligne des erreurs Luau) |
| **Journal IA** | Chaque action de l'IA : outil, paramètres, résultat |
| **Assets** | Les fichiers du projet ; double-clic pour ouvrir |
| **Pixel art** | Éditeur de sprites : calques, animation, palette |
| **Cinématique** | Caméras, pistes, rendu vidéo, mode photo |
| **Paramètres → IA** | Adresse et jeton du serveur MCP |

Tous les panneaux s'ancrent où tu veux (glisser l'onglet).

## Scènes 3D

La vue passe en 3D dès que la scène contient une caméra 3D ou un modèle.

| Souris | Effet |
|---|---|
| Clic droit maintenu | Tourner autour de la scène |
| Clic milieu, ou Maj + clic droit | Déplacer la vue |
| Molette | Zoomer |
| Glisser l'objet sélectionné | Le déplacer au sol, ou en hauteur avec Maj |

Pendant la lecture, la vue montre l'image de la caméra du jeu.

## Régler un objet

L'inspecteur affiche d'abord la position, puis les réglages du jeu (composant **Data**) et l'apparence. Les nombres se changent en glissant ou d'un double-clic, les couleurs d'un clic. Les autres composants se modifient en JSON.

## Jouer à plusieurs

Un projet avec une section `[multiplayer]` affiche le bouton **Jouer à plusieurs** : l'éditeur enregistre la scène, lance un serveur sur ton ordinateur et ouvre deux fenêtres de jeu reliées à lui. **Arrêter la partie** ferme le tout.

## Raccourcis essentiels

| Raccourci | Action |
|---|---|
| Ctrl+Z / Ctrl+Y | Annuler / refaire (y compris les actions de l'IA) |
| Ctrl+S | Enregistrer la scène |
| Suppr | Supprimer l'entité sélectionnée |
| F | Cadrer la sélection |

## Construire le jeu

Le bouton **Build** produit une version distribuable du jeu (archive `.sepak`, option Steam). Voir [Publier et vendre son jeu](Publier-et-vendre-son-jeu).

## Ouvrir un projet d'une version plus ancienne

Un ancien projet s'ouvre et se joue sans rien faire. L'éditeur signale ce qu'il peut moderniser ; **Fichier > Mettre à jour le projet…** montre chaque changement avant de l'écrire et garde les originaux, pour revenir en arrière. La règle complète : [Compatibilité dans le temps](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/compatibilite.md).
