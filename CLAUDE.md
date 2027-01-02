# CLAUDE.md — guide pour les assistants IA

Ce fichier s'adresse aux assistants IA (Claude Code, Codex, etc.) qui contribuent à **SimpleEngine**. Les contributeurs humains trouveront la même chose, en plus détaillé, dans [`CONTRIBUTING.md`](CONTRIBUTING.md) et le [wiki](https://github.com/ThomasGJack/SimpleEngine/wiki).

SimpleEngine est le moteur de jeu de **SimpleGames** : 2D et 3D, écrit en Rust, piloté par l'IA via MCP. Son objectif premier est de **permettre à tout le monde de créer un jeu vidéo**. Il est optimisé pour les sujets techniques pointus (multijoueur massif avec 1000 joueurs par serveur, mobile, 2D et 3D, rendu) afin qu'un débutant puisse réaliser un jeu ambitieux.

**Langue :** réponses, messages de commit, documentation et commentaires en **français**. Le code (identifiants, noms de fonctions, de types) reste en **anglais**.

---

## 1. Avant de coder

1. **Lire [`INDEX.md`](INDEX.md) en premier** : il indique où se trouve chaque crate, module et fonction publique importante.
2. N'ouvrir **que** les fichiers concernés par la tâche. Ne jamais charger tout le code.
3. Lire [`ROADMAP.md`](ROADMAP.md), la ligne directrice : ses règles, l'ordre par vagues et la phase visée. Les phases terminées sont dans [`docs/roadmap-archive.md`](docs/roadmap-archive.md). **Une tâche = une phase (ou une sous-partie de phase).** Ne pas anticiper les phases suivantes.
4. Les décisions techniques validées sont dans [`docs/decisions.md`](docs/decisions.md). Ne pas en changer une sans l'accord du mainteneur.

