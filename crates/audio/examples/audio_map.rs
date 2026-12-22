//! Carte du son de la maison de démo (phase 55), porte d'entrée ouverte puis fermée.
//!
//! `cargo run -p se_audio --example audio_map -- <dossier de sortie>`

use std::path::PathBuf;

use anyhow::{Context, Result};
use glam::Vec3;
use se_audio::{AudioMapOptions, AudioOccluder, register_audio_components, render_audio_map};
use se_ecs::{ComponentRegistry, Name, Transform3d};

fn main() -> Result<()> {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".to_owned()));
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut registry = ComponentRegistry::with_base_components();
    register_audio_components(&mut registry)?;
    let mut world = bevy_ecs::world::World::new();
    se_core::load_scene(
        &mut world,
        &registry,
        assets.join("scenes/maison_audio.sescene"),
    )?;
    let options = AudioMapOptions {
        pixels_per_meter: 28.0,
        ..AudioMapOptions::default()
    };
    let open = render_audio_map(&world, None, &options).map_err(anyhow::Error::msg)?;
    std::fs::write(out.join("maison_porte_ouverte.png"), &open.png).context("écriture PNG")?;
    world.spawn((
        Name("porte_entree".into()),
        Transform3d::from_xyz(-2.3, 1.5, 4.0),
        AudioOccluder {
            size: Vec3::new(1.4, 3.0, 0.2),
            material: Some("door".into()),
            absorption: None,
            gap: None,
        },
    ));
    let closed = render_audio_map(&world, None, &options).map_err(anyhow::Error::msg)?;
    std::fs::write(out.join("maison_porte_fermee.png"), &closed.png).context("écriture PNG")?;
    println!(
        "cartes {}×{} px écrites dans « {} »",
        open.size[0],
        open.size[1],
        out.display()
    );
    Ok(())
}
