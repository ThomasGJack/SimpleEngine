# L'éditeur

L'éditeur est la fenêtre où tu construis ton jeu : tu poses des objets, tu les règles, tu lances le jeu et tu le compiles. Cette page présente les panneaux, les gestes de tous les jours et les raccourcis.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/studio-meuble.jpg" alt="Un studio meublé, avec un lit, un salon et un bureau" width="760"></p>

*Un studio monté avec les meubles livrés dans le panneau Fichiers.*

## L'écran d'accueil

Sans projet, l'éditeur s'ouvre sur l'écran d'accueil. On y revient par **Fichier > Nouveau projet ou ouvrir…**.

- **Nouveau projet** : un nom, un dossier et un modèle. Il y en a cinq : jeu de plateforme 2D, aventure 3D, jeu de voiture, arène multijoueur, et projet vide. Les quatre premiers sont de petits jeux complets, à lancer puis à modifier.
- **Faire mon premier jeu** : le tutoriel, une visite guidée d'environ 15 minutes, du premier objet au jeu exporté. Si tu l'as quittée, **Reprendre le tutoriel** te ramène à la même étape.
- **Projets récents** : un clic rouvre le projet sur sa scène de départ.
- **Ouvrir un exemple** : l'exemple est copié dans tes projets, l'original reste intact.

Un fichier `.seproj` s'ouvre aussi en le glissant sur l'éditeur.

## Les mots de l'éditeur

Une **scène** est un niveau ou une carte. Elle contient des **entités** : un personnage, un mur, une lampe. Une entité n'est rien toute seule ; ce sont ses **composants** qui lui donnent une position, une image, un poids ou un script. La page [Concepts du moteur](Concepts-du-moteur) va plus loin.

## Les panneaux

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/editeur-projet.jpg" alt="L'éditeur et ses panneaux, ouvert sur un jeu de plateforme" width="760"></p>

| Panneau | Ce qu'on y fait |
|---|---|
| **Objets** | Voir et chercher les entités de la scène, en ajouter, glisser l'une sur l'autre pour les attacher |
| **Scène** | Regarder et déplacer les objets ; le jeu s'y affiche pendant la lecture |
| **Inspecteur** | Régler l'entité sélectionnée |
| **Messages** | Lire les messages du moteur et des scripts, avec le fichier et la ligne des erreurs |
| **Journal IA** | Relire chaque action de l'IA : outil, paramètres, résultat |
| **Fichiers** | Ranger le projet en dossiers, chercher un meuble, un modèle, une image, un son ou un script, et le glisser dans la scène |
| **Code** | Écrire les scripts, avec complétion (Ctrl+Espace), points d'arrêt et tests |
| **Pixel art** | Dessiner des sprites : calques, animation, palette |
| **Éditeur d'UI** | Composer les menus et l'affichage en jeu |
| **Chargement** | Régler l'écran de chargement et voir une attente lente ou une panne |
| **Particules** | Créer un effet, un feu ou une explosion, puis le régler |
| **Alliage** | Empiler vernis, rouille, poussière ou neige sur un matériau |
| **Semis** | Générer une île, un donjon ou un village |
| **Arbres** | Créer un arbre d'une phrase, le régler, le poser ou l'exporter |
| **Pantin** | Animer un personnage |
| **Cinématique** | Placer des caméras, filmer une vidéo, prendre une photo |
| **Instinct** | Entraîner les mini IA des personnages |
| **Réflexion IA** | Suivre le déroulé d'un script, étape par étape |
| **Mods** | Choisir ce que les joueurs pourront modifier |
| **Atelier** | Construire un véhicule pièce par pièce |
| **Git**, **Profileur** | Enregistrer des versions du projet, mesurer le temps de chaque image |

Glisse un onglet pour le déplacer. **Ctrl+Maj+D** sort le panneau actif dans sa propre fenêtre, pratique avec deux écrans. Si tu te perds, **Affichage > Réinitialiser la disposition** remet tout en place.

L'adresse et le jeton qui relient ton IA à l'éditeur sont dans **Paramètres > IA (MCP)…** ; la page [Connecter une IA](Connecter-une-IA) explique quoi en faire.

Tu cherches une commande, une entité ou un fichier ? **Ctrl+K** ouvre la palette : tape quelques lettres, puis Entrée.

## Se déplacer dans la vue

La vue passe en 3D dès que la scène contient une caméra 3D ou un modèle.

| En 3D | Effet |
|---|---|
| Clic droit maintenu | Regarder autour de soi |
| Clic droit maintenu + **Z Q S D** (W A S D sur un clavier QWERTY) | Avancer, reculer, aller de côté, comme dans un jeu |
| Clic droit maintenu + **E** / **A** (E / Q en QWERTY) | Monter, descendre |
| Clic droit maintenu + **Maj**, ou + molette | Aller plus vite, régler la vitesse |
| Glisser dans le vide | Tourner autour de ce que montre la souris |
| Clic milieu, **Espace** + glisser, ou Maj + clic droit | Faire glisser la vue |

