//! Vérification des sons du monde : une caisse en bois tombe sur du métal, sans script ni
//! fichier son, et ce que l'on entend est mesuré puis comparé aux formules.

use std::f32::consts::PI;

use glam::Vec3;
use se_core::Engine;
use se_ecs::{RealMaterial, Transform3d};
use se_matter::{Library, Property};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, install_physics3d,
};
use serde::Serialize;

use super::body::bar_hz;
use super::{
    Outline, RATE, Rendered, SoundBody, Strike, Substance, WorldSound, WorldSounds,
    install_world_sounds, strike,
};
use crate::components::AudioListener;
use crate::{AudioEngine, AudioError, SpatialAudio};

/// Ce qui est comparé : valeur mesurée sur le son, valeur attendue, et verdict.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measure {
    /// Ce qui est mesuré.
    pub name: String,
    /// Valeur mesurée.
    pub measured: f32,
    /// Valeur attendue.
    pub expected: f32,
    /// Unité.
    pub unit: &'static str,
    /// Écart accepté (part de la valeur attendue).
    pub tolerance: f32,
    /// Dans la tolérance.
    pub ok: bool,
}

impl Measure {
    fn new(name: &str, measured: f32, expected: f32, unit: &'static str, tolerance: f32) -> Self {
        Self {
            name: name.to_owned(),
            measured,
            expected,
            unit,
            tolerance,
            ok: (measured / expected - 1.0).abs() <= tolerance,
        }
    }
}

/// Résultat de la chute d'une caisse.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DropCheck {
    /// Matière de la caisse et du sol.
    pub materials: [String; 2],
    /// Sons entendus, dans l'ordre.
    pub knocks: Vec<WorldSound>,
    /// Crête entendue à 3 m (0 à 1).
    pub peak: f32,
    /// Le son s'est arrêté une fois la caisse posée.
    pub quiet_at_rest: bool,
}

/// Matière reconnue à l'oreille : la durée d'une vibration la trahit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recognized {
    /// Matière frappée.
    pub material: String,
    /// Facteur de perte mesuré sur le son.
    pub loss: f32,
    /// Groupe de matières le plus proche.
    pub heard_as: String,
}

/// Rapport complet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorldSoundCheck {
    /// La caisse en bois sur le sol en métal, dans un vrai monde.
    pub drop: DropCheck,
    /// Mesures comparées aux formules.
    pub measures: Vec<Measure>,
    /// Matières reconnues.
    pub recognized: Vec<Recognized>,
    /// Tout est juste.
    pub ok: bool,
}

fn missing(what: &str) -> AudioError {
    AudioError::Limit(format!("vérification des sons du monde : {what}"))
}

/// Fait tomber une caisse de `side` mètres d'une hauteur de `height` mètres, penchée de `tilt`
/// degrés.
///
/// # Errors
/// Matière inconnue, ou monde impossible à préparer.
pub fn check_drop(
    crate_material: &str,
    floor: &str,
    side: f32,
    height: f32,
    tilt: f32,
) -> Result<DropCheck, AudioError> {
    let library = Library::builtin().map_err(|e| missing(&e.to_string()))?;
    let density = library
        .material(crate_material)
        .and_then(|m| library.material(floor).map(|_| m))
        .map_err(|e| missing(&e.to_string()))?
        .value(Property::Density)
        .unwrap_or(600.0) as f32;
    let mut game = Engine::new(20.0).map_err(|e| missing(&e.to_string()))?;
    install_physics3d(&mut game, Physics3dConfig::default())
        .and_then(|()| install_world_sounds(&mut game))
        .map_err(|e| missing(&e.to_string()))?;
    let real = |id: &str| RealMaterial {
        material: id.to_owned(),
        finish: "raw".to_owned(),
        wet: false,
    };
    let solid = |half: Vec3| Collider3d::new(ColliderShape3d::Box { half_extents: half });
    let at = |p: Vec3| Transform3d {
        translation: p,
        ..Transform3d::default()
    };
    game.world.spawn((
        at(Vec3::new(0.0, -0.25, 0.0)),
        solid(Vec3::new(10.0, 0.25, 10.0)),
        real(floor),
    ));
    game.world.spawn((
        Transform3d {
            rotation: Vec3::new(tilt, 0.0, 0.7 * tilt),
            ..at(Vec3::new(0.0, height + side * 0.5, 0.0))
        },
        Collider3d {
            // Une caisse vide : 18 mm de paroi.
            density: density * 6.0 * 0.018 / side,
            ..solid(Vec3::splat(side / 2.0))
        },
        RigidBody3d::new(BodyKind::Dynamic),
        real(crate_material),
    ));
    game.world
        .spawn((at(Vec3::new(0.0, 1.7, 3.0)), AudioListener::default()));
    let mut engine = AudioEngine::new_silent()?;
    let mut spatial = SpatialAudio::new();
    let (mut knocks, mut peak, mut last) = (Vec::new(), 0.0_f32, 0.0_f32);
    let ticks = 100;
    for tick in 0..ticks {
        game.run_ticks(1);
        knocks.extend_from_slice(game.world.resource::<WorldSounds>().this_tick());
        for _ in 0..3 {
            spatial.sync(
                &mut game.world,
                &mut engine,
                std::path::Path::new("."),
                1.0 / 60.0,
            );
            let mut loudest = 0.0_f32;
            engine.render_offline(6, |block| {
                loudest = block.iter().fold(loudest, |m, s| m.max(s.abs()));
            });
            peak = peak.max(loudest);
            if tick >= ticks - 5 {
                last = last.max(loudest);
            }
        }
    }
    Ok(DropCheck {
        materials: [crate_material.to_owned(), floor.to_owned()],
        quiet_at_rest: last < peak * 1e-2,
        knocks,
        peak,
    })
}

