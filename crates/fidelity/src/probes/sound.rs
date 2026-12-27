//! Sons mesurés sans les écouter : sons du monde (`world_sound_check`), son en relief
//! (`audio_space_check`), bruit du moteur (`vehicle_sound`) et blocs moteur (`vehicle_engine`).
//!
//! Mesures : « world/nom de la mesure », « relief/… », « engine/régime », « block/firing », « block/pipe »,
//! « block/chamber » (le pire écart aux lois de l'échappement), « timbre/identifiant » (un vrai
//! moteur de `references/timbres_reels.toml`) et, pour les objets
//! réels frappés en laboratoire (`sound_reference`), « object/identifiant/pitch » ou
//! « …/duration » : l'écart moyen, en pour cent.

use glam::Vec3;
use se_audio::contact::check_world_sounds;
use se_audio::motor::{compare_bands, pipe_resonances, transmission_loss};
use se_audio::real::{check_object, measured_objects};
use se_audio::{EngineSound, check_engine_sound, check_relief};
use se_vehicle::block::describe_engine;

use super::timed;
use crate::defect::Defect;
use crate::file::Tolerance;
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Pièce de `audio_space_check`.
const ROOM: Vec3 = Vec3::new(8.0, 3.0, 6.0);

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sounds;

impl Probe for Sounds {
    fn name(&self) -> &'static str {
        "sound"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/audio"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        if ask.wants("world/") {
            world(&mut out)?;
        }
        if ask.wants("object/") {
            objects(&mut out)?;
        }
        if ask.wants("relief/") {
            relief(&mut out)?;
        }
        if ask.wants("block/") {
            blocks(ask.defect == Some(Defect::Sound), &mut out);
        }
        if ask.wants("timbre/") {
            timbres(&mut out)?;
        }
        engine(ask, &mut out)?;
        Ok(out)
    }
}

fn failed(e: impl ToString) -> ProbeError {
    ProbeError::Failed(e.to_string())
}

fn world(out: &mut Vec<Reading>) -> Result<(), ProbeError> {
    let (check, ms) = timed(check_world_sounds);
    for m in check.map_err(failed)?.measures {
        out.push(
            Reading::new(format!("world/{}", m.name), f64::from(m.measured))
                .expecting(f64::from(m.expected))
                .within(Tolerance::Percent(f64::from(m.tolerance) * 100.0))
                .costing(ms, "essai"),
        );
    }
    Ok(())
}

/// Écart moyen du calcul aux notes publiées de chaque objet.
fn objects(out: &mut Vec<Reading>) -> Result<(), ProbeError> {
    for object in measured_objects().map_err(failed)? {
        let (check, ms) = timed(|| check_object(object));
        let check = check.map_err(failed)?;
        let id = &object.id;
        let notes = |f: fn(&se_audio::real::NoteCheck) -> f32| -> Vec<[f64; 2]> {
            (1_u32..)
                .zip(&check.notes)
                .map(|(i, n)| [f64::from(i), f64::from(f(n))])
                .collect()
        };
        out.push(
            Reading::new(format!("object/{id}/pitch"), f64::from(check.pitch_percent))
                .drawn(Curve {
                    x: "note".to_owned(),
                    y: "hauteur (Hz)".to_owned(),
                    measured: notes(|n| n.computed_hz),
                    expected: notes(|n| n.measured_hz),
                })
                .costing(ms, "essai"),
        );
        if let Some(gap) = check.duration_percent {
            out.push(
                Reading::new(format!("object/{id}/duration"), f64::from(gap)).costing(ms, "essai"),
            );
        }
    }
    Ok(())
}

