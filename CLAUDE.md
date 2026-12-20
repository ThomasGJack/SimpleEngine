# CLAUDE.md — SimpleEngine

Moteur de jeu de **SimpleGames**, assisté par IA via MCP, pensé pour des jeux **multijoueur massifs** (cible : 1000 joueurs par serveur) en 2D puis 3D.
Genres visés : rythme lent — MMO, survie, RP, Life, type Sims.

Le propriétaire du projet (Thomas) est francophone : **toutes les réponses, commentaires de commit et docs en français.** Le code (identifiants, noms de fonctions) reste en anglais.

---

## 1. Workflow obligatoire

1. **Lire `INDEX.md` en premier.** Il dit où se trouve chaque crate, module et fonction importante.
2. Ouvrir **uniquement** les fichiers ciblés par la tâche. Ne jamais charger tout le code.
3. Lire `ROADMAP.md` pour savoir quelle phase est en cours. **Une session = une phase (ou une sous-tâche de phase).** Ne pas anticiper les phases suivantes.
4. Après chaque ajout ou déplacement de module/fonction publique : **mettre à jour `INDEX.md`** dans le même commit.
5. Une phase est terminée uniquement si son **critère de validation** (dans `ROADMAP.md`) est rempli et testé. Cocher la phase dans `ROADMAP.md`.
6. `cargo fmt`, `cargo clippy -- -D warnings` et `cargo test` doivent passer avant de déclarer une tâche finie.
7. Décisions techniques : voir `docs/decisions.md`. Ne pas changer une décision validée sans le demander à Thomas.

---

## 2. Règles d'or de l'architecture

1. **L'état vit dans l'ECS, jamais dans les scripts Luau.** Un script doit pouvoir être rechargé à tout moment sans perte (inventaires, positions, stats).
2. **Tout passe par le système de commandes** (`crates/command`). Éditeur, MCP et scripts utilisent les mêmes `Command`. Cela donne undo/redo et le journal IA gratuitement.
3. **Serveur autoritaire.** Le client affiche, prédit son propre déplacement et interpole les autres. Il ne décide jamais d'un résultat de gameplay.
4. **Boucle à pas fixe.** Logique à 20 Hz côté serveur (configurable), rendu libre avec interpolation côté client. La logique doit être déterministe.
5. **Tout en texte.** Scènes, prefabs, ressources, configs : JSON ou TOML lisibles. Chaque fichier de données a un champ `"version"`.
6. **Headless possible.** Le moteur doit tourner sans fenêtre (`--headless`) pour le serveur, les tests et l'IA.
7. **Erreurs lisibles par une IA.** Chaque erreur dit ce qui manque et ce qui existe (ex. « entité 42 introuvable, IDs existants : 1, 2, 7 »).
8. **Pas de `unwrap()` / `expect()`** hors tests et prototypes jetables. Utiliser `anyhow` (binaires) et `thiserror` (bibliothèques).

---

## 3. Stack technique

| Rôle | Choix |
|---|---|
| Langage | Rust stable, workspace Cargo multi-crates |
| Fenêtre / input | `winit`, `gilrs` (manettes) |
| Rendu | `wgpu` |
| Maths | `glam` |
| ECS | `bevy_ecs` (seul, sans Bevy complet) |
| Scripting | Luau via `mlua` (feature `luau`), sandbox activée |
| Éditeur | `egui`, `egui-wgpu`, `egui-winit`, `egui_dock` |
| MCP | `rmcp` — transport Streamable HTTP (défaut, `127.0.0.1` uniquement) + stdio |
| Async | `tokio`, uniquement dans les threads réseau / MCP |
| Réseau jeu | `renet2` (UDP) + réplication par composants maison |
| Persistance serveur | PostgreSQL via `sqlx` |
| Audio | `kira` (bus : musique, effets, UI) |
| Physique 2D | AABB maison d'abord, `rapier2d` plus tard |
| UI en jeu | Système maison + `taffy` (layout) — **egui est réservé à l'éditeur** |
| Sérialisation | `serde`, `serde_json`, `toml` |
| Hot reload fichiers | `notify` |
| Images | `image` |
| 3D (plus tard) | `gltf` (.glb uniquement) |
| Steam (plus tard) | `steamworks`, dans `crates/platform`, derrière une feature Cargo |

Conventions : Y vers le haut, 1 unité = 1 mètre. Assets : PNG, OGG, .glb.

---

## 4. Structure du workspace

```
simpleengine/
  CLAUDE.md
  INDEX.md
  ROADMAP.md
  docs/
    decisions.md
  crates/
    core/        # boucle à pas fixe, temps, scène, chargement .sescene/.seprefab
    ecs/         # composants de base, enregistrement, sérialisation des composants
    command/     # enum Command, exécution, historique undo/redo, journal
    render/      # wgpu : sprites, batching, caméra, capture d'écran
    script/      # mlua/Luau : sandbox, API exposée, hot reload
    input/       # système d'actions (input.toml), winit + gilrs
    audio/       # kira
    net/         # protocole, réplication, AOI, prédiction, interpolation
    server/      # binaire serveur headless
    client/      # binaire client (runtime du jeu)
    persist/     # PostgreSQL (sqlx), sauvegarde par lots
    resources/   # système de ressources, manifestes, hot reload niveaux 1-3
    assets/      # cache, hash, streaming, .sepak
    mcp/         # serveur rmcp, définition des outils
    editor/      # binaire éditeur egui + panneaux
    pixel/       # éditeur pixel art (.sesprite, .seanim, .sepalette)
    ui/          # UI en jeu (taffy)
    i18n/        # localisation (clés + fichiers JSON par langue)
    platform/    # Steam (plus tard)
  examples/
    pong/        # projet de test (validation phase 6)
```

