//! Phase 114 : les fichiers de terrain deviennent un sol solide du monde physique commun.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::Transform3d;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig,
    QueryFilter3d, RigidBody3d, physics3d_step,
};
use se_terrain::{
    Cave, Relief, SculptMode, SculptOp, Shape, Terrain, TerrainComponent, TerrainSolids,
    terrain_solids_system,
};

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("se_sol_solide_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn world(root: &std::path::Path, file: &str) -> (World, Entity) {
    let mut world = World::new();
    world.insert_resource(TerrainSolids::new(root));
    world.insert_resource(Physics3d::default());
    world.insert_resource(Physics3dConfig::default());
    let entity = world
        .spawn(TerrainComponent {
            path: file.into(),
            chunk_size: 64.0,
            lod: 0,
        })
        .id();
    (world, entity)
}

fn ticks(world: &mut World, n: usize) {
    for _ in 0..n {
        terrain_solids_system(world);
        physics3d_step(world);
    }
}

fn ground(world: &World, x: f32, y: f32, z: f32) -> Option<f32> {
    let hit = world.resource::<Physics3d>().ground_below(
        Vec3::new(x, y, z),
        500.0,
        &QueryFilter3d::fixed(),
    )?;
    assert_eq!(hit.layer, CollisionLayer::Terrain);
    Some(hit.point.y)
}

fn ball(world: &mut World, at: Vec3) -> Entity {
    world
        .spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            }),
        ))
        .id()
}

fn hills() -> Terrain {
    let mut t = Terrain::flat("collines", Vec2::splat(300.0), 2.0, 0.0).unwrap();
    for j in 0..t.heights.rows() {
        for i in 0..t.heights.cols() {
            let p = t.heights.sample_pos(i, j);
            t.heights
                .set(i, j, 6.0 * (p.x * 0.03).sin() * (p.y * 0.04).cos());
        }
    }
    t
}

#[test]
fn heightmap_is_solid_and_follows_its_file() {
    let root = dir("grille");
    let path = root.join("t.seterrain");
    let mut terrain = hills();
    terrain.save(&path).unwrap();
    let (mut world, entity) = world(&root, "t.seterrain");
    ticks(&mut world, 2);
    assert!(
        world.resource::<TerrainSolids>().errors().is_empty(),
        "{:?}",
        world.resource::<TerrainSolids>().errors()
    );
    let mut worst = 0.0f32;
    for k in 0..400 {
        let (x, z) = (
            (k % 20) as f32 * 14.3 - 140.0,
            (k / 20) as f32 * 14.1 - 138.0,
        );
        let hit = ground(&world, x, 100.0, z).expect("sol partout, coutures comprises");
        worst = worst.max((hit - terrain.height_at(x, z)).abs());
    }
    // La hauteur lue est bilinéaire, le maillage est en triangles : quelques centimètres.
    assert!(worst < 0.05, "écart {worst}");

    let crate_ = ball(&mut world, Vec3::new(10.0, 8.0, 10.0));
    ticks(&mut world, 100);
    let y = world.get::<Transform3d>(crate_).unwrap().translation;
    let floor = ground(&world, y.x, 100.0, y.z).unwrap();
    assert!(
        (y.y - floor - 0.5).abs() < 0.2,
        "caisse posée : {y} / {floor}"
    );

    // Le fichier change (outil MCP, éditeur) : le sol solide suit en moins de deux secondes.
    terrain.heights.data_mut().fill(12.0);
    std::thread::sleep(std::time::Duration::from_millis(20));
    terrain.save(&path).unwrap();
    ticks(&mut world, 25);
    assert!((ground(&world, 0.0, 100.0, 0.0).unwrap() - 12.0).abs() < 0.01);

    world.despawn(entity);
    ticks(&mut world, 2);
    assert_eq!(ground(&world, 0.0, 100.0, 0.0), None);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cave_entrance_is_open_and_its_floor_is_solid() {
    let root = dir("grotte");
    let mut t = Terrain::flat("g", Vec2::splat(128.0), 1.0, 10.0).unwrap();
    t.add_cave(Cave {
        points: vec![[0.0, 12.0, 0.0], [10.0, 5.0, 0.0], [30.0, 0.0, 0.0]],
        radius: 4.0,
    })
    .unwrap();
    t.save(&root.join("g.seterrain")).unwrap();
    let (mut world, _) = world(&root, "g.seterrain");
    ticks(&mut world, 1);
    let mut inside = None;
    for i in 0..60 {
        let x = i as f32 * 0.5;
        if t.is_hole(x, 0.0) {
            inside = inside.or(ground(&world, x, 30.0, 0.0).map(|y| (x, y)));
        }
    }
    let (x, y) = inside.expect("un trou");
    assert!(y < 9.9, "sol de la grotte en x = {x} : {y}");
    let deep = ground(&world, 25.0, 1.5, 0.0).expect("sol de la galerie");
    assert!((-5.0..0.0).contains(&deep), "{deep}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn relief_is_solid_under_and_over_an_arch() {
    let root = dir("relief");
    let mut r = Relief::flat(
        "r",
        Vec3::new(-32.0, -8.0, -32.0),
        Vec3::new(32.0, 24.0, 32.0),
        1.0,
        16,
        0.0,
    )
    .unwrap();
    r.sculpt(SculptOp {
        mode: SculptMode::Add,
        shape: Shape::Arch {
            center: [0.0, 0.0, 0.0],
            span: 8.0,
            height: 5.0,
            thickness: 2.0,
            width: 4.0,
            yaw_degrees: 0.0,
        },
        smooth: 0.0,
    })
    .unwrap();
    r.save(&root.join("r.serelief")).unwrap();
    let (mut world, _) = world(&root, "r.serelief");
    ticks(&mut world, 1);
    assert!(
        ground(&world, 0.0, 2.0, 0.0).unwrap().abs() < 0.2,
        "passage"
    );
    let top = ground(&world, 0.0, 20.0, 0.0).unwrap();
    assert!(top > 4.0, "sommet de l'arche : {top}");
    let below = ball(&mut world, Vec3::new(0.0, 1.5, 0.0));
    let above = ball(&mut world, Vec3::new(0.0, top + 1.0, 0.0));
    ticks(&mut world, 60);
    let y = |e| world.get::<Transform3d>(e).unwrap().translation.y;
    assert!((y(below) - 0.5).abs() < 0.2, "{}", y(below));
    assert!(y(above) > top, "{} / {top}", y(above));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn missing_file_is_a_readable_error() {
    let root = dir("absent");
    let (mut world, _) = world(&root, "rien.seterrain");
    ticks(&mut world, 1);
    let errors = world.resource::<TerrainSolids>().errors();
    assert!(errors[0].contains("rien.seterrain"), "{errors:?}");
}
