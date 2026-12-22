//! Banc CPU du tick logique (phase 98, Élan 1) : la ville de la démo RP sans fenêtre ni GPU.
//!
//! Ville procédurale d'1 km (`city_generate`, ~50 000 entités), navmesh, 5000 piétons animés
//! (`crowd_spawn`, mode « path »), 2000 caisses physiques qui tombent puis s'endorment, et
//! 1 000 000 d'objets statiques (Transform3d + Model3d) : ~1,05 M d'entités. Mesure le tick
//! étape par étape ([`se_core::TickProfile`]) et écrit un rapport JSON.
//!
//! ```text
//! cargo run --release -p server --example banc_cpu
//! cargo run --release -p server --example banc_cpu -- --ticks 400 --out banc.json
//! ```
//!
//! Options : `--city M` (défaut 1000), `--walkers N` (5000), `--boxes N` (2000), `--props N`
//! (1 000 000), `--ticks N` (ticks mesurés après la chauffe, défaut 200), `--warmup N` (100),
//! `--seed S` (7), `--out f.json` (défaut `banc_cpu.json`), `--threads N` (fils de travail des
//! systèmes parallèles, défaut : tous les cœurs), `--lod` (phase 99 : LOD de simulation sur
//! les piétons, `--viewers N` joueurs placés dans la ville, défaut 8), `--full-sync` (physique
//! relue en entier à chaque tick, comme avant la phase 99, pour comparer).
//!
//! Critère de la phase 99 :
//! `cargo run --release -p server --example banc_cpu -- --walkers 20000 --boxes 10000 --lod`

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{Animator, Model3d, Name, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_nav::NavAgent;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, install_physics3d,
};
use serde_json::{Value, json};

// Phase 101 : allocateur compteur, pour les allocations de chaque étape du tick.
#[global_allocator]
static GLOBAL: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

fn alloc_probe() -> se_core::AllocCounters {
    let s = GLOBAL.stats();
    se_core::AllocCounters {
        allocations: (s.allocations + s.reallocations) as u64,
        bytes: (s.bytes_allocated as u64).saturating_add(s.bytes_reallocated.max(0) as u64),
    }
}

const WALKER_MODEL: &str = "models/personnage_lod0.glb";
const COPIED_ASSETS: [&str; 4] = [
    "models/personnage_lod0.glb",
    "models/personnage_lod1.glb",
    "models/personnage_lod2.glb",
    "crowd.toml",
];

struct Options {
    city: f32,
    walkers: u32,
    boxes: u32,
    props: u32,
    ticks: u32,
    warmup: u32,
    seed: u64,
    out: PathBuf,
    threads: Option<usize>,
    lod: bool,
    viewers: u32,
    full_sync: bool,
}

fn parse() -> Result<Options> {
    let mut o = Options {
        city: 1000.0,
        walkers: 5000,
        boxes: 2000,
        props: 1_000_000,
        ticks: 200,
        warmup: 100,
        seed: 7,
        out: "banc_cpu.json".into(),
        threads: None,
        lod: false,
        viewers: 8,
        full_sync: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .with_context(|| format!("{arg} : valeur manquante"))
        };
        match arg.as_str() {
            "--city" => o.city = value()?.parse().context("--city : nombre attendu")?,
            "--walkers" => o.walkers = value()?.parse().context("--walkers : entier attendu")?,
            "--boxes" => o.boxes = value()?.parse().context("--boxes : entier attendu")?,
            "--props" => o.props = value()?.parse().context("--props : entier attendu")?,
            "--ticks" => o.ticks = value()?.parse().context("--ticks : entier attendu")?,
            "--warmup" => o.warmup = value()?.parse().context("--warmup : entier attendu")?,
            "--seed" => o.seed = value()?.parse().context("--seed : entier attendu")?,
            "--out" => o.out = value()?.into(),
            "--lod" => o.lod = true,
            "--full-sync" => o.full_sync = true,
            "--viewers" => o.viewers = value()?.parse().context("--viewers : entier attendu")?,
            "--threads" => {
                o.threads = Some(value()?.parse().context("--threads : entier attendu")?);
            }
            other => bail!(
                "option « {other} » inconnue ; options : --city M, --walkers N, --boxes N, \
                 --props N, --ticks N, --warmup N, --seed S, --out f.json, --threads N, \
                 --lod, --viewers N, --full-sync"
            ),
        }
    }
    Ok(o)
}

