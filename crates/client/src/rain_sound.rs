//! La pluie s'entend (phase 194) : gouttes une à une sous une bruine, souffle d'une averse, et
//! tambour sur le toit quand on est à l'abri. Tout est fabriqué par calcul et réglé à chaque image
//! par la pluie qui tombe à l'oreille du joueur.

use se_audio::{AudioEngine, AudioError, Bus, Hearing, VoiceId};
use se_ecs::world::World;
use se_ecs::{Environment, LivingSky, Transform3d};
use se_sky::SkyNow;
use se_vehicle::{Puddles, Vehicle};

use crate::wind_sound::{Noise, RATE, band, hearing, looped};

/// Plus bas que cela, les voix s'arrêtent.
const SILENT: f32 = 1e-3;

/// Pluie à l'oreille : volume (0 à 1) de chaque voix et fréquence la plus haute entendue (Hz).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct RainSound {
    /// Gouttes qu'on distingue.
    pub drops: f32,
    /// Souffle de toutes les autres.
    pub hiss: f32,
    /// Coups sur le toit ou la tôle au-dessus de la tête.
    pub roof: f32,
    pub cutoff: f32,
}

/// Où se tient l'oreille.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Open,
    UnderRoof,
    InCar,
}

impl RainSound {
    /// Son de `rain` mm/h : l'énergie suit celle que les gouttes apportent au sol, à peu près la
    /// pluie à la puissance 1,2.
    fn of(rain: f32, place: Place) -> Self {
        if rain < 0.02 {
            return Self::default();
        }
        let loud = (0.3 * (rain / 10.0).powf(0.6)).min(1.0);
        // Au-delà de 4 mm/h, trop de gouttes par seconde pour en entendre une seule.
        let apart = 1.0 / (1.0 + rain / 4.0);
        let (outside, roof, cutoff) = match place {
            Place::Open => (1.0, 0.0, 11_000.0),
            Place::UnderRoof => (0.35, 0.45, 1_800.0),
            Place::InCar => (0.18, 0.8, 1_200.0),
        };
        Self {
            drops: loud * outside * (0.35 + 0.65 * apart),
            hiss: loud * outside * (1.0 - apart),
            roof: loud * roof,
            cutoff,
        }
    }

    fn loudest(&self) -> f32 {
        self.drops.max(self.hiss).max(self.roof)
    }
}

/// Coups de gouttes au hasard, `each` par seconde, chacun résonnant entre `low` et `high` Hz.
fn patter(seed: u32, each: f32, (low, high): (f32, f32), ring: f32) -> Vec<f32> {
    const BANDS: usize = 6;
    let mut chance = Noise(seed);
    let mut noise = Noise(seed ^ 0x5a5a_1234);
    let mut bands: Vec<_> = (0..BANDS)
        .map(|k| {
            let hz = low * (high / low).powf(k as f32 / (BANDS - 1) as f32);
            (band(hz, hz * ring), 0.0f32)
        })
        .collect();
    let often = each / RATE as f32 / BANDS as f32;
    looped(move || {
        let mut sum = 0.0;
        for (filter, level) in &mut bands {
            if chance.next().mul_add(0.5, 0.5) < often {
                // Beaucoup de petites gouttes, peu de grosses.
                *level += (0.25 + 0.75 * chance.next().abs()).powi(3);
            }
            sum += filter(noise.next() * *level);
            // Un choc dure une à deux millisecondes.
            *level *= 0.975;
        }
        sum
    })
}

fn hiss() -> Vec<f32> {
    let mut noise = Noise(0x3141_5927);
    let (mut low, mut soft) = (0.0f32, 0.0f32);
    looped(move || {
        let x = noise.next();
        soft += 0.6 * (x - soft);
        low += 0.12 * (soft - low);
        soft - 0.75 * low
    })
}

/// Voix de la pluie en cours.
#[derive(Default)]
pub(crate) struct RainVoices {
    voices: Option<[VoiceId; 3]>,
    pub last: RainSound,
}

impl RainVoices {
    /// Mesure la pluie à l'oreille. `true` s'il y a quelque chose à jouer ou à arrêter.
    pub fn listen(&mut self, world: &mut World) -> bool {
        let wanted = heard(world);
        // On sort d'un abri en un quart de seconde, sans coupure.
        let toward = |now: f32, goal: f32| now + 0.12 * (goal - now);
        let near = |now: f32, goal: f32| {
            let next = toward(now, goal);
            if next < SILENT && goal < SILENT {
                0.0
            } else {
                next
            }
        };
        self.last = RainSound {
            drops: near(self.last.drops, wanted.drops),
            hiss: near(self.last.hiss, wanted.hiss),
            roof: near(self.last.roof, wanted.roof),
            cutoff: if wanted.cutoff > 0.0 {
                toward(self.last.cutoff.max(200.0), wanted.cutoff)
            } else {
                self.last.cutoff
            },
        };
        self.voices.is_some() || self.last.loudest() > SILENT
    }

