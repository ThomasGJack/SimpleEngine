# Tutoriel : aventure 3D

Un personnage animé explore une île, pousse des caisses et ramasse des cristaux. Tu vas apprendre à te déplacer dans une scène 3D, à la modifier et à régler la caméra.

## 1. Créer et jouer

1. Écran d'accueil → **Aventure 3D** → **Créer le projet**.
2. **Jouer**, souris sur la vue. Flèches ou ZQSD : marcher. Espace : sauter. R : recommencer.
3. **Arrêter** pour revenir à l'édition.

## 2. Se déplacer dans la vue

| Souris | Effet |
|---|---|
| Clic droit maintenu | Tourner autour de la scène |
| Clic milieu, ou Maj + clic droit | Déplacer la vue |
| Molette | Zoomer |
| Clic sur un objet | Le sélectionner |
| Glisser l'objet sélectionné | Le déplacer au sol, ou en hauteur avec Maj |

Les outils **Tourner** et **Échelle**, en haut, changent l'effet du glissement. En 3D, X va vers la droite, Y vers le haut, et Z vers toi.

## 3. Ajouter une plateforme

1. Clique sur **plateforme 2**, puis **Ctrl+D**.
2. Fais glisser la copie, puis monte-la avec **Maj** + glisser.
3. Dans **Model3d**, clique sur la couleur pour la changer.
4. Duplique un cristal et pose-le dessus.

## 4. Ajouter un objet qui tombe

1. **Ajouter un objet** ajoute un cube.
2. **+ Ajouter un composant → Collider3d** : il devient solide.
3. **+ Ajouter un composant → RigidBody3d** : il tombe et se pousse.
4. Monte-le de quelques mètres, puis **Jouer**.

## 5. Régler la caméra

Dans l'onglet **Code**, ouvre `heros.luau`. Cette ligne place la caméra par rapport au héros :

```lua
local CAMERA_OFFSET: { number } = { 0, 6, 10 } -- place de la caméra par rapport au héros
```

`{ 0, 3, 6 }` donne une vue plus proche, `{ 0, 16, 5 }` une vue de dessus. Enregistre et joue.

La marche et le saut se règlent dans le composant **Data** de **heros**, sans ouvrir le script.

## 6. Mettre tes propres modèles

Copie un fichier `.glb` (exporté depuis Blender par exemple) dans le dossier `assets/models` du projet, puis écris son chemin dans `model` du composant **Model3d** : `models/mon_modele.glb`.

## 7. Compiler

**Ctrl+S**, puis **Exporter → Jeu pour ordinateur**. Menu **Fichier → Ouvrir le dossier du jeu**.

Pour voir une autre caméra et une voiture, ouvre l'exemple **Circuit 3D**. Suite : [Arène multijoueur](Tutoriel-arene-multijoueur).
