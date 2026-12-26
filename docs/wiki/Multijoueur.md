# Multijoueur

À la fin de cette page, tu sauras comment fonctionne un jeu en ligne fait avec SimpleEngine, comment l'essayer sur ton ordinateur et quels réglages changer. Pour en construire un pas à pas, suis plutôt le [tutoriel de l'arène](Tutoriel-arene-multijoueur).

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/multijoueur-deux-fenetres.jpg" alt="Deux fenêtres côte à côte montrent la même partie" width="760"></p>
<p align="center"><em>Deux joueurs dans la même partie, chacun dans sa fenêtre.</em></p>

## Essayer tout de suite

1. Sur l'écran d'accueil, clique sur **Nouveau jeu**, choisis **Arène multijoueur**, puis **Créer le projet**.
2. Clique sur **Jouer à plusieurs**. L'éditeur lance un serveur local et deux fenêtres de jeu.
3. **Arrêter la partie** ferme tout.

Ce serveur d'essai n'est joignable que depuis ton ordinateur. Pour y faire entrer un ami, voir [Jouer entre amis avec un code](Jouer-entre-amis).

Pour passer un jeu solo en ligne, demande à l'IA de le faire avec `make_multiplayer` : l'outil écrit les réglages du serveur et signale ce qui reste à adapter.

## Qui décide quoi

Le **serveur** exécute les règles du jeu, 20 fois par seconde. Lui seul connaît les vraies positions, les scores et les inventaires. Le **client**, c'est-à-dire le jeu sur l'ordinateur de chaque joueur, envoie les touches et affiche le résultat.

Un joueur qui modifie son jeu ne peut donc pas s'inventer de l'argent. En contrepartie, la réponse du serveur prend du temps. Pour que cette attente ne se sente pas :

- ton propre personnage avance tout de suite ; le client **prédit** ce que le serveur va répondre ;
- les autres joueurs sont affichés avec un léger retard, ce qui permet de les faire bouger sans à-coups ;
- ouvrir une porte, ramasser un objet (**E**) ou tirer (clic gauche) se voit à l'image suivante. Si le serveur refuse, le geste est défait.

L'IA pose une porte avec `nav_door_add` et un objet à ramasser avec `action_object_add`. `action_probe` mesure ce que ressent un joueur à la latence de ton choix.

## Régler le serveur

Les réglages sont dans un fichier `.seserver`. Ceux du modèle d'arène ressemblent à ceci :

```toml
version = 1
name = "Mon arène"
bind = "0.0.0.0"          # accepte les autres ordinateurs ; "127.0.0.1" : le tien seulement
port = 5000               # port UDP
slots = 16                # places
tick_rate = 20.0
scene = "scenes/arene.sescene"
player_speed = 5.0        # mètres par seconde
respawn_mode = "spawn"    # ou "last_position" : le joueur revient où il était
```

Les personnages sont solides sans réglage : murs, terrain et véhicules les arrêtent. La section `[character]` change leur taille et leur saut :

```toml
[character]
height = 1.8        # taille debout (m)
step_height = 0.35  # marche franchie sans sauter (m)
max_slope = 50      # pente la plus raide (degrés)
jump_height = 1.0   # hauteur d'un saut (m)
```

Pour des joueurs qui bougent comme de vraies personnes, ajoute `motion = "realistic"` dans cette section : ils prennent de l'élan, s'arrêtent en plusieurs pas, ralentissent avant un virage serré et dans un escalier. Sans cette ligne (`"nervous"`), ils obéissent tout de suite, ce qui convient mieux à un jeu d'action.

Pour que les joueurs courent en tenant **Maj** (bouton « Courir » au tactile), ajoute une vitesse de course. L'élan et l'endurance sont facultatifs :

```toml
sprint_speed = 2.5      # vitesse de course, en multiple de la marche (1 = on ne court pas)
acceleration = 8.0      # élan (m/s²) ; 0 = vitesse atteinte tout de suite
braking = 12.0          # freinage (m/s²) ; 0 = arrêt immédiat
stamina = 6.0           # secondes de course avant l'essoufflement ; 0 = sans limite
stamina_recovery = 8.0  # secondes pour récupérer
```

L'outil MCP `walk_settings` change ces valeurs en pleine partie, pour tous les joueurs à la fois.

### Des animations qui suivent le joueur

Donne un graphe d'animation aux joueurs (`AnimGraph`) : le serveur remplit les paramètres suivants dès que le graphe les déclare, sans script.

