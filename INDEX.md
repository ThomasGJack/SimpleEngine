# INDEX — SimpleEngine

À lire **en premier** à chaque session. Dit où se trouve chaque crate, module et fonction publique.
**À mettre à jour dans le même commit** que tout ajout, renommage ou déplacement.

Dernière mise à jour : phase 0 (non commencée)

---

## Crates

| Crate | Rôle | Phase | Statut |
|---|---|---|---|
| `core` | Boucle à pas fixe, temps, scènes | 0–2 | À créer |
| `ecs` | Composants de base, sérialisation | 2 | À créer |
| `command` | Commandes, undo/redo, journal | 3 | À créer |
| `render` | wgpu, sprites, caméra, capture | 1 | À créer |
| `script` | Luau, sandbox, hot reload | 4 | À créer |
| `mcp` | Serveur MCP et outils | 5 | À créer |
| `editor` | Éditeur egui | 0, 6 | À créer |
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

_(vide — à remplir au fil des phases)_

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
