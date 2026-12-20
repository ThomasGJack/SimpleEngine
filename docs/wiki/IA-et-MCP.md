# L'IA et le MCP

Le **MCP** (Model Context Protocol) est un protocole ouvert qui permet à un assistant IA d'utiliser des outils. SimpleEngine expose **plus de 200 outils** qui couvrent tout le moteur : l'IA peut faire tout ce que tu fais dans l'éditeur.

## Sécurité

- Le serveur MCP écoute **uniquement sur `127.0.0.1`** (ta machine), jamais sur le réseau.
- Un **jeton** secret est obligatoire (`<projet>/.simpleengine/mcp.toml`, ignoré par Git).
- **Permissions par client** : `read`, `scenes`, `scripts`, `run`.
- **Confirmation** avant toute suppression ou écrasement.
- Chaque appel est noté dans le **journal IA** et passe par le système de commandes : **Ctrl+Z** l'annule.

## Les groupes d'outils

| Groupe | Exemples d'outils |
|---|---|
| Scène | `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `new_scene` |
| Exécution | `run`, `pause`, `step`, `screenshot`, `get_logs` |
| Scripts | `write_script`, `check_script`, `reload_script` |
| Ressources | `list_resources`, `restart_resource`, `push_assets` |
| Serveur | `list_players`, `server_metrics`, `spawn_bots`, `kick_bots` |
| Pixel art | `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_generate` |
| Build | `build_game`, `build_status` |
| Découverte | `find_tools` (chercher un outil), `tool_coverage` (couverture par domaine) |

Et aussi : rendu, terrain, végétation, villes, animation, personnages, UI, audio, cinématiques, administration, déploiement… `find_tools` donne la liste à jour.

`screenshot` et `sprite_preview` renvoient une **image** : l'IA voit le résultat de son travail et peut se corriger.

## L'IA qui joue

L'IA peut aussi **jouer** à ton jeu : lire l'interface, appuyer sur les actions, observer la scène, filmer et écrire un **rapport de playtest** (« la quête 2 ne se termine pas si on parle au forgeron avant le maire »).

## Réflexion IA

Chaque script peut avoir un fichier `.seflow` à côté : le déroulé du script expliqué étape par étape, avec les lignes concernées et des liens vers le journal IA. L'éditeur l'affiche dans la vue **Réflexion IA** : tu comprends ce que fait un script sans lire le code.

## Agents et mini IA (Instinct)

- **Agents autonomes** (`se_agents`) : plusieurs IA travaillent en parallèle sur un projet (par exemple la nuit).
- **Génération de contenu** (`se_gen`, `se_gamegen`) : objets, villages, voire un jeu entier en une conversation.
- **Instinct, les mini IA locales** (`se_brain`, fichiers `.sebrain`) : de tout petits réseaux de neurones pour les PNJ, qui apprennent dans l'éditeur et tournent dans ton jeu sans Internet ni GPU.