/// Niveau d'une fréquence dans un son (fenêtre de Hann).
fn level_at(samples: &[f32], hz: f32) -> f32 {
    let step = f64::from(2.0 * PI * hz / RATE as f32);
    let n = samples.len() as f64;
    let (mut re, mut im) = (0.0_f64, 0.0_f64);
    for (i, s) in samples.iter().enumerate() {
        let i = i as f64;
        let window = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i / n).cos();
        re += f64::from(*s) * window * (step * i).cos();
        im += f64::from(*s) * window * (step * i).sin();
    }
    (re.hypot(im) / n) as f32
}

/// Fréquence la plus forte du son autour de `hz`, à 6 % près.
fn peak_near(sound: &Rendered, hz: f32) -> f32 {
    let samples = &sound.samples[..sound.samples.len().min(RATE as usize / 2)];
    (0..=240)
        .map(|i| hz * (0.94 + 0.0005 * i as f32))
        .max_by(|a, b| level_at(samples, *a).total_cmp(&level_at(samples, *b)))
        .unwrap_or(hz)
}

/// Facteur de perte d'une vibration de `hz` seule, mesuré à la vitesse où l'énergie qui reste
/// baisse (intégration inverse de Schroeder, de −5 à −25 dB).
fn measured_loss(sound: &Rendered, hz: f32) -> f32 {
    let mut left = 0.0_f64;
    let mut energy: Vec<f64> = sound
        .samples
        .iter()
        .rev()
        .map(|s| {
            left += f64::from(*s).powi(2);
            left
        })
        .collect();
    energy.reverse();
    let when = |db: f64| {
        let level = left * 10.0_f64.powf(-db / 10.0);
        energy.partition_point(|e| *e > level) as f32 / RATE as f32
    };
    let t60 = 3.0 * (when(25.0) - when(5.0));
    2.2 / (hz * t60.max(1e-6))
}

/// Barre suspendue de 40 cm : l'essai classique pour entendre une matière.
fn hung_bar(substance: Substance) -> SoundBody {
    let size = Vec3::new(0.4, 0.04, 0.02);
    SoundBody::new(
        substance,
        Outline::Box(size),
        Some(substance.density * size.element_product()),
        None,
    )
}

fn tap(bar: &SoundBody, hammer: &SoundBody) -> Strike {
    let mut s = strike(bar, hammer, 1.0, 3);
    // Le petit marteau sonne bien plus haut que la barre : on n'écoute qu'elle.
    let bars = bar.modes().len();
    s.partials.truncate(bars);
    s
}

