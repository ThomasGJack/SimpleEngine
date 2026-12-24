# Personnages de Dernier Virage

Huit personnages originaux, faits par des scripts Blender, et les règles qui les animent en ligne.

## Contenu

| Quoi | Où |
|---|---|
| Modèles : `malo`, `ines`, `kenzo`, `lea`, `bastien`, `awa`, `henri`, `tariq`, chacun en `_lod0`, `_lod1`, `_lod2` | `assets/models/personnages/` |
| Graphe d'animation | `assets/anim/personnage.seanimgraph` |
| Règles du serveur et gestes du joueur (ressource `personnages`) | `zones/personnages/` |
| Essai seul : sol, escalier, pente, mur | `zones/personnages.seserver` |
| Scripts Blender | `personnages/outils/` |

Refaire un personnage : `python3 fabriquer.py malo` (Python 3.11 avec `pip install bpy`), environ deux minutes. `--brouillon` : textures réduites.

## Mettre les personnages dans le jeu

1. Moteur : lot 8 à partir de `1c3efdc4` (il lit les cartes de relief, de rugosité et de métal ; un moteur plus ancien montre des vêtements métalliques), **avec `feat/course-a-pied`**. Sans elle, le serveur refuse les réglages de course et l'animation reste au repos.
2. Dans le `.seserver` :

```toml
player_model = "models/personnages/malo_lod0.glb"
walk_clip = "marche"
idle_clip = "repos"
player_speed = 1.9

[character]
height = 1.8
sprint_speed = 2.7
acceleration = 9.0
braking = 12.0
stamina = 15.0
stamina_recovery = 10.0
```

3. Lancer le serveur avec `--resources zones`. La ressource habille chaque arrivant (huit tenues à tour de rôle), pose le graphe d'animation et décide des chutes.

## Commandes

ZQSD ou WASD : marcher. **Maj** : courir. Espace : sauter. Ctrl : s'accroupir. **F** : monter, descendre. **1 à 8** : salut, applaudir, pouce, téléphone, bras croisés, montrer, poignée de main, danse.

## Clips (25)

`repos`, `marche` (1,5 m/s), `trot` (3,2), `course` (5,2), `recul`, `accroupi`, `marche_accroupie` (1,1), `saut`, `chute`, `reception`, `conduite`, `volant_gauche`, `volant_droite`, `passager`, `monter`, `descendre`, `salut`, `applaudir`, `pouce`, `telephone`, `bras_croises`, `montrer`, `poignee_de_main`, `danse`, `appuye`.

Conduite : centre du volant à 0,60 m au-dessus des pieds du conducteur et 0,145 m devant, rayon 0,18 m. Avec les pieds à x = −0,4 et z = +0,1 du centre de la voiture, 0,15 m au-dessus du sol, le volant se place donc à x = −0,4, z = −0,045, 0,75 m du sol.

## Quand un corps tombe

Réglages en tête de `zones/personnages/server/main.luau` : voiture à plus de 2,5 m/s, chute de plus de 3,7 m, souffle d'une explosion, choc qui coûte 11 m/s en un tick à une voiture occupée (`EJECT = math.huge` coupe cette éjection si le moteur s'en charge). Le joueur se relève seul et reprend la main debout.
