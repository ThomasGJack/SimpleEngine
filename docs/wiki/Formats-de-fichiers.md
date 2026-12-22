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

Les noms des autres joueurs s'affichent au-dessus d'eux en 3D. `names = false` dans cette section les retire.

## Compteurs et affichage en jeu

Dans un écran `.seui`, `gauge` dessine un cadran rond et `visible_if` cache un nœud selon une valeur. Un compte-tours visible seulement au volant :

```json
{ "type": "panel", "visible_if": "Joueur local.PlayerHud.driving", "background": "#141418", "children": [
  { "type": "gauge", "id": "compteur.regime", "alt": "Régime du moteur", "width": 220,
    "bind": "Joueur local.PlayerHud.rpm", "bind_max": "Joueur local.PlayerHud.rpm_max",
    "bind_red": "Joueur local.PlayerHud.rpm_red", "step": 1000, "unit": 1000, "needle": true },
  { "type": "text", "bind": "Joueur local.PlayerHud.speed", "text": "0", "size": 32 } ] }
```

| Champ de `gauge` | Rôle | Défaut |
|---|---|---|
| `value`, `max` ; `bind`, `bind_max` | Valeur et maximum, fixes ou lus dans le jeu | 0 et 100 |
| `width` | Côté du cadran | 180 |
| `start`, `sweep` | Départ de l'arc (degrés depuis le haut, sens horaire) et ouverture | -135 et 270 |
| `thickness` | Épaisseur de l'arc | 10 |
| `step` | Écart entre deux graduations | aucune |
| `unit` | Écrit à chaque graduation sa valeur divisée par ce nombre | pas de nombre |
| `red`, `bind_red` | Début de la zone rouge | aucune |
| `needle` | Aiguille au lieu d'un arc rempli | non |
| `color`, `background` | Couleur de la valeur et du reste de l'arc | thème |
| `alt` | Nom lu par le lecteur d'écran | texte voisin |

`visible_if` accepte un chemin (vrai, non nul ou non vide), `!chemin`, ou une comparaison : `Joueur local.PlayerHud.gear == R`, avec `==`, `!=`, `<`, `<=`, `>`, `>=`.

Valeurs du joueur de cet écran, sous `Joueur local.PlayerHud.` :

| Valeur | Contenu |
|---|---|
| `speed`, `speed_max` | Vitesse et fin du cadran (km/h) |
| `rpm`, `rpm_max`, `rpm_red` | Régime, fin du cadran, zone rouge (tr/min) |
| `gear` | Rapport : `R`, `N`, `1`, `2`… |
| `vehicle`, `in_vehicle`, `driving` | Nom du véhicule, assis dedans, au volant |
| `online`, `ping` | Partie en ligne, aller-retour (ms) |
| `players`, `player_lines`, `player_count` | Noms, lignes prêtes à afficher (`player_lines.0`), nombre de joueurs |

`Course.RaceHud` a aussi `rpm`, `rpm_max`, `rpm_red`, `gear` et `speed_max`.

`Touches.<action>` écrit la touche d'une action d'`input.toml`, au clavier ou à la manette selon ce que le joueur utilise. Le moteur ajoute `move`, `jump`, `crouch`, `vehicle`, `interact`, `chat`, `players`, `pause` et `map`. `Touches.device` vaut `keyboard`, `gamepad` ou `touch`.

Le moteur ouvre lui-même ces écrans si le jeu les a dans `ui/` :

| Écran | Quand |
|---|---|
| `joueurs` | Tant que Tab (Select à la manette) est tenu, en ligne |
| `pause` | Échap (Start à la manette), en ligne hors d'une course ; l'action `quit` quitte la partie |
| `aide_touches` | Une seule fois par joueur, au début de sa première partie |

Un interrupteur d'identifiant `options.game.names` laisse le joueur cacher les noms au-dessus des autres.

## Données des joueurs

La section `[creator]` du `.seproj` relie le jeu au serveur de son créateur (voir [Suivre son jeu](Suivre-son-jeu)). Sans elle, le jeu n'envoie rien :

```toml
[creator]
url = "https://stats.monjeu.example"   # https obligatoire hors de ce PC
game = "mon_jeu"                       # nom du jeu sur le serveur
cloud_saves = true                     # propose les parties en ligne
```