fn relief(out: &mut Vec<Reading>) -> Result<(), ProbeError> {
    let (check, ms) = timed(|| check_relief(ROOM, "brick"));
    let check = check.map_err(failed)?;
    let mut push = |r: Reading| out.push(r.costing(ms, "essai"));
    /// Mesure et loi à chaque azimut : le pire, et la courbe.
    fn cues(name: &str, y: &str, points: &[[f32; 3]]) -> Option<Reading> {
        let worst = points
            .iter()
            .max_by(|a, b| (a[1] - a[2]).abs().total_cmp(&(b[1] - b[2]).abs()))?;
        let column = |k: usize| {
            points
                .iter()
                .map(|p| [f64::from(p[0]), f64::from(p[k])])
                .collect()
        };
        Some(
            Reading::new(name, f64::from(worst[1]))
                .expecting(f64::from(worst[2]))
                .drawn(Curve {
                    x: "azimut (°)".to_owned(),
                    y: y.to_owned(),
                    measured: column(1),
                    expected: column(2),
                }),
        )
    }
    let table = |f: fn(&se_audio::PositionCue) -> [f32; 3]| -> Vec<[f32; 3]> {
        check.cues.iter().map(f).collect()
    };
    let time = table(|c| [c.azimuth, c.time_us, c.woodworth_us]);
    let low = table(|c| [c.azimuth, c.level_500_db, c.sphere_500_db]);
    let high = table(|c| [c.azimuth, c.level_1000_db, c.sphere_1000_db]);
    for reading in [
        cues("relief/time", "avance (µs)", &time),
        cues("relief/level_500", "écart (dB)", &low),
        cues("relief/level_1000", "écart (dB)", &high),
    ]
    .into_iter()
    .flatten()
    {
        push(reading);
    }
    push(Reading::new(
        "relief/recognized",
        f64::from(check.localization.turning) * 100.0,
    ));
    let room = &check.room;
    let bands: Vec<[f32; 3]> = (0..room.band_hz.len())
        .map(|i| [room.band_hz[i], room.measured[i], room.sabine[i]])
        .collect();
    let part = |b: &[f32; 3]| (b[1] / b[2] - 1.0).abs();
    if let Some(worst) = bands.iter().max_by(|a, b| part(a).total_cmp(&part(b))) {
        push(
            Reading::new("relief/room", f64::from(worst[1]))
                .expecting(f64::from(worst[2]))
                .drawn(Curve {
                    x: "fréquence (Hz)".to_owned(),
                    y: "réverbération (s)".to_owned(),
                    measured: bands
                        .iter()
                        .map(|b| [f64::from(b[0]), f64::from(b[1])])
                        .collect(),
                    expected: bands
                        .iter()
                        .map(|b| [f64::from(b[0]), f64::from(b[2])])
                        .collect(),
                }),
        );
    }
    push(Reading::new(
        "relief/door",
        f64::from(check.door.treble_db - check.door.bass_db),
    ));
    let motion = &check.motion;
    push(
        Reading::new("relief/delay", f64::from(motion.delay))
            .expecting(f64::from(motion.expected_delay)),
    );
    push(
        Reading::new("relief/doppler", f64::from(motion.heard_hz))
            .expecting(f64::from(motion.expected_hz)),
    );
    Ok(())
}

/// « engine/3000 » : explosions par seconde entendues à 3 000 tr/min, quatre cylindres.
fn engine(ask: &Ask<'_>, out: &mut Vec<Reading>) -> Result<(), ProbeError> {
    let design = EngineSound::default();
    for line in ask.lines {
        let Some(rpm) = line
            .measure
            .as_deref()
            .and_then(|m| m.strip_prefix("engine/"))
        else {
            continue;
        };
        let speed: f32 = rpm
            .parse()
            .map_err(|_| failed(format!("régime « {rpm} » : nombre de tours attendu")))?;
        let heard = if ask.defect == Some(Defect::Sound) {
            speed * 1.03
        } else {
            speed
        };
        let load = if speed <= design.idle_rpm { 0.0 } else { 1.0 };
        let check = check_engine_sound(&design, heard, load);
        // Coût : part d'un cœur, ramenée à une seconde de son.
        out.push(
            Reading::new(format!("engine/{rpm}"), f64::from(check.found.hz))
                .expecting(f64::from(design.firing_hz(speed)))
                .costing(f64::from(check.core_percent) * 10.0, "seconde de son")
                .faulty(ask.defect == Some(Defect::Sound)),
        );
    }
    Ok(())
}

