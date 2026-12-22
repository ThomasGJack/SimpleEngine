# Formats de fichiers

Tous les fichiers SimpleEngine commencent par **`.se`**, sont en **JSON ou TOML lisible** (sauf les archives) et ont un champ `"version"`.

| Extension | Contenu | Format |
|---|---|---|
| `.seproj` | Projet de jeu : nom, version, description, filtre 2D, ressources activées, serveur (`[multiplayer]`) | TOML |
| `.sescene` | Scène ou carte : entités et composants | JSON |
| `.seprefab` | Modèle d'entité réutilisable (imbricable, avec variantes) | JSON |
| `.seres` | Manifeste d'une ressource | TOML |
| `.seserver` | Configuration serveur : port, places, tick, `respawn_mode` | TOML |
| `.semeta` | Fiche d'un asset, à côté de lui : identifiant stable, anciens chemins, réglages d'import | TOML |
| `.semanifest` | Liste des assets et de leurs empreintes, pour le streaming | JSON |
| `.sepak` | Archive d'assets pour distribuer un jeu | Zip |
| `.sesprite` | Sprite pixel art éditable : calques, images, palette | JSON |
| `.seanim` | Animations d'une planche de sprites | JSON |
| `.sepalette` | Palette du projet | JSON |
| `.sebrain` | Mini IA : sens, actions, architecture (+ poids `.sebrain.bin`) | TOML |
| `.setalk` | Modèle de dialogue maison : architecture, fiche du PNJ, lore, versions notées (+ `.setalk.bin`) | TOML |
| `.seflow` | Réflexion IA : déroulé expliqué d'un script | JSON |
| `.serelief` | Relief : terrain volumique en maillage (sol de base, arches, surplombs, tunnels) | JSON |
| `.semat` | Matériaux réels ajoutés par un jeu ou un mod (`materials/` des assets) : grandeurs avec unité et source, couleur, finitions, tenue à la chaleur et au feu | TOML |
| `.seproc` | Semis : graphe de génération procédurale (terrain, forêt, labyrinthe, donjon…) | JSON |
| `.sepatine` | Patine : matière par graphe de nœuds et ses réglages simples (+ dossier `.patine` : ses images PNG) | JSON |
| `.setrail` | Sillage : trajet enregistré ou généré (position, rotation, vitesse, entrées par tick) pour poursuites, PNJ, hélicoptères, caméras | JSON |
| `.sesession` | Partie rejouable : état de départ, entrées et empreinte de l'état à chaque tick, pour reproduire un bug | JSON |
| `.sesave` | Partie enregistrée par un joueur : scène, état des scripts, données du jeu, titre et temps de jeu | JSON |
| `.luau` | Script | Luau |

Assets standards : `.png` (images), `.hdr` (images en lumière réelle), `.ogg` (sons), `.glb` (modèles 3D).

## Déplacer ses fichiers sans rien casser

Chaque asset a une fiche `.semeta` à côté de lui. Elle porte un identifiant qui ne change jamais. Rangez, renommez, déplacez vos fichiers comme vous voulez : l'éditeur retrouve l'asset et réécrit les scènes, les prefabs et les scripts qui le désignent. Gardez les fiches avec votre projet (dans Git aussi) ; elles ne partent pas dans le jeu distribué.

```toml
version = 1
id = "a593ce4f792402b3"
path = "2d/ciel.png"

[import]
compress = "png"     # auto, compressed ou png
max_size = 1024      # plus grand côté, en pixels
filter = "nearest"   # nearest ou linear
```

Sans l'éditeur : `sebuild <projet>.seproj --sync-assets` répare les liens et liste ceux qui restent cassés. Une IA utilise `asset_sync` et `asset_move`.

## Des textures pour chaque machine

Dans le projet, gardez vos PNG. Au build, SimpleEngine les convertit dans le format que lit la machine visée : 4 à 8 fois moins de mémoire vidéo. Le pixel art reste en PNG.

| | PC | Mobile | Vieux Android |
|---|---|---|---|
| Couleur | BC7 | ASTC | ETC2 |
| Normales | BC5 | ASTC | EAC |
| HDR (`.hdr`) | BC6H | RGB9E5 | RGB9E5 |

