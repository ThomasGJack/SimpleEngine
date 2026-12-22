# Rapier pour SimpleEngine

Copie de [Rapier](https://github.com/dimforge/rapier) 0.36.1 (Dimforge, licence Apache 2.0, voir
[`LICENSE`](LICENSE)), avec des corrections pour les grands mondes. `src/` sert aux deux paquets,
`rapier2d` et `rapier3d`, comme dans le dépôt d'origine ; `[patch.crates-io]` du `Cargo.toml`
principal les substitue à ceux de crates.io.

Règle : le résultat de la simulation reste identique, au bit près, à celui de Rapier 0.36.1. Seul
le temps de calcul change. Chaque endroit modifié porte un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/data/graph.rs` | Ajouter ou retirer une paire parcourait toutes les paires du sol, donc tous les objets du monde | On parcourt les paires des deux objets à la fois et on s'arrête à la plus courte liste |
| `src/geometry/narrow_phase/mod.rs` | La liste des paires à revoir se faisait sur un seul fil, puis se triait | Chaque fil parcourt une partie des corps éveillés, et un tableau de bits remplace le tri |
| `src/pipeline/physics_pipeline/substep.rs` | Une plateforme mobile faisait relire tous les objets du monde à chaque pas dès qu'un objet allait vite | La liste des décors fixes n'est refaite que si un décor fixe change |
| `src/pipeline/collision_pipeline.rs`, `src/pipeline/physics_world.rs` | `PhysicsWorld::detect_collisions`, appelé entre deux pas, avalait les changements sans prévenir les îlots : corps déplacé jamais réveillé, contact retiré resté lié | Les îlots et les articulations suivent, comme pendant un vrai pas (`step` ne change pas) |

## Changer de version

1. Remplacer `src/` par celui de la nouvelle version de `rapier3d` sur crates.io (le même dans
   les deux paquets) et reporter les dépendances dans les deux `Cargo.toml`.
2. Reprendre les modifications ci-dessus, si la nouvelle version ne les contient pas.
3. Lancer les tests d'origine sur cette copie : copier `tests/` et les `[dev-dependencies]` du
   paquet de crates.io dans un dossier à part, puis `cargo test --features
   parallel,enhanced-determinism`.
4. Lancer `cargo test -p se_physics` et `cargo run --release -p se_physics --example banc_physique`.
