# Architecture

Cette page s'adresse à qui veut lire ou modifier le code du moteur. Elle montre comment les parties s'assemblent, ce que devient une modification et ce qui se passe pendant un tick. Les notions de base sont dans [Concepts du moteur](Concepts-du-moteur).

## Vue d'ensemble

```mermaid
flowchart LR
    ED["Éditeur"] --> CMD["Commandes"]
    IA["Assistant IA"] -- MCP --> CMD
    LU["Scripts Luau"] --> CMD
    CMD --> ECS[("Entités et composants")]
    SYS["Physique, navigation,<br/>animation, météo…"] <--> ECS
    ECS --> R["Rendu 2D et 3D"]
    ECS --> A["Son"]
    ECS <--> N["Réseau"]
    N <--> J["Joueurs"]
    N --> DB[("PostgreSQL")]
```

Au centre, un ECS (`bevy_ecs`) contient tout l'état du jeu. Autour, chaque partie du moteur lit et écrit des composants sans connaître les autres. Le serveur utilise les mêmes bibliothèques que le client, sans le rendu ni la fenêtre.

## Ce que devient une modification

```mermaid
sequenceDiagram
    participant IA as Assistant IA
    participant M as Serveur MCP
    participant H as Historique
    participant E as ECS
    IA->>M: set_component (entité 3, Transform)
    M->>M: jeton et permissions
    M->>H: Command::SetComponent
    H->>E: valide, puis applique
    E-->>H: ancienne valeur
    H->>H: range l'inverse et note l'auteur
    H-->>IA: résultat, ou erreur qui dit quoi corriger
```

Une `Command` décrit une modification : créer ou supprimer une entité, changer ou retirer un composant, écrire ou déplacer un fichier, ou plusieurs de ces actions d'un bloc. Elle est refusée en entier si une de ses parties est invalide. L'historique garde les 1 000 dernières et le journal note leur origine : éditeur, IA ou moteur.

Les scripts emploient les mêmes commandes, donc les mêmes vérifications. Pendant une partie, elles sont appliquées sans entrer dans l'historique, pour ne pas y ajouter des centaines de lignes par seconde. Le bouton **Stop** restaure la scène d'avant la lecture.

Code : [`crates/command`](https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/command).

## La boucle à pas fixe

```mermaid
flowchart TB
    T["Temps écoulé depuis<br/>la dernière image"] --> ACC["Ajouté au temps en réserve"]
    ACC --> Q{"Au moins 50 ms<br/>en réserve ?"}
    Q -- "oui, 5 fois au plus" --> TICK["Un tick de logique"]
    TICK --> Q
    Q -- non --> I["Mélange des deux derniers états"]
    I --> D["Image affichée"]
    D --> T
```

La logique avance par pas de 50 millisecondes (20 Hz, réglable). Le rendu mélange les deux derniers états selon le temps restant. Si une image a pris très longtemps, au plus cinq ticks sont rattrapés, et le reste du retard est abandonné.

Quand un tick dure plus longtemps que prévu, un second fil d'exécution continue à dessiner des images entre les deux états connus. Dans le navigateur, tout reste sur un seul fil.

Les systèmes sans conflit peuvent tourner ensemble sur plusieurs cœurs. Leur ordre est fixé d'avance, et le résultat est le même au bit près avec un ou plusieurs cœurs. Un système qui plante est désactivé et signalé ; les autres continuent.

Code : [`crates/core`](https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/core), fichiers `time.rs`, `engine.rs` et `ordering.rs`.

## Un tick du serveur

```mermaid
flowchart LR
    A["1. Déplacements<br/>demandés par les joueurs"] --> B["2. Messages reçus<br/>par les scripts"]
    B --> C["3. Logique : scripts,<br/>physique, PNJ…"]
    C --> D["4. Envoi à chaque joueur<br/>de ce qui l'entoure"]
    D --> E["5. Positions gardées<br/>pour juger les tirs"]
```

Entre deux ticks, le serveur relève le réseau environ toutes les millisecondes et répond aux actions immédiates, comme un tir ou l'ouverture d'une porte. Chaque joueur reçoit seulement les changements proches de lui, les plus importants d'abord, dans la limite de son budget de données. Les joueurs sont enregistrés dans PostgreSQL par lots, sur un autre fil, et quand ils se déconnectent.

Un objet ou une pièce gagnés sont mis à l'abri avant que le joueur les voie : une coupure ne peut pas les faire disparaître. <!--lot-->

Pour les scripts, un tick suit toujours le même ordre : les `on_start`, les événements et les messages, les minuteries, puis les `on_tick`.

Code : [`crates/server`](https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/server) et [`crates/net`](https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/net).

## Les programmes

| Programme | Rôle |
|---|---|
| `editor` | L'éditeur, avec son serveur MCP |
| `client` | Le jeu lui-même, avec ou sans fenêtre |
| `server` | Le serveur de jeu |
| `sebuild` | Fabrique le jeu à distribuer |
| `simpleengine-setup` | L'installeur |

## Les bibliothèques

Le code est découpé en 78 crates, le nom des paquets en Rust. Chacun est dans `crates/<nom>` et s'appelle `se_<nom>`, sauf les programmes.

Huit crates s'y ajoutent dans la version en préparation : `access`, `electric`, `gas`, `heat`, `look`, `seasons`, `sky` et `space`. <!--lot-->

| Famille | Crates |
|---|---|
| Cœur | `core`, `ecs`, `command`, `compat`, `debug` |
| Image | `render`, `render2d`, `shader`, `color`, `tilemap`, `pixel` |
| Son et interface | `audio`, `voice`, `ui`, `i18n`, `input` |
| Physique et matières | `physics`, `matter`, `liquid`, `wind`, `destruction`, `cloth` |
| Personnages | `anim`, `character`, `walk`, `senses`, `nav`, `brain`, `living_city` |
| Monde | `terrain`, `world`, `populate`, `proc`, `building` |
| Jeu | `gameplay`, `action`, `combat`, `vehicle`, `race`, `trail`, `store`, `cine` |
| Scripts et IA | `script`, `script_api`, `mcp`, `agents`, `gen`, `gamegen` |
| En ligne | `net`, `server`, `shard`, `lobby`, `chat`, `persist`, `admin`, `deploy`, `creator` |
| Contenu et mods | `resources`, `assets`, `assetpipe`, `mods`, `native_mods`, `portal`, `community` |
| Outils et machines | `editor`, `client`, `build`, `starter`, `installer`, `launcher`, `vcs`, `collab`, `platform`, `web`, `android`, `xr`, `openxr`, `zstd` |

Pour trouver une fonction, cherche un mot dans [`INDEX.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/INDEX.md), la carte du code. Les choix techniques et leurs raisons sont dans [`docs/decisions.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/decisions.md).

## Les règles à respecter

1. L'état du jeu vit dans l'ECS, jamais dans un script.
2. L'éditeur, l'IA et les scripts modifient le jeu par des commandes.
3. Le serveur décide, le client affiche et prédit seulement son joueur.
4. La logique avance à pas fixe et ne dépend pas de l'horloge.
5. Une erreur dit ce qui manque et ce qui existe.
6. Une bibliothèque du moteur n'utilise ni `unwrap()` ni `expect()`, et `unsafe` est interdit sauf exception justifiée.
7. Une nouveauté arrive avec un test qui mesure son critère de réussite.

La [feuille de route](https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md) donne ce critère pour chaque étape.

Suite : [les technologies employées](Technologies), [les mesures](Performances) ou [contribuer](Contribuer).