| En 2D | Effet |
|---|---|
| Clic droit, clic milieu, ou **Espace** + glisser | Faire glisser la vue |

| En 2D et en 3D | Effet |
|---|---|
| Molette | Zoomer vers la souris |
| **Flèches**, sans objet choisi et la souris sur la vue | Se déplacer |
| Double-clic sur un objet, ou **F** | Aller à l'objet choisi (toute la scène si rien n'est choisi) |
| **Maj+F** | Voir toute la scène |

Les boutons en haut à droite de la vue font la même chose : la main fait glisser la vue, **+** et **−** zooment, le cadre montre toute la scène. En 3D, clique sur un des axes X, Y ou Z pour regarder de face, de côté ou du dessus, ou fais glisser la boule pour tourner.

Au pavé tactile : deux doigts vers le haut ou le bas pour zoomer, vers le côté pour glisser, pincer pour zoomer.

Pendant la lecture, la vue montre l'image de la caméra du jeu.

### L'éditeur n'est pas fluide ?

Dans la barre d'outils, le bouton **Qualité de l'image** (des curseurs, à droite de « Jouer ») propose deux choix, de **Faible** à **Ultra** :

- **Vue de la scène** : pour te promener et construire. **Faible** est le plus fluide.
- **Pendant « Jouer »** : pour l'essai, seul ou à plusieurs.

Le choix reste sur ton ordinateur : le jeu exporté garde sa propre qualité. Une scène en 2D n'en dépend pas.

## Construire une scène

1. Dans **Fichiers**, cherche un objet (« chaise », « lampe »…) et glisse-le dans la scène. Il se pose au sol, sur la table ou contre le mur que tu vises. **R** le tourne d'un quart de tour avant de le lâcher.
2. Clique sur un objet pour le sélectionner, puis glisse-le. Il reste au sol ; avec **Maj**, il monte et descend.
3. Pour en poser plusieurs, maintiens **Alt** et glisse : une copie apparaît.
4. Sélectionne plusieurs objets avec **Ctrl + clic**, ou trace un cadre autour d'eux (en 3D, **Maj + glisser** à partir d'un endroit vide). Ils se déplacent, se tournent et se règlent ensemble. **Ctrl+G** les regroupe.

Le bouton **Ajouter** du panneau Objets ajoute un carré ou un cube. Le menu **Autres**, à côté, propose le reste : texte, lumière, cuve et étendue d'eau, objet cassable, objet mou, ventilateur, drapeau.
Il propose aussi l'eau qui coule, les éléments porteurs, les appareils électriques et les réservoirs de gaz.

Les objets s'alignent sur une grille de 0,25 m et tournent par pas de 15°. Le menu **Aimant** de la barre d'outils change ces pas ou coupe l'alignement ; **Ctrl** l'inverse le temps d'un geste.

> [!TIP]
> Une IA connectée fait la même chose. Essaie : « construis un studio meublé avec un lit, un salon et un bureau ». Elle utilise `search_assets` et `place_assets`, et **Ctrl+Z** annule son travail comme le tien.

## Ranger les fichiers

Le panneau **Fichiers** montre le projet dossier par dossier. Double-clique sur un dossier pour l'ouvrir ; le chemin en haut (« Projet › images › ennemis ») ramène en arrière. Les meubles et modèles du moteur sont dans le dossier **Prêts à poser**.

- **Nouveau dossier** en crée un là où tu es, pour des images, des sons, des scripts ou des scènes.
- Glisse un fichier ou un dossier sur un autre dossier, ou sur le chemin en haut, pour l'y ranger. Ctrl + clic en choisit plusieurs.
- Clic droit : **Renommer…**, **Déplacer vers**, et **Supprimer le dossier** quand il est vide.
- **Ranger** propose un dossier à chaque fichier : les fichiers en vrac vont avec ceux de leur genre, et un dossier de plus de douze fichiers se découpe par début de nom (`joueur_bleu`, `joueur_rouge` dans `joueur`). Tu vois le résultat avant de dire oui.

Les scènes, les objets prêts à poser et les scripts suivent : un fichier déplacé reste utilisé partout. **Ctrl+Z** remet tout à sa place.

Une recherche ou un genre (**Images**, **Sons**, **Scripts**…) montre tous les fichiers sous le dossier ouvert, sans avoir à les ouvrir un par un.

Quelques fichiers restent où ils sont, parce que le moteur les cherche là : les réglages à la racine (`input.toml`…), les écrans de `ui`, les polices, les traductions et l'intérieur d'une ressource.

