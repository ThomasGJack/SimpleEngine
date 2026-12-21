//! Banc d'essai `brain_bench` (phase 69) : mesure ce que cette machine tient en mini vies
//! (cerveaux + navigation + besoins) et en dialogues, puis recommande des réglages.
//!
//! Disponible en outil MCP (`brain_bench`) et en exemple
//! (`cargo run --release -p se_brain --example brain_bench`).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_nav::{CrowdSettings, NavConfig, build_nav_world, install_nav};
use serde::Serialize;

use crate::component::BrainVars;
use crate::file::{LoadedBrain, load_brain};
use crate::library::BrainLibrary;
use crate::living::{Living, LivingPlace, install_living};
use crate::machine::{MachineProfile, TalkTier, choose_tier};
use crate::net::Network;
use crate::spec::{Action, Activation, BrainSpec, NetKind, Precision, Sense, Target};
use crate::system::{BrainSettings, install_brains};
use crate::talk::file::load_talk;

/// Réglages du banc d'essai.
#[derive(Debug, Clone)]
pub struct BenchOptions {
    /// Mini vies simulées.
    pub npcs: usize,
    /// Ticks mesurés (à 20 Hz : 200 = 10 s de jeu).
    pub ticks: u64,
    /// Fils de calcul des cerveaux.
    pub threads: usize,
    /// PNJ calculés ensemble par l'inférence groupée (phase 102 ; 1 = un par un).
    pub batch: usize,
    /// Racine du projet (pour `brain` et les modèles de dialogue).
    pub root: std::path::PathBuf,
    /// Cerveau à mesurer (relatif à `root`) ; vide : cerveau de mini vie intégré.
    pub brain: String,
    /// Petit modèle de dialogue (relatif à `root`) ; vide : non mesuré.
    pub petit_model: String,
    /// Modèle micro (relatif à `root`) ; vide : non mesuré.
    pub micro_model: String,
}

impl Default for BenchOptions {
    fn default() -> Self {
        Self {
            npcs: 200,
            ticks: 200,
            threads: 1,
            batch: BrainSettings::default().batch,
            root: std::path::PathBuf::from("."),
            brain: String::new(),
            petit_model: String::new(),
            micro_model: String::new(),
        }
    }
}

/// Résultat du banc d'essai.
#[derive(Debug, Clone, Serialize)]
pub struct BenchReport {
    /// Machine.
    pub machine: MachineProfile,
    /// Machine faible ?
    pub weak: bool,
    /// Mini vies simulées.
    pub npcs: usize,
    /// Paramètres du cerveau mesuré.
    pub brain_params: usize,
    /// Durée moyenne d'un tick logique complet (ms).
    pub tick_ms: f64,
    /// Pire tick (ms).
    pub worst_tick_ms: f64,
    /// Part d'un tick à 20 Hz utilisée (1 = 50 ms).
    pub tick_load: f64,
    /// Mini vies tenables en gardant 25 % d'un tick à 20 Hz (estimation linéaire).
    pub max_npcs: usize,
    /// Vitesse du petit modèle (mots/s), si mesuré.
    pub petit_words_per_s: Option<f32>,
    /// Vitesse du micro (mots/s), si mesuré.
    pub micro_words_per_s: Option<f32>,
    /// Niveau de dialogue recommandé.
    pub tier: TalkTier,
    /// Conseils lisibles.
    pub advice: Vec<String>,
}

/// Cerveau de mini vie intégré : besoins → lieu à rejoindre (sans horloge : chacun suit
/// ses propres besoins au lieu d'un horaire commun à tout le village).
#[must_use]
pub fn mini_vie_spec(places: &[&str]) -> BrainSpec {
    BrainSpec {
        version: 1,
        name: "mini_vie".into(),
        kind: NetKind::Mlp,
        hidden: vec![16],
        activation: Activation::Tanh,
        precision: Precision::I8,
        rate_hz: 2.0,
        lod: None,
        weights: String::new(),
        weights_sha256: String::new(),
        training: None,
        senses: [
            Sense::Var {
                name: "besoin_faim".into(),
                scale: 100.0,
            },
            Sense::Var {
                name: "besoin_energie".into(),
                scale: 100.0,
            },
            Sense::Var {
                name: "besoin_social".into(),
                scale: 100.0,
            },
        ]
        .into_iter()
        .chain(places.iter().map(|p| Sense::Var {
            name: format!("ici_{p}"),
            scale: 1.0,
        }))
        .chain([Sense::Bias])
        .collect(),
        actions: vec![Action::MoveTo {
            targets: places
                .iter()
                .map(|p| Target::Named((*p).to_owned()))
                .collect(),
        }],
    }
}

/// Lieux du village de mesure : (nom, position x-z, besoin comblé).
pub const BENCH_PLACES: [(&str, [f32; 2], &str); 3] = [
    ("Cantine", [-40.0, 20.0], "faim"),
    ("Maisons", [40.0, 20.0], "energie"),
    ("Place", [0.0, -25.0], "social"),
];

