//! Validation de la phase 55 : occlusion et réverbération correctes dans une maison,
//! musique qui change en combat. Scène : `assets/scenes/maison_audio.sescene`
//! (salon + salle de bain, murs en brique, cloison en bois, porte, radio dans le salon).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::{
    AudioEmitter, AudioEngine, AudioMapOptions, AudioOccluder, Hearing, MapPlane, SpatialAudio,
    hear_all, load_music_director, register_audio_components, render_audio_map,
};
use se_ecs::{ComponentRegistry, Name, Transform3d};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn house() -> World {
    let mut registry = ComponentRegistry::with_base_components();
    register_audio_components(&mut registry).unwrap();
    let mut world = World::new();
    se_core::load_scene(
        &mut world,
        &registry,
        assets().join("scenes/maison_audio.sescene"),
    )
    .unwrap();
    world
}

fn named(world: &mut World, name: &str) -> Entity {
    let mut q = world.query::<(Entity, &Name)>();
    q.iter(world)
        .find(|(_, n)| n.0 == name)
        .map(|(e, _)| e)
        .unwrap_or_else(|| panic!("entité « {name} » absente"))
}

fn move_to(world: &mut World, name: &str, pos: [f32; 3]) {
    let e = named(world, name);
    world.get_mut::<Transform3d>(e).unwrap().translation = Vec3::from_array(pos);
}

/// Ce que le joueur entend de la radio, joueur placé en `pos`.
fn radio_from(world: &mut World, pos: [f32; 3]) -> Hearing {
    move_to(world, "joueur", pos);
    let radio = named(world, "radio");
    hear_all(world)
        .into_iter()
        .find(|(e, _)| *e == radio)
        .map(|(_, h)| h)
        .unwrap()
}

#[test]
fn occlusion_in_the_house() {
    let mut world = house();
    // Même pièce que la radio : son clair, aucun obstacle.
    let salon = radio_from(&mut world, [-1.0, 1.7, 0.0]);
    assert_eq!(salon.obstacles, 0, "{salon:?}");
    assert_eq!(salon.cutoff_hz, se_audio::acoustics::OPEN_CUTOFF_HZ);

    // Salle de bain derrière la porte et la cloison en bois : étouffé.
    let sdb = radio_from(&mut world, [3.0, 1.7, -1.0]);
    assert!(sdb.obstacles >= 1, "{sdb:?}");
    assert!(sdb.cutoff_hz < 6_000.0, "{sdb:?}");
    assert!(
        sdb.gain < salon.gain * 0.5,
        "{} vs {}",
        sdb.gain,
        salon.gain
    );

    // Dehors derrière le mur nord en brique, à distance égale : plus étouffé que la cloison.
    let behind_brick = radio_from(&mut world, [-3.5, 1.7, -7.0]);
    let through_wood = radio_from(&mut world, [3.5, 1.7, -2.5]);
    assert_eq!(behind_brick.obstacles, 1);
    assert!(behind_brick.transmission < through_wood.transmission);

    // Dehors devant la porte d'entrée ouverte (trou dans le mur sud) : le son passe.
    let door_open = radio_from(&mut world, [-2.3, 1.7, 7.0]);
    let wall_side = radio_from(&mut world, [3.0, 1.7, 7.0]);
    assert_eq!(door_open.obstacles, 0, "{door_open:?}");
    assert!(wall_side.obstacles >= 1, "{wall_side:?}");
    assert!(door_open.cutoff_hz > wall_side.cutoff_hz);

    // Fermer la porte d'entrée (ajout d'un obstacle « door ») étouffe le son devant elle.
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
    let door_closed = radio_from(&mut world, [-2.3, 1.7, 7.0]);
    assert_eq!(door_closed.obstacles, 1);
    assert!(door_closed.gain < door_open.gain * 0.6);
}