Avec une IA : « range mon projet », « mets les sons des ennemis dans un dossier à part ».

## Régler un objet

L'inspecteur montre d'abord le nom de l'objet, puis des sections prêtes à l'emploi selon ce qu'il est : **Matière réelle**, **Casse et corps mous**, **Liquide réel**, **Vent**. Viennent ensuite ses composants. Un nombre se change en glissant ou d'un double-clic, une couleur d'un clic.
D'autres sections apparaissent selon l'objet : **Chaleur et feu**, **Électricité**, **Gaz**, **Structure porteuse**, et **Ciel et météo** ou **Saisons** sur l'environnement.

Le composant **Réglages du jeu** (`Data`) contient les réglages propres à ton jeu, comme la vitesse ou les points de vie. Les composants sans formulaire se modifient en JSON, un format texte, puis se valident avec **Appliquer**.

- **Ajouter un script** crée un script de départ et l'ouvre dans l'onglet Code.
- **+ Ajouter un composant** ouvre une liste où tu peux chercher par nom.
- **En faire un objet prêt à poser** réunit l'objet et ce qui y est attaché dans un seul fichier. Voir [Objets prêts à poser](Objets-prets-a-poser).

Voici un cube posé sur le sol, tel qu'il est écrit dans la scène. Il tombe s'il est en l'air, grâce à `RigidBody3d`, et se cogne grâce à `Collider3d` :

```json
{
  "components": {
    "Name": "caisse",
    "Transform3d": { "translation": [0, 0.5, 0] },
    "Model3d": { "model": "@cube" },
    "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
    "RigidBody3d": { "kind": "dynamic" }
  }
}
```

## Lancer le jeu

**Jouer** (F5) lance le jeu dans la vue. Quand la souris est dessus, le clavier commande le jeu ; F5 l'arrête. **Pause** fige la partie et **Avancer d'un pas** avance d'un seul pas de 50 ms. **Arrêter** remet la scène exactement comme avant : rien de ce qui se passe pendant la partie n'abîme ton travail.

### Le jeu sur un écran, l'éditeur sur l'autre

Le bouton avec deux écrans, à côté de « Jouer », choisit où le jeu s'affiche :

- **Dans la scène** : la vue devient le jeu, comme d'habitude ;
- **À côté de la scène** : le jeu a son panneau **Jeu**, la scène reste visible et modifiable ;
- **Dans sa fenêtre** : le jeu s'ouvre sur ton deuxième écran si tu en as un. **F11** le met en plein écran, et fermer la fenêtre arrête la partie. Sa place est retenue pour la fois suivante.

Ce choix est gardé sur ton ordinateur. Le clavier va à la fenêtre ou au panneau où tu as cliqué. Un jeu qui vise à la souris la prend quand tu cliques dans sa fenêtre.

### Changer le jeu pendant qu'il tourne

Pendant la partie, déplace un objet, change un réglage dans l'inspecteur, ajoute ou supprime quelque chose : le jeu suit aussitôt. Un objet que tu tiens à la souris n'est plus soumis à la gravité ; il repart de là où tu le lâches.

À l'arrêt, la scène redevient celle d'avant, puis l'éditeur te montre la liste de **tes** changements. Coche ceux qui te plaisent et clique sur **Garder**, ou sur **Tout abandonner**. Ce que le jeu a bougé tout seul n'est jamais gardé. Un Ctrl+Z annule d'un coup ce que tu as gardé. Les changements faits par une IA sont dans la liste, mais pas cochés.

Un jeu qui tourne sa caméra à la souris (`capture_mouse`, voir [Commandes et manettes](Commandes-et-manettes)) la prend dès le lancement : elle est cachée et reste dans la vue. **Maj+²**, la touche à gauche du 1, te la rend sans arrêter la partie ; un clic dans le jeu la lui redonne. Un menu ouvert, une pause ou une autre fenêtre la rendent aussi. Un jeu qui se joue au curseur garde son curseur.

### Prendre une capture d'écran

Clique sur l'appareil photo, en haut à droite de la vue, ou appuie sur **F12**. L'image est celle de la scène, sans la grille, les poignées ni les panneaux. Pendant une partie, c'est celle du jeu avec son interface : le jeu continue, et F12 marche même quand il tient la souris.

Un aperçu s'affiche avec **Ouvrir le dossier** et **Copier l'image**. Les captures sont datées et rangées dans le dossier `captures/` du projet. Elles n'entrent pas dans le jeu exporté.

Le même appareil photo dans la barre d'outils règle la taille (celle de la vue, 1080p ou 4K), garde les panneaux si tu veux montrer l'éditeur, et change le raccourci. Pendant une partie très lourde, l'image 4K est calculée plus petite puis agrandie, pour que le jeu ne se fige pas ; l'aperçu le dit. Pour une vraie 4K dans tous les cas, coche « Toujours calculer tous les pixels » : la partie se fige alors un court instant.

