# INDEX — SimpleEngine

À lire **en premier** à chaque session. Dit où se trouve chaque crate, module et fonction publique.
**À mettre à jour dans le même commit** que tout ajout, renommage ou déplacement.

Dernière mise à jour : phase 1 (terminée)

---

## Crates

| Crate | Rôle | Phase | Statut |
|---|---|---|---|
| `core` (paquet `se_core`) | Boucle à pas fixe, temps, scènes | 0–2 | Créé (vide) |
| `ecs` | Composants de base, sérialisation | 2 | À créer |
| `command` | Commandes, undo/redo, journal | 3 | À créer |
| `render` (paquet `se_render`) | wgpu, sprites, caméra, capture | 1 | Phase 1 faite (fenêtre, sprites, caméra 2D, filtrage, rendu hors écran) |
| `script` | Luau, sandbox, hot reload | 4 | À créer |
| `mcp` | Serveur MCP et outils | 5 | À créer |
| `editor` (paquet `editor`, binaire) | Éditeur egui | 0, 6 | Créé (squelette) |
| `input` | Système d'actions | 7 | À créer |
| `audio` | kira | 7 | À créer |
| `ui` | UI en jeu (taffy) | 7 | À créer |
| `i18n` | Localisation | 7 | À créer |
| `net` | Protocole, réplication, AOI | 8–9 | À créer |
| `server` | Binaire serveur headless | 8 | À créer |
| `client` | Binaire client | 8 | À créer |
| `persist` | PostgreSQL | 10 | À créer |
| `resources` | Ressources, hot reload | 11, 13 | À créer |
| `assets` | Cache, hash, streaming, .sepak | 12 | À créer |
| `pixel` | Éditeur pixel art | 14 | À créer |
| `platform` | Steam | 16 | À créer |

---

## Modules et fonctions publiques

Format : une section par crate, un tableau par module.

<!-- Exemple à suivre :

### core

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `time` | `crates/core/src/time.rs` | `FixedClock`, `FixedClock::tick()` | Pas fixe + accumulateur |
| `scene` | `crates/core/src/scene.rs` | `load_scene()`, `save_scene()` | Lecture/écriture .sescene |

-->

### Racine du dépôt

| Fichier | Rôle |
|---|---|
| `Cargo.toml` | Workspace (membres, `[workspace.package]`, dépendances partagées, lints communs : `unwrap_used`/`expect_used` interdits, `unsafe_code` interdit) |
| `clippy.toml` | Autorise `unwrap`/`expect` dans les tests |
| `rust-toolchain.toml` | Rust stable + `rustfmt` + `clippy` |
| `scripts/ci.sh` / `scripts/ci.ps1` | CI locale : `fmt --check`, `clippy -D warnings`, `build`, `test` |

Convention de nommage : dossier `crates/<nom>`, paquet `se_<nom>` pour les bibliothèques (évite le conflit avec le crate `core` de Rust), nom court pour les binaires (`editor`, `server`, `client`) afin que `cargo run -p editor` fonctionne.

### core (`se_core`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/core/src/lib.rs` | `ENGINE_NAME`, `ENGINE_VERSION` | Identité du moteur |

### render (`se_render`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/render/src/lib.rs` | ré-exports ci-dessous | Point d'entrée du crate |
| `window` | `crates/render/src/window.rs` | `WindowRenderer` (`new`, `resize`, `render`, `set_vsync`, `load_png_file`, `sprites_mut`), `FrameStatus` | Surface wgpu d'une fenêtre `winit` ; minimisation (taille 0) et surface perdue gérées |
| `offscreen` | `crates/render/src/offscreen.rs` | `OffscreenRenderer` (`new`, `load_texture`, `render` → `ImageData`) | Rendu sans fenêtre + relecture des pixels (tests, futur `screenshot`) |
| `sprite` | `crates/render/src/sprite.rs`, `sprite.wgsl` | `Sprite` (`texture`, `position`, `size`, `color`, `filter`), `SpriteRenderer` (`load_texture`, `load_png_file`, `draw`, `set_default_filter`, `clear_color`) | Pipeline instancié, un appel de dessin par suite de sprites de même texture + filtrage |
| `camera` | `crates/render/src/camera.rs` | `Camera2d` (`position`, `view_height`, `view_projection`, `visible_size`, `screen_to_world`) | Caméra orthographique, Y vers le haut, 1 unité = 1 m, hauteur visible fixe |
| `filter` | `crates/render/src/filter.rs` | `TextureFilter` (`Nearest`, `Linear`, `toggled`, `FromStr` « nearest »/« linear ») | Filtrage par défaut du projet, surchargeable par sprite |
| `texture` | `crates/render/src/texture.rs` | `ImageData` (`from_png_file`, `from_png_bytes`, `from_rgba`, `pixel`), `TextureId` | Décodage PNG (crate `image`) et envoi au GPU (sRGB) |
| `gpu` | `crates/render/src/gpu.rs` | `GpuContext` (`create_instance`, `default_backends`, `new_headless`, `from_instance`, `adapter_summary`) | Instance, adaptateur, périphérique, file wgpu |
| `error` | `crates/render/src/error.rs` | `RenderError` | Erreurs lisibles (ex. « texture 5 introuvable ; textures chargées : 0, 1 ») |

Tests et démo :

| Fichier | Rôle |
|---|---|
| `crates/render/tests/offscreen.rs` | Rendu GPU réel hors écran : nearest ≠ linear, Y vers le haut, 1000 sprites, texture inconnue. Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1` |
| `crates/render/examples/sprite.rs` | Démo phase 1 : `cargo run -p se_render --example sprite`. `F`/`Espace` = nearest↔linear, flèches/ZQSD = caméra, molette = zoom, `V` = vsync, FPS dans le titre. Options `--filter`, `--no-vsync`, `--seconds N`, `--stress-resize` |
| `assets/test/smiley_16.png` | Sprite pixel art 16×16 de test |

### editor (binaire)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `main` | `crates/editor/src/main.rs` | `main()` | Affiche nom + version (squelette) |

---

## Outils MCP implémentés

| Outil | Fichier | Phase |
|---|---|---|
| _(aucun pour l'instant)_ | | |

---

## Formats de fichiers implémentés

| Extension | Lecture | Écriture | Fichier |
|---|---|---|---|
| _(aucun pour l'instant)_ | | | |