```
sebuild mon_jeu.seproj                                               # paquet PC
sebuild mon_jeu.seproj --platform mobile                             # paquet mobile (ASTC)
sebuild mon_jeu.seproj --platform mobile --mobile-textures etc2      # tout Android
```

Le paquet mobile contient les assets seuls ; pour une application à installer, voir [Android](Publier-et-vendre-son-jeu#android). Le réglage `mobile_textures = "etc2"` de la section `[pipeline]` vaut aussi pour elle. Une image dont un côté n'est pas un multiple de 4 pixels reste en PNG. Une IA fait la même chose avec `build_game`, et compare les formats avec `asset_report`.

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

Les composants qui désignent d'autres entités (la maison ou la famille d'un habitant dans `Resident`, les relations dans `Relationships`, le chef d'un `NavGroup`) emploient ces mêmes `id` : les liens restent justes quand la scène est rechargée.

## Conventions

- **Y vers le haut**, **1 unité = 1 mètre**.
- Filtrage 2D : `filter = "nearest"` (pixel art net) ou `"linear"` (HD lissé) dans le `.seproj`, surchargeable par asset.

## Projet sur téléphone

Section facultative du `.seproj` :

```toml
[mobile]
application_id = "com.monstudio.monjeu"  # à choisir avant de publier, ne change plus ensuite
orientation = "landscape"                # landscape, portrait ou auto
icon = "icone.png"                       # PNG, dans assets/
version_code = 3                         # facultatif, calculé depuis game_version
```

Les commandes à l'écran sont dans `assets/touch.toml`. Positions de 0 à 1 depuis le coin en haut à gauche, tailles en part de la hauteur :

```toml
version = 1

[[control]]
kind = "stick"
zone = [0.0, 0.3, 0.45, 1.0]   # gauche, haut, droite, bas
left = "PadAxis:LeftStickX-"
right = "PadAxis:LeftStickX+"

[[control]]
kind = "button"
at = [0.9, 0.78]
label = "Sauter"
binding = "Key:Space"
```

Une zone de visée fait tourner la vue comme la souris, et `[settings]` donne les réglages de départ, que le joueur peut changer :

```toml
[[control]]
kind = "look"
zone = [0.45, 0.0, 1.0, 1.0]
tap = "Mouse:Left"             # un toucher bref tire

[settings]
gyro = "touching"              # off, on, ou touching : tant qu'un doigt vise
scale = 1.0                    # taille des commandes
```

Sans ce fichier, elles sont déduites des liaisons d'`input.toml`.

Dans une partie en ligne, le moteur montre un manche et les boutons utiles sur le moment : **Agir** près d'une porte ou d'un objet, **Monter** près d'une voiture, **Frein** au volant. Pour les choisir toi-même, écris `assets/touch_online.toml`, au même format, avec les touches du client en ligne (`Key:KeyW`, `Key:KeyE`, `Key:Space`…).

Un geste hors des commandes se lie à une action dans `input.toml` : `Touch:Tap`, `Touch:DoubleTap`, `Touch:Hold`, `Touch:SwipeLeft`, `Touch:SwipeRight`, `Touch:SwipeUp`, `Touch:SwipeDown`, `Touch:PinchIn`, `Touch:PinchOut`.

## Projet en ligne

La section `[multiplayer]` du `.seproj` indique au bouton **Build** que le jeu se joue en ligne :

```toml
[multiplayer]
server = "serveur.seserver"     # réglages du serveur, dans assets/
address = "127.0.0.1:5000"      # adresse que le jeu rejoint au lancement
```

Le build contient alors le fichier `multijoueur.toml`, où changer l'adresse sans recompiler, et le dossier `serveur/`.

## Données des joueurs

La section `[creator]` du `.seproj` relie le jeu au serveur de son créateur (voir [Suivre son jeu](Suivre-son-jeu)). Sans elle, le jeu n'envoie rien :

```toml
[creator]
url = "https://stats.monjeu.example"   # https obligatoire hors de ce PC
game = "mon_jeu"                       # nom du jeu sur le serveur
cloud_saves = true                     # propose les parties en ligne
```