/// Refait tous les essais.
///
/// # Errors
/// Voir [`check_drop`].
pub fn check_world_sounds() -> Result<WorldSoundCheck, AudioError> {
    let library = Library::builtin().map_err(|e| missing(&e.to_string()))?;
    let substance = |id: &str| {
        library
            .material(id)
            .ok()
            .and_then(Substance::of)
            .ok_or_else(|| missing(&format!("matière « {id} » absente")))
    };
    let height = 1.0;
    let drop = check_drop("wood_pine_eastern_white", "steel", 0.6, height, 4.0)?;
    let flat = check_drop("wood_pine_eastern_white", "steel", 0.6, height, 0.0)?;
    let mut measures = Vec::new();
    // Penchée, la caisse claque plus fort : un coin s'arrête et fait fouetter l'autre côté,
    // jusqu'à une fois et demie la vitesse de chute. À plat, c'est la chute seule.
    let hardest = flat.knocks.iter().map(|k| k.speed).fold(0.0, f32::max);
    measures.push(Measure::new(
        "vitesse du choc d'une caisse à plat",
        hardest,
        (2.0 * 9.81 * height).sqrt(),
        "m/s",
        0.15,
    ));

    let steel = substance("steel")?;
    let hammer = SoundBody::new(steel, Outline::Ball(0.008), Some(0.0168), None);
    let bar = hung_bar(steel);
    let sound = tap(&bar, &hammer).render();
    let first = bar_hz(&steel, 0.4, 0.02, 1);
    measures.push(Measure::new(
        "note d'une barre d'acier de 40 cm",
        peak_near(&sound, first),
        1.028 * 0.02 / 0.16 * (steel.young / steel.density).sqrt(),
        "Hz",
        0.01,
    ));
    measures.push(Measure::new(
        "deuxième vibration de la barre",
        peak_near(&sound, first * 2.757),
        first * 2.757,
        "Hz",
        0.01,
    ));

    // Une bille d'acier de 20 mm sur un bloc d'acier, à 1 m/s : formule de Hertz.
    let ball = Outline::Ball(0.01);
    let mass = steel.density * ball.volume();
    let block = SoundBody::new(steel, Outline::Box(Vec3::splat(0.5)), None, None);
    let modulus = steel.contact_modulus() / 2.0;
    let ball = SoundBody::new(steel, ball, Some(mass), None);
    measures.push(Measure::new(
        "durée du contact d'une bille d'acier",
        strike(&ball, &block, 1.0, 1).contact * 1e6,
        2.87 * (mass * mass / (0.01 * modulus * modulus)).powf(0.2) * 1e6,
        "µs",
        0.02,
    ));

    // Le même geste sur cinq matières. L'oreille sépare ces trois groupes sans erreur, mais
    // confond à l'intérieur : acier et verre, bois et plastique (Giordano et McAdams, 2006).
    let table = [
        ("steel", "métal ou verre"),
        ("glass", "métal ou verre"),
        ("wood_oak_white_white", "bois ou plastique"),
        ("pmma", "bois ou plastique"),
        ("rubber", "caoutchouc"),
    ];
    let mut recognized = Vec::new();
    for (id, _) in table {
        let s = substance(id)?;
        let bar = hung_bar(s);
        let Some(mode) = bar.modes().first().copied() else {
            return Err(missing(&format!("« {id} » ne vibre pas")));
        };
        let mut alone = tap(&bar, &hammer);
        alone.partials.truncate(1);
        let loss = measured_loss(&alone.render(), mode.hz);
        let family = |loss: f32| {
            table
                .iter()
                .filter_map(|(id, name)| {
                    let body = hung_bar(substance(id).ok()?);
                    let m = body.modes().first().copied()?;
                    let own = m.decay / (PI * m.hz);
                    Some(((loss / own).ln().abs(), *name))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map_or("", |(_, name)| name)
        };
        measures.push(Measure::new(
            &format!("amortissement de « {id} »"),
            loss,
            mode.decay / (PI * mode.hz),
            "η",
            0.15,
        ));
        recognized.push(Recognized {
            material: id.to_owned(),
            heard_as: family(loss).to_owned(),
            loss,
        });
    }
    let ok = measures.iter().all(|m| m.ok)
        && drop.quiet_at_rest
        && drop.peak > 0.05
        && recognized
            .iter()
            .zip(table)
            .all(|(r, (_, name))| r.heard_as == name);
    Ok(WorldSoundCheck {
        drop,
        measures,
        recognized,
        ok,
    })
}
