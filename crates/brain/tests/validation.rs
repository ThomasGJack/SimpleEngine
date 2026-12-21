//! Validation de la phase 66 : déterminisme (un fil ou plusieurs), niveau de détail,
//! fichiers modifiés à la main refusés, et performance (1000 PNJ < 2 ms par tick).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use glam::Vec3;
use se_brain::{
    Action, Activation, Brain, BrainFocus, BrainLibrary, BrainOutput, BrainSettings, BrainSpec,
    BrainStats, BrainVars, Lod, NearbyOf, NetKind, Network, Precision, Sense, Target, decide_now,
    install_brains, load_brain, save_brain,
};
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_nav::{CrowdSettings, NavAgent, NavConfig, build_nav_world, install_nav};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_brain_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Cerveau d'environ 5 000 paramètres : porter de l'eau du puits au village.
fn porteur(kind: NetKind, precision: Precision, lod: Option<Lod>) -> BrainSpec {
    BrainSpec {
        version: 1,
        name: "porteur_eau".into(),
        kind,
        hidden: vec![64, 48],
        activation: Activation::Tanh,
        precision,
        rate_hz: 20.0,
        lod,
        weights: String::new(),
        weights_sha256: String::new(),
        training: None,
        senses: vec![
            Sense::Target {
                target: Target::Named("Puits".into()),
                scale: 50.0,
            },
            Sense::Target {
                target: Target::Named("Village".into()),
                scale: 50.0,
            },
            Sense::NavDistance {
                target: Target::Named("Puits".into()),
                scale: 100.0,
            },
            Sense::Rays {
                count: 8,
                range: 4.0,
            },
            Sense::Nearby {
                radius: 6.0,
                of: NearbyOf::Npcs,
            },
            Sense::Clock { period_s: 60.0 },
            Sense::Var {
                name: "soif".into(),
                scale: 100.0,
            },
            Sense::Bias,
        ],
        actions: vec![
            Action::MoveTo {
                targets: vec![
                    Target::Named("Puits".into()),
                    Target::Named("Village".into()),
                ],
            },
            Action::Speed { min: 0.8, max: 2.0 },
            Action::Choice {
                name: "humeur".into(),
                options: vec!["calme".into(), "presse".into(), "fuite".into()],
            },
            Action::Flag {
                name: "interagir".into(),
            },
        ],
    }
}

fn world_with_npcs(root: &Path, count: usize, threads: usize, nav: bool) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    if nav {
        install_nav(&mut engine).unwrap();
    }
    install_brains(&mut engine, root.to_path_buf()).unwrap();
    engine.world.insert_resource(BrainSettings {
        threads,
        parallel_min: 64,
        ..BrainSettings::default()
    });
    for (name, x) in [("Puits", -40.0), ("Village", 40.0)] {
        engine.world.spawn((
            Name(name.into()),
            Transform3d {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Default::default()
            },
        ));
    }
    let side = (count as f32).sqrt().ceil() as usize;
    for i in 0..count {
        let (gx, gz) = ((i % side) as f32, (i / side) as f32);
        let mut vars = BrainVars::default();
        vars.values.insert("soif".into(), (i % 100) as f32);
        engine.world.spawn((
            Name(format!("pnj_{i}")),
            Transform3d {
                translation: Vec3::new(
                    -30.0 + gx * 60.0 / side as f32,
                    0.0,
                    -30.0 + gz * 60.0 / side as f32,
                ),
                ..Default::default()
            },
            Brain::new("brains/porteur.sebrain"),
            NavAgent::default(),
            vars,
        ));
    }
    se_command::assign_ids(&mut engine.world, &engine.registry);
    if nav {
        let config = NavConfig {
            min: [-50.0, -50.0],
            max: [50.0, 50.0],
            cell_size: 1.0,
            ..NavConfig::default()
        };
        build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    }
    engine
}

