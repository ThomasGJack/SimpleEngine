//! Validation de la phase 67 : un porteur d'eau apprend à aller au puits puis au village
//! en évitant obstacles et joueurs, évalué sur des cartes jamais vues.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use se_brain::{
    Action, Activation, Arena, BrainSpec, NearbyOf, NetKind, Network, Precision, Sense, Target,
    TrainProgress, TrainingSpec, evaluate_unseen, train,
};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_brain_train_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Porteur d'eau : suit le navmesh vers le but courant, s'écarte des joueurs.
fn porteur(generations: u32, players: u32) -> BrainSpec {
    BrainSpec {
        version: 1,
        name: "porteur_eau".into(),
        kind: NetKind::Mlp,
        hidden: vec![16],
        activation: Activation::Tanh,
        precision: Precision::F32,
        rate_hz: 10.0,
        lod: None,
        weights: String::new(),
        weights_sha256: String::new(),
        senses: vec![
            // L'étape en cours : le puits, puis le village.
            Sense::NavDirection {
                target: Target::Step {
                    var: "but".into(),
                    of: vec![
                        Target::Named("Puits".into()),
                        Target::Named("Village".into()),
                    ],
                },
            },
            Sense::Rays {
                count: 8,
                range: 2.0,
            },
            Sense::Nearby {
                radius: 3.0,
                of: NearbyOf::Players,
            },
            Sense::Bias,
        ],
        actions: vec![Action::Steer { speed: 3.0 }],
        training: Some(TrainingSpec {
            goals: vec![
                Target::Named("Puits".into()),
                Target::Named("Village".into()),
            ],
            area: [40.0, 40.0],
            players,
            episode_s: 40.0,
            maps: 12,
            generations,
            population: 24,
            sigma: 0.1,
            learning_rate: 0.05,
            ..TrainingSpec::default()
        }),
    }
}

#[test]
fn arena_episode_runs() {
    let root = temp_root("episode");
    let spec = porteur(1, 2);
    let mut arena = Arena::new(&spec, &root, 3).unwrap();
    assert_eq!(arena.goals().len(), 2);
    let net = Network::random(&spec, 1);
    let ep = arena.run_episode(&net, 0, true, None).unwrap();
    assert!(ep.reward.is_finite());
    assert!(ep.ticks > 0 && !ep.path.is_empty());
    // Même graine → même épisode (déterminisme).
    let again = arena.run_episode(&net, 0, true, None).unwrap();
    assert_eq!(ep, again);
}

fn learn(generations: u32, eval_maps: u32) -> (f32, f32) {
    let root = temp_root("porteur");
    let spec = porteur(generations, 3);
    let net = Network::random(&spec, 7);
    let before = evaluate_unseen(&spec, &root, &net, eval_maps).unwrap();
    let progress = Mutex::new(TrainProgress::default());
    let start = Instant::now();
    let trained = train(&spec, &root, &net, &progress, &AtomicBool::new(false)).unwrap();
    let minutes = start.elapsed().as_secs_f32() / 60.0;
    let after = evaluate_unseen(&spec, &root, &trained, eval_maps).unwrap();
    let p = progress.lock().unwrap();
    eprintln!(
        "avant {:.0} %, après {:.0} % sur {eval_maps} cartes jamais vues ; {minutes:.1} min, ×{:.0} ; courbe {:?}",
        before.success_rate * 100.0,
        after.success_rate * 100.0,
        p.speedup,
        p.curve
            .iter()
            .map(|c| (c.generation, c.success_rate, c.mean_reward, c.eval_reward))
            .collect::<Vec<_>>()
    );
    (after.success_rate, minutes)
}

/// Version rapide (debug) : l'apprentissage améliore nettement le cerveau.
#[test]
fn water_carrier_improves() {
    let (rate, _) = learn(40, 10);
    assert!(rate >= 0.3, "réussite {rate}");
}

/// Critère de la phase 67 : ≥ 90 % sur 100 cartes jamais vues, en moins de 30 min.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "release uniquement : cargo test --release -p se_brain --test training"
)]
fn water_carrier_ninety_percent() {
    let (rate, minutes) = learn(150, 100);
    assert!(rate >= 0.9, "réussite {rate}");
    assert!(minutes < 30.0, "{minutes} min");
}

/// Un pilote écrit à la main (suivre la direction du navmesh vers le but courant) réussit :
/// le terrain, les sens et le déplacement sont cohérents.
#[test]
fn hand_written_pilot_succeeds() {
    let root = temp_root("pilote");
    let spec = porteur(1, 0);
    let net = Network::random(&spec, 1);
    let mut ok = 0;
    for map in 0..10 {
        let mut arena = Arena::new(&spec, &root, map).unwrap();
        let mut pilot = |d: &mut se_brain::Decision| {
            d.outputs[0] = d.inputs[0] * 4.0;
            d.outputs[1] = d.inputs[1] * 4.0;
        };
        let ep = arena.run_episode(&net, 0, true, Some(&mut pilot)).unwrap();
        ok += u32::from(ep.success);
    }
    assert!(ok >= 9, "{ok} / 10");
}
