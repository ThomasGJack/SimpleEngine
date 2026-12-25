//! Sons mesurés sans les écouter : sons du monde (`world_sound_check`), son en relief
//! (`audio_space_check`) et bruit du moteur (`vehicle_sound`).
//!
//! Mesures : « world/nom de la mesure », « relief/… » et « engine/régime ».

use glam::Vec3;
use se_audio::contact::check_world_sounds;
use se_audio::{EngineSound, check_engine_sound, check_relief};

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
        if ask.wants("relief/") {
            relief(&mut out)?;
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
