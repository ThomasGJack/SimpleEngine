# Formats de fichiers

Cette page dit à quoi sert chaque fichier d'un projet, lesquels tu peux modifier à la main et comment déplacer un fichier sans casser ton jeu.

Les fichiers propres au moteur ont une extension qui commence par **`.se`**. Presque tous sont du texte, en JSON ou en TOML, avec un champ `version` : une nouvelle version du moteur sait ainsi relire les anciens fichiers. Les images sont en `.png` (ou `.hdr` pour un éclairage réel), les sons en `.ogg`, les modèles 3D en `.glb` et les scripts en `.luau`.

## Le dossier d'un projet

```
mon_jeu.seproj          le projet : ouvre ce fichier dans l'éditeur
assets/
  scenes/               les niveaux et les menus (.sescene)
  scripts/              les scripts (.luau)
  input.toml            les touches
  ui/                   les écrans (.seui)
  images, sons, modèles rangés comme tu veux
.simpleengine/          réglages de ta machine, à ne pas partager
```

Garde tes fichiers dans Git, y compris les `.semeta`. Le dossier `.simpleengine/` contient le jeton qui protège l'accès de l'IA : ne le publie pas.

## Le projet et ses niveaux

| Extension | Contenu | Format |
|---|---|---|
<<<<<<< HEAD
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
=======
| `.seproj` | Le projet : nom, scène de départ, filtre 2D, ressources, réglages en ligne et mobiles | TOML |
| `.sescene` | Une scène : ses entités et leurs composants | JSON |
| `.seprefab` | Un modèle d'entité à réutiliser, avec ses variantes | JSON |
| `.seui` | Un écran d'interface : menu, score, pause | JSON |
| `.semeta` | La fiche d'une image, d'un son ou d'un modèle : identifiant et réglages d'import | TOML |
| `.sepak` | L'archive d'un jeu terminé | Zip |
>>>>>>> origin/chore/integration-lot-8

## Les images et les personnages

| Extension | Contenu | Format |
|---|---|---|
| `.sesprite` | Un dessin en pixel art, avec ses calques | JSON |
| `.seanim` | Les animations d'une planche d'images | JSON |
| `.sepalette` | La palette de couleurs du projet | JSON |
| `.seclip` | Une animation de personnage créée dans l'onglet Pantin | JSON |
| `.seanimgraph` | L'enchaînement des animations : marche, course, saut | JSON |
| `.secharacter`, `.sefigure` | Un personnage assemblé, un personnage réaliste | JSON |
| `.seface` | Une capture de visage | JSON |

## Le monde

| Extension | Contenu | Format |
|---|---|---|
| `.seterrain`, `.serelief` | Un terrain sculpté ; un terrain avec arches et tunnels | JSON |
| `.seworld` | Un grand monde découpé en tuiles | JSON |
| `.seproc` | Un graphe de génération : forêt, donjon, labyrinthe | JSON |
| `.sevehicle` | Un type de véhicule | TOML |
| `.semat` | Des matériaux réels ajoutés par ton jeu | TOML |
| `.setrail` | Un trajet enregistré, à rejouer | JSON |
| `.secine`, `.sereplay` | Une cinématique ; le replay d'une partie | JSON |

## L'IA des personnages et des scripts

| Extension | Contenu | Format |
|---|---|---|
| `.sebrain` | Une mini IA ; ses poids sont dans `.sebrain.bin` | TOML |
| `.sedemo` | Des démonstrations à imiter | JSON |
| `.setalk` | Un modèle de dialogue ; ses poids sont dans `.setalk.bin` | TOML |
| `.seflow` | L'explication, étape par étape, d'un script | JSON |

## En ligne, mods et sauvegardes

| Extension | Contenu | Format |
|---|---|---|
| `.seserver` | Les réglages d'un serveur : port, places, scène, fréquence | TOML |
| `.seres` | Le manifeste d'une [ressource](Ressources-et-mises-a-jour-a-chaud) | TOML |
| `.semanifest` | La liste des fichiers à télécharger, avec leur empreinte | JSON |
| `.sedeploy`, `.secluster` | Où déployer le serveur ; la carte d'un monde sur plusieurs serveurs | TOML |
| `.semod`, `.semodpack` | Un [mod](Mods) ; une liste de mods | Zip et TOML ; TOML |
| `.sesave` | La partie enregistrée d'un joueur | JSON |
| `.sesession` | Une partie rejouable à l'identique, pour retrouver un bug | JSON |
| `.sejourney` | Un parcours de clics rejoué dans l'éditeur, pour les tests | JSON |
| `.seperf`, `.secrash` | Une mesure de référence ; un rapport de plantage | JSON |

