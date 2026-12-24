//! Phase 101 (Élan 4) : le tick n'alloue plus de mémoire une fois chaud.
//!
//! Ville procédurale (comme le banc CPU, en plus petit) : piétons qui marchent vers une
//! destination lointaine (chemins déjà calculés), caisses physiques, objets statiques et
//! environnement. Après la chauffe, un allocateur compteur (`stats_alloc`) vérifie qu'aucune
//! étape du moteur n'alloue ; seuls restent, bornés : les points d'un chemin A* nouvellement
//! calculé (événement, pas coût fixe), une allocation amortie de la réserve de fils de temps
//! en temps, et les quelques petits tableaux que rapier3d crée à chaque pas (code de la
//! bibliothèque). En cas d'échec, le message donne l'étape fautive.
//!
//! Un seul test dans ce fichier : l'allocateur compteur est global au binaire de test.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::CommandHistory;
use se_core::{Engine, ParallelSystems};
use se_ecs::{Model3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContext, handle_request};
use se_nav::{NavAgent, NavWander};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, install_physics3d,
};
use serde_json::{Value, json};

#[global_allocator]
static GLOBAL: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

fn probe() -> se_core::AllocCounters {
    let s = GLOBAL.stats();
    se_core::AllocCounters {
        allocations: (s.allocations + s.reallocations) as u64,
        bytes: (s.bytes_allocated as u64).saturating_add(s.bytes_reallocated.max(0) as u64),
    }
}

const WALKER_MODEL: &str = "models/personnage_lod0.glb";

fn assets() -> PathBuf {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se_tick_alloc_{}", std::process::id()));
    for rel in [
        "models/personnage_lod0.glb",
        "models/personnage_lod1.glb",
        "models/personnage_lod2.glb",
        "crowd.toml",
    ] {
        let to = dir.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(repo.join(rel), to).unwrap();
    }
    dir
}

