//! Le vent s'entend (phase 158) : souffle, sifflement et feuillage, fabriqués par calcul et
//! réglés à chaque image par le vent à l'oreille du joueur ([`se_wind::WindSound`]).

use se_audio::{AudioEngine, Bus, Hearing, VoiceId};
use se_ecs::world::World;
use se_wind::{WindField, WindSound};

use crate::rain_sound::RainVoices;

pub(crate) const RATE: u32 = 24_000;
/// Durée d'une boucle (s) : assez longue pour ne pas s'entendre revenir.
const LOOP_SECONDS: f32 = 7.0;
/// Hauteur du sifflement fabriqué (Hz), avant changement de vitesse de lecture.
const WHISTLE_HZ: f32 = 600.0;
/// Images entre deux recherches du feuillage autour de l'oreille.
const LOOK_EVERY: u32 = 60;
/// Plus bas que cela, la voix s'arrête.
const SILENT: f32 = 1e-3;

/// Voix du vent en cours, et de la pluie qu'il porte.
#[derive(Default)]
pub struct WindVoices {
    rain: RainVoices,
    voices: Option<[VoiceId; 3]>,
    leaves: f32,
    age: u32,
    /// Dernier son demandé.
    pub last: WindSound,
}

/// Bruit blanc reproductible, de −1 à 1.
pub(crate) struct Noise(pub(crate) u32);

