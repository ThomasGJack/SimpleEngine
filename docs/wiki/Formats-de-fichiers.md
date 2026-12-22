# Formats de fichiers

Tous les fichiers SimpleEngine commencent par **`.se`**, sont en **JSON ou TOML lisible** (sauf les archives) et ont un champ `"version"`.

| Extension | Contenu | Format |
|---|---|---|
| `.seproj` | Projet de jeu : nom, version, description, filtre 2D, ressources activées, serveur (`[multiplayer]`) | TOML |
| `.sescene` | Scène ou carte : entités et composants | JSON |
| `.seprefab` | Modèle d'entité réutilisable (imbricable, avec variantes) | JSON |
| `.seres` | Manifeste d'une ressource | TOML |
| `.seserver` | Configuration serveur : port, places, tick, `respawn_mode` | TOML |
| `.semanifest` | Liste des assets et de leurs empreintes, pour le streaming | JSON |
| `.sepak` | Archive d'assets pour distribuer un jeu | Zip |
| `.sesprite` | Sprite pixel art éditable : calques, images, palette | JSON |
| `.seanim` | Animations d'une planche de sprites | JSON |
| `.sepalette` | Palette du projet | JSON |
| `.sebrain` | Mini IA : sens, actions, architecture (+ poids `.sebrain.bin`) | TOML |
| `.setalk` | Modèle de dialogue maison : architecture, fiche du PNJ, lore, versions notées (+ `.setalk.bin`) | TOML |
| `.seflow` | Réflexion IA : déroulé expliqué d'un script | JSON |
| `.serelief` | Relief : terrain volumique en maillage (sol de base, arches, surplombs, tunnels) | JSON |
| `.semat` | Matériaux réels ajoutés par un jeu ou un mod (`materials/` des assets) : grandeurs avec unité et source, couleur, finitions | TOML |
| `.seproc` | Semis : graphe de génération procédurale (terrain, forêt, labyrinthe, donjon…) | JSON |
| `.setrail` | Sillage : trajet enregistré ou généré (position, rotation, vitesse, entrées par tick) pour poursuites, PNJ, hélicoptères, caméras | JSON |
| `.sesession` | Partie rejouable : état de départ, entrées et empreinte de l'état à chaque tick, pour reproduire un bug | JSON |
| `.luau` | Script | Luau |

Assets standards : `.png` (images), `.ogg` (sons), `.glb` (modèles 3D).

## Exemple : une entité dans une scène

```json
{
  "Name": "balle",
  "Transform": { "translation": [0.0, 0.0] },
  "Sprite": { "image": "@white", "size": [0.3, 0.3], "color": [0.94, 0.54, 0.24, 1.0] },
  "Script": { "path": "ball.luau" }
}
```

## Objets attachés

Depuis la version 2 des scènes, une entité peut en suivre une autre. Le parent porte un `id` propre au fichier, l'enfant le cite avec sa place par rapport à lui :

```json
{ "id": 1, "Name": "voiture", "Transform3d": { "translation": [10, 0, 0] } }
{ "Name": "roue", "Parent": { "id": 1, "local": { "translation": [0.8, 0.3, 1.4] } } }
```

Déplacer la voiture déplace la roue ; la supprimer supprime la roue. Les scènes en version 1 s'ouvrent toujours.

## Conventions

- **Y vers le haut**, **1 unité = 1 mètre**.
- Filtrage 2D : `filter = "nearest"` (pixel art net) ou `"linear"` (HD lissé) dans le `.seproj`, surchargeable par asset.

## Projet en ligne

La section `[multiplayer]` du `.seproj` indique au bouton **Build** que le jeu se joue en ligne :

```toml
[multiplayer]
server = "serveur.seserver"     # réglages du serveur, dans assets/
address = "127.0.0.1:5000"      # adresse que le jeu rejoint au lancement
```

Le build contient alors le fichier `multijoueur.toml`, où changer l'adresse sans recompiler, et le dossier `serveur/`.