/// Monde de mesure : village, navmesh et `npcs` mini vies sur `brain` (déjà rangé dans la
/// bibliothèque sous `path`).
///
/// # Errors
/// Installation ou navmesh impossibles (message lisible).
pub fn bench_world(
    root: &Path,
    path: &str,
    brain: Option<Arc<LoadedBrain>>,
    npcs: usize,
    threads: usize,
) -> Result<Engine, String> {
    let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
    install_nav(&mut engine).map_err(|e| e.to_string())?;
    install_brains(&mut engine, root.to_path_buf()).map_err(|e| e.to_string())?;
    install_living(&mut engine).map_err(|e| e.to_string())?;
    engine.world.insert_resource(BrainSettings {
        threads: threads.max(1),
        parallel_min: 64,
        ..BrainSettings::default()
    });
    if let Some(b) = brain
        && let Some(mut lib) = engine.world.get_resource_mut::<BrainLibrary>()
    {
        lib.insert(path, b);
    }
    for (name, [x, z], need) in BENCH_PLACES {
        engine.world.spawn((
            Name(name.into()),
            Transform3d {
                translation: Vec3::new(x, 0.0, z),
                ..Default::default()
            },
            LivingPlace {
                satisfies: vec![need.into()],
                ..LivingPlace::default()
            },
        ));
    }
    let side = (npcs as f32).sqrt().ceil().max(1.0) as usize;
    for i in 0..npcs {
        let (gx, gz) = ((i % side) as f32, (i / side) as f32);
        let mut living = Living::default();
        // Besoins de départ variés (déterministes).
        for (k, need) in ["faim", "energie", "social"].iter().enumerate() {
            let v = ((i * 37 + k * 53) % 100) as f32;
            living.needs.insert((*need).to_owned(), 20.0 + v * 0.7);
        }
        engine.world.spawn((
            Name(format!("villageois_{i}")),
            Transform3d {
                translation: Vec3::new(
                    -30.0 + gx * 60.0 / side as f32,
                    0.0,
                    -15.0 + gz * 30.0 / side as f32,
                ),
                ..Default::default()
            },
            crate::component::Brain::new(path),
            se_nav::NavAgent {
                mode: se_nav::NavMode::Flow,
                arrive_radius: 2.0,
                ..se_nav::NavAgent::default()
            },
            BrainVars::default(),
            living,
        ));
    }
    se_command::assign_ids(&mut engine.world, &engine.registry);
    let config = NavConfig {
        min: [-60.0, -40.0],
        max: [60.0, 40.0],
        cell_size: 1.0,
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default())
        .map_err(|e| e.to_string())?;
    Ok(engine)
}

/// Vitesse d'un modèle de dialogue (mots/s), mesurée comme le fait le jeu.
fn talk_speed(root: &Path, rel: &str) -> Option<f32> {
    if rel.is_empty() {
        return None;
    }
    let (_, talker) = load_talk(root, rel).ok()?;
    let mut lib = crate::talk::ecs::TalkLibrary::new(root);
    Some(lib.speed(rel, &talker))
}

/// Lance le banc d'essai.
///
/// # Errors
/// Cerveau illisible, installation impossible.
pub fn run_bench(options: &BenchOptions) -> Result<BenchReport, String> {
    let names: Vec<&str> = BENCH_PLACES.iter().map(|p| p.0).collect();
    let (path, brain) = if options.brain.is_empty() {
        let mut spec = mini_vie_spec(&names);
        let net = Network::random(&spec, 69).quantize();
        spec.weights = "integre".into();
        (
            "bench/mini_vie.sebrain".to_owned(),
            Arc::new(LoadedBrain {
                path: "bench/mini_vie.sebrain".into(),
                spec,
                net,
            }),
        )
    } else {
        let b = load_brain(&options.root, &options.brain).map_err(|e| e.to_string())?;
        (options.brain.clone(), Arc::new(b))
    };
    let params = brain.net.param_count();
    let mut engine = bench_world(
        &options.root,
        &path,
        Some(brain),
        options.npcs,
        options.threads,
    )?;
    if let Some(mut s) = engine.world.get_resource_mut::<BrainSettings>() {
        s.batch = options.batch.max(1);
    }
    // Échauffement (flow fields, caches), puis mesure.
    for _ in 0..20 {
        engine.tick();
    }
    let (mut total, mut worst) = (0.0f64, 0.0f64);
    let ticks = options.ticks.max(1);
    for _ in 0..ticks {
        let t = Instant::now();
        engine.tick();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        total += ms;
        worst = worst.max(ms);
    }
    let tick_ms = total / ticks as f64;
    let machine = MachineProfile::detect();
    let per_npc = tick_ms / options.npcs.max(1) as f64;
    let max_npcs = if per_npc > 0.0 {
        (12.5 / per_npc) as usize
    } else {
        usize::MAX
    };
    let petit = talk_speed(&options.root, &options.petit_model);
    let micro = talk_speed(&options.root, &options.micro_model);
    let tier = choose_tier(&machine, petit, micro, 15.0);
    let mut advice = vec![format!(
        "{} mini vies : {tick_ms:.2} ms par tick (pire {worst:.2} ms), soit {:.0} % d'un tick à 20 Hz",
        options.npcs,
        tick_ms / 50.0 * 100.0
    )];
    advice.push(format!(
        "jusqu'à ≈ {max_npcs} mini vies sur cette machine en gardant 75 % du tick libre"
    ));
    advice.push(match tier {
        TalkTier::Petit => "dialogues : petit modèle (le plus riche)".to_owned(),
        TalkTier::Micro => "dialogues : modèle micro (machine modeste)".to_owned(),
        TalkTier::Ecrit => {
            "dialogues : écrits (modèles trop lents ou absents sur cette machine)".to_owned()
        }
    });
    if machine.is_weak() && options.threads > 1 {
        advice.push("machine faible : garder les cerveaux sur 1 fil (threads = 1)".to_owned());
    }
    Ok(BenchReport {
        weak: machine.is_weak(),
        machine,
        npcs: options.npcs,
        brain_params: params,
        tick_ms,
        worst_tick_ms: worst,
        tick_load: tick_ms / 50.0,
        max_npcs,
        petit_words_per_s: petit,
        micro_words_per_s: micro,
        tier,
        advice,
    })
}
