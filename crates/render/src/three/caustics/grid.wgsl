// Lecture des photons rangés dans le monde. Le lancer (`photons.wgsl`) écrit les cases par atomiques ;
// ici elles ne changent plus et se lisent simplement.

@group(1) @binding(1) var<storage, read_write> photons: array<u32>;

// Toujours vrai (aucune clé ne vaut 0xffffffff). Lue une fois en tête de programme : le rendu logiciel
// de Mesa plante quand l'adresse d'un tampon n'est cherchée que dans une boucle où plus aucun rayon
// du groupe n'est actif.
fn grid_is_bound() -> bool {
    return photons[0] != 0xffffffffu;
}

// Lumière reçue par la surface en `p` depuis les photons (éclairement, W/m² ou lux).
fn photon_light(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let spot = spot_of(p, n);
    var sum = vec3<f32>(0.0);
    for (var slab = 0; slab < 2; slab++) {
        let key = spot_key(spot.cell + vec3<i32>(0, 0, slab * spot.beside), spot.face);
        for (var i = 0u; i < CELL_TRIES; i++) {
            let at = ((key.x + i) & caustics.counts.w) * CELL_WORDS;
            let found = photons[at];
            if found == 0u {
                break;
            }
            if found == key.y {
                sum += vec3<f32>(bitcast<vec3<i32>>(vec3<u32>(photons[at + 1u], photons[at + 2u], photons[at + 3u])));
                break;
            }
        }
    }
    // Une couleur pure sort du sRGB : sa part négative compte, seule la moyenne finale est bornée.
    return sum * spot.slope / caustics.grid.y;
}