/// Lois d'un bloc moteur : à chaque fois, le pire écart de la série.
fn blocks(faulty: bool, out: &mut Vec<Reading>) {
    let skew = if faulty { 1.05 } else { 1.0 };
    let column = |rows: &[[f32; 3]], i: usize| -> Vec<[f64; 2]> {
        rows.iter()
            .map(|r| [f64::from(r[0]), f64::from(r[i])])
            .collect()
    };
    let mut push = |name: &str, x: &str, y: &str, worst: f32, rows: &[[f32; 3]], ms: f64| {
        out.push(
            Reading::new(format!("block/{name}"), f64::from(worst))
                .costing(ms, "essai")
                .faulty(faulty)
                .drawn(Curve {
                    x: x.to_owned(),
                    y: y.to_owned(),
                    measured: column(rows, 1),
                    expected: column(rows, 2),
                }),
        );
    };
    let percent = |rows: &[[f32; 3]]| {
        (rows.iter())
            .map(|r| (r[1] / r[2] - 1.0).abs() * 100.0)
            .fold(0.0, f32::max)
    };

    // Explosions de 1 à 16 cylindres : régime × cylindres ÷ 120.
    let (rows, ms) = timed(|| {
        (1..=16_u8)
            .map(|n| {
                let design = EngineSound {
                    cylinders: u32::from(n),
                    roughness: 0.1,
                    ..EngineSound::default()
                };
                let check = check_engine_sound(&design, 3000.0 * skew, 0.9);
                [f32::from(n), check.found.hz, 25.0 * f32::from(n)]
            })
            .collect::<Vec<_>>()
    });
    push(
        "firing",
        "cylindres",
        "explosions (Hz)",
        percent(&rows),
        &rows,
        ms,
    );

    // Tuyau ouvert ou fermé d'un côté : quart d'onde et demi-onde, bouts corrigés.
    let (rows, ms) = timed(|| {
        let mut rows = Vec::new();
        for length in [0.5, 1.0, 2.0, 3.5] {
            for closed in [false, true] {
                for [heard, law] in pipe_resonances(length, 50.0, 600.0, closed) {
                    rows.push([law, heard * skew, law]);
                }
            }
        }
        rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
        rows
    });
    push(
        "pipe",
        "loi (Hz)",
        "résonance (Hz)",
        percent(&rows),
        &rows,
        ms,
    );

    // Chambre d'expansion simple, Munjal : TL = 10 log(1 + ¼ (m − 1/m)² sin² kL).
    let (rows, ms) = timed(|| {
        let hertz: Vec<f32> = (1..=60_u8).map(|i| 25.0 * f32::from(i)).collect();
        let mut rows = transmission_loss(12.0, 0.45, 50.0, 600.0, &hertz);
        for r in &mut rows {
            r[1] += if faulty { 4.0 } else { 0.0 };
        }
        rows
    });
    let worst = (rows.iter())
        .map(|r| (r[1] - r[2]).abs())
        .fold(0.0, f32::max);
    push(
        "chamber",
        "fréquence (Hz)",
        "atténuation (dB)",
        worst,
        &rows,
        ms,
    );
}

/// Vrais moteurs enregistrés : leurs niveaux seulement, jamais leur son.
const REAL_TIMBRES: &str = include_str!("../../references/timbres_reels.toml");

#[derive(serde::Deserialize)]
struct RealTimbres {
    engine: Vec<RealTimbre>,
}

#[derive(serde::Deserialize)]
struct RealTimbre {
    id: String,
    describe: String,
    rpm: f32,
    bands: Vec<[f32; 2]>,
}

/// Écart (dB) entre un vrai moteur et celui que la même description donne.
fn timbres(out: &mut Vec<Reading>) -> Result<(), ProbeError> {
    let all: RealTimbres = toml::from_str(REAL_TIMBRES).map_err(failed)?;
    for real in all.engine {
        let design = describe_engine(&real.describe, None)
            .map_err(failed)?
            .engine;
        let (check, ms) = timed(|| compare_bands(&real.bands, &design, real.rpm));
        let check = check.map_err(failed)?;
        let column = |i: usize| -> Vec<[f64; 2]> {
            (check.bands.iter())
                .map(|b| [f64::from(b[0]), f64::from(b[i])])
                .collect()
        };
        out.push(
            Reading::new(format!("timbre/{}", real.id), f64::from(check.gap_db))
                .costing(ms, "essai")
                .drawn(Curve {
                    x: "fréquence (Hz)".to_owned(),
                    y: "niveau (dB)".to_owned(),
                    measured: column(2),
                    expected: column(1),
                }),
        );
    }
    Ok(())
}