fn mcp(engine: &mut Engine, assets: &Path, tool: &str, args: Value) {
    let (mut history, mut run, mut log) = (
        CommandHistory::default(),
        RunState::default(),
        McpLog::default(),
    );
    let (request, rx) = McpRequest::new("test", tool, args);
    let mut ctx = ToolContext {
        engine,
        history: &mut history,
        run: &mut run,
        log: &mut log,
        assets_root: assets,
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    rx.blocking_recv()
        .unwrap()
        .unwrap_or_else(|e| panic!("{tool} : {e}"));
}

#[test]
fn warm_tick_does_not_allocate() {
    se_core::set_alloc_probe(probe);
    let dir = assets();
    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE).unwrap();
    let half = 150.0;
    mcp(
        &mut engine,
        &dir,
        "city_generate",
        json!({ "params": { "seed": 3, "size": [300.0, 300.0], "floors": [2, 4] },
                "confirm": true }),
    );
    mcp(&mut engine, &dir, "nav_build", json!({}));
    mcp(
        &mut engine,
        &dir,
        "crowd_spawn",
        json!({ "count": 300, "seed": 3, "model": WALKER_MODEL, "mode": "path",
                "min": [-half, -half], "max": [half, half] }),
    );
    // Destination lointaine et fixe : pas d'arrivée (donc pas de nouveau chemin A*) pendant
    // la mesure ; la chauffe calcule tous les chemins.
    let walkers: Vec<(Entity, Vec3)> = engine
        .world
        .query::<(Entity, &Transform3d, &NavAgent)>()
        .iter(&engine.world)
        .map(|(e, t, _)| (e, t.translation))
        .collect();
    assert!(walkers.len() >= 250, "{} piétons", walkers.len());
    for (entity, pos) in &walkers {
        let mut e = engine.world.entity_mut(*entity);
        e.remove::<NavWander>();
        if let Some(mut agent) = e.get_mut::<NavAgent>() {
            agent.destination = Some(Vec3::new(-pos.x, 0.0, -pos.z));
        }
    }
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    engine.world.spawn((
        Transform3d::from_xyz(0.0, -0.5, half + 100.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(60.0, 0.5, 60.0),
        }),
    ));
    for i in 0..200u32 {
        engine.world.spawn((
            Transform3d::from_xyz(
                -20.0 + (i % 15) as f32 * 2.5,
                2.0 + (i % 5) as f32,
                half + 80.0 + (i / 15) as f32 * 2.5,
            ),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            }),
        ));
    }
    engine.world.spawn_batch((0..20_000).map(|i| {
        (
            Transform3d::from_xyz((i % 200) as f32 * 3.0 - 300.0, 0.0, (i / 200) as f32 * 3.0),
            Model3d::new("@arbre"),
        )
    }));
    engine.world.spawn(se_ecs::Environment::default());
    se_command::assign_ids(&mut engine.world, &engine.registry);

    // Un système après l'autre : en réglage automatique, une machine chargée fait passer le
    // moteur à l'exécuteur parallèle de `bevy_ecs`, qui alloue ses propres tâches (mesuré à la
    // fin du test).
    engine.set_parallel_systems(ParallelSystems::Never);
    engine.run_ticks(150);
    let paths = |engine: &Engine| {
        engine
            .world
            .resource::<se_nav::NavWorld>()
            .stats
            .paths_computed
    };
    let mut problems = Vec::new();
    let (mut nav_quiet, mut physics_max, mut quiet_ticks) = (0u64, 0u64, 0u32);
    for tick in 0..40 {
        let before = paths(&engine);
        engine.tick();
        let new_paths = paths(&engine) - before;
        let report = engine.tick_profile().report();
        for stage in &report.stages {
            let n = stage.allocs_last;
            if stage.name.contains("physics3d_step") {
                // rapier3d alloue quelques petits tableaux à chaque pas (code de la
                // bibliothèque, hors de notre portée) : borné, jamais proportionnel.
                physics_max = physics_max.max(n);
            } else if stage.name.contains("nav_step_agents") && new_paths > 0 {
                // Un chemin A* nouvellement calculé alloue ses points : attendu.
            } else if stage.name.contains("nav_step_agents") {
                nav_quiet += n;
                quiet_ticks += 1;
            } else if n > 0 {
                problems.push(format!("tick {tick}, {} : {n} allocations", stage.name));
            }
        }
    }
    assert!(problems.is_empty(), "le tick chaud alloue : {problems:?}");
    // Réserve de fils (rayon / crossbeam-epoch) : une allocation amortie de temps en temps.
    assert!(
        nav_quiet <= 4,
        "navigation : {nav_quiet} allocations sur {quiet_ticks} ticks sans nouveau chemin"
    );
    assert!(
        physics_max <= 16,
        "physique : {physics_max} allocations au pire en un tick"
    );
    eprintln!(
        "tick chaud : 0 allocation dans le moteur ; navigation {nav_quiet} sur {quiet_ticks} \
         ticks (réserve de fils) ; rapier3d {physics_max} au pire par pas"
    );

    // Systèmes en parallèle : seules s'ajoutent les tâches de l'exécuteur, quelques-unes par
    // tick quel que soit le nombre d'entités (ici plus de 20 000).
    engine.set_parallel_systems(ParallelSystems::Always);
    engine.run_ticks(20);
    let mut executor_max = 0u64;
    for _ in 0..40 {
        engine.tick();
        let report = engine.tick_profile().report();
        let spent = report
            .stages
            .iter()
            .filter(|s| !s.name.contains("physics3d_step") && !s.name.contains("nav_step_agents"))
            .map(|s| s.allocs_last)
            .sum::<u64>();
        executor_max = executor_max.max(spent);
    }
    assert!(
        executor_max <= 16,
        "exécuteur parallèle : {executor_max} allocations au pire en un tick"
    );
    eprintln!("systèmes en parallèle : {executor_max} allocations au pire par tick");
    let _ = std::fs::remove_dir_all(dir);
}
