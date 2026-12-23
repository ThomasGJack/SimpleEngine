# wgpu-core pour SimpleEngine

Copie de [wgpu-core](https://github.com/gfx-rs/wgpu) 30.0.2 (licence MIT ou Apache 2.0, voir
[`LICENSE.MIT`](LICENSE.MIT) et [`LICENSE.APACHE`](LICENSE.APACHE)), avec une correction.
`[patch.crates-io]` du `Cargo.toml` principal la substitue à celle de crates.io.

Règle : les mêmes vérifications et les mêmes commandes envoyées au GPU que l'original. Seul le temps
de calcul change. L'endroit modifié porte un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/command/ray_tracing.rs` | La liste des maillages (BLAS) dont dépend une TLAS contenait une entrée par objet de la scène ; elle est relue deux fois, à l'envoi au GPU, pour chaque groupe de ressources qui contient la TLAS | Une entrée par maillage différent |

Mesuré dans la ville RP de nuit, qualité haute, sur 4 cœurs sans carte graphique : 13,0 → 4,6 ms de
processeur par envoi au GPU.

## Mettre à jour

Copier `src/`, `Cargo.toml`, `build.rs` et les licences de la nouvelle version, refaire la
modification du tableau, puis lancer `rayons`, `lueur` et `lumiere` dans `crates/render/tests`. Si
l'original ne range plus un objet à la fois dans cette liste, supprimer cette copie.
