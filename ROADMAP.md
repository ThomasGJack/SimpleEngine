# ROADMAP — SimpleEngine

Règle : **une phase = une session Claude Code.** On ne passe à la phase suivante que si le critère de validation est rempli. Cocher `[x]` une fois validé et commité.

Légende : **Livrables** = ce qui doit exister. **Validé si** = test concret à réussir.

---

## Bloc A — Fondations (solo, local)

### [x] Phase 0 — Workspace
- **Livrables :** workspace Cargo, crates vides `core`, `render`, `editor`, `INDEX.md` initial, `.gitignore`, CI locale (`fmt`, `clippy`, `test`).
- **Validé si :** `cargo build` et `cargo clippy -- -D warnings` passent sans erreur.

### [x] Phase 1 — Fenêtre et sprite
- **Livrables :** fenêtre `winit`, init `wgpu`, affichage d'un sprite PNG, caméra 2D orthographique (Y vers le haut, 1 unité = 1 m), filtrage `nearest`/`linear`.
- **Validé si :** un sprite s'affiche à 60 FPS, redimensionnement de fenêtre sans crash, bascule nearest/linear visible.

### [x] Phase 2 — ECS, scènes, boucle fixe
- **Livrables :** `bevy_ecs` intégré, composants de base (`Transform`, `Sprite`, `Name`), chargement/sauvegarde `.sescene` (JSON avec `version`), boucle logique à pas fixe + interpolation du rendu, mode `--headless`.
- **Validé si :** une scène de 1000 sprites se charge et s'affiche ; sauvegarde puis rechargement donne un fichier identique ; `--headless` tourne 600 ticks et se ferme proprement.

### [x] Phase 3 — Système de commandes
- **Livrables :** crate `command` (`CreateEntity`, `DeleteEntity`, `SetComponent`…), historique undo/redo, journal (source, commande, résultat).
- **Validé si :** test automatisé : 50 commandes aléatoires, puis 50 undo → état initial identique.

### [x] Phase 4 — Luau et hot reload
- **Livrables :** crate `script` (`mlua` feature `luau`), sandbox, API ECS minimale exposée, hot reload via `notify`, erreurs avec fichier + ligne.
- **Validé si :** un script qui déplace un sprite est modifié pendant l'exécution → le changement s'applique sans redémarrer et la position actuelle est conservée.

