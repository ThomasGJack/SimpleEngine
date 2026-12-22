# Tutoriel : jeu de plateforme 2D

Un héros marche, saute, ramasse des pièces et rejoint un drapeau. Tu vas y jouer, puis le modifier : réglages, niveau, nouvelle pièce, nouveau piège.

## 1. Créer et jouer

1. Écran d'accueil → **Jeu de plateforme 2D** → **Créer le projet**.
2. **Jouer**, puis place la souris sur la vue. Flèches ou Q et D : marcher. Espace : sauter. R : recommencer.
3. **Arrêter** remet la scène comme avant.

## 2. Régler le héros

1. Clique sur **heros** dans la hiérarchie.
2. Dans **Data**, passe `speed` de 7 à 10 et `jump` de 13 à 16.
3. **Jouer** : il court plus vite et saute plus haut. **Ctrl+Z** annule un réglage qui ne te plaît pas.

Le composant **Data** contient les réglages d'un objet du jeu. Tous les scripts du modèle y lisent les leurs.

## 3. Agrandir le niveau

1. Clique sur une plateforme dans la vue, puis fais **Ctrl+D** : une copie apparaît à côté.
2. Fais glisser la copie où tu veux.
3. Fais pareil avec une pièce et pose-la au-dessus. Le total en haut à gauche s'adapte tout seul : le script `partie.luau` compte les pièces de la scène.

Pour changer la largeur d'une plateforme, modifie `size` dans **Sprite** et `half_extents` dans **Collider** : la première valeur est la taille visible, la seconde la moitié de la taille solide.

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

Enregistre et joue : Espace marche une fois de plus en l'air. Le nombre de sauts est rangé dans **Data**, et non dans une variable du script : c'est la règle du moteur, expliquée dans [Scripts Luau](Scripts-Luau).

## 6. Compiler

**Ctrl+S**, puis **Exporter → Jeu pour ordinateur**. Menu **Fichier → Ouvrir le dossier du jeu** pour le lancer ou le partager.

Suite : [Aventure 3D](Tutoriel-aventure-3D) ou [Créer son jeu de zéro](Creer-son-jeu-de-zero).