fn snapshot(engine: &mut Engine) -> Vec<(String, [u32; 3], BrainOutput, Vec<u32>)> {
    let mut q = engine
        .world
        .query::<(&Name, &Transform3d, &Brain, Option<&BrainOutput>)>();
    let mut v: Vec<_> = q
        .iter(&engine.world)
        .map(|(n, t, b, o)| {
            (
                n.0.clone(),
                t.translation.to_array().map(f32::to_bits),
                o.cloned().unwrap_or_default(),
                b.memory.iter().map(|m| m.to_bits()).collect(),
            )
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[test]
fn same_decisions_every_run_one_or_many_threads() {
    let root = temp_root("det");
    let mut spec = porteur(NetKind::Gru, Precision::I8, None);
    let net = Network::random(&spec, 42);
    save_brain(&root, "brains/porteur.sebrain", &mut spec, &net).unwrap();
    let mut a = world_with_npcs(&root, 200, 1, true);
    let mut b = world_with_npcs(&root, 200, 4, true);
    let mut c = world_with_npcs(&root, 200, 1, true);
    for _ in 0..60 {
        a.tick();
        b.tick();
        c.tick();
    }
    let (sa, sb, sc) = (snapshot(&mut a), snapshot(&mut b), snapshot(&mut c));
    assert_eq!(sa, sc, "deux exécutions identiques");
    assert_eq!(sa, sb, "un fil ou quatre : même résultat au bit près");
    // Les cerveaux ont bien décidé, ont une mémoire, et pilotent la navigation.
    let stats = a.world.resource::<BrainStats>().clone();
    assert_eq!(stats.brains, 200);
    assert!(stats.total_decisions >= 200 * 59, "{stats:?}");
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    assert!(
        sa.iter()
            .all(|s| s.2.choices.contains_key("move_to") && s.3.len() == 64)
    );
    let moving = a
        .world
        .query::<&NavAgent>()
        .iter(&a.world)
        .filter(|n| n.destination.is_some())
        .count();
    assert_eq!(moving, 200);
    // Luau : brain.decide lit la décision.
    let first = a
        .world
        .query::<(&se_command::EntityId, &Brain)>()
        .iter(&a.world)
        .map(|(i, _)| i.0)
        .min()
        .unwrap();
    let d = se_brain::decide_json(&mut a.world, &serde_json::json!(first)).unwrap();
    assert!(d["choices"]["humeur"].is_string(), "{d}");
    assert!(
        se_brain::decide_json(&mut a.world, &serde_json::json!(99_999))
            .unwrap_err()
            .contains("IDs existants")
    );
}

#[test]
fn lod_slows_far_brains() {
    let root = temp_root("lod");
    let mut spec = porteur(
        NetKind::Mlp,
        Precision::I8,
        Some(Lod {
            distance: 20.0,
            rate_hz: 4.0,
        }),
    );
    let net = Network::random(&spec, 1);
    save_brain(&root, "brains/porteur.sebrain", &mut spec, &net).unwrap();
    let mut e = world_with_npcs(&root, 100, 1, false);
    e.world.spawn((
        BrainFocus,
        Transform3d {
            translation: Vec3::new(-30.0, 0.0, -30.0),
            ..Default::default()
        },
    ));
    e.run_ticks(20);
    let mut near = Vec::new();
    let mut far = Vec::new();
    for (t, b) in e.world.query::<(&Transform3d, &Brain)>().iter(&e.world) {
        let d = (t.translation - Vec3::new(-30.0, 0.0, -30.0)).length();
        if d <= 20.0 {
            near.push(b.decisions);
        } else {
            far.push(b.decisions);
        }
    }
    assert!(!near.is_empty() && !far.is_empty());
    assert!(near.iter().all(|&n| n == 20), "{near:?}");
    assert!(far.iter().all(|&n| (3..=5).contains(&n)), "{far:?}");
    // decide_now ignore la fréquence et ne modifie rien.
    let ids: BTreeSet<_> = e
        .world
        .query::<&se_command::EntityId>()
        .iter(&e.world)
        .copied()
        .take(3)
        .collect();
    let before = snapshot(&mut e);
    let d = decide_now(&mut e.world, Some(&ids));
    assert!(!d.is_empty() && d.iter().all(|x| x.inputs.len() == spec.inputs()));
    assert_eq!(before, snapshot(&mut e));
}

#[test]
fn hand_edited_files_are_refused() {
    let root = temp_root("edit");
    let mut spec = porteur(NetKind::Mlp, Precision::I8, None);
    let net = Network::random(&spec, 3);
    save_brain(&root, "brains/porteur.sebrain", &mut spec, &net).unwrap();
    let brain = load_brain(&root, "brains/porteur.sebrain").unwrap();
    assert!(
        brain.net.param_count() > 4500 && brain.net.param_count() < 5500,
        "{}",
        brain.net.param_count()
    );

    // 1. Un octet des poids modifié : empreinte refusée.
    let bin = root.join("brains/porteur.sebrain.bin");
    let mut bytes = std::fs::read(&bin).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0x55;
    std::fs::write(&bin, &bytes).unwrap();
    let e = load_brain(&root, "brains/porteur.sebrain")
        .unwrap_err()
        .to_string();
    assert!(e.contains("refusé") && e.contains("modifié"), "{e}");
    bytes[mid] ^= 0x55;
    std::fs::write(&bin, &bytes).unwrap();
    load_brain(&root, "brains/porteur.sebrain").unwrap();

    // 2. Couche cachée changée à la main dans le TOML : forme refusée.
    let path = root.join("brains/porteur.sebrain");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("64,", "65,")).unwrap();
    let e = load_brain(&root, "brains/porteur.sebrain")
        .unwrap_err()
        .to_string();
    assert!(e.contains("refusé") && e.contains("attend"), "{e}");

    // 3. Sens inconnu : la liste des sens possibles est donnée.
    std::fs::write(&path, text.replace("kind = \"bias\"", "kind = \"faim\"")).unwrap();
    let e = load_brain(&root, "brains/porteur.sebrain")
        .unwrap_err()
        .to_string();
    assert!(e.contains("nav_distance") && e.contains("rays"), "{e}");

    // 4. Le système n'utilise pas un cerveau refusé et le dit dans les stats.
    let mut engine = world_with_npcs(&root, 3, 1, false);
    engine.run_ticks(2);
    let stats = engine.world.resource::<BrainStats>().clone();
    assert_eq!(stats.total_decisions, 0);
    assert!(
        stats.errors.iter().any(|e| e.contains("faim")),
        "{:?}",
        stats.errors
    );
    assert!(
        engine
            .world
            .resource::<BrainLibrary>()
            .failures()
            .contains_key("brains/porteur.sebrain")
    );
}

/// Critère : 1000 PNJ avec un cerveau de ~5 000 paramètres en moins de 2 ms par tick sur un
/// seul cœur (compilation optimisée : `cargo test --release -p se_brain`).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "mesure de performance : lancer avec --release"
)]
fn thousand_npcs_under_two_ms() {
    let root = temp_root("perf");
    let mut spec = porteur(NetKind::Mlp, Precision::I8, None);
    let net = Network::random(&spec, 9);
    save_brain(&root, "brains/porteur.sebrain", &mut spec, &net).unwrap();
    let mut e = world_with_npcs(&root, 1000, 1, true);
    e.run_ticks(5); // préchauffage (chargement, flow field)
    let mut total = 0.0;
    let mut worst: f64 = 0.0;
    let ticks = 40;
    for _ in 0..ticks {
        e.tick();
        let s = e.world.resource::<BrainStats>();
        assert_eq!(s.decided, 1000);
        total += s.last_step_ms;
        worst = worst.max(s.last_step_ms);
    }
    let avg = total / f64::from(ticks);
    println!("1000 PNJ : {avg:.3} ms en moyenne par tick (pire {worst:.3} ms)");
    assert!(avg < 2.0, "moyenne {avg:.3} ms ≥ 2 ms");
}

