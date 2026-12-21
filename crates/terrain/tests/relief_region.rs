//! Validation de la phase 83 (Relief) : une région de 4 km² convertie depuis une heightmap,
//! sculptée avec arches, surplomb, tunnel et falaise verticale, traversée à pied et en
//! véhicule sans trou ni saccade, maillée sans fissure et streamable par tuiles.
#![allow(clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use glam::{Vec2, Vec3};
use se_terrain::{
    ChunkCoord, Relief, ReliefView, SculptMode, SculptOp, Shape, Terrain, TerrainMesh,
    TerrainTileLoader, bake_relief_columns, relief_column_mesh,
};

const HALF: f32 = 1024.0;

fn base_terrain() -> Terrain {
    let mut t = Terrain::flat("relief_val", Vec2::splat(2.0 * HALF), 8.0, 10.0).expect("terrain");
    let (cols, rows) = (t.heights.cols(), t.heights.rows());
    for j in 0..rows {
        for i in 0..cols {
            let p = t.heights.sample_pos(i, j);
            let h = 10.0
                + 4.0 * (p.x / 600.0 * std::f32::consts::TAU).sin()
                + 3.0 * (p.y / 500.0 * std::f32::consts::TAU).cos();
            t.heights.set(i, j, h);
        }
    }
    t
}

fn add(shape: Shape, smooth: f32) -> SculptOp {
    SculptOp {
        mode: SculptMode::Add,
        shape,
        smooth,
    }
}