## Une scène, vue de l'intérieur

```json
{
  "version": 2,
  "entities": [
    {
      "components": {
        "Name": "balle",
        "Transform": { "translation": [0.0, 0.0] },
        "Sprite": { "image": "@white", "size": [0.3, 0.3], "color": [0.94, 0.54, 0.24, 1.0] },
        "Script": { "path": "ball.luau" }
      }
    }
  ]
}
```

Les positions sont en mètres, l'axe Y vers le haut. Les scènes en version 1 s'ouvrent toujours. `@white` est une image fournie par le moteur.

### Un objet qui en suit un autre

Le parent porte un `id`, valable dans ce fichier seulement. L'enfant le cite, avec sa place par rapport à lui :

```json
{ "id": 1, "components": { "Name": "voiture", "Transform3d": { "translation": [10, 0, 0] } } },
{ "components": { "Name": "roue", "Parent": { "id": 1, "local": { "translation": [0.8, 0.3, 1.4] } } } }
```

Déplacer la voiture déplace la roue, la supprimer supprime la roue. Les autres liens entre entités, comme la maison d'un habitant, s'écrivent avec les mêmes `id`.

## Déplacer ses fichiers sans rien casser

Chaque image, son ou modèle a une fiche `.semeta` à côté de lui, avec un identifiant qui ne change jamais. Range, renomme et déplace tes fichiers comme tu veux : l'éditeur les retrouve et corrige les scènes, les prefabs et les scripts qui les citent. Ces fiches ne partent pas dans le jeu distribué.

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

Garde des PNG dans ton projet. Quand tu fabriques le jeu, SimpleEngine les convertit dans le format que lit la carte graphique visée : elles y prennent 4 à 8 fois moins de mémoire. Le pixel art reste en PNG, car cette compression l'abîme.

Le filtre 2D par défaut se choisit dans le `.seproj` : `filter = "nearest"` garde des pixels nets, `"linear"` lisse l'image.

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

## Les réglages facultatifs du projet

Ces sections s'ajoutent à la fin du `.seproj`.

### Téléphone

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

Sans `touch.toml`, les commandes à l'écran sont déduites des touches d'`input.toml`.

Dans une partie en ligne, le moteur montre un manche et les boutons utiles sur le moment : **Agir** près d'une porte ou d'un objet, **Monter** près d'une voiture, **Frein** au volant. Pour les choisir toi-même, écris `assets/touch_online.toml`, au même format, avec les touches du client en ligne (`Key:KeyW`, `Key:KeyE`, `Key:Space`…).

Un geste hors des commandes se lie à une action dans `input.toml` : `Touch:Tap`, `Touch:DoubleTap`, `Touch:Hold`, `Touch:SwipeLeft`, `Touch:SwipeRight`, `Touch:SwipeUp`, `Touch:SwipeDown`, `Touch:PinchIn`, `Touch:PinchOut`.

### Jeu en ligne

La section `[multiplayer]` indique au bouton **Build** que le jeu se joue en ligne :

```toml
[multiplayer]
server = "serveur.seserver"     # réglages du serveur, dans assets/
address = "127.0.0.1:5000"      # adresse que le jeu rejoint au lancement
```

Le build contient alors le fichier `multijoueur.toml`, où changer l'adresse sans recompiler, et le dossier `serveur/`.

### Statistiques et sauvegardes en ligne

La section `[creator]` relie le jeu au serveur de son créateur (voir [Suivre son jeu](Suivre-son-jeu)). Sans elle, le jeu n'envoie rien :

```toml
[creator]
url = "https://stats.monjeu.example"   # https obligatoire hors de ce PC
game = "mon_jeu"                       # nom du jeu sur le serveur
cloud_saves = true                     # propose les parties en ligne
```

Suite : [les ressources](Ressources-et-mises-a-jour-a-chaud), [écrire un script](Scripts-Luau) ou [publier son jeu](Publier-et-vendre-son-jeu).