/// Phase 102 : l'inférence groupée et le niveau de détail par défaut.
#[test]
fn batched_inference_same_bits_and_default_far_lod_slows_distant_brains() {
    let root = temp_root("batch");
    let mut spec = porteur(NetKind::Gru, Precision::I8, None);
    let net = Network::random(&spec, 7);
    save_brain(&root, "brains/porteur.sebrain", &mut spec, &net).unwrap();
    let mut runs = Vec::new();
    for batch in [1, 32] {
        let mut e = world_with_npcs(&root, 150, 1, true);
        e.world.resource_mut::<BrainSettings>().batch = batch;
        for _ in 0..30 {
            e.tick();
        }
        runs.push(snapshot(&mut e));
    }
    assert_eq!(
        runs[0], runs[1],
        "un par un ou par lots : même résultat au bit près"
    );

    // Un joueur dans un coin : les PNJ loin de lui décident moins souvent.
    let mut e = world_with_npcs(&root, 150, 1, false);
    {
        let mut s = e.world.resource_mut::<BrainSettings>();
        s.far_distance = 20.0;
        s.far_rate_hz = 2.0;
    }
    e.world.spawn((
        BrainFocus,
        Transform3d {
            translation: Vec3::new(-30.0, 0.0, -30.0),
            ..Default::default()
        },
    ));
    e.tick();
    let stats = e.world.resource::<BrainStats>().clone();
    assert!(stats.lod_slowed > 100, "{stats:?}");
    assert!(stats.decided < 60, "{stats:?}");
}
