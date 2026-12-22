# L'éditeur

L'éditeur de SimpleEngine (programme `editor`) est fait avec `egui`, dans le thème **Forge** : sombre, accent orange, panneaux arrondis détachables.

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
