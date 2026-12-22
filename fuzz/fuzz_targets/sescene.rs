//! Scènes et prefabs quelconques : ouvrir, faire tourner quelques ticks (gameplay et
//! physique), enregistrer, rouvrir. Une scène refusée est normale ; une panique ne l'est pas.
#![no_main]

use libfuzzer_sys::fuzz_target;
use se_core::Engine;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = se_core::PrefabFile::from_json(text, "fuzz");
    let Ok(mut engine) = Engine::new(20.0) else {
        return;
    };
    let config = se_gameplay::GameplayConfig::new("absent");
    if se_gameplay::install(&mut engine, config).is_err()
        || se_physics::install_physics(&mut engine, Default::default()).is_err()
        || se_physics::install_physics3d(&mut engine, Default::default()).is_err()
    {
        return;
    }
    let loaded = se_core::load_scene_str(&mut engine.world, &engine.registry, text, "fuzz");
    if loaded.is_err() {
        return;
    }
    let saved = se_core::scene_to_string(&mut engine.world, &engine.registry)
        .expect("une scène ouverte s'enregistre");
    se_core::load_scene_str(&mut engine.world, &engine.registry, &saved, "relecture")
        .expect("une scène enregistrée se rouvre");
    engine.run_ticks(3);
});