impl Noise {
    pub(crate) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / (u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Boucle sans raccord : la fin se fond dans ce qui précède le début.
pub(crate) fn looped(mut next: impl FnMut() -> f32) -> Vec<f32> {
    let (length, fade) = ((LOOP_SECONDS * RATE as f32) as usize, RATE as usize / 2);
    let raw: Vec<f32> = (0..length + fade).map(|_| next()).collect();
    let mut out: Vec<f32> = raw[fade..].to_vec();
    for (i, before) in raw.iter().enumerate().take(fade) {
        let k = i as f32 / fade as f32;
        let at = length - fade + i;
        // Puissance constante : les deux bruits sont indépendants.
        out[at] = out[at] * (1.0 - k).sqrt() + before * k.sqrt();
    }
    let peak = out.iter().fold(1e-6f32, |m, x| m.max(x.abs()));
    for x in &mut out {
        *x *= 0.9 / peak;
    }
    out
}

/// Souffle : bruit dont la puissance baisse avec la fréquence.
fn roar() -> Vec<f32> {
    let mut noise = Noise(0x9e37_79b9);
    let (mut slow, mut fast) = (0.0f32, 0.0f32);
    looped(move || {
        let x = noise.next();
        slow += 0.02 * (x - slow);
        fast += 0.18 * (x - fast);
        3.0 * slow + 0.5 * fast
    })
}

/// Filtre passe-bande à deux pôles autour de `hz`.
pub(crate) fn band(hz: f32, width: f32) -> impl FnMut(f32) -> f32 {
    let r = (-std::f32::consts::PI * width / RATE as f32).exp();
    let turn = 2.0 * r * (std::f32::consts::TAU * hz / RATE as f32).cos();
    let (mut a, mut b) = (0.0f32, 0.0f32);
    move |x| {
        let y = x * (1.0 - r) + turn * a - r * r * b;
        b = a;
        a = y;
        y
    }
}

/// Sifflement : bandes étroites (câbles de diamètres voisins).
fn whistle() -> Vec<f32> {
    let mut noise = Noise(0x1234_5677);
    let mut bands = [
        band(WHISTLE_HZ, 14.0),
        band(WHISTLE_HZ * 1.31, 22.0),
        band(WHISTLE_HZ * 0.77, 18.0),
    ];
    looped(move || {
        let x = noise.next();
        bands.iter_mut().map(|b| b(x)).sum()
    })
}

/// Feuillage : souffle aigu fait de petits froissements.
fn leaves() -> Vec<f32> {
    let mut noise = Noise(0x0bad_cafe);
    let mut chance = Noise(0x7f4a_7c15);
    let (mut low, mut level) = (0.0f32, 0.0f32);
    looped(move || {
        let x = noise.next();
        low += 0.35 * (x - low);
        if chance.next() > 0.994 {
            level += 0.5;
        }
        level *= 0.9985;
        (x - low) * (0.35 + level.min(1.5))
    })
}

pub(crate) fn hearing(gain: f32, cutoff_hz: f32) -> Hearing {
    // Sans trajet : le vent vient de partout, il ne passe ni par les murs ni par l'écho.
    Hearing {
        distance: 0.0,
        gain,
        cutoff_hz,
        ..Hearing::default()
    }
}

impl WindVoices {
    /// Mesure le vent à l'oreille. `true` s'il y a quelque chose à jouer ou à arrêter.
    pub fn listen(&mut self, world: &mut World) -> bool {
        self.last = WindSound::default();
        if world
            .get_resource::<WindField>()
            .is_some_and(|field| !field.is_calm())
        {
            let ear = se_audio::find_listener(world).position;
            if self.age.is_multiple_of(LOOK_EVERY) {
                self.leaves = se_wind::leaves_near(world, ear);
            }
            self.age = self.age.wrapping_add(1);
            if let Some(field) = world.get_resource::<WindField>() {
                self.last = field.sound(ear, self.leaves);
            }
        }
        let rain = self.rain.listen(world);
        rain || self.voices.is_some() || self.loudest() > SILENT
    }

    fn loudest(&self) -> f32 {
        self.last.roar.max(self.last.whistle).max(self.last.leaves)
    }

    /// Joue ce que [`Self::listen`] a mesuré, sur le bus d'ambiance.
    ///
    /// # Errors
    /// Trop de voix, bus absent.
    pub fn play(&mut self, audio: &mut AudioEngine) -> Result<(), se_audio::AudioError> {
        self.rain.play(audio)?;
        if self.loudest() <= SILENT {
            self.hush(audio);
            return Ok(());
        }
        let sound = self.last;
        let heard = [
            hearing(sound.roar, sound.cutoff.max(100.0)),
            hearing(sound.whistle, 8000.0),
            hearing(sound.leaves * 0.7, 9000.0),
        ];
        let voices = match self.voices {
            Some(voices) => voices,
            None => {
                let mut start = |samples: Vec<f32>, h: &Hearing| {
                    audio.play_spatial_pcm(Bus::Ambience, &samples, RATE, true, h)
                };
                let voices = [
                    start(roar(), &heard[0])?,
                    start(whistle(), &heard[1])?,
                    start(leaves(), &heard[2])?,
                ];
                self.voices = Some(voices);
                voices
            }
        };
        for (voice, heard) in voices.iter().zip(&heard) {
            audio.update_voice(*voice, heard);
        }
        let speed = (sound.whistle_hz / WHISTLE_HZ).clamp(0.4, 3.0);
        audio.set_voice_pitch(voices[1], speed);
        Ok(())
    }

    /// Fait taire le vent et la pluie.
    pub fn stop(&mut self, audio: &mut AudioEngine) {
        self.rain.stop(audio);
        self.hush(audio);
    }

    fn hush(&mut self, audio: &mut AudioEngine) {
        for voice in self.voices.take().into_iter().flatten() {
            audio.stop_voice(voice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loops_have_no_click() {
        for sound in [roar(), whistle(), leaves()] {
            let step = sound
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max);
            let seam = (sound[0] - sound[sound.len() - 1]).abs();
            assert!(seam <= step * 1.01, "raccord {seam}, plus grand pas {step}");
            assert!(sound.iter().all(|x| x.abs() <= 0.91));
        }
    }

    #[test]
    fn a_stronger_wind_is_louder_in_the_speakers() {
        let mut audio = AudioEngine::new_silent().unwrap();
        let mut voices = WindVoices::default();
        let mut level = |gain: f32| {
            voices.last = WindSound {
                roar: gain,
                cutoff: 2000.0,
                ..WindSound::default()
            };
            voices.play(&mut audio).unwrap();
            audio.render_silent(200);
            let (mut sum, mut count) = (0.0f64, 0u32);
            audio.render_offline(400, |block| {
                for x in block {
                    sum += f64::from(x * x);
                    count += 1;
                }
            });
            (sum / f64::from(count)).sqrt()
        };
        let (soft, loud) = (level(0.1), level(0.4));
        assert!(soft > 1e-4);
        assert!((3.0..5.0).contains(&(loud / soft)), "{soft} puis {loud}");
        assert!(level(0.0) < soft / 10.0);
        assert_eq!(audio.voice_count(), 0);
    }
}
