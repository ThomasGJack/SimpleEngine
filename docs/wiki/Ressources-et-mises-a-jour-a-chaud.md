# Ressources et mises à jour à chaud

Un jeu en ligne change sans arrêt : un prix à corriger, une nouvelle quête, une image à remplacer. Cette page explique comment découper ton jeu en ressources et le mettre à jour pendant que les joueurs sont connectés.

## Une ressource

Une **ressource** est un dossier qui contient une partie du jeu : l'inventaire, les quêtes, une boutique. Si tu as déjà géré un serveur FiveM, c'est la même idée.

```
resources/
  boutique/
    boutique.seres      le manifeste : nom, version, dépendances, scripts
    server/main.luau    ce qui tourne sur le serveur
    client/main.luau    ce qui tourne chez chaque joueur
    shared/prix.luau    ce qui sert des deux côtés
    assets/             images, sons, modèles
```

Le manifeste est un court fichier TOML :

```toml
version = 1
name = "boutique"                       # le même nom que le dossier
description = "Vend des outils"
resource_version = "1.0.0"
dependencies = ["inventaire"]           # démarrées avant celle-ci
server_scripts = ["server/main.luau"]
client_scripts = ["client/main.luau"]
shared_scripts = ["shared/prix.luau"]
```

Un nom de ressource s'écrit en minuscules, avec des chiffres, `_` ou `-`. Les scripts cités dans le manifeste sont **globaux** : ils n'appartiennent à aucune entité, leurs fonctions n'ont donc pas de paramètre `self`. Les autres fichiers `.luau` du dossier s'attachent à une entité comme n'importe quel script, avec le chemin `boutique/server/coffre.luau`.

Demande à l'IA « crée une ressource boutique » : elle utilise `create_resource`, `write_script` puis `start_resource`.

## Les commandes du serveur

Lance le serveur avec le dossier des ressources :

```bash
cargo run -p server -- --config assets/server.seserver --resources assets/resources
```

Puis écris dans sa console :

| Commande | Effet |
|---|---|
| `list` | Affiche les ressources, leur version et leur état |
| `start boutique` | Démarre la ressource et ses dépendances |
| `stop boutique` | L'arrête, avec celles qui en dépendent |
| `restart boutique` | La recharge pendant la partie |
| `ensure boutique` | La démarre, ou la recharge si elle tourne déjà |
| `refresh` | Relit le dossier pour trouver les nouvelles ressources |
| `help` | Rappelle ces commandes |

## Trois niveaux de mise à jour

### 1. Les scripts : personne ne s'en aperçoit

`restart boutique` recompile les scripts du serveur et envoie les nouveaux scripts à chaque joueur. Personne n'est déconnecté. Rien n'est perdu, à condition de ranger l'état du jeu dans les composants et pas dans les scripts ([pourquoi](Concepts-du-moteur)). La fonction `on_start` des scripts globaux est appelée de nouveau.

### 2. Les images, les sons et les modèles : en arrière-plan

Le moteur calcule l'empreinte de chaque fichier. Le client compare cette liste à son cache et ne télécharge que ce qui a changé, puis remplace les images sans redémarrer.

Cette diffusion passe par un processus à part, lancé avec le client du dépôt :

```bash
cargo run -p client -- ma_scene.sescene --serve-assets 127.0.0.1:7879 --mcp    # publie le dossier d'assets
cargo run -p client -- ma_scene.sescene --asset-server http://127.0.0.1:7879   # télécharge et suit les changements
```

L'outil `push_assets` du premier annonce les fichiers modifiés.

> [!NOTE]
> Le programme `server` ne diffuse pas encore lui-même les images et les sons du jeu.

### 3. Le moteur : une courte coupure

Pour changer le programme du serveur, écris `update 30 Nouvelle version` dans sa console :

1. les joueurs voient un compte à rebours de 30 secondes ;
2. le serveur enregistre les joueurs et le monde, puis s'arrête ;
3. il redémarre avec le nouveau programme et recharge le monde ;
4. les joueurs se reconnectent tout seuls, sans se réidentifier.

`respawn_mode` dans le fichier `.seserver` choisit où ils réapparaissent : `"last_position"` (là où ils étaient) ou `"spawn"` (au point de départ). Un test du moteur fait vivre cette mise à jour à dix joueurs connectés, qui doivent tous être revenus en moins de 30 secondes.

Si la nouvelle version change la façon de communiquer, un jeu trop ancien est refusé avec un message clair : « Ton jeu n'est plus à jour […]. Installe la dernière version. »

## Les ressources fournies

Elles sont dans [`assets/resources/`](https://github.com/ThomasGJack/SimpleEngine/tree/main/assets/resources) :

| Ressource | Ce qu'elle apporte |
|---|---|
| `inventaire` | Objets, fabrication, boutiques, argent |
| `quetes` | Quêtes à embranchements, dialogues à choix, compétences, métiers |
| `survie` | Faim, soif, récolte, cultures, chasse |
| `rp` | Logements et clés, téléphone, police, médecins |
| `vie` | Besoins, humeurs et relations des personnages |
| `mmo` | Classes, groupes, donjons, hôtel des ventes |
| `pnj` | Personnages avec une routine et une mémoire |
| `mini-vie` | Villageois guidés par une mini IA |
| `demo` | Une petite ressource à recharger pour essayer |

Leurs fonctions sont décrites dans l'[API Luau](API-Luau) et présentées dans [Systèmes de jeu](Systemes-de-jeu).

Suite : [mettre un serveur en ligne](Deployer-un-serveur), [administrer un serveur](Administrer-un-serveur) ou [ouvrir son jeu aux mods](Mods).