    /// Joue ce que [`Self::listen`] a mesuré, sur le bus d'ambiance.
    ///
    /// # Errors
    /// Trop de voix, bus absent.
    pub fn play(&mut self, audio: &mut AudioEngine) -> Result<(), AudioError> {
        if self.last.loudest() <= SILENT {
            self.stop(audio);
            return Ok(());
        }
        let heard: [Hearing; 3] = [
            hearing(self.last.drops, self.last.cutoff),
            hearing(self.last.hiss, self.last.cutoff),
            hearing(self.last.roof, 5_000.0),
        ];
        if let Some(voices) = &self.voices {
            for (voice, heard) in voices.iter().zip(&heard) {
                audio.update_voice(*voice, heard);
            }
            return Ok(());
        }
        let mut start = |samples: Vec<f32>, h: &Hearing| {
            audio.play_spatial_pcm(Bus::Ambience, &samples, RATE, true, h)
        };
        self.voices = Some([
            start(
                patter(0x1357_2468, 260.0, (1_400.0, 7_500.0), 0.35),
                &heard[0],
            )?,
            start(hiss(), &heard[1])?,
            start(
                patter(0x2468_1357, 420.0, (170.0, 1_500.0), 0.25),
                &heard[2],
            )?,
        ]);
        Ok(())
    }

    /// Fait taire la pluie.
    pub fn stop(&mut self, audio: &mut AudioEngine) {
        for voice in self.voices.take().into_iter().flatten() {
            audio.stop_voice(voice);
        }
    }
}

/// Pluie à l'oreille du joueur.
fn heard(world: &mut World) -> RainSound {
    let mut skies = world.query::<(&LivingSky, &Environment)>();
    let Some((sky, env)) = skies
        .iter(world)
        .next()
        .map(|(s, e)| (s.clone(), e.clone()))
    else {
        return RainSound::default();
    };
    let ear = se_audio::find_listener(world).position;
    let rain = SkyNow::new(&sky, &env)
        .sample(ear.x.into(), ear.z.into())
        .rain;
    if rain <= 0.0 {
        return RainSound::default();
    }
    let mut cars = world.query::<(&Vehicle, &Transform3d)>();
    let aboard = cars.iter(world).any(|(vehicle, at)| {
        let params = &vehicle.params;
        let Some(car) = params.real_car() else {
            return false;
        };
        let local = at.matrix().inverse().transform_point3(ear);
        local.x.abs() < 0.5 * car.width
            && local.z.abs() < 0.5 * car.length
            && (-0.5..car.height).contains(&local.y)
    });
    let covered = || {
        let at = world.get_resource::<Puddles>()?.at(ear.as_dvec3())?;
        Some(at.film <= 0.0)
    };
    let place = if aboard {
        Place::InCar
    } else if covered().unwrap_or(false) {
        Place::UnderRoof
    } else {
        Place::Open
    };
    RainSound::of(rain, place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shower_is_louder_than_a_drizzle_and_duller_indoors() {
        let [drizzle, shower] = [0.5, 30.0].map(|r| RainSound::of(r, Place::Open));
        assert!(drizzle.drops > drizzle.hiss, "{drizzle:?}");
        assert!(shower.hiss > shower.drops && shower.loudest() > 3.0 * drizzle.loudest());
        let car = RainSound::of(30.0, Place::InCar);
        assert!(car.roof > car.hiss && car.cutoff < shower.cutoff);
        assert_eq!(RainSound::of(0.0, Place::Open), RainSound::default());
    }

    #[test]
    fn the_rain_stops_without_leaving_a_voice() {
        let mut audio = AudioEngine::new_silent().unwrap();
        let mut rain = RainVoices {
            last: RainSound::of(20.0, Place::Open),
            ..RainVoices::default()
        };
        rain.play(&mut audio).unwrap();
        audio.render_silent(100);
        let mut loud = 0.0f32;
        audio.render_offline(300, |block| {
            loud = block.iter().fold(loud, |m, x| m.max(x.abs()));
        });
        assert!((0.02..1.0).contains(&loud), "crête {loud}");
        let mut world = World::new();
        for _ in 0..200 {
            rain.listen(&mut world);
        }
        rain.play(&mut audio).unwrap();
        audio.render_silent(400);
        assert_eq!(audio.voice_count(), 0);
        for sound in [hiss(), patter(7, 260.0, (1_400.0, 7_500.0), 0.35)] {
            assert!(sound.iter().all(|x| x.abs() <= 0.91));
        }
    }
}
