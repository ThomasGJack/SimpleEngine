# Tutoriel : aventure 3D

Un personnage animé explore une île, pousse des caisses et ramasse des cristaux. Tu vas apprendre à te déplacer dans une scène 3D, à la modifier et à régler la caméra.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/crates/starter/templates/collecte-3d/apercu.png" alt="Le modèle Aventure 3D : le héros, des plateformes, des caisses et des cristaux" width="480"></p>

## 1. Créer et jouer

1. Sur l'écran d'accueil, clique sur **Nouveau jeu**, choisis **Aventure 3D**, puis clique sur **Créer le projet**.
2. Clique sur **Jouer** et place la souris sur la vue. Il y a huit cristaux à ramasser.
3. **Arrêter** te ramène à l'édition.

| Clavier | Manette | Effet |
|---|---|---|
| Flèches ou ZQSD | Croix ou stick gauche | Marcher |
| Espace | A | Sauter |
| R | Start | Recommencer |

## 2. Se déplacer dans la vue

| Souris | Effet |
|---|---|
| Clic droit maintenu + Z, Q, S, D | Se promener dans la scène, comme dans un jeu |
| Glisser dans le vide | Tourner autour de ce que montre la souris |
| Glisser avec le clic milieu, ou Espace + glisser | Faire glisser la vue |
| Molette | Zoomer vers la souris |
| Clic sur un objet | Le sélectionner |
| Glisser l'objet sélectionné | Le déplacer au sol, ou en hauteur avec Maj |

Les outils **Tourner** et **Échelle**, en haut, changent l'effet du glissement. **F** ou un double-clic va à l'objet choisi, **Maj+F** montre toute la scène.

En 3D, chaque position a trois nombres : X va vers la droite, Y vers le haut, et Z vers toi.

## 3. Ajouter une plateforme

1. Clique sur **plateforme 2**, puis **Ctrl+D**.
2. Fais glisser la copie, puis monte-la avec **Maj** + glisser.
3. Dans **Modèle 3D**, clique sur la couleur pour la changer.
4. Duplique un cristal et pose-le dessus.

## 4. Ajouter un objet qui tombe

1. **Ajouter** ajoute un cube.
2. **+ Ajouter un composant**, puis **Solide** (`Collider3d`) : il devient solide.
3. **+ Ajouter un composant**, puis **Poids et chute** (`RigidBody3d`) : il tombe et se pousse.
4. Monte-le de quelques mètres, puis clique sur **Jouer**.

Un composant est un morceau de fiche ajouté à un objet : l'un dit où il est, un autre à quoi il ressemble, un autre comment il réagit aux chocs.

## 5. Régler la caméra

Dans l'onglet **Code**, ouvre `heros.luau`. Cette ligne place la caméra par rapport au héros :

```lua
local CAMERA_OFFSET: { number } = { 0, 6, 10 } -- place de la caméra par rapport au héros
```

`{ 0, 3, 6 }` donne une vue plus proche, `{ 0, 16, 5 }` une vue de dessus. Enregistre et joue.

La vitesse (`speed`) se règle dans **Réglages du jeu** de **heros**, sans ouvrir le script. La hauteur de saut (`jump_height`) est dans **Déplacement du personnage**, avec `motion` : `nervous` obéit tout de suite aux touches, `realistic` donne au héros l'élan et le poids d'une vraie personne.

## 6. Mettre tes propres modèles

Copie un fichier `.glb` (exporté depuis Blender par exemple) dans le dossier `assets/models` du projet, puis écris son chemin dans le réglage **Modèle** de **Modèle 3D** : `models/mon_modele.glb`.

## 7. Exporter

**Ctrl+S**, puis **Exporter → Jeu pour ordinateur**. Le jeu est dans le dossier qu'ouvre **Ouvrir le dossier du jeu**, dans le menu **Fichier**.

Suite : [Jeu de voiture](Tutoriel-jeu-de-voiture), [Arène multijoueur](Tutoriel-arene-multijoueur) ou l'exemple Circuit 3D, dans [Exemples](Exemples).
