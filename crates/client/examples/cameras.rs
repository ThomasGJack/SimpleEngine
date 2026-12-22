//! Les vues de la caméra du joueur, en captures sans fenêtre : à pied (épaule, mur dans le dos,
//! première personne) puis dans une course (derrière, capot, intérieur, haut, accident).
//!
//! ```text
//! cargo run -p client --example cameras -- DOSSIER
//! ```

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use client::capture::Capturer;
use glam::Vec3;
use se_core::Engine;
use se_ecs::{Camera3d, DirectionalLight, Model3d, PlayerCamera, Transform3d};
use se_physics::{
    BodyKind, CharacterController, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d,
};
use se_race::state::CameraView;
use se_race::{RaceCamera, RaceCar, RaceState, start_race};
use se_render::{ScreenshotRequest, TextureFilter};
use se_script::ScriptActions;
use se_vehicle::VehicleState;

/// Capture de ce que voit la caméra de la scène.
fn shot(capturer: &mut Capturer, engine: &mut Engine, path: &Path) -> Result<()> {
    let png = capturer
        .capture(
            engine,
            &ScreenshotRequest {
                width: 1280,
                height: 720,
                center: None,
                view_height: None,
                eye: None,
                look_at: None,
            },
        )
        .map_err(|e| anyhow!(e))?;
    std::fs::write(path, png)?;
    println!("{}", path.display());
    Ok(())
}

/// Boîte solide de demi-tailles `half`, affichée.
fn block(engine: &mut Engine, center: Vec3, half: Vec3) {
    let mut place = Transform3d::from_xyz(center.x, center.y, center.z);
    place.scale = half * 2.0;
    engine.world.spawn((
        place,
        Model3d::new("models/building/cube.glb"),
        RigidBody3d::new(BodyKind::Fixed),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::splat(0.5),
        }),
    ));
}

fn on_foot(out: &Path) -> Result<()> {
    let mut engine = Engine::new(20.0)?;
    se_physics::install_physics3d(&mut engine, Physics3dConfig::default())?;
    se_camera::install(&mut engine);
    engine.world.insert_resource(ScriptActions::new(
        [se_camera::solo::VIEW_ACTION.to_owned()],
    ));
    block(
        &mut engine,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(30.0, 0.5, 30.0),
    );
    for x in [-5.0, 4.0] {
        block(
            &mut engine,
            Vec3::new(x, 1.5, -9.0),
            Vec3::new(1.5, 1.5, 1.5),
        );
    }
    engine.world.spawn((
        Transform3d::from_xyz(0.0, 0.0, 0.0),
        Model3d::new("models/personnage.glb"),
        CharacterController::default(),
    ));
    let mut sun = Transform3d::IDENTITY;
    sun.rotation = Vec3::new(-50.0, 30.0, 0.0);
    engine.world.spawn((sun, DirectionalLight::default()));
    engine.world.spawn((
        Transform3d::IDENTITY,
        Camera3d::default(),
        PlayerCamera::default(),
    ));
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut capturer = Capturer::new(assets, TextureFilter::Linear);
    engine.run_ticks(10);
    shot(&mut capturer, &mut engine, &out.join("pied_epaule.png"))?;
    block(
        &mut engine,
        Vec3::new(0.0, 1.5, 1.8),
        Vec3::new(6.0, 1.5, 0.2),
    );
    engine.run_ticks(5);
    shot(&mut capturer, &mut engine, &out.join("pied_mur.png"))?;
    engine
        .world
        .resource_mut::<ScriptActions>()
        .record(se_camera::solo::VIEW_ACTION, true, 1.0);
    engine.run_ticks(1);
    engine.world.resource_mut::<ScriptActions>().end_tick();
    engine.run_ticks(2);
    shot(&mut capturer, &mut engine, &out.join("pied_premiere.png"))
}

fn write(root: &Path, files: &[(String, Vec<u8>)]) -> Result<()> {
    for (path, bytes) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(root))?;
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

fn driving(out: &Path) -> Result<()> {
    let brief = se_race::brief::Brief::from_text("une course de 4 voitures en montagne");
    let project = se_race::project::build_project(&brief)?;
    let assets = out.join("projet/assets");
    write(&assets, &project.files)?;
    write(&assets, &project.scene.files)?;
    let mut engine = Engine::new(20.0)?;
    se_race::install(&mut engine)?;
    engine.load_scene(assets.join(se_race::project::SCENE_FILE))?;
    let mut capturer = Capturer::new(assets, TextureFilter::Linear);
    let world = &mut engine.world;
    for mut state in world.query::<&mut RaceState>().iter_mut(world) {
        state.autopilot = true;
    }
    start_race(&mut engine.world).map_err(|e| anyhow!(e))?;
    engine.run_ticks(300);
    for (view, name) in [
        (CameraView::Poursuite, "course_derriere.png"),
        (CameraView::Capot, "course_capot.png"),
        (CameraView::Interieur, "course_interieur.png"),
        (CameraView::Haut, "course_haut.png"),
        (CameraView::Poursuite, "course_avant_choc.png"),
    ] {
        let world = &mut engine.world;
        for mut camera in world.query::<&mut RaceCamera>().iter_mut(world) {
            camera.view = view;
        }
        engine.run_ticks(10);
        shot(&mut capturer, &mut engine, &out.join(name))?;
    }
    // Arrêt net, comme contre un mur.
    let world = &mut engine.world;
    for (car, mut state) in world
        .query::<(&RaceCar, &mut VehicleState)>()
        .iter_mut(world)
    {
        if car.slot == 0 {
            state.velocity *= 0.05;
            state.speed *= 0.05;
        }
    }
    engine.run_ticks(12);
    shot(&mut capturer, &mut engine, &out.join("course_accident.png"))
}

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .context("dossier de sortie attendu")?;
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out)?;
    on_foot(&out)?;
    driving(&out)
}
