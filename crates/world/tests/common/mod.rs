//! Outils partagés des tests de `se_world`.

#![allow(dead_code, clippy::unwrap_used)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use se_command::IdAllocator;
use se_ecs::ComponentRegistry;
use se_world::{
    TileCoord, TileEntry, TileExtent, WORLD_VERSION, WorldFile, register_world_components,
};

/// Dossier temporaire vide propre au test.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_world_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Registre de base + composants du monde.
pub fn registry() -> ComponentRegistry {
    let mut registry = ComponentRegistry::with_base_components();
    register_world_components(&mut registry).unwrap();
    registry
}

/// Monde ECS vide avec l'allocateur d'IDs.
pub fn world() -> World {
    let mut world = World::new();
    world.insert_resource(IdAllocator::default());
    world
}

/// Écrit directement une grande carte (plus rapide que de passer par une scène géante en
/// mémoire) : `nx` × `nz` tuiles de `tile_size` m, `per_tile` entités 3D par tuile.
pub fn write_big_world(
    dir: &Path,
    name: &str,
    nx: i32,
    nz: i32,
    tile_size: f32,
    per_tile: u32,
) -> PathBuf {
    let first_id = 1_000_000u64;
    let mut next = first_id;
    let mut tiles = Vec::new();
    std::fs::create_dir_all(dir.join("tiles")).unwrap();
    for z in 0..nz {
        for x in 0..nx {
            let coord = TileCoord::new(x, z);
            let mut text = String::from("{\n  \"version\": 1,\n  \"entities\": [\n");
            for i in 0..per_tile {
                // Répartition pseudo-aléatoire déterministe dans la tuile.
                let h = (u64::from(i) * 2_654_435_761 + (x as u64) * 97 + (z as u64) * 13) % 10_007;
                let fx = (h % 101) as f32 / 101.0;
                let fz = ((h / 101) % 99) as f32 / 99.0;
                let px = (x as f32 + fx) * tile_size;
                let pz = (z as f32 + fz) * tile_size;
                let kind = ["arbre", "rocher", "buisson", "maison"][(h % 4) as usize];
                let sep = if i + 1 < per_tile { "," } else { "" };
                writeln!(
                    text,
                    "    {{\"components\":{{\"Name\":\"{kind}_{next}\",\"Transform3d\":{{\"translation\":[{px},0,{pz}],\"rotation\":[0,{},0],\"scale\":[1,1,1]}},\"Model3d\":{{\"model\":\"models/{kind}.glb\"}},\"WorldId\":{next}}}}}{sep}",
                    (h % 360)
                )
                .unwrap();
                next += 1;
            }
            text.push_str("  ]\n}\n");
            std::fs::write(dir.join(coord.file_name()), text).unwrap();
            tiles.push(TileEntry {
                coord,
                file: coord.file_name(),
                entities: per_tile,
            });
        }
    }
    let file = WorldFile {
        version: WORLD_VERSION,
        name: name.to_owned(),
        id: 1,
        tile_size,
        extent: TileExtent {
            min: TileCoord::new(0, 0),
            max: TileCoord::new(nx - 1, nz - 1),
        },
        id_range: [first_id, next - 1],
        load_radius: None,
        tiles,
        interiors: Vec::new(),
        instance_templates: Vec::new(),
    };
    let path = dir.join(format!("{name}.seworld"));
    std::fs::write(&path, file.to_json()).unwrap();
    path
}

/// Copie best effort d'une capture dans le dossier partagé du projet.
pub fn publish_capture(name: &str, png: &[u8]) {
    let local = std::env::temp_dir().join(name);
    std::fs::write(&local, png).unwrap();
    println!("capture : {}", local.display());
    let shared = Path::new("/mnt/project-files/phase27/");
    if std::fs::create_dir_all(shared).is_ok() && std::fs::write(shared.join(name), png).is_ok() {
        println!("capture copiée dans {}", shared.join(name).display());
    }
}