| Paramètre | Valeur |
|---|---|
| `walk.speed` | vitesse au sol (m/s) |
| `walk.rise` | vitesse verticale en l'air (m/s, négative en chute) |
| `walk.grounded`, `walk.crouched`, `walk.winded` | au sol, accroupi, essoufflé (0 ou 1) |
| `drive.seat` | 0 à pied, 1 au volant, 2 et plus passager |
| `drive.steer` | volant, de -1 (gauche) à 1 (droite) |

En 2D, `view = "side"` donne un jeu de plateforme et `view = "top_down"` une vue de dessus.

## Un menu pour héberger et rejoindre

Avec `menu = true` dans la section `[multiplayer]` du `.seproj`, le jeu compilé s'ouvre sur ta scène de départ, et le joueur choisit : jouer chez lui avec ses amis, ou rejoindre quelqu'un. Il n'y a rien à programmer : donne ces identifiants et ces actions aux widgets de ton écran d'accueil.

| Identifiant (`id`) | Widget | Rôle |
|---|---|---|
| `player.name` | champ de saisie | Pseudo du joueur, gardé d'une fois sur l'autre |
| `online.address` | champ de saisie | Adresse d'un ami, ex. `192.168.1.20` |
| `online.status` | texte | Ce qui se passe, ou pourquoi la partie n'a pas démarré |
| `online.lan` | texte | Adresse à donner aux amis du même réseau (dans la partie, pour l'hôte) |

| Action d'un bouton | Effet |
|---|---|
| `host` | Lance le serveur sur cet ordinateur et rejoint la partie ; il s'arrête quand l'hôte quitte |
| `online` | Rejoint `online.address`, ou le serveur du projet si le champ est vide |
| `menu` | Pendant la partie : revient à l'accueil |
| `quit` | Ferme le jeu |

Pour des amis hors de chez toi, le plus simple est un [code à six caractères](Jouer-entre-amis) : aucun port à ouvrir. Sans code, il faut ouvrir le port UDP du `.seserver` sur la box.

## Les scripts du joueur

Les scripts `client/` d'une ressource tournent chez chaque joueur. Ils lisent ses commandes (`input.pressed("lancer")`, d'après `assets/input.toml`), jouent les sons (`audio.play`) et demandent les actions au serveur (`net.to_server`). Le serveur décide. Pour les scores et les jauges, voir [Interface en jeu](Interface-en-jeu).

Les erreurs des scripts du serveur et `log.info` s'affichent dans la console du serveur, et dans celle de l'éditeur avec **Jouer à plusieurs**. Une erreur chez un joueur y arrive aussi, avec son nom.

## Choisir ce que chacun reçoit

Le serveur n'envoie à un joueur que ce qui est près de lui, et seulement ce qui a changé. Le budget est de 8 000 octets par seconde et par joueur. Quand il est atteint, les joueurs proches passent avant le décor lointain. Pour le changer :

```toml
client_budget_bytes_per_sec = 8000
```

`bandwidth_report` montre ce qui prend de la place.

Un grand sol, un lac ou un son qui porte loin restent connus à proportion de leur taille. Pour garder un objet visible de plus loin, donne-lui le composant `NetReach`, dont la valeur est un rayon en mètres, par exemple `400`.

## Mauvaise connexion

En Wi-Fi ou en 4G, des paquets se perdent. Le retard d'affichage des autres joueurs s'allonge alors un peu, et leur mouvement est prolongé un court instant. En jeu, **F8** affiche l'aller-retour, les pertes et le débit.

La section `[smoothing]` du `.seserver`, ou l'outil `net_smoothing` pendant la partie, change les limites :

```toml
[smoothing]
min_delay_ms = 100   # retard sur une bonne connexion
max_delay_ms = 200   # retard maximal quand elle se dégrade
extend_ms = 250      # durée du mouvement prolongé
```

`net_probe` connecte deux joueurs témoins avec les pertes de ton choix, puis compte les sauts et les arrêts visibles.

## Garder les joueurs et le monde

Avec une base de données PostgreSQL, le serveur retient les joueurs et le monde d'une partie à l'autre. Donne son adresse dans la variable `SE_DATABASE_URL` ou avec l'option `--database`. Sans base, les joueurs ne sont retenus que tant que le serveur tourne.

Un joueur coupé se reconnecte seul et retrouve sa position.

Il garde aussi son inventaire, son argent, ses compétences et ses quêtes. Chaque changement est écrit sur le disque du serveur avant d'être montré, ce qui le protège d'un plantage ou d'une coupure de la base. Pour garder autre chose, modifie les listes, ou demande-le à l'IA (`player_save`) :