/// Appels MCP, comme l'IA.
struct Ai {
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Ai {
    fn call(&mut self, engine: &mut Engine, tool: &str, args: Value) -> Result<String> {
        let (request, rx) = McpRequest::new("banc_cpu", tool, args);
        let mut ctx = ToolContext {
            engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let reply = rx
            .blocking_recv()
            .with_context(|| format!("pas de réponse de {tool}"))?
            .map_err(|e| anyhow::anyhow!("{tool} : {e}"))?;
        Ok(reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => Some(t),
                _ => None,
            })
            .unwrap_or_default())
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

fn prepare_assets() -> Result<PathBuf> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join("simpleengine_banc_cpu");
    for rel in COPIED_ASSETS {
        let from = repo.join(rel);
        let to = dir.join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&from, &to)
            .with_context(|| format!("copie de {} impossible", from.display()))?;
    }
    Ok(dir)
}

/// Générateur pseudo-aléatoire déterministe (xorshift), pour placer les objets.
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[derive(Default, serde::Serialize)]
struct Counts {
    entities: u32,
    city_entities: usize,
    walkers: usize,
    boxes: u32,
    props: u32,
    viewers: u32,
}

fn build(engine: &mut Engine, o: &Options) -> Result<Counts> {
    let mut ai = Ai {
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: prepare_assets()?,
    };
    let mut counts = Counts::default();
    let half = o.city * 0.5;
    let text = ai.call(
        engine,
        "city_generate",
        json!({ "params": { "seed": o.seed, "size": [o.city, o.city], "floors": [2, 6] },
                "confirm": true }),
    )?;
    println!("{}", first_line(&text));
    counts.city_entities = engine
        .world
        .query::<&se_populate::CityPiece>()
        .iter(&engine.world)
        .count();
    let text = ai.call(engine, "nav_build", json!({}))?;
    println!("navmesh : {}", first_line(&text));
    if o.walkers > 0 {
        // `crowd_spawn` pose au plus 5000 PNJ par appel : plusieurs appels, graines différentes.
        let mut left = o.walkers;
        let mut call = 0u64;
        while left > 0 {
            let count = left.min(5000);
            let text = ai.call(
                engine,
                "crowd_spawn",
                json!({ "count": count, "seed": o.seed + call, "model": WALKER_MODEL,
                        "mode": "path", "min": [-half, -half], "max": [half, half] }),
            )?;
            println!("{}", first_line(&text));
            left -= count;
            call += 1;
        }
        let mut q = engine
            .world
            .query::<(bevy_ecs::entity::Entity, &NavAgent)>();
        let walkers: Vec<(bevy_ecs::entity::Entity, f32)> =
            q.iter(&engine.world).map(|(e, a)| (e, a.speed)).collect();
        counts.walkers = walkers.len();
        for (k, (entity, speed)) in walkers.into_iter().enumerate() {
            engine.world.entity_mut(entity).insert(Animator {
                clip: "marche".to_owned(),
                time: (k as f32 * 0.37) % 1.0,
                speed: speed / 1.4,
                looping: true,
            });
        }
    }
    if o.boxes > 0 {
        install_physics3d(
            engine,
            Physics3dConfig {
                incremental_sync: !o.full_sync,
                threads: o.threads.unwrap_or(0),
                ..Physics3dConfig::default()
            },
        )?;
        engine.world.spawn((
            Name("Sol du banc".to_owned()),
            Transform3d::from_xyz(0.0, -0.5, half + 200.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(150.0, 0.5, 150.0),
            }),
        ));
        let side = (f64::from(o.boxes).sqrt().ceil() as u32).max(1);
        for i in 0..o.boxes {
            let (x, z) = ((i % side) as f32, (i / side) as f32);
            engine.world.spawn((
                Transform3d::from_xyz(
                    -100.0 + x * 2.5,
                    2.0 + (i % 7) as f32,
                    half + 100.0 + z * 2.5,
                ),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.5),
                }),
            ));
        }
        counts.boxes = o.boxes;
    }
    let mut rng = Rng(o.seed | 1);
    if o.lod {
        // Phase 99 : piétons simulés selon leur distance aux joueurs.
        engine
            .world
            .insert_resource(se_core::SimLodConfig::default());
        let mut q = engine
            .world
            .query_filtered::<bevy_ecs::entity::Entity, bevy_ecs::query::With<NavAgent>>();
        let walkers: Vec<bevy_ecs::entity::Entity> = q.iter(&engine.world).collect();
        for (k, entity) in walkers.into_iter().enumerate() {
            engine
                .world
                .entity_mut(entity)
                .insert(se_core::SimLod::with_phase(k as u64 + 1));
        }
        for _ in 0..o.viewers {
            let x = (rng.unit() - 0.5) * o.city;
            let z = (rng.unit() - 0.5) * o.city;
            engine.world.spawn((
                Name("Joueur du banc".to_owned()),
                se_core::SimViewer::default(),
                Transform3d::from_xyz(x, 0.0, z),
            ));
        }
        counts.viewers = o.viewers;
    }
    let props: Vec<(Transform3d, Model3d)> = (0..o.props)
        .map(|_| {
            let x = (rng.unit() - 0.5) * (o.city + 1800.0);
            let z = (rng.unit() - 0.5) * (o.city + 1800.0);
            (Transform3d::from_xyz(x, 0.0, z), Model3d::new("@arbre"))
        })
        .collect();
    engine.world.spawn_batch(props);
    counts.props = o.props;
    se_command::assign_ids(&mut engine.world, &engine.registry);
    counts.entities = engine.world.entities().count_spawned();
    Ok(counts)
}

