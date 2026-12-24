# Tutoriel : jeu de plateforme 2D

Un héros marche, saute, ramasse des pièces et rejoint un drapeau. Tu vas y jouer, puis régler le héros, agrandir le niveau et lui apprendre le double saut.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/crates/starter/templates/plateforme-2d/apercu.png" alt="Le modèle de jeu de plateforme : héros, plateformes, pièces, pics et drapeau" width="480"></p>

## 1. Créer et jouer

1. Sur l'écran d'accueil, clique sur **Nouveau jeu**, choisis **Jeu de plateforme 2D**, puis clique sur **Créer le projet**.
2. Clique sur **Jouer**, puis place la souris sur la vue.
3. **Arrêter** remet la scène comme avant.

| Clavier | Manette | Effet |
|---|---|---|
| Flèches gauche et droite, ou Q et D | Croix ou stick gauche | Marcher |
| Espace, flèche haut ou Z | A | Sauter |
| R | Start | Recommencer |

Prends les huit pièces, évite les pics, puis touche le drapeau. Sans toutes les pièces, il ne se passe rien.

## 2. Régler le héros

1. Clique sur **heros** dans le panneau **Objets**.
2. Dans **Réglages du jeu**, passe **Vitesse** (`speed`) de 7 à 10 et **Saut** (`jump`) de 13 à 16.
3. **Jouer** : il court plus vite et saute plus haut. **Ctrl+Z** annule un réglage qui ne te plaît pas.

Ces réglages sont ceux du composant `Data` : il contient les réglages d'un objet du jeu. Tous les scripts du modèle y lisent les leurs.

## 3. Agrandir le niveau

1. Clique sur une plateforme dans la vue, puis fais **Ctrl+D** : une copie apparaît à côté.
2. Fais glisser la copie où tu veux.
3. Fais la même chose avec une pièce et pose-la au-dessus. Le total en haut à gauche s'adapte tout seul : le script `partie.luau` compte les pièces de la scène.

Pour changer la largeur d'une plateforme, modifie **Taille** dans **Image** et **Demi-taille** dans **Solide** : la première valeur est la taille visible, la seconde la moitié de la taille solide. Le héros s'arrête aux bords du décor, à 13,4 m du centre : cette limite est écrite dans `heros.luau`.

## 4. Comprendre les scripts

Ouvre l'onglet **Code** et choisis un fichier. Chaque script est commenté.

| Script | Rôle |
|---|---|
| `heros.luau` | Marcher, sauter, revenir au départ après une chute |
| `piece.luau` | Tourner, disparaître quand le héros passe |
| `pics.luau` | Renvoyer le héros au départ |
| `drapeau.luau` | Gagner quand toutes les pièces sont prises |
| `partie.luau` | Compter, afficher le score, relancer avec R |

## 5. Écrire un double saut

Dans `heros.luau`, cherche ces lignes :

```lua
    if input.just_pressed("jump") and on_ground(self, x, y) then
        vertical = settings.jump
```

Remplace-les par :

```lua
    local grounded = on_ground(self, x, y)
    if input.just_pressed("jump") and (grounded or (settings.jumps or 0) < 1) then
        settings.jumps = if grounded then 0 else 1
        entity.set(self, "Data", settings)
        vertical = settings.jump
```

Enregistre et joue : Espace marche une fois de plus en l'air. Le nombre de sauts est rangé dans `Data`, et non dans une variable du script : c'est la règle du moteur, expliquée dans [Scripts Luau](Scripts-Luau).

## 6. Exporter

**Ctrl+S**, puis **Exporter → Jeu pour ordinateur**. Le menu **Fichier**, **Ouvrir le dossier du jeu**, te montre le résultat : lance-le ou partage le dossier `game` entier.

## 7. Y jouer à plusieurs

Dans le menu **Fichier**, **Rendre jouable à plusieurs** prépare une partie en ligne à partir de la scène ouverte. La scène en solo ne change pas, et **Ctrl+Z** annule tout. Les scripts du jeu en solo ne tournent pas en ligne : les règles de la partie sont dans un nouveau script, `assets/resources/partie/server/main.luau`, à compléter.

Suite : [Aventure 3D](Tutoriel-aventure-3D) ou [Créer son jeu de zéro](Creer-son-jeu-de-zero).