### Jouer à plusieurs

Quand le projet a une section `[multiplayer]`, la barre d'outils affiche **Jouer à plusieurs**. L'éditeur enregistre la scène, lance un serveur sur ton ordinateur et ouvre deux fenêtres de jeu reliées à lui. **Arrêter la partie** ferme le tout.

Ton jeu se joue seul ? Ouvre sa scène, puis choisis **Fichier > Rendre jouable à plusieurs**, ou demande-le à l'IA (outil `make_multiplayer`). L'éditeur crée :

- une copie de la scène pour le serveur (`…-en-ligne.sescene`), avec le décor ;
- `serveur.seserver`, avec la taille, la vitesse et le saut de ton héros ;
- `resources/partie/server/main.luau`, les règles : score, objets à ramasser, retour au départ après une chute.

Le jeu en solo ne change pas, et Ctrl+Z annule tout. Les scripts de la scène ne tournent pas en ligne, car le serveur décide de tout : ce qu'ils faisaient (ennemis, portes, victoire) se réécrit dans les règles. La console donne leur liste.

## Compiler et mettre en ligne

| Bouton | Résultat |
|---|---|
| **Exporter → Jeu pour ordinateur** (Ctrl+B) | Le jeu pour ordinateur, sans l'éditeur, dans `dist/` |
| **Exporter → Jeu pour navigateur** | La version navigateur, dans `dist/web` |
| **Exporter → Jeu pour Android** | Un fichier `.apk` pour téléphone et tablette, dans `dist/android` |
| **Déployer** | Met en ligne le serveur d'un jeu multijoueur |

La suite est dans [Publier et vendre son jeu](Publier-et-vendre-son-jeu) et [Déployer un serveur](Deployer-un-serveur).

## Ne rien perdre

**Ctrl+Z** annule tes actions et celles de l'IA. L'éditeur garde une sauvegarde automatique toutes les 2 minutes ; après un plantage, il propose de la restaurer. Il demande aussi confirmation avant de quitter une scène modifiée.

## Aider à corriger l'éditeur

**Paramètres > Rapports et statistiques…** propose deux choix séparés, refusés tant que tu n'as rien coché :

- **Plantages et journaux** : si l'éditeur se ferme tout seul, l'erreur, l'endroit du code du moteur, ta carte graphique et les dernières fonctions utilisées partent au lancement suivant ;
- **Statistiques d'usage** : fonctions utilisées, durée, images par seconde et matériel, à la fermeture.

La fenêtre montre le contenu exact avant l'envoi. Ton projet, tes scripts, tes échanges avec l'IA, tes mots de passe et tes clés ne partent jamais ; les chemins, ton nom et ceux de tes projets sont effacés. Tout est gardé 90 jours, et **Effacer mes données** retire tout plus tôt. Une IA branchée peut lire ces choix, pas les changer.

Les envois vont sur le serveur de SimpleEngine, `se.simplegames.fr`, qui ne note pas ton adresse IP. Tant que tu n'as pas dit oui, rien ne part.

## Raccourcis essentiels

| Raccourci | Action |
|---|---|
| F1 | Tous les raccourcis |
| Ctrl+K | Palette de commandes |
| Ctrl+S | Enregistrer la scène |
| Ctrl+Z / Ctrl+Y | Annuler / rétablir |
| F5 / Maj+F5 | Lancer / arrêter |
| F12 | Prendre une capture d'écran |
| Maj+² (la touche à gauche du 1) | Reprendre la souris au jeu, ou la lui rendre |
| A, Z, E, R (clavier AZERTY) | Outils Sélection, Déplacer, Tourner, Échelle |
| Q, W, E, R (clavier QWERTY) | Les mêmes outils |
| Flèches | Déplacer, tourner ou redimensionner petit à petit |
| Ctrl+A / Échap | Tout sélectionner / désélectionner |
| Ctrl+D / Suppr | Dupliquer / supprimer la sélection |
| Ctrl+G / Ctrl+Maj+G | Grouper / dégrouper |
| Fin | Poser la sélection sur ce qui se trouve dessous |

## Ouvrir un projet plus ancien

Un ancien projet s'ouvre et se joue sans rien faire. L'éditeur signale ce qu'il peut moderniser. **Fichier > Mettre à jour le projet…** montre chaque changement avant de l'écrire et garde les originaux, pour revenir en arrière. La règle complète est dans [Compatibilité dans le temps](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/compatibilite.md).

**Suite :** [Créer son jeu de zéro](Creer-son-jeu-de-zero) · [Connecter une IA](Connecter-une-IA) · [Rendu 2D et 3D](Rendu-2D-et-3D)
