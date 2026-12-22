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
| Scripts | `write_script`, `read_script`, `check_script`, `script_api`, `reload_script` |
| Assets | `asset_info`, `asset_sync`, `asset_move`, `asset_import_settings`, `asset_reimport` |
| Compatibilité | `project_compat`, `upgrade_project`, `rollback_project` |
| Ressources | `list_resources`, `restart_resource`, `push_assets` |
| Serveur | `list_players`, `server_metrics`, `spawn_bots`, `kick_bots` |
| Physique | `mechanism_create` (porte, pont de corde, grue), `joint_create`, `joint_set`, `collider_fit`, `physics_raycast` |
| Véhicules | `vehicle_design`, `vehicle_part`, `vehicle_repair` ([Atelier de véhicules](Atelier-de-vehicules)), `vehicle_spawn`, `vehicle_set_params`, `vehicle_bench`, `vehicle_status` ([Voitures réalistes](Voitures-realistes)) |
| Espace | `space_system`, `space_ship`, `space_fly`, `space_board`, `space_state` ([Vaisseaux spatiaux](Vaisseaux-spatiaux)) |
| Pixel art | `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_generate` |
| Build | `build_game`, `build_status` |
| Fiabilité | `system_list`, `system_enable`, `tick_threads`, `test_panic`, `upgrade_files`, `session_record`, `session_stop`, `session_replay` |
| Découverte | `find_tools` (chercher un outil), `tool_coverage` (couverture par domaine) |

Et aussi : rendu, terrain, végétation, villes, animation, personnages, UI, audio, cinématiques, administration, déploiement… `find_tools` donne la liste à jour.

`screenshot` et `sprite_preview` renvoient une **image** : l'IA voit le résultat de son travail et peut se corriger.

## L'IA qui joue

L'IA peut aussi **jouer** à ton jeu : lire l'interface, appuyer sur les actions, observer la scène, filmer et écrire un **rapport de playtest** (« la quête 2 ne se termine pas si on parle au forgeron avant le maire »).

## Réflexion IA

Chaque script peut avoir un fichier `.seflow` à côté : le déroulé du script expliqué étape par étape, avec les lignes concernées et des liens vers le journal IA. L'éditeur l'affiche dans la vue **Réflexion IA** : tu comprends ce que fait un script sans lire le code.

## Textes et langues

« Traduis le menu de mon jeu en arabe et en hindi » suffit. Dans un écran `.seui`, un texte écrit `@menu.play` prend la traduction de cette clé ; l'IA remplit les langues avec `set_translations`, change celle du jeu avec `set_language`, puis vérifie sur une capture. En arabe et en hébreu, l'écran se met en miroir tout seul.

Avec `"rich": true`, une phrase mélange les styles et les icônes : `Appuie sur [icon=ui/e.png] pour [b]ouvrir[/b] [color=#f2782a]la porte[/color]`. Le même réglage existe sur le composant `UiLabel`.

Un nœud `input` est un champ de texte : nom du joueur, recherche, message. Il accepte toutes les écritures, claviers japonais et chinois compris. L'IA y écrit avec `ui_type`.

## Interface reliée au monde

- « Ajoute une minimap » : `ui_add_minimap` la pose et elle suit le joueur, sans autre réglage. Avec `full_map`, le jeu reçoit aussi une grande carte, avec légende et zoom ; un script l'ouvre par `ui.open("carte")`.
- « Montre la boulangerie sur la carte » : `add_map_marker`. Avec `edge`, le repère reste au bord quand le lieu est loin, comme un objectif de quête.
- « Pose un panneau "Ouvert" devant la porte » ou « affiche son nom au-dessus du marchand » : `add_world_panel`. Un écran `.seui` avec des boutons devient un écran cliquable dans la scène.
- « Je veux un style parchemin » : `ui_set_theme` change tous les écrans d'un coup et prévient si un texte devient peu lisible. Thèmes livrés : `forge`, `light`, `midnight`, `parchment`, `arcade`.
- « Fais arriver l'inventaire par le bas » : `ui_set_transition`.

L'accessibilité vient avec le moteur : importe l'écran d'options (`ui_import_template options`), et la taille du texte, le contraste, les sous-titres, le mouvement réduit et le filtre pour daltoniens agissent sur tout le jeu, 3D comprise.

Pour aller plus loin, voir [Un jeu accessible à tous](Accessibilite).

