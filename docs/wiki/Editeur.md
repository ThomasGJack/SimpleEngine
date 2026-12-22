# L'éditeur

L'éditeur de SimpleEngine (programme `editor`) est fait avec `egui`, dans le thème **Forge** : gris sombre ou clair, accent orange, panneaux arrondis détachables.

## L'écran d'accueil

Sans projet, l'éditeur s'ouvre sur l'écran d'accueil. On y revient par **Fichier → Nouveau projet ou ouvrir…**.

- **Nouveau jeu** : un modèle (jeu de plateforme 2D, aventure 3D, arène multijoueur…), un nom et un dossier. Chaque modèle est jouable dès sa création et ses scripts sont commentés.
- **Faire mon premier jeu** : le tutoriel, pas à pas. S'il est déjà commencé, il reprend où tu en étais.
- **Brancher une IA** : l'adresse et le jeton pour Claude Code, Codex ou LM Studio.
- **Projets récents** : un clic rouvre le projet sur sa scène de départ.
- **Ouvrir un exemple** : l'exemple est copié dans tes projets, l'original reste intact.

Un fichier `.seproj` s'ouvre aussi d'un double-clic dans l'Explorateur, ou en le glissant sur l'éditeur.

## Simple ou complet, sombre ou clair

En haut à droite, **Simple** montre l'essentiel en plus grand : la scène, les objets, leurs réglages, les fichiers, les messages et le code. **Complet** ouvre tous les panneaux et tous les réglages. Le soleil ou la lune change de thème.

**Paramètres → Affichage…** règle aussi la taille de l'interface (utile sur un écran 4K) et coupe les animations. Ces choix restent sur ton ordinateur, ils ne changent pas tes projets.

**Ctrl+K** cherche partout : commandes, objets, panneaux et fichiers.

## Les panneaux

| Panneau | Rôle |
|---|---|
| **Objets** | Les objets de la scène ; clic pour sélectionner (Ctrl ou Maj pour plusieurs), glisser pour attacher un objet à un autre |
| **Scène** | La vue du jeu ; outils sélection, déplacement, rotation, échelle. Un cadre orange l'entoure quand le jeu tourne |
| **Inspecteur** | Les réglages de l'objet choisi, rangés par cartes qui se replient |
| **Messages** | Les logs du moteur et des scripts (avec fichier et ligne des erreurs Luau) |
| **Journal IA** | Chaque action de l'IA : outil, paramètres, résultat |
| **Fichiers** | Les meubles et objets prêts à poser et les fichiers du projet, avec leur image ; glisser dans la scène, double-clic pour ouvrir |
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

## Construire une scène

1. Dans **Fichiers**, cherche un objet (« chaise », « lampe »…) et glisse-le dans la scène. Il se pose au sol, sur la table ou contre le mur que tu vises. **R** le tourne d'un quart de tour avant de le lâcher.
2. Pour en poser plusieurs, maintiens **Alt** et glisse l'objet : une copie apparaît.
3. Sélectionne plusieurs objets avec **Ctrl + clic**, ou en traçant un cadre autour d'eux. Ils se déplacent, se tournent et se règlent ensemble. **Ctrl+G** les regroupe.

Les objets s'alignent sur une grille de 0,25 m. Le menu **Aimant** change le pas ou coupe l'alignement ; **Ctrl** l'inverse le temps d'un geste.

Une IA fait la même chose par MCP : demande-lui par exemple « construis un studio meublé avec un lit, un salon et un bureau ».

## Régler un objet

L'inspecteur affiche d'abord la position, puis les réglages du jeu (composant **Data**) et l'apparence. Les nombres se changent en glissant ou d'un double-clic, les couleurs d'un clic. Chaque réglage garde son nom technique au survol. En affichage complet, **Texte JSON** montre la valeur brute d'un composant.

## Jouer à plusieurs

Ton jeu se joue seul ? Ouvre sa scène, puis **Fichier → Rendre jouable à plusieurs** (ou demande-le à l'IA : outil `make_multiplayer`). L'éditeur crée :

- une copie de la scène pour le serveur (`…-en-ligne.sescene`), avec le décor ;
- `serveur.seserver`, avec la taille, la vitesse et le saut de ton héros ;
- `resources/partie/server/main.luau`, les règles : score, objets à ramasser, retour au départ après une chute.

Le jeu en solo ne change pas, et Ctrl+Z annule tout. Les scripts de la scène ne tournent pas en ligne, car le serveur décide de tout : ce qu'ils faisaient (ennemis, portes, victoire) se réécrit dans les règles. Le panneau Messages donne leur liste.

Un projet avec une section `[multiplayer]` affiche le bouton **Jouer à plusieurs** : l'éditeur enregistre la scène, lance un serveur sur ton ordinateur et ouvre deux fenêtres de jeu reliées à lui. **Arrêter la partie** ferme le tout.

## Raccourcis essentiels

| Raccourci | Action |
|---|---|
| Ctrl+Z / Ctrl+Y | Annuler / refaire (y compris les actions de l'IA) |
| Ctrl+S | Enregistrer la scène |
| Suppr | Supprimer la sélection |
| Ctrl+A | Tout sélectionner |
| Ctrl+D | Dupliquer la sélection |
| Ctrl+G / Ctrl+Maj+G | Grouper / dégrouper |
| Fin | Poser la sélection sur ce qui se trouve dessous |
| F1 | Tous les raccourcis |
| F / Maj+F | Cadrer la scène / la sélection |

## Construire le jeu

Le bouton **Exporter → Jeu pour ordinateur** produit une version distribuable du jeu (archive `.sepak`, option Steam). Voir [Publier et vendre son jeu](Publier-et-vendre-son-jeu).

## Ouvrir un projet d'une version plus ancienne

Un ancien projet s'ouvre et se joue sans rien faire. L'éditeur signale ce qu'il peut moderniser ; **Fichier > Mettre à jour le projet…** montre chaque changement avant de l'écrire et garde les originaux, pour revenir en arrière. La règle complète : [Compatibilité dans le temps](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/compatibilite.md).