Créer un crate seulement quand la phase en cours en a besoin.

---

## 5. Formats de fichiers SimpleEngine

Préfixe d'extension : **`.se`**. Contenu toujours lisible (JSON/TOML), sauf `.sepak`.

| Extension | Contenu | Format |
|---|---|---|
| `.seproj` | Projet de jeu (nom, version, filtre 2D, ressources activées) | TOML |
| `.sescene` | Scène / carte (entités + composants) | JSON |
| `.seprefab` | Modèle d'entité réutilisable | JSON |
| `.seres` | Manifeste d'une ressource | TOML |
| `.sepak` | Archive d'assets pour la distribution | Zip |
| `.semanifest` | Liste des assets + hash pour le streaming | JSON |
| `.seserver` | Config serveur (port, slots, tick, `respawn_mode`) | TOML |
| `.sesprite` | Sprite pixel art éditable (calques, frames, palette) | JSON |
| `.seanim` | Animations d'une spritesheet | JSON |
| `.sepalette` | Palette du projet | JSON |
| `.sebrain` | Mini IA : sens, actions, architecture, hash des poids (+ `.sebrain.bin` binaire à côté) | TOML |
| `.sedemo` | Démonstrations enregistrées pour l'imitation d'une mini IA (entrées perçues + actions) | JSON |
| `.setalk` | Modèle de dialogue maison : architecture, fiche du PNJ, lore, historique des versions notées (+ `.setalk.bin` : tokeniseur et poids) | TOML |
| `.seflow` | Déroulé expliqué d'un script (étapes, lignes, liens journal IA), à côté du `.luau` | JSON |

Scripts : `.luau`. Assets standards : `.png`, `.ogg`, `.glb`.

Filtrage 2D : `filter = "nearest" | "linear"` dans le `.seproj`, surchargeable par asset (HD et pixel art mélangeables).

---

## 6. Ressources (façon FiveM)

Un jeu = un ensemble de ressources indépendantes :

```
resources/
  inventaire/
    inventaire.seres
    server/*.luau
    client/*.luau
    shared/*.luau
    assets/
```

Mises à jour à chaud sur 3 niveaux :

| Niveau | Change | Comportement |
|---|---|---|
| 1. Scripts | Luau d'une ressource | `restart <ressource>` : rechargement serveur + clients, aucune déconnexion |
| 2. Assets | PNG/OGG/glb | Diff de manifeste par hash, téléchargement HTTP en arrière-plan, purge des anciens |
| 3. Cœur | Moteur / protocole | Annonce, sauvegarde monde + positions, écran de mise à jour, reconnexion auto par jeton, réapparition selon `respawn_mode = "last_position" \| "spawn"` |

Le handshake réseau porte une **version de protocole** : client trop ancien → message « Mets à jour via Steam ».

---

## 7. Luau

- Syntaxe Luau avec **types annotés** sur les fonctions publiques.
- Sandbox : aucun accès fichiers, réseau ou OS. Seule l'API moteur exposée est disponible.
- Les scripts lisent/écrivent l'ECS via l'API (`entity.get`, `entity.set`, `world.query`…), jamais de table globale persistante.
- Chaque erreur Luau remonte dans la console de l'éditeur et dans `get_logs` (MCP) avec fichier + ligne.

---

## 8. MCP

- Écoute sur `127.0.0.1` uniquement, jamais `0.0.0.0`. Token obligatoire.
- Un outil = une action simple. Pas d'outil fourre-tout.
- Chaque outil renvoie un résultat structuré + un message d'erreur explicite.
- Chaque appel est enregistré dans le journal IA (client, outil, paramètres, résultat) et passe par `Command` (annulable).
- Permissions par client : `read`, `scenes`, `scripts`, `run`. Confirmation avant suppression/écrasement.

Outils prévus (à implémenter selon la roadmap) :

| Groupe | Outils |
|---|---|
| Scène | `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene` |
| Exécution | `run`, `pause`, `step(n)`, `screenshot`, `get_logs` |
| Scripts | `write_script`, `check_script` (luau-analyze), `reload_script` |
| Ressources | `list_resources`, `restart_resource`, `push_assets` |
| Serveur | `list_players`, `server_metrics`, `spawn_bots(n)`, `kick_bots` |
| Pixel art | `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate` |

`screenshot` et `sprite_preview` renvoient une image PNG (base64) pour que l'IA vérifie son travail.

---

## 9. Réseau (cible 1000 joueurs, rythme lent)

- Tick serveur 20 Hz (10 Hz pour les entités lointaines).
- **AOI par grille** (cellules ~50 m) : un client ne reçoit que les cellules voisines.
- Delta + quantification (positions 16 bits) + priorité par distance. Objectif < 20 Ko/s par joueur.
- Prédiction uniquement pour le déplacement du joueur local ; interpolation pour les autres. Pas de rollback.
- Composants répliqués marqués explicitement (`#[replicated]` ou registre équivalent).
- Persistance PostgreSQL par lots + à chaque déconnexion.

---

## 10. Commandes utiles

```
cargo build
cargo run -p editor
cargo run -p server -- --headless
cargo run -p client
cargo test
cargo clippy -- -D warnings
cargo fmt
```

Pré-requis Windows : `rustup` (stable) + Visual Studio Build Tools (C++), nécessaires pour compiler Luau via `mlua`.

---

## 11. À ne pas faire

- Ajouter une dépendance non listée sans le signaler et justifier.
- Utiliser egui pour l'UI en jeu.
- Mettre de l'état de gameplay dans des variables Luau.
- Faire décider le client (dégâts, inventaire, argent…).
- Exposer le serveur MCP hors localhost.
- Coder plusieurs phases de la roadmap en une seule session.
- Oublier de mettre à jour `INDEX.md`.