## 2. Avant de rendre

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` et `cargo test --workspace` passent (scripts : `scripts/ci.sh`, `scripts/ci.ps1`).
- **`INDEX.md` est mis à jour dans le même commit** dès qu'un module ou une fonction publique est ajouté ou déplacé.
- Une phase n'est terminée que si son **critère de validation** (`ROADMAP.md`) est rempli et testé, y compris par MCP pour les phases 110 et suivantes ; on coche alors la phase.
- La section « Non publié » de [`CHANGELOG.md`](CHANGELOG.md) décrit le changement.
- Branche nommée d'après le sujet (`phase-68-dialogue`, `fix/installeur-raccourcis`…). Le travail rejoint la **PR d'intégration** en cours (branche `chore/integration-lot-<N>`, en brouillon vers `main`, qui suit `.github/pull_request_template.md`) au lieu d'ouvrir une PR par sujet.
- **Pas de CI GitHub à chaque push** : une PR en brouillon ne lance aucun job. On compile et on teste en local (PC fixe pour les grosses compilations) ; la CI complète ne part qu'une fois, quand la PR d'intégration est terminée et sans bug connu, puis on fusionne. Détails : [`docs/ci.md`](docs/ci.md), « Flux de travail ».

---

## 3. Règles d'architecture

1. **L'état vit dans l'ECS, jamais dans les scripts Luau.** Un script peut être rechargé à tout moment sans perte (inventaires, positions, stats).
2. **Tout passe par le système de commandes** (`crates/command`). Éditeur, MCP et scripts utilisent les mêmes `Command` : undo/redo et journal IA sont gratuits.
3. **Serveur autoritaire.** Le client affiche, prédit son propre déplacement et interpole les autres. Il ne décide jamais d'un résultat de gameplay.
4. **Boucle à pas fixe.** Logique à 20 Hz côté serveur (configurable), rendu libre avec interpolation côté client. La logique est déterministe.
5. **Tout en texte.** Scènes, prefabs, ressources, configs : JSON ou TOML lisibles, avec un champ `"version"`.
6. **Headless possible.** Le moteur tourne sans fenêtre (`--headless`) pour le serveur, les tests et l'IA.
7. **Erreurs lisibles par une IA.** Chaque erreur dit ce qui manque et ce qui existe (« entité 42 introuvable, IDs existants : 1, 2, 7 »).
8. **Pas de `unwrap()` / `expect()`** hors tests. `anyhow` dans les binaires, `thiserror` dans les bibliothèques. `unsafe` est interdit par les lints du workspace.

## 4. Stack

| Rôle | Choix |
|---|---|
| Langage | **Rust 1.100**, épinglé par `rust-toolchain.toml` (rustup l'installe tout seul), workspace multi-crates |
| Fenêtre, entrées | `winit`, `gilrs` |
| Rendu | `wgpu` (Vulkan, DirectX 12, Metal) |
| Maths | `glam` |
| ECS | `se_ecs`, avec notre copie améliorée de `bevy_ecs` dans `vendor/` |
| Scripts | Luau via `mlua` (feature `luau`), sandbox activée |
| Éditeur | `egui`, `egui-wgpu`, `egui-winit`, `egui_dock` |
| UI en jeu | maison + `taffy`, textes mis en forme par `parley` (**egui est réservé à l'éditeur**) |
| MCP | `rmcp`, Streamable HTTP sur `127.0.0.1` + stdio |
| Async | `tokio`, uniquement dans les threads réseau et MCP |
| Réseau | `renet2` (UDP) + réplication par composants |
| Persistance | PostgreSQL via `sqlx` |
| Audio | `kira` (console : bus standard et bus du projet, limiteur), sortie `cpal` |
| Réalité virtuelle | OpenXR par `openxr` et `ash`, uniquement dans `crates/openxr` |
| Physique | `rapier2d` / `rapier3d` |
| Données | `serde`, `serde_json`, `toml` ; hot reload `notify` ; images `image` ; 3D `gltf` (.glb) |
| Steam | `steamworks` dans `crates/platform`, derrière une feature |

Conventions : Y vers le haut, 1 unité = 1 mètre. Assets : PNG, OGG, .glb.

Ajouter une dépendance hors de cette liste : le signaler et le justifier dans la PR.

**Tout en Rust :** une brique existante n'est reprise que si elle est en Rust, très bonne et modifiable pour SE. Exceptions dans `docs/decisions.md` (Luau, Steam, Tracy).

**Juste d'abord, rapide ensuite :** lumière, physique et ragdolls partent des lois physiques et sont comparés à une référence, puis optimisés à fond sans changer le résultat (règle complète dans `ROADMAP.md`, « Règles »). Vérifier les reflets et les ombres sur une capture avant de rendre.

## 5. Organisation

- Bibliothèques : `crates/<nom>`, paquet `se_<nom>` (ex. `se_core`, `se_render`). Binaires courts : `editor`, `client`, `server`, `simpleengine-setup` (installeur).
- `assets/` : assets du moteur et ressources officielles ; `examples/` : projets d'exemple ; `demos/` : démos techniques, hors installeur ; `tools/` : scripts de génération (Blender, logo…) ; `docs/` : documentation, dont le wiki dans `docs/wiki/`.
- Créer un crate seulement quand la phase en cours en a besoin.

La liste complète et à jour des crates est dans `INDEX.md`.

## 6. Formats de fichiers

Extension préfixée par **`.se`**, contenu toujours lisible (sauf `.sepak`).

| Extension | Contenu | Format |
|---|---|---|
| `.seproj` | Projet de jeu (nom, version, filtre 2D, ressources activées) | TOML |
| `.sescene` | Scène / carte (entités + composants) | JSON |
| `.seprefab` | Objet prêt à poser : modèles, scripts, sons, collisions et réglages reliés, posé en un geste | JSON |
| `.seres` | Manifeste d'une ressource | TOML |
| `.sepak` | Archive d'assets pour la distribution | Zip |
| `.semeta` | Fiche d'un asset, à côté de lui : identifiant stable, anciens chemins, réglages d'import | TOML |
| `.semanifest` | Liste des assets + hash pour le streaming | JSON |
| `.selight` | Lumière précalculée du décor fixe : soleil et lampes du calcul, réglages (+ `.selight.bin` : valeurs compressées) | TOML |
| `.seserver` | Config serveur (port, slots, tick, `respawn_mode`, `[brain_learning]`) | TOML |
| `.sesprite` / `.seanim` / `.sepalette` | Pixel art : sprite éditable, animations, palette | JSON |
| `.seui` | Écran d'UI en jeu (menus, HUD, superpositions) | JSON |
| `.sebrain` | Mini IA : sens, actions, architecture, hash des poids (+ `.sebrain.bin`) | TOML |
| `.sedemo` | Démonstrations enregistrées pour l'imitation d'une mini IA | JSON |
| `.setalk` | Modèle de dialogue maison : architecture, fiche du PNJ, lore, versions notées (+ `.setalk.bin` : tokeniseur et poids) | TOML |
| `.seflow` | Déroulé expliqué d'un script, à côté du `.luau` | JSON |
| `.setrail` | Trajet enregistré ou généré Sillage (un échantillon par tick : position, rotation, vitesse, entrées) | JSON |
| `.sesession` | Partie rejouable : état de départ, entrées et empreinte de l'état à chaque tick (reproduire un bug) | JSON |
| `.seblackbox` | Boîte noire : mesures du moteur et de la machine deux fois par seconde, à-coups, événements et contenu de la mémoire d'une partie (une ligne JSON par élément) | JSON |
| `.seproc` | Graphe de génération procédurale Semis (nœuds, graine) | JSON |
| `.sepatine` | Matière Patine : graphe de nœuds, réglages simples, taille réelle (+ dossier `.patine` : images PNG et `patine.json`) | JSON |
| `.setree` | Arbre d'une phrase : espèce, âge, saison, santé, neige, vent, graine | JSON |
| `.seface` | Clip de capture faciale Miroir (canaux du visage par image) | JSON |
| `.sefigure` | Personnage réaliste Figure (corps, visage, peau, cheveux, yeux, dents, tenue) | JSON |
| `.seclip` | Clip d'animation créé dans l'éditeur Pantin (clés sur les os, courbes, couches, IK, poses) | JSON |
| `.sejourney` | Parcours rejouable de l'éditeur : clics, touches et vérifications (tests, `run_journey`) | JSON |
| `.semodpack` | Modpack : liste de mods épinglés par version et empreinte, partageable par fichier ou code court | TOML |
| `.semod` | Mod d'un jeu : dossier ou archive avec manifeste `mod.toml` (id, semver, compatibilité, dépendances, permissions, signature), `assets/`, `patches/` | Zip + TOML |
| `.sesave` | Partie enregistrée par un joueur : scène, état des scripts, données du jeu, titre et temps de jeu | JSON |
| `.serelief` | Terrain volumique Relief (région, sol de base, sculptures) | JSON |
| `.semat` | Matériaux réels ajoutés par un jeu ou un mod (`materials/` des assets) : grandeurs avec unité et source, couleur, finitions, tenue à la chaleur et au feu | TOML |
| `.seref` | Références du tableau de fidélité : valeur attendue, unité, source, tolérance, et la scène ou le banc qui la mesure | TOML |

Autres fichiers des assets, en TOML : `input.toml` (touches), `loading.toml` (écran de chargement : style, couleurs, logo, astuces, étapes, bouton), `render.toml` (échelle de lumière du projet : `light_scale = "real"` ou `"classic"`). À côté du `.seproj` : `publication.toml` (page du jeu publié : titre, présentation, âge, commandes, image, visibilité).

Scripts : `.luau`. Filtrage 2D : `filter = "nearest" | "linear"` dans le `.seproj`, surchargeable par asset.

## 7. Ressources et mises à jour à chaud

Un jeu est un ensemble de ressources indépendantes (`resources/<nom>/<nom>.seres`, `server/`, `client/`, `shared/`, `assets/`), mises à jour sur trois niveaux :

| Niveau | Change | Comportement |
|---|---|---|
| 1. Scripts | Luau d'une ressource | `restart <ressource>` : rechargement serveur + clients sans déconnexion |
| 2. Assets | PNG / OGG / glb | Diff de manifeste par hash, téléchargement en arrière-plan |
| 3. Cœur | Moteur / protocole | Sauvegarde du monde, écran de mise à jour, reconnexion par jeton, `respawn_mode` |

Le handshake réseau porte une **version de protocole** : un client trop ancien reçoit un message clair.

## 8. Luau

- Types annotés sur les fonctions publiques.
- Sandbox : aucun accès fichiers, réseau ou OS ; seule l'API moteur est disponible.
- Lecture et écriture de l'ECS par l'API (`entity.get`, `entity.set`, `world.query`…), jamais de table globale persistante.
- Chaque erreur remonte dans la console de l'éditeur et dans `get_logs` (MCP) avec fichier et ligne.

## 9. MCP

- Écoute sur `127.0.0.1` uniquement, jamais `0.0.0.0`. Token obligatoire.
- Un outil = une action simple, un résultat structuré et une erreur explicite. Son champ `hints` (`ToolHints`) dit ce que son code fait vraiment ; en cas de doute, le plus risqué.
- Une IA ne lit d'une description que 2 048 caractères, mots-clés compris, et cherche souvent en anglais : l'essentiel dans la première phrase, chaque nombre avec son unité et sa valeur par défaut dans le schéma, une ligne de mots anglais dans `KEYWORDS` (`crates/mcp/src/reach.rs`). Le test `public_api` le contrôle.
- Toute nouveauté (phases 110 et suivantes) se crée, se règle et se teste par MCP dès sa sortie, avec des réglages par défaut qui marchent pour un débutant.
- Chaque appel est enregistré dans le journal IA et passe par `Command` (annulable).
- Permissions par client : `read`, `scenes`, `scripts`, `run`. Confirmation avant suppression ou écrasement.
- `screenshot` et `sprite_preview` renvoient une image PNG pour que l'IA vérifie son travail.

## 10. Réseau

- Tick serveur 20 Hz (10 Hz pour les entités lointaines), AOI par grille (~50 m).
- Delta + quantification (positions 16 bits) + priorité par distance : objectif < 20 Ko/s par joueur.
- Prédiction du seul joueur local, interpolation des autres, pas de rollback.
- Composants répliqués marqués explicitement. Persistance PostgreSQL par lots et à chaque déconnexion.

## 11. Commandes

```
cargo build
cargo run -p editor
cargo run -p client
cargo run -p server -- --headless
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Toolchain : `rustup` installe automatiquement Rust 1.100 (`rust-toolchain.toml`) au premier `cargo` ; sans rustup, installer cette version à la main. Windows : Visual Studio Build Tools (C++) en plus, nécessaires pour compiler Luau. Linux : voir les paquets listés dans `.github/workflows/ci.yml`.

## 12. À ne pas faire

- Ajouter une dépendance non listée sans le signaler.
- Utiliser egui pour l'UI en jeu.
- Mettre de l'état de gameplay dans des variables Luau.
- Faire décider le client (dégâts, inventaire, argent…).
- Exposer le serveur MCP hors de localhost.
- Coder plusieurs phases de la roadmap dans une même tâche.
- Oublier de mettre à jour `INDEX.md`.
