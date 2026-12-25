# Rapier pour SimpleEngine

Copie de [Rapier](https://github.com/dimforge/rapier) 0.36.1 (Dimforge, licence Apache 2.0, voir
[`LICENSE`](LICENSE)), avec des corrections pour les grands mondes. `src/` sert aux deux paquets,
`rapier2d` et `rapier3d-f64` (3D en double précision, phase 113), comme dans le dépôt d'origine ;
`[patch.crates-io]` du `Cargo.toml` principal les substitue à ceux de crates.io.

Règle : le résultat de la simulation reste identique, au bit près, à celui de Rapier 0.36.1. Seul
le temps de calcul change. Trois exceptions, voulues et mesurées : la résolution des contacts en 3D, les
corps mous et le vol des corps libres en 3D, décrites plus bas. Chaque endroit modifié porte un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/data/graph.rs` | Ajouter ou retirer une paire parcourait toutes les paires du sol, donc tous les objets du monde | On parcourt les paires des deux objets à la fois et on s'arrête à la plus courte liste |
| `src/geometry/narrow_phase/mod.rs` | La liste des paires à revoir se faisait sur un seul fil, puis se triait | Chaque fil parcourt une partie des corps éveillés, et un tableau de bits remplace le tri |
| `src/pipeline/physics_pipeline/substep.rs` | Une plateforme mobile faisait relire tous les objets du monde à chaque pas dès qu'un objet allait vite | La liste des décors fixes n'est refaite que si un décor fixe change |
| `src/pipeline/collision_pipeline.rs`, `src/pipeline/physics_world.rs` | `PhysicsWorld::detect_collisions`, appelé entre deux pas, avalait les changements sans prévenir les îlots : corps déplacé jamais réveillé, contact retiré resté lié | Les îlots et les articulations suivent, comme pendant un vrai pas (`step` ne change pas) |
| `src/geometry/narrow_phase/contacts.rs`, `src/data/arena.rs` | Chaque paire attendait que la mémoire lui apporte ses deux objets | Les objets des paires suivantes sont demandés d'avance : environ 10 % de temps en moins par pas |
| `src/geometry/broad_phase_bvh/`, `src/pipeline/physics_pipeline/solve.rs` | Les paires qui apparaissent ou disparaissent étaient notées deux fois à la suite, par la recherche des voisins puis par celle des contacts | Les deux carnets se remplissent en même temps |
| `src/pipeline/physics_pipeline/mod.rs`, `solve.rs` | Un pas attendait que la remise en ordre de son arbre passe sur un autre fil : plusieurs mondes sur la même réserve de fils s'attendaient pour toujours | Si aucun fil ne l'a commencée, le pas la fait lui-même |
| `src/geometry/narrow_phase/pair_management.rs`, `src/geometry/interaction_graph.rs` | Chaque paire ajoutée ou retirée était cherchée sur un seul fil | Tous les fils les cherchent d'avance ; une place qui a bougé depuis est revérifiée |
| `src/dynamics/solver/staged_island_solver/` | Les couleurs de peu de contacts se résolvaient sur un seul fil, à chaque passe | Elles se partagent à partir de 8 paquets, dans le même ordre |
| `src/dynamics/solver/staged_island_solver/`, `src/dynamics/solver/solver_body.rs` | À chaque pas, un seul fil relisait tous les contacts pour les compter et remettait à zéro des tampons aussitôt réécrits | Les fils comptent les contacts en les préparant, et les tampons réécrits ne sont plus effacés |

## Contacts 3D : positions en 64 bits, efforts en 32 bits

En double précision, un vecteur du processeur porte moitié moins de nombres, et la physique 3D
coûtait 39 % de plus qu'en simple précision. Or seules les positions ont besoin de 64 bits. Avec le
modèle de frottement par défaut (`FrictionModel::Simplified`), les contacts sont donc résolus en
32 bits, quatre à la fois, dans un repère centré sur l'un des deux corps : les nombres y restent
petits, donc précis, à 100 km du centre du monde comme au centre. Les positions, les vitesses
gardées d'un pas à l'autre, la recherche des contacts et les articulations restent en 64 bits. Le
surcoût passe de 39 % à environ 19 %.

- `src/utils/solver_simd.rs` : les types de ce calcul (`SolverReal`, `SolverSimd`). En 2D et en
  simple précision, ce sont les types d'origine : rien n'y change.
- `src/utils/` : les mêmes opérations que pour les autres types, pour ces vecteurs.
- `src/dynamics/solver/solver_body.rs` : lecture des corps dans le repère du contact, écriture des
  vitesses.
- `src/dynamics/solver/contact_constraint/contact_with_twist_friction.rs` : le calcul lui-même.

Le résultat ne dépend toujours pas du nombre de fils. Il diffère de l'original par les arrondis.

## Corps mous : matrice gardée d'un pas à l'autre

Un corps mou recalculait à chaque sous-pas sa matrice de rigidité et sa factorisation, même
immobile. Elles sont maintenant gardées tant qu'aucune cellule n'a tourné ou changé de forme de plus
de 0,005 (radian ou déformation relative). Les forces, elles, restent exactes à chaque sous-pas :
la forme d'équilibre est la même, seule la façon de s'en approcher change un peu. Une balle de 125
points posée passe de 8,6 à environ 3 ms par tick.

- `src/dynamics/solver/soft_fem/system/` : matrice, factorisation et réponses gardées, et résolution
  directe quand la factorisation est celle de la matrice du sous-pas.
- `src/dynamics/solver/soft_fem/soft_fem_skyline.rs` : produits scalaires huit termes à la fois.
- `src/dynamics/soft_body/soft_body_shape_matching.rs` : rotation d'une cellule par la méthode de
  Newton, deux ou trois passages au lieu de huit.
- `src/dynamics/soft_body/soft_body_accessors.rs` : lecture de la charge des contacts.

## Vol exact d'un corps libre (3D)

Le solveur avance la vitesse, puis la position avec cette nouvelle vitesse : un corps en vol prenait
un retard d'un demi-sous-pas interne. Quand ni contact ni articulation n'a changé sa vitesse (à 1 %
près de l'effet de la gravité), sa position avance maintenant à la vitesse moyenne du sous-pas. Sous
une force constante, la parabole est exacte. Les particules des corps mous ne sont pas concernées.

- `src/dynamics/solver/velocity_solver.rs`, `staged_island_solver/helpers.rs` : vitesse qu'aurait
  chaque corps sans contact (`free_linvels`).
- `src/dynamics/solver/staged_island_solver/worker.rs` : comparaison et avance de la position.

## Changer de version

1. Remplacer `src/` par celui de la nouvelle version de `rapier3d-f64` sur crates.io (le même dans
   les deux paquets) et reporter les dépendances dans les deux `Cargo.toml`.
2. Reprendre les modifications ci-dessus, si la nouvelle version ne les contient pas.
3. Lancer les tests d'origine sur cette copie : copier `tests/` et les `[dev-dependencies]` du
   paquet de crates.io dans un dossier à part, puis `cargo test --features
   parallel,enhanced-determinism`. Pour `rapier3d-f64`, partir des tests de `rapier3d` et y
   remplacer `f32` par `f64` ; seul `simd_backend_determinism` échoue alors, car il compare à une
   empreinte calculée en simple précision.
4. Lancer `cargo test -p se_physics` et `cargo run --release -p se_physics --example banc_physique`.