#[test]
fn reverb_follows_rooms() {
    let mut world = house();
    let mut engine = AudioEngine::new_silent().unwrap();
    let mut spatial = SpatialAudio::new();
    let assets = assets();

    move_to(&mut world, "joueur", [-1.0, 1.7, 0.0]);
    let r = spatial.sync(&mut world, &mut engine, &assets, 0.05);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(r.listener_zone.as_deref(), Some("salon"));
    assert_eq!(r.voices, 1, "la radio joue");
    let room = engine.ambience();

    move_to(&mut world, "joueur", [3.0, 1.7, 0.0]);
    let r = spatial.sync(&mut world, &mut engine, &assets, 0.05);
    assert_eq!(r.listener_zone.as_deref(), Some("salle_de_bain"));
    let bath = engine.ambience();
    assert!(
        bath.feedback > room.feedback && bath.damping < room.damping,
        "carrelage : queue plus longue et plus brillante ({bath:?} vs {room:?})"
    );

    move_to(&mut world, "joueur", [-2.0, 1.7, 10.0]);
    let r = spatial.sync(&mut world, &mut engine, &assets, 0.05);
    assert_eq!(r.listener_zone, None, "dehors");
    assert!(engine.ambience().mix < 0.1);

    // La radio est dans le salon : son envoi en réverbération reste celui du salon.
    let radio = named(&mut world, "radio");
    let voice = spatial.voice_of(radio).unwrap();
    let h = engine.voice_hearing(voice).unwrap();
    assert_eq!(h.source_zone.as_deref(), Some("salon"));
    assert!((h.reverb_send - 0.25).abs() < 1e-6);

    // Couper la radio libère sa voix.
    world.get_mut::<AudioEmitter>(radio).unwrap().playing = false;
    let r = spatial.sync(&mut world, &mut engine, &assets, 0.05);
    assert_eq!(r.voices, 0);
}

#[test]
fn music_switches_to_combat_and_back() {
    let mut world = house();
    let assets = assets();
    assert!(load_music_director(&mut world, &assets).unwrap());
    let mut engine = AudioEngine::new_silent().unwrap();
    let mut spatial = SpatialAudio::new();
    let dt = 0.05;

    let r = spatial.sync(&mut world, &mut engine, &assets, dt);
    assert_eq!(r.music_state.as_deref(), Some("exploration"));
    assert!(
        engine
            .current_music()
            .unwrap()
            .ends_with("music_exploration.ogg")
    );

    // Le loup approche : la musique de combat démarre dès qu'il entre dans le rayon (12 m).
    let mut switched_at = None;
    for step in 0..200 {
        let x = 18.0 - step as f32 * 0.2;
        move_to(&mut world, "loup", [x, 0.0, 6.0]);
        let r = spatial.sync(&mut world, &mut engine, &assets, dt);
        if let Some(change) = r.music_change {
            assert_eq!(change.state, "combat");
            assert!((change.fade_secs - 0.8).abs() < 1e-6);
            switched_at = Some(x);
            break;
        }
    }
    let x = switched_at.expect("la musique de combat aurait dû démarrer");
    let dist = Vec3::new(x, 0.0, 6.0).distance(Vec3::new(-2.0, 1.7, 1.0));
    assert!(dist <= 12.0 && dist > 11.0, "déclenché à {dist} m");
    assert!(
        engine
            .current_music()
            .unwrap()
            .ends_with("music_combat.ogg")
    );

    // Le loup s'enfuit : la musique de combat tient 6 s (hold_secs) puis repart en exploration.
    move_to(&mut world, "loup", [60.0, 0.0, 60.0]);
    let mut t = 0.0;
    loop {
        let r = spatial.sync(&mut world, &mut engine, &assets, dt);
        t += dt;
        if r.music_change.is_some() {
            assert_eq!(r.music_state.as_deref(), Some("exploration"));
            break;
        }
        assert!(t < 10.0, "pas de retour au calme");
    }
    assert!((5.8..6.3).contains(&t), "retour au calme après {t} s");
    assert!(
        engine
            .current_music()
            .unwrap()
            .ends_with("music_exploration.ogg")
    );
}

#[test]
fn audio_map_shows_the_house() {
    let mut world = house();
    move_to(&mut world, "joueur", [-1.0, 1.7, 0.0]);
    let map = render_audio_map(&world, None, &AudioMapOptions::default()).unwrap();
    assert_eq!(map.plane, MapPlane::Xz);
    assert_eq!(map.emitters, 1);
    assert!(map.size[0] > 100 && map.size[1] > 100, "{:?}", map.size);
    assert_eq!(&map.png[1..4], b"PNG");
    if let Ok(dir) = std::env::var("SE_AUDIO_MAP_OUT") {
        std::fs::write(PathBuf::from(dir).join("maison_audio_map.png"), &map.png).unwrap();
    }
}