/// Empreinte de l'état de la simulation (positions, décisions, chemins, animations) : la même
/// quel que soit le nombre de fils.
fn state_fingerprint(engine: &mut Engine) -> u64 {
    use std::fmt::Write as _;
    use std::hash::{Hash, Hasher};
    // `DefaultHasher::new` a une clé fixe : comparable d'un lancement à l'autre.
    let mut hasher = std::hash::DefaultHasher::new();
    let mut query = engine.world.query::<(
        &se_command::EntityId,
        &Transform3d,
        Option<&NavAgent>,
        Option<&se_nav::NavPath>,
        Option<&se_nav::NavWander>,
        Option<&Animator>,
        Option<&RigidBody3d>,
    )>();
    let mut rows: Vec<_> = query.iter(&engine.world).collect();
    rows.sort_unstable_by_key(|r| r.0.0);
    let mut text = String::new();
    for (id, t, agent, path, wander, animator, body) in rows {
        id.0.hash(&mut hasher);
        for v in t
            .translation
            .to_array()
            .into_iter()
            .chain(t.rotation.to_array())
        {
            v.to_bits().hash(&mut hasher);
        }
        if agent.is_some() || animator.is_some() || body.is_some() {
            text.clear();
            let _ = write!(text, "{agent:?}{path:?}{wander:?}{animator:?}{body:?}");
            text.hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn main() -> Result<()> {
    let o = parse()?;
    se_core::set_alloc_probe(alloc_probe);
    if let Some(threads) = o.threads {
        se_core::set_worker_threads(threads);
    }
    let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
    let begin = Instant::now();
    let counts = build(&mut engine, &o)?;
    let build_s = begin.elapsed().as_secs_f64();
    println!(
        "{} entités construites en {build_s:.1} s ; chauffe {} ticks…",
        counts.entities, o.warmup
    );
    engine.run_ticks(u64::from(o.warmup));
    let mut ticks: Vec<Duration> = Vec::with_capacity(o.ticks as usize);
    let mut sums: Vec<(String, f64, f64)> = Vec::new();
    let mut tick_allocs = 0u64;
    for _ in 0..o.ticks {
        let t = Instant::now();
        engine.tick();
        ticks.push(t.elapsed());
        let report = engine.tick_profile().report();
        if sums.len() != report.stages.len() {
            sums = report
                .stages
                .iter()
                .map(|s| (s.name.clone(), 0.0, 0.0))
                .collect();
        }
        for (sum, stage) in sums.iter_mut().zip(&report.stages) {
            sum.1 += stage.last_ms;
            sum.2 += stage.allocs_last as f64;
        }
        tick_allocs += report.total.allocs_last;
    }
    ticks.sort_unstable();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let n = ticks.len().max(1);
    let mean = ticks.iter().map(|d| ms(*d)).sum::<f64>() / n as f64;
    let p95 = ticks
        .get((n as f64 * 0.95) as usize)
        .or(ticks.last())
        .map_or(0.0, |d| ms(*d));
    let max = ticks.last().map_or(0.0, |d| ms(*d));
    let mut stages: Vec<(String, f64, f64)> = sums
        .into_iter()
        .map(|(name, sum, allocs)| (name, sum / n as f64, allocs / n as f64))
        .collect();
    stages.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!(
        "tick : moyenne {mean:.2} ms, p95 {p95:.2} ms, max {max:.2} ms (budget 50 ms à 20 Hz)"
    );
    let allocs_per_tick = tick_allocs as f64 / n as f64;
    println!("allocations : {allocs_per_tick:.1} par tick une fois chaud");
    for (name, mean, allocs) in stages.iter().take(12) {
        println!("  {mean:8.2} ms  {allocs:8.1} alloc.  {name}");
    }
    if let Some(lod) = engine.world.get_resource::<se_core::SimLodStats>() {
        println!(
            "LOD : {} entités, {} simulées au dernier tick, {} gelées, 20/10/5/1 Hz : {:?}",
            lod.entities, lod.simulated, lod.frozen, lod.by_period
        );
    }
    if let Some(p) = engine.world.get_resource::<se_physics::Physics3d>() {
        let s = p.stats();
        println!(
            "physique : {} corps, {} éveillés, {} relus, {} réécrits (synchro {:.2} ms, pas {:.2} ms, réécriture {:.2} ms)",
            s.bodies,
            s.active_bodies,
            s.synced,
            s.written_back,
            s.sync_ms,
            s.step_ms,
            s.write_back_ms
        );
    }
    let fingerprint = format!("{:016x}", state_fingerprint(&mut engine));
    println!("empreinte de l'état : {fingerprint}");
    let report = json!({
        "version": 1,
        "fingerprint": fingerprint,
        "bench": "banc_cpu",
        "threads": se_core::worker_threads(),
        "counts": counts,
        "build_s": build_s,
        "ticks": o.ticks,
        "tick_ms": { "mean": mean, "p95": p95, "max": max },
        "allocs_per_tick": allocs_per_tick,
        "stages_ms": stages
            .iter()
            .map(|(n, m, a)| json!({ "name": n, "mean_ms": m, "allocs_per_tick": a }))
            .collect::<Vec<_>>(),
        "memory": se_core::memory_report(&engine.world),
        "profile": engine.tick_profile().report(),
        "sim_lod": engine.world.get_resource::<se_core::SimLodStats>().copied(),
        "physics3d": engine.world.get_resource::<se_physics::Physics3d>().map(se_physics::Physics3d::stats),
    });
    std::fs::write(&o.out, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("écriture de {} impossible", o.out.display()))?;
    println!("rapport : {}", o.out.display());
    Ok(())
}
