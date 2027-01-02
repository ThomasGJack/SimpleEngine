# Formats de fichiers

Cette page dit à quoi sert chaque fichier d'un projet, lesquels tu peux modifier à la main et comment déplacer un fichier sans casser ton jeu.

Les fichiers propres au moteur ont une extension qui commence par **`.se`**. Presque tous sont du texte, en JSON ou en TOML, avec un champ `version` : une nouvelle version du moteur sait ainsi relire les anciens fichiers. Les images sont en `.png` (ou `.hdr` pour un éclairage réel), les sons en `.ogg`, les modèles 3D en `.glb` et les scripts en `.luau`.

## Le dossier d'un projet

```
mon_jeu.seproj          le projet : ouvre ce fichier dans l'éditeur
publication.toml        la page du jeu publié : titre, présentation, âge, commandes, image
assets/
  scenes/               les niveaux et les menus (.sescene)
  scripts/              les scripts (.luau)
  input.toml            les touches
  loading.toml          l'écran de chargement (absent : celui du moteur)
  ui/                   les écrans (.seui)
  images, sons, modèles rangés comme tu veux
.simpleengine/          réglages de ta machine, à ne pas partager
```

Garde tes fichiers dans Git, y compris les `.semeta`. Le dossier `.simpleengine/` contient le jeton qui protège l'accès de l'IA : ne le publie pas.

## Le projet et ses niveaux

| Extension | Contenu | Format |
|---|---|---|
| `.seproj` | Le projet : nom, scène de départ, filtre 2D, ressources, réglages en ligne et mobiles | TOML |
| `.sescene` | Une scène : ses entités et leurs composants | JSON |
| `.seprefab` | Un [objet prêt à poser](Objets-prets-a-poser) : modèle 3D, scripts, sons, collisions et réglages réunis | JSON |
| `.seui` | Un écran d'interface : menu, score, pause | JSON |
| `.semeta` | La fiche d'une image, d'un son ou d'un modèle : identifiant et réglages d'import | TOML |
| `.sepak` | L'archive d'un jeu terminé | Zip |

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
| `.sepatine` | Patine : matière par graphe de nœuds et ses réglages simples (+ dossier `.patine` : ses images PNG) | JSON |
| `.setree` | Arbre : espèce, âge, saison, santé, neige, vent, graine | JSON |
| `.sevehicle` | Un type de véhicule | TOML |
| `.seref` | Des valeurs de référence à comparer au moteur ([explications](Fidelite-du-moteur)) | TOML |
| `.selight` | La lumière précalculée d'un décor (garde aussi le `.selight.bin` à côté) | TOML |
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
| `.seblackbox` | La boîte noire d'une partie : FPS, processeur, RAM, carte graphique, deux fois par seconde | JSON, une ligne par mesure |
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
show_fps = true                          # compteur d'images par seconde, le temps d'un essai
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

La section `[multiplayer]` indique au bouton **Exporter → Jeu pour ordinateur** que le jeu se joue en ligne :

```toml
[multiplayer]
server = "serveur.seserver"     # réglages du serveur, dans assets/
address = "127.0.0.1:5000"      # adresse que le jeu rejoint au lancement
```

Le build contient alors le fichier `multijoueur.toml`, où changer l'adresse sans recompiler, et le dossier `serveur/`.

Les noms des autres joueurs s'affichent au-dessus d'eux, en 3D comme en 2D. `names = false` dans cette section les retire.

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
| `hud`, ou le seul écran marqué `"hud": true` | En ligne, hors d'une course, dès l'entrée dans la partie |
| `joueurs` | Tant que Tab (Select à la manette) est tenu, en ligne |
| `pause` | Échap (Start à la manette), en ligne hors d'une course ; l'action `quit` quitte la partie |
| `aide_touches` | Une seule fois par joueur, au début de sa première partie |

Un interrupteur d'identifiant `options.game.names` laisse le joueur cacher les noms au-dessus des autres.

### Statistiques et sauvegardes en ligne

La section `[creator]` relie le jeu au serveur de son créateur (voir [Suivre son jeu](Suivre-son-jeu)). Sans elle, le jeu n'envoie rien :

```toml
[creator]
url = "https://stats.monjeu.example"   # https obligatoire hors de ce PC
game = "mon_jeu"                       # nom du jeu sur le serveur
cloud_saves = true                     # propose les parties en ligne
```

Suite : [les ressources](Ressources-et-mises-a-jour-a-chaud), [écrire un script](Scripts-Luau) ou [publier son jeu](Publier-et-vendre-son-jeu).