```toml
[player_save]
keep = ["Inventory", "Wallet", "Skills", "QuestLog"]   # à l'abri dès qu'ils changent
periodic = ["Job", "CriminalRecord", "Data"]           # une fois par seconde
```

## Comptes, file d'attente et discussion

La section `[lobby]` règle l'entrée dans la partie :

```toml
[lobby]
queue_size = 256               # joueurs en attente quand c'est plein ; 0 : refus direct
password = "entre-amis"        # facultatif
accounts = ["steam"]           # steam ou discord ; absent : pas de compte demandé
```

Les outils `whitelist_add` et `whitelist_remove` gèrent une liste d'invités, et `list_queue` montre la file.

Le moteur fournit une discussion écrite et une voix de proximité, plus faible quand on s'éloigne. `set_voice_range` et `set_chat_filter` les règlent.

Pour parler, le joueur tient **T** : ceux qui sont autour l'entendent, ou son correspondant pendant un appel. **B** parle à la radio et à son canal (`/radio 101.5`, `/vc nom`). À la manette, c'est le stick gauche enfoncé. Le micro reste fermé le reste du temps. L'écran « Audio » fourni propose aussi l'activation vocale, ou de tout couper. Parler ne marche pas encore sur téléphone, ni dans un navigateur.

## Combien de joueurs ?

L'objectif est de **1000 joueurs par serveur**. Il a été mesuré avec des **bots**, des joueurs simulés par le serveur, et pas encore avec 1000 vraies personnes. Le serveur dispose de 50 ms pour calculer un tick.

| Essai avec 1000 bots | Temps par tick | Débit par joueur |
|---|---|---|
| Répartis sur la carte | 4 ms | 4 Ko/s |
| Tous visibles les uns des autres, PC fixe | 29 ms | 8 Ko/s |
| Même foule, machine à 4 cœurs | 62 ms, trop lent pour tenir 20 ticks par seconde | 8 Ko/s |

Tes scripts s'ajoutent à ces temps. Mesure ton propre jeu :

```bash
cargo run --release -p server -- --config mon_jeu/assets/serveur.seserver --resources mon_jeu/assets/resources --bots 200 --mcp
```

Puis demande à l'IA les `server_metrics`. Avec `spawn_bots`, elle en ajoute pendant la partie.

Pour savoir si le serveur tient dans la durée, un essai provoque des coupures du réseau, de la base et du serveur, puis écrit `rapport.html`. Il demande une base PostgreSQL et dure 24 heures par défaut ; ici, dix minutes :

```bash
cargo run --release -p server -- --endurance essai --endurance-seconds 600
```

L'essai complet de 24 heures avec 1000 bots n'est pas encore validé.

### Diviser une grande carte

Un fichier `.secluster` découpe la carte en zones, chacune avec son serveur, lancées ensemble par `server --cluster carte.secluster`. Un joueur passe d'une zone à l'autre sans écran de chargement.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/reseau_shards.jpg" alt="Une carte partagée en trois zones colorées, avec le trajet de joueurs qui passent de l'une à l'autre" width="560"></p>
<p align="center"><em>Trois zones et le trajet de quelques bots qui changent de serveur.</em></p>

Toutes les zones tournent aujourd'hui dans un seul programme, donc sur une seule machine. Les répartir sur plusieurs ordinateurs n'est pas encore possible.

## Rejoindre un serveur

Le bouton **Exporter → Jeu pour ordinateur** d'un projet en ligne crée `game`, pour les joueurs, et `serveur`, pour l'hébergement. L'adresse rejointe est dans `game/multijoueur.toml` :

```toml
version = 1
connect = "mon-jeu.fr:5000"
```

On peut aussi jouer depuis un navigateur : les réglages et les limites sont dans [Plateformes](Plateformes#navigateur).

## Commander les écrans d'un joueur

Un script du serveur ouvre et remplit les écrans `.seui` d'un joueur, sur PC comme dans le navigateur. Les boutons qu'il presse reviennent au serveur :

```lua
function on_start()
    net.on("ui.action", "bouton")
end
function bouton(data: any, player: number?)
    if player and data.action == "acheter" then
        ui.set("hud.pieces", 12, player)
        ui.open("boutique", false, player)
    end
end
```

Dans un écran, `@joueur.Name` affiche le nom du joueur qui regarde.

**Suite :** [Tutoriel : arène multijoueur](Tutoriel-arene-multijoueur) · [Déployer un serveur](Deployer-un-serveur) · [Administrer un serveur](Administrer-un-serveur)