## Génération procédurale (Semis)

Une phrase suffit : « île avec forêt, un labyrinthe et un donjon sous la montagne ». L'outil `proc_graph_run` la transforme en **graphe Semis** (fichier `.seproc` lisible) et génère la zone : terrain, forêt avec clairières et lisières, labyrinthe sur un replat, donjon à clés sous le sommet avec son tunnel d'accès, chemins entre les lieux. Chaque contenu a aussi son outil (`proc_terrain`, `proc_forest`, `proc_maze`, `proc_dungeon`, `proc_caves`, `proc_rivers_roads`, `proc_village`, `proc_level_2d`). La même **graine** redonne exactement le même monde, chaque appel renvoie un aperçu de dessus et des points de vue pour vérifier par capture, et tout s'annule d'un Ctrl+Z. Dans l'éditeur, le panneau **Semis** montre le graphe en nœuds que l'on déplace, règle et relance.

## Matières (Patine)

« Mets un mur de briques mouillé sur la façade », « des pavés moussus par terre » : `patine_from_text` crée la matière, la pose à sa taille réelle et renvoie une image. L'IA peut aussi construire le graphe nœud par nœud (`patine_nodes`, `patine_edit`) et ouvrir un fichier de Material Maker. Voir [Créer des matières](Creer-des-matieres).

## Agents et mini IA (Instinct)

- **Agents autonomes** (`se_agents`) : plusieurs IA travaillent en parallèle sur un projet (par exemple la nuit).
- **Génération de contenu** (`se_gen`, `se_gamegen`) : objets, villages, voire un jeu entier en une conversation.
- **Vies des habitants** (outils `lives_*`) : « crée une ville de 100 habitants où l'on se souvient de tout » suffit. L'IA crée la ville, signale un vol ou déclenche un incendie, puis lit la vie d'un habitant, la chronique et qui est au courant de quoi.
- **Saisons et nature** (outils `season_*`, `plants_*`, `animals_*`) : « fais vivre les saisons », « plante un verger », « ajoute un troupeau de cerfs ». Voir [Saisons et nature](Saisons-et-nature).
- **Foules** (outils `crowd_*`) : « fais la queue devant la boutique », « cette famille marche ensemble », « les gardes se mettent à l'abri du joueur ». `crowd_status` dit si quelqu'un est bloqué ou chevauche son voisin.
- **Son en relief** (outils `audio_*`) : « mets une radio derrière la porte et vérifie qu'on l'entend moins une fois fermée » suffit. L'IA place le son, lit par où il arrive et combien il perd, puis enregistre ce qu'on entend à un endroit dans un fichier à écouter au casque.
- **Sons du monde** (outils `world_sound*`) : rien à demander, tout objet qui tombe, frotte ou marche sonne d'après sa matière. « Baisse les bruits de pas » ou « fais entendre du verre qui tombe sur du granit » suffisent pour régler ou essayer. Une vitre ou un mur qui casse s'entend aussi, et chaque éclat tinte en tombant.
- **Sens des PNJ** (outils `senses_*`) : « ajoute un garde qui fait sa ronde et cherche le joueur » suffit. L'IA crée le garde, règle sa vue et son ouïe, fait un bruit pour l'essayer et peut dire pourquoi il voit ou n'entend pas quelqu'un.
- **Destruction et objets mous** (outils `destruction_*` et `soft_body`) : « construis un mur de brique et casse-le avec une boule de 60 kg » suffit. L'IA choisit la matière, dit à quelle vitesse l'objet cède, le brise, puis le répare. « Pose une balle en mousse sur l'eau » marche aussi.
- **Bâtiments qui s'effondrent** (outils `structure_*` et `debris_clear`) : « construis un immeuble de cinq étages, retire deux poteaux et montre-moi ce qui tombe » suffit. Chaque poteau, poutre, dalle et mur porte vraiment sa charge. `structure_state` dit quelle part de sa résistance chaque élément emploie, donc lequel cédera le premier. « Rends porteuses les maisons des joueurs » vaut pour ce qu'ils ont déjà bâti. Une explosion (`gas_blast`), un feu (`heat_object`) ou une voiture font céder un appui comme dans la réalité.
- **Instinct, les mini IA locales** (`se_brain`, fichiers `.sebrain`) : de tout petits réseaux de neurones pour les PNJ, qui apprennent dans l'éditeur et tournent dans ton jeu sans Internet ni GPU.