### [x] Phase 5 — Serveur MCP
- **Livrables :** crate `mcp` (`rmcp`, HTTP `127.0.0.1` + stdio, token), outils : `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `run`, `pause`, `step`, `screenshot`, `get_logs`, `write_script`, `reload_script`. Tous passent par `command`.
- **Validé si :** Claude Code connecté crée 3 entités, prend une capture d'écran et la décrit correctement ; un `undo` dans le moteur annule l'action de l'IA.

### [x] Phase 6 — Éditeur de base
- **Livrables :** `egui_dock` avec panneaux Viewport (Play/Pause/Step), Console, Journal IA, Hiérarchie, Inspecteur, Assets. Paramètres > IA (MCP on/off, port, token, permissions, bouton « Copier la config » pour Claude Code / Codex / LM Studio).
- **Validé si :** **Test Pong** — une IA crée un Pong jouable de A à Z (`examples/pong`) uniquement via MCP, sans édition manuelle du code.

### [x] Phase 7 — Input, audio, UI en jeu
- **Livrables :** système d'actions (`input.toml`, `winit` + `gilrs`), `kira` avec bus musique/effets/UI, UI en jeu minimale (texte, image, bouton, focus clavier/manette, `taffy`), localisation par clés (JSON par langue).
- **Validé si :** le Pong a un menu principal traduit FR/EN, jouable au clavier et à la manette, avec musique et effets réglables séparément.

---

## Bloc B — Multijoueur

### [x] Phase 8 — Client / serveur
- **Livrables :** binaires `server` (headless) et `client`, `renet2`, handshake avec version de protocole et jeton de session, réplication des composants marqués, prédiction du joueur local, interpolation des autres.
- **Validé si :** 2 clients sur le même serveur se voient bouger de façon fluide avec 100 ms de latence simulée ; un client avec mauvaise version de protocole reçoit un message clair.

### [x] Phase 9 — AOI et montée en charge
- **Livrables :** AOI par grille (~50 m), delta + quantification, priorité par distance, tick lointain réduit, outils MCP `list_players`, `server_metrics`, `spawn_bots(n)`, `kick_bots`.
- **Validé si :** **200 bots** stables à 20 Hz, puis **1000 bots** avec tick moyen < 25 ms et < 20 Ko/s par client, mesurés par `server_metrics`.
- **Validé par :** `crates/server/tests/load.rs` en release (outils appelés via MCP HTTP) : 200 bots → tick moyen 0,66 ms, 20,0 Hz ; 1000 bots → tick moyen 3,97 ms (max 5,76), 19,99 Hz, 4,0 Ko/s par client en moyenne (max 7,3).

### [x] Phase 10 — Persistance et reconnexion
- **Livrables :** crate `persist` (PostgreSQL, `sqlx`), sauvegarde par lots + à la déconnexion, reconnexion automatique par jeton, `respawn_mode` dans `.seserver`.
- **Validé si :** on tue le serveur en pleine partie, on le relance → les clients se reconnectent seuls et réapparaissent à leur dernière position (ou au spawn selon la config).
- **Validé par :** `crates/server/tests/reconnect.rs` : vrai serveur + PostgreSQL tué par SIGKILL puis relancé, 3 clients UDP revenus seuls en ~4 s avec leur jeton, à leur position (écart < 5 cm) ; `respawn_mode = "spawn"` vérifié aussi.

---

## Bloc C — Contenu et mises à jour à chaud

### [x] Phase 11 — Ressources (niveau 1)
- **Livrables :** crate `resources`, manifeste `.seres`, dossiers `server/`, `client/`, `shared/`, commandes `restart <ressource>`, outils MCP `list_resources`, `restart_resource`.
- **Validé si :** 10 clients connectés, modification d'un script serveur et client d'une ressource → rechargement sans aucune déconnexion ni perte d'état.
- **Validé par :** `crates/client/tests/net_resources.rs` (10 clients UDP réels, `restart demo` dans la console du serveur).

### [x] Phase 12 — Streaming d'assets (niveau 2)
- **Livrables :** crate `assets`, hash par fichier, `.semanifest`, diff client/serveur, téléchargement HTTP en arrière-plan, purge du cache, chargement par zone, outil MCP `push_assets`.
- **Validé si :** remplacement d'une texture côté serveur → les clients la téléchargent et l'affichent sans redémarrer ; l'ancienne disparaît du cache.

### [ ] Phase 13 — Mise à jour du cœur (niveau 3)
- **Livrables :** annonce de mise à jour avec compte à rebours, sauvegarde monde + positions, écran de mise à jour côté client, redémarrage serveur, reconnexion automatique.
- **Validé si :** scénario complet avec 10 clients : annonce → redémarrage → tous reconnectés et repositionnés en moins de 30 s.
- **État :** partie 1 faite (annonce + compte à rebours, écran de mise à jour, instantané du monde, relance du serveur avec `--restore`). Reste la reconnexion automatique par jeton et la persistance des positions, livrées par la phase 10, puis le test à 10 clients.

---

## Bloc D — Outils créatifs et finition

### [x] Phase 14 — Éditeur pixel art
- **Livrables :** crate `pixel`, panneau éditeur (crayon, gomme, ligne, rectangle, cercle, remplissage, pipette, symétrie, calques, palette `.sepalette`, frames, onion skin), formats `.sesprite` / `.seanim`, export spritesheet rechargée à chaud, import Aseprite (`asefile`). Outils MCP `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate`.
- **Validé si :** l'IA crée via MCP un objet 32×32 animé (4 frames) qui apparaît en jeu sans redémarrage ; un humain peut l'éditer ensuite dans le panneau.

### [x] Phase 15 — Physique
- **Livrables :** collisions AABB maison (si pas déjà fait), puis `rapier2d` derrière un composant `RigidBody`, calculé côté serveur.
- **Validé si :** 500 objets physiques sur le serveur à 20 Hz, état identique entre deux exécutions avec les mêmes entrées.
- **Fait :** `crates/physics/tests/determinism.rs` (500 objets, 400 ticks à 20 Hz, deux exécutions identiques octet pour octet, 0,44 ms par tick en release, moteur headless = celui du serveur).

### [x] Phase 16 — Build et Steam
- **Livrables :** bouton « Build » (runtime release sans éditeur ni MCP + `.sepak`), crate `platform` avec `steamworks` (succès, Steam Cloud pour les réglages, overlay) derrière une feature.
- **Validé si :** le build produit un dossier prêt à envoyer sur Steam, qui se lance sur un PC sans Rust installé.

---

## Bloc E — 3D

### [x] Phase 17 — Rendu 3D de base
- **Livrables :** chargement `.glb` (`gltf`), caméra perspective, lumière directionnelle, matériaux PBR simples, ombres basiques.
- **Validé si :** une scène 3D importée depuis Blender s'affiche correctement et se modifie via MCP.

### [x] Phase 18 — 3D multijoueur
- **Livrables :** AOI en 3D, `rapier3d`, animations squelettiques.
- **Validé si :** 200 bots en 3D stables à 20 Hz.

---

## Jalons

| Jalon | Après la phase | Signification |
|---|---|---|
| Test Pong | 6 | Le pilotage par IA fonctionne |
| Premier multi | 8 | 2 joueurs se voient |
| 1000 bots | 9 | La cible de performance est atteinte |
| Façon FiveM | 13 | Mises à jour à chaud complètes |
| Premier jeu Steam | 16 | Un jeu SimpleEngine peut sortir |
