//! Phase 69 : apprentissage pendant la partie, borné, et retour au cerveau gelé.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use se_brain::bench::{BENCH_PLACES, bench_world, mini_vie_spec};
use se_brain::online::{
    MINUS_SUFFIX, OnlineLearning, OnlineState, PLUS_SUFFIX, install_online_learning,
    revert_to_frozen,
};
use se_brain::{Brain, LoadedBrain, Network};

const PATH: &str = "mini-vie/data/villageois.sebrain";

fn brains(engine: &mut se_core::Engine) -> Vec<String> {
    let mut q = engine.world.query::<&Brain>();
    q.iter(&engine.world).map(|b| b.brain.clone()).collect()
}

#[test]
fn online_learning_stays_bounded_and_reverts() {
    let names: Vec<&str> = BENCH_PLACES.iter().map(|p| p.0).collect();
    let mut spec = mini_vie_spec(&names);
    spec.weights = "x.bin".into();
    let net = Network::random(&spec, 3).quantize();
    let brain = Arc::new(LoadedBrain {
        path: PATH.into(),
        spec,
        net,
    });
    let root = std::env::temp_dir();
    let mut engine = bench_world(&root, PATH, Some(brain), 40, 1).unwrap();

    // Désactivé par défaut : rien ne bouge.
    install_online_learning(&mut engine, OnlineLearning::default());
    for _ in 0..50 {
        engine.tick();
    }
    assert!(brains(&mut engine).iter().all(|b| b == PATH));

    let settings = OnlineLearning {
        enabled: true,
        brains: vec![PATH.into()],
        window_s: 5.0,
        max_change: 0.05,
        cpu_budget_ms: 50.0,
        ..OnlineLearning::default()
    };
    install_online_learning(&mut engine, settings);
    for _ in 0..1300 {
        engine.tick();
    }
    let b = brains(&mut engine);
    assert!(b.iter().any(|x| x.ends_with(PLUS_SUFFIX)));
    assert!(b.iter().any(|x| x.ends_with(MINUS_SUFFIX)));
    let status = engine.world.resource::<OnlineState>().status();
    let s = &status[0];
    assert!(s.windows >= 8, "{} fenêtres", s.windows);
    assert!(
        s.change > 0.0 && s.change <= 0.05 + 1e-4,
        "écart {}",
        s.change
    );
    assert!(engine.world.resource::<OnlineState>().paused.is_none());

    // Un cerveau hors de la liste n'apprend jamais.
    assert!(status.iter().all(|s| s.brain == PATH));

    // Retour au cerveau gelé en un clic.
    let n = revert_to_frozen(&mut engine.world);
    assert_eq!(n, 40);
    assert!(brains(&mut engine).iter().all(|b| b == PATH));
    assert!(engine.world.resource::<OnlineState>().status().is_empty());
}

#[test]
fn cpu_budget_pauses_learning() {
    let names: Vec<&str> = BENCH_PLACES.iter().map(|p| p.0).collect();
    let mut spec = mini_vie_spec(&names);
    spec.weights = "x.bin".into();
    let net = Network::random(&spec, 3).quantize();
    let brain = Arc::new(LoadedBrain {
        path: PATH.into(),
        spec,
        net,
    });
    let mut engine = bench_world(&std::env::temp_dir(), PATH, Some(brain), 10, 1).unwrap();
    install_online_learning(
        &mut engine,
        OnlineLearning {
            enabled: true,
            brains: vec![PATH.into()],
            cpu_budget_ms: 1e-6,
            ..OnlineLearning::default()
        },
    );
    for _ in 0..20 {
        engine.tick();
    }
    let paused = engine.world.resource::<OnlineState>().paused.clone();
    assert!(paused.is_some_and(|p| p.contains("budget CPU")));
}