/// Région sculptée et abscisses des passages (arche, surplomb, tunnel, falaise, pont).
fn sculpted_region() -> (Terrain, Relief, Vec<(&'static str, f32)>) {
    let terrain = base_terrain();
    let g = |x: f32| terrain.height_at(x, 0.0);
    let mut r = Relief::from_terrain(&terrain, "relief_val.seterrain", 1.0, 32, 24.0, 60.0)
        .expect("conversion");
    // Arche de pierre au-dessus du chemin (ouverture tournée vers le chemin, axe X).
    r.sculpt(add(
        Shape::Arch {
            center: [-600.0, g(-600.0), 0.0],
            span: 12.0,
            height: 9.0,
            thickness: 4.0,
            width: 6.0,
            yaw_degrees: 90.0,
        },
        0.8,
    ))
    .expect("arche");
    // Surplomb : un mur vertical et une corniche qui avance au-dessus du chemin.
    let gy = g(-200.0);
    r.sculpt(add(
        Shape::Box {
            center: [-200.0, gy + 6.0, 14.0],
            half_size: [10.0, 10.0, 4.0],
            yaw_degrees: 0.0,
        },
        1.0,
    ))
    .expect("mur");
    r.sculpt(add(
        Shape::Box {
            center: [-200.0, gy + 7.5, 4.0],
            half_size: [10.0, 1.5, 8.0],
            yaw_degrees: 0.0,
        },
        1.0,
    ))
    .expect("corniche");
    // Colline percée d'un tunnel.
    r.sculpt(add(
        Shape::Sphere {
            center: [300.0, g(300.0) - 15.0, 0.0],
            radius: 35.0,
        },
        4.0,
    ))
    .expect("colline");
    let radius = 4.0;
    r.sculpt(SculptOp {
        mode: SculptMode::Subtract,
        shape: Shape::Capsule {
            a: [255.0, g(255.0) + radius - 0.2, 0.0],
            b: [345.0, g(345.0) + radius - 0.2, 0.0],
            radius,
        },
        smooth: 0.5,
    })
    .expect("tunnel");
    // Falaise verticale de 26 m le long du chemin.
    r.sculpt(add(
        Shape::Box {
            center: [600.0, g(600.0) + 12.0, 12.0],
            half_size: [30.0, 14.0, 5.0],
            yaw_degrees: 0.0,
        },
        0.0,
    ))
    .expect("falaise");
    // Grande arche « pont » sous laquelle passent les véhicules.
    r.sculpt(add(
        Shape::Arch {
            center: [800.0, g(800.0), 0.0],
            span: 14.0,
            height: 7.0,
            thickness: 3.0,
            width: 8.0,
            yaw_degrees: 90.0,
        },
        0.5,
    ))
    .expect("pont");
    let passages = vec![
        ("arche", -600.0),
        ("surplomb", -200.0),
        ("tunnel", 300.0),
        ("pont", 800.0),
    ];
    (terrain, r, passages)
}

#[test]
fn region_of_4_km2_is_walkable_drivable_and_watertight() {
    let (terrain, relief, passages) = sculpted_region();
    let size = relief.max() - relief.min();
    assert!(size.x * size.z >= 4.0e6, "région de {} m²", size.x * size.z);
    let json = relief.to_json().expect("json");
    eprintln!(
        "relief : {:.0} × {:.0} m, {} sculptures, .serelief de {} octets",
        size.x,
        size.z,
        relief.ops.len(),
        json.len()
    );

    // Falaise verticale : 26 m de dénivelé en 4 m horizontaux.
    let foot = relief.top_height(600.0, 5.0).expect("pied");
    let crest = relief.top_height(600.0, 9.0).expect("crête");
    assert!(crest - foot > 20.0, "falaise : pied {foot}, crête {crest}");

    // Aucun trou sur toute la région (grille de 64 m).
    let mut x = -HALF + 8.0;
    while x < HALF {
        let mut z = -HALF + 8.0;
        while z < HALF {
            assert!(relief.top_height(x, z).is_some(), "trou en ({x}, {z})");
            z += 64.0;
        }
        x += 64.0;
    }

    // À pied : pas de 25 cm d'un bout à l'autre, sans marche de plus de 60 cm.
    let shared = Arc::new(relief.clone());
    let mut view = ReliefView::new(shared.clone(), terrain.height_at(-1000.0, 0.0));
    let mut walked = HashMap::new();
    let mut x = -1000.0f32;
    while x <= 1000.0 {
        let y = view
            .ground(x, 0.0)
            .unwrap_or_else(|| panic!("trou à pied en x = {x}"));
        assert!(
            (y - view.reference_y).abs() <= 0.6,
            "saccade à pied en x = {x} : {} → {y}",
            view.reference_y
        );
        view.reference_y = y;
        for (name, px) in &passages {
            if (x - px).abs() < 0.13 {
                walked.insert(*name, y);
            }
        }
        x += 0.25;
    }
    for (name, px) in &passages {
        let y = walked[name];
        let roof = relief.top_height(*px, 0.0).expect("toit");
        assert!(
            roof > y + 4.5,
            "{name} : sol {y}, toit {roof} (on passe dessous)"
        );
        assert!(
            (y - terrain.height_at(*px, 0.0)).abs() < 1.0,
            "{name} : on reste au niveau du sol ({y})"
        );
    }

    // En véhicule : 15 m/s à 20 Hz (0,75 m par pas), 4 roues, 2,2 m de garde au toit.
    let mut body = terrain.height_at(-1000.0, 0.0);
    let mut x = -1000.0f32;
    while x <= 1000.0 {
        let wheel_view = ReliefView {
            relief: shared.clone(),
            reference_y: body,
            step_up: 0.6,
        };
        let wheels: Vec<f32> = [(-1.5, -1.0), (-1.5, 1.0), (1.5, -1.0), (1.5, 1.0)]
            .iter()
            .map(|(dx, dz)| {
                wheel_view
                    .ground(x + dx, *dz)
                    .unwrap_or_else(|| panic!("roue sans sol en x = {x}"))
            })
            .collect();
        let center = wheels.iter().sum::<f32>() / 4.0;
        assert!(
            (center - body).abs() <= 0.55,
            "saccade du véhicule en x = {x} : {body} → {center}"
        );
        let pitch = ((wheels[2] + wheels[3]) - (wheels[0] + wheels[1])) * 0.5 / 3.0;
        let roll = ((wheels[1] + wheels[3]) - (wheels[0] + wheels[2])) * 0.5 / 2.0;
        assert!(
            pitch.atan().to_degrees().abs() < 30.0 && roll.atan().to_degrees().abs() < 30.0,
            "véhicule trop penché en x = {x} (tangage {pitch}, roulis {roll})"
        );
        let mut h = 0.5;
        while h <= 2.2 {
            assert!(
                !relief.is_solid(Vec3::new(x, center + h, 0.0)),
                "le véhicule touche la roche en x = {x}, {h} m au-dessus du sol"
            );
            h += 0.3;
        }
        body = center;
        x += 0.75;
    }

    // Maillage autour de chaque passage : étanche (coutures comprises) et présent sous le
    // chemin.
    let cs = relief.chunk_size();
    let mut timings = Vec::new();
    for (name, px) in &passages {
        let cx = ((px - relief.min[0]) / cs) as u32;
        let cz = ((0.0 - relief.min[2]) / cs) as u32;
        let mut meshes: Vec<TerrainMesh> = Vec::new();
        for z in cz - 1..=cz {
            for x in cx - 1..=cx + 1 {
                let t0 = Instant::now();
                meshes.push(relief_column_mesh(&relief, x, z));
                timings.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let lo = relief.min() + Vec3::new((cx - 1) as f32, 0.0, (cz - 1) as f32) * cs;
        let hi = lo + Vec3::new(3.0 * cs, 0.0, 2.0 * cs);
        let mut edges: HashMap<([u32; 3], [u32; 3]), u32> = HashMap::new();
        for m in &meshes {
            let key = |i: u32| m.positions[i as usize].map(f32::to_bits);
            for t in m.indices.chunks(3) {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let (ka, kb) = (key(a), key(b));
                    *edges
                        .entry(if ka < kb { (ka, kb) } else { (kb, ka) })
                        .or_insert(0) += 1;
                }
            }
        }
        let near_border = |k: [u32; 3]| {
            let p = Vec3::from(k.map(f32::from_bits));
            let v = relief.voxel * 1.01;
            p.x - lo.x < v || hi.x - p.x < v || p.z - lo.z < v || hi.z - p.z < v
        };
        for ((a, b), count) in &edges {
            if count % 2 == 1 {
                assert!(
                    near_border(*a) && near_border(*b),
                    "{name} : arête ouverte hors du bord du bloc ({:?} – {:?})",
                    a.map(f32::from_bits),
                    b.map(f32::from_bits)
                );
            }
        }
        let floor = walked[name];
        let under = meshes
            .iter()
            .flat_map(|m| m.positions.iter())
            .any(|p| (p[0] - px).abs() < 1.0 && p[2].abs() < 1.0 && (p[1] - floor).abs() < 1.0);
        assert!(under, "{name} : maillage présent sous le chemin");
    }
    let worst = timings.iter().copied().fold(0.0, f64::max);
    let mean = timings.iter().sum::<f64>() / timings.len() as f64;
    eprintln!("maillage d'une colonne 32 m : moyenne {mean:.1} ms, pire {worst:.1} ms");

    // Streaming : les colonnes cuites sont servies par le chargeur de tuiles de la phase 27.
    let cx = ((-600.0 - relief.min[0]) / cs) as u32;
    let cz = ((0.0 - relief.min[2]) / cs) as u32;
    let out = bake_relief_columns(
        &relief,
        "models/relief/val",
        &[ChunkCoord { x: cx, z: cz }, ChunkCoord { x: cx + 1, z: cz }],
    )
    .expect("cuisson");
    assert_eq!(out.chunks.len(), 2);
    let loader = TerrainTileLoader::new("relief_val", out.chunks);
    let tile = loader.chunks_in(Vec2::new(-640.0, -32.0), Vec2::new(-560.0, 32.0));
    assert!(!tile.is_empty(), "la tuile de l'arche reçoit ses morceaux");
}

#[test]
fn relief_file_round_trip_with_terrain_base() {
    let (terrain, relief, _) = sculpted_region();
    let dir = std::env::temp_dir().join(format!("se_relief_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dossier");
    terrain
        .save(&dir.join("relief_val.seterrain"))
        .expect("terrain");
    let path = dir.join("relief_val.serelief");
    relief.save(&path).expect("relief");
    let back = Relief::load(&path).expect("relecture");
    for x in [-600.0, -200.0, 300.0, 800.0] {
        let a = relief.ground_below(x, 40.0, 0.0).expect("a");
        let b = back.ground_below(x, 40.0, 0.0).expect("b");
        assert!((a - b).abs() < 0.05, "x = {x} : {a} ≠ {b}");
    }
    assert!(relief.save(&dir.join("mauvais.json")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
