# Parry pour SimpleEngine

Copie de [Parry](https://github.com/dimforge/parry) 0.31.1, paquet `parry3d-f64` (Dimforge, licence
Apache 2.0, voir [`LICENSE`](LICENSE)) : les formes et les contacts de la physique 3D, dont se sert
Rapier. `[patch.crates-io]` du `Cargo.toml` principal la substitue à celle de crates.io.

Règle : le résultat reste identique, au bit près, à celui de Parry 0.31.1. Seul le temps de calcul
change. Chaque endroit modifié porte un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/shape/convex_polyhedron.rs` | `from_convex_mesh` cherchait chaque arête dans une table de hachage et agrandissait ses listes au fur et à mesure | L'arête se cherche parmi celles du même sommet, et chaque liste prend sa taille d'un coup |
| `src/transformation/to_trimesh/convex_polyhedron_to_trimesh.rs` | La liste des triangles s'agrandissait au fur et à mesure | Elle prend sa taille d'un coup |
| `src/shape/trimesh.rs` | Chaque déplacement des sommets (surface d'un objet mou) cherchait chaque arête dans deux tables de hachage pour refaire les normales | Les arêtes sont numérotées une fois, leurs normales s'additionnent dans une liste |

Une casse fabrique une forme par morceau : la phase 204 en a besoin de cinquante dans un même tick.

## Mettre à jour

Reprendre `src/` et `Cargo.toml` de la nouvelle version, reporter les passages marqués
« SimpleEngine », puis lancer `cargo test -p se_physics -p se_destruction` et
`cargo test -p se_build --test licences`.
