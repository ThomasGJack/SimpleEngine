//! Joue les sons du monde : chaque choc une fois, chaque frottement en boucle tant qu'il dure.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};

use glam::Vec3;
use kira::sound::static_sound::StaticSoundData;
use se_matter::Library;

use super::world::WorldRub;
use super::{
    BodySpec, Burst, RATE, Rendered, RubKind, WorldSound, WorldSoundKind, blast, hiss, scrape,
    shatter, step, strike_seen,
};
use crate::acoustics::{Acoustics, HearOptions, Listener, Source};
use crate::engine::pcm;
use crate::propagation::{Detour, find_detour};
use crate::{AudioEngine, Bus, VoiceId};

/// Sons calculés gardés en mémoire.
const KEPT: usize = 192;
/// Façons différentes de frapper le même objet : deux chocs de suite ne sont pas identiques.
const TAKES: u32 = 4;
/// Un choc prend la place du plus faible s'il s'entend au moins autant de fois plus fort.
const LOUDER: f32 = 1.5;
/// Chocs lancés au plus par image, et à la fois.
const STARTS: usize = 8;
const MAX_SHOTS: usize = 100;
/// Niveau joué à plein volume (dB à 1 m).
const FULL_LEVEL: f32 = 100.0;
/// Écart en décibels réels rendu par 20 dB à l'écoute : du pas au tonneau qui tombe, l'écart
/// réel (70 dB) ne tient pas sous une musique.
const SQUEEZE: f32 = 50.0;
/// Niveau que l'on n'entend plus (dB) : fixe la portée d'un son.
const INAUDIBLE: f32 = 25.0;
/// Plus grande portée (m).
const FARTHEST: f32 = 150.0;
/// Une explosion s'entend de bien plus loin (m), et reste à plein volume jusqu'à cette
/// distance au plus (m).
const BLAST_FARTHEST: f32 = 1500.0;
const BLAST_NEAR: f32 = 60.0;
/// Arrêt d'un frottement après ce silence de la physique (s) : entre deux ticks, rien ne coupe.
const LINGER: f32 = 0.12;

type Cached = (StaticSoundData, f32);
/// Frottement calculé à côté, avec sa clé.
type Made = (u64, Rendered);

/// Un choc en cours.
struct Shot {
    voice: VoiceId,
    source: Source,
    detour: Option<Detour>,
}

/// Un frottement en cours.
struct Loop {
    /// `None` tant que le son se calcule.
    voice: Option<VoiceId>,
    sound: u64,
    level: f32,
    volume: f32,
    silent: f32,
    rub: WorldRub,
    detour: Option<Detour>,
}

/// Voix des sons du monde.
#[derive(Default)]
pub(crate) struct ContactVoices {
    cache: HashMap<u64, (Cached, u64)>,
    clock: u64,
    shots: Vec<Shot>,
    loops: BTreeMap<u64, Loop>,
    pending: BTreeMap<u64, ()>,
    workshop: Option<(Sender<Made>, Receiver<Made>)>,
}

/// Volume de lecture d'un niveau réel.
pub(crate) fn playback_gain(level: f32) -> f32 {
    10.0_f32.powf((level - FULL_LEVEL) / SQUEEZE).min(1.0)
}

/// Distance à laquelle un son de ce niveau ne s'entend plus (m).
pub(crate) fn reach(level: f32) -> f32 {
    reach_within(level, FARTHEST)
}

fn reach_within(level: f32, farthest: f32) -> f32 {
    10.0_f32
        .powf((level - INAUDIBLE) / 20.0)
        .clamp(3.0, farthest)
}

/// Même distance, selon le genre du son.
pub(crate) fn reach_of(sound: &WorldSound) -> f32 {
    match sound.kind {
        WorldSoundKind::Blast => reach_within(sound.level, BLAST_FARTHEST),
        _ => reach(sound.level),
    }
}

/// Source d'une explosion. Son niveau dépasse le plein volume : l'excédent, resserré comme les
/// autres niveaux, repousse la distance où elle commence à faiblir.
fn blast_source(sound: &WorldSound, volume: f32) -> Source {
    let excess = 10.0_f32.powf((sound.level - FULL_LEVEL) / SQUEEZE);
    Source {
        min_distance: excess.clamp(1.0, BLAST_NEAR),
        max_distance: reach_of(sound),
        ..source(sound.position, sound.level, volume)
    }
}

fn source(position: Vec3, level: f32, volume: f32) -> Source {
    Source {
        position,
        volume: playback_gain(level) * volume,
        min_distance: 1.0,
        max_distance: reach(level),
        velocity: Vec3::ZERO,
    }
}

/// Vitesses voisines : même son, à une demi-octave près.
fn step_of(speed: f32) -> i32 {
    (speed.max(1e-3).log2() * 2.0).round() as i32
}

fn key(bodies: &[BodySpec; 2], library: &Library, extra: impl Hash) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    for body in bodies {
        body.body(library)?.hash(&mut hasher);
    }
    extra.hash(&mut hasher);
    Some(hasher.finish())
}

impl ContactVoices {
    pub(crate) fn is_empty(&self) -> bool {
        self.shots.is_empty() && self.loops.is_empty()
    }

    pub(crate) fn stop_all(&mut self, engine: &mut AudioEngine) {
        for shot in self.shots.drain(..) {
            engine.stop_voice(shot.voice);
        }
        for (_, l) in std::mem::take(&mut self.loops) {
            if let Some(voice) = l.voice {
                engine.stop_voice(voice);
            }
        }
    }

    fn keep(&mut self, key: u64, sound: Rendered) -> Cached {
        if self.cache.len() >= KEPT
            && let Some(oldest) = self
                .cache
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| *k)
        {
            self.cache.remove(&oldest);
        }
        let cached = (pcm(&sound.samples, RATE), sound.level);
        self.cache.insert(key, (cached.clone(), self.clock));
        cached
    }

    fn cached(&mut self, key: u64) -> Option<Cached> {
        let (sound, used) = self.cache.get_mut(&key)?;
        *used = self.clock;
        Some(sound.clone())
    }

    /// Lance les nouveaux sons et suit ceux qui durent. Renvoie les problèmes.
    pub(crate) fn sync(
        &mut self,
        engine: &mut AudioEngine,
        library: &Library,
        acoustics: &Acoustics,
        listener: &Listener,
        (sounds, rubs): (Vec<WorldSound>, &[WorldRub]),
        dt: f32,
    ) -> Vec<String> {
        self.clock += 1;
        let mut warnings = Vec::new();
        self.shots.retain(|s| {
            let playing = !engine.voice_finished(s.voice);
            if !playing {
                engine.stop_voice(s.voice);
            }
            playing
        });
        let options = HearOptions::default();
        let hear = |source: &Source, detour: Option<Detour>| {
            acoustics.hear_by(listener, source, &options, |crossing| {
                if crossing.obstacles > 0 { detour } else { None }
            })
        };
        let around = |source: &Source| {
            find_detour(
                acoustics,
                source.position,
                listener.position,
                source.max_distance,
                &options.ignore,
            )
        };
        for shot in &self.shots {
            engine.move_voice(shot.voice, &hear(&shot.source, shot.detour), dt, false);
        }

        let world = engine.mixer().world;
        let mut audible: Vec<(WorldSound, Source, f32)> = sounds
            .into_iter()
            .filter_map(|s| {
                let volume = match s.kind {
                    WorldSoundKind::Impact => world.impacts,
                    WorldSoundKind::Step => world.steps,
                    WorldSoundKind::Break | WorldSoundKind::Blast => world.breaks,
                };
                let source = match s.kind {
                    WorldSoundKind::Blast => blast_source(&s, volume),
                    _ => source(s.position, s.level, volume),
                };
                let away = source.position.distance(listener.position);
                let heard = s.level - 20.0 * away.max(1.0).log10();
                (volume > 0.0 && away < source.max_distance).then_some((s, source, heard))
            })
            .collect();
        audible.sort_by(|a, b| b.2.total_cmp(&a.2));
        audible.truncate(STARTS);
        for (sound, source, _) in audible {
            let detour = around(&source);
            let hearing = hear(&source, detour);
            // Trop de chocs à la fois : le plus faible laisse sa place, ou celui-ci attendra.
            let quietest = (self.shots.len() >= MAX_SHOTS)
                .then(|| {
                    let gain = |s: &Shot| {
                        engine
                            .voice_hearing(s.voice)
                            .map_or(0.0, |heard| heard.gain)
                    };
                    let gains = self.shots.iter().map(gain).enumerate();
                    gains.min_by(|a, b| a.1.total_cmp(&b.1))
                })
                .flatten();
            if quietest.is_some_and(|(_, gain)| hearing.gain < LOUDER * gain) {
                continue;
            }
            let take = sound.seed % TAKES;
            // Le niveau suit l'énergie ; seul le nombre d'éclats change le son lui-même.
            let burst = sound.burst.map(|b| Burst {
                pieces: b.pieces.clamp(1, 16).next_power_of_two(),
                energy: 1.0,
            });
            // Trois directions suffisent : de face, de biais, par la tranche.
            let facing = sound.facing.map(|face| {
                let toward = (listener.position - sound.position).normalize_or_zero();
                (2.0 * face.dot(toward).abs()).round() / 2.0
            });
            let extra = (
                sound.kind == WorldSoundKind::Step,
                step_of(sound.speed),
                take,
                burst.map(|b| b.pieces),
                facing.map(|f| (f * 2.0) as u8),
            );
            // Explosions de même ordre d'énergie : même son, le niveau reste le leur.
            let explosion = (sound.kind == WorldSoundKind::Blast)
                .then(|| step_of(sound.burst.map_or(0.0, |b| b.energy)));
            let key = match explosion {
                Some(step) => {
                    let mut hasher = DefaultHasher::new();
                    ("blast", step, take).hash(&mut hasher);
                    Some(hasher.finish())
                }
                None => key(&sound.bodies, library, extra),
            };
            let Some(key) = key else {
                continue;
            };
            let data = match self.cached(key) {
                Some(data) => data,
                None if explosion.is_some() => {
                    let energy = 2.0_f32.powf(explosion.unwrap_or(0) as f32 / 2.0);
                    self.keep(key, blast(energy, take + 1))
                }
                None => {
                    let [Some(a), Some(b)] = [0, 1].map(|i: usize| sound.bodies[i].body(library))
                    else {
                        continue;
                    };
                    let speed = 2.0_f32.powf(step_of(sound.speed) as f32 / 2.0);
                    let made = match burst {
                        Some(burst) => shatter(&a, burst, take + 1).render(),
                        None if sound.kind == WorldSoundKind::Step => {
                            step(&a, &b, speed, take + 1).render()
                        }
                        None => strike_seen(&a, &b, speed, take + 1, facing).render(),
                    };
                    self.keep(key, made)
                }
            };
            if let Some((i, _)) = quietest {
                engine.stop_voice(self.shots.swap_remove(i).voice);
            }
            match engine.place_shot(Bus::Effects, data.0, &hearing) {
                Ok(voice) => self.shots.push(Shot {
                    voice,
                    source,
                    detour,
                }),
                Err(err) => warnings.push(format!("son d'un choc : {err}")),
            }
        }

        self.receive();
        for l in self.loops.values_mut() {
            l.silent += dt;
        }
        if world.frictions > 0.0 {
            for rub in rubs {
                self.follow(rub, library, world.frictions);
            }
        }
        let mut loops = std::mem::take(&mut self.loops);
        loops.retain(|_, l| {
            if l.silent > LINGER {
                if let Some(voice) = l.voice {
                    engine.stop_voice(voice);
                }
                return false;
            }
            // La vitesse change à chaque tick : le niveau glisse.
            let target = l.rub.level;
            l.level += (target - l.level) * (1.0 - (-dt / 0.05).exp());
            let source = source(l.rub.position, l.level, l.volume);
            // Plus vite, les mêmes aspérités passent plus souvent.
            let base = 2.0_f32.powf(step_of(l.rub.speed) as f32 / 2.0);
            let power = if l.rub.jet { 1.0 } else { 0.3 };
            let pitch = (l.rub.speed.max(1e-3) / base).powf(power).clamp(0.8, 1.25);
            if let Some(voice) = l.voice {
                engine.move_voice(voice, &hear(&source, l.detour), dt, false);
                engine.set_voice_pitch(voice, pitch);
            } else if let Some((data, _)) = self.cached(l.sound) {
                l.detour = around(&source);
                match engine.place(Bus::Effects, data, true, &hear(&source, l.detour)) {
                    Ok(voice) => l.voice = Some(voice),
                    Err(err) => warnings.push(format!("son d'un frottement : {err}")),
                }
            }
            true
        });
        self.loops = loops;
        warnings
    }

    /// Suit un frottement ; son son se calcule à côté pour ne pas retarder l'image.
    fn follow(&mut self, rub: &WorldRub, library: &Library, volume: f32) {
        // Garder le son en cours tant que la vitesse n'a pas changé d'une octave.
        if let Some(l) = self.loops.get_mut(&rub.key)
            && (l.rub.rolling, l.rub.jet) == (rub.rolling, rub.jet)
            && (step_of(rub.speed) - step_of(l.rub.speed)).abs() < 2
        {
            let speed = l.rub.speed;
            l.rub.clone_from(rub);
            // Le pas de vitesse reste celui du son joué.
            if step_of(speed) != step_of(rub.speed) {
                l.rub.speed = speed;
            }
            l.silent = 0.0;
            return;
        }
        let step = step_of(rub.speed);
        let kind = RubKind::of(rub.rolling);
        let sound = if rub.jet {
            let mut hasher = DefaultHasher::new();
            ("jet", step).hash(&mut hasher);
            Some(hasher.finish())
        } else {
            key(&rub.bodies, library, (step, kind, "rub"))
        };
        let Some(sound) = sound else {
            return;
        };
        if self.cached(sound).is_none() && !self.pending.contains_key(&sound) {
            let speed = 2.0_f32.powf(step as f32 / 2.0);
            let bodies = [0, 1].map(|i: usize| rub.bodies[i].body(library));
            let (jet, level, force) = (rub.jet, rub.level, rub.force);
            let make = move || match bodies {
                _ if jet => hiss(speed, level, 7),
                [Some(a), Some(b)] => scrape(&a, &b, kind, speed, force, 7).render(),
                _ => silence(),
            };
            let (sender, _) = self.workshop.get_or_insert_with(channel);
            let sender = sender.clone();
            let work = std::thread::Builder::new()
                .name("se-frottement".to_owned())
                .spawn(move || {
                    // Le jeu a pu se fermer entre-temps : personne n'attend plus ce son.
                    let _ = sender.send((sound, make()));
                });
            if work.is_ok() {
                self.pending.insert(sound, ());
            } else {
                // Pas de fil d'exécution (navigateur) : calcul sur place.
                self.keep(sound, make());
            }
        }
        // L'ancienne boucle s'éteint d'elle-même, sous une clé qui ne sera plus suivie.
        if let Some(mut old) = self.loops.remove(&rub.key) {
            old.silent = LINGER;
            self.loops.insert(!rub.key, old);
        }
        self.loops.insert(
            rub.key,
            Loop {
                voice: None,
                sound,
                level: rub.level - 12.0,
                volume,
                silent: 0.0,
                rub: rub.clone(),
                detour: None,
            },
        );
    }

    /// Range les frottements calculés à côté.
    fn receive(&mut self) {
        let done: Vec<_> = self
            .workshop
            .as_ref()
            .map(|(_, r)| r.try_iter().collect())
            .unwrap_or_default();
        for (key, sound) in done {
            self.pending.remove(&key);
            self.keep(key, sound);
        }
    }
}

fn silence() -> Rendered {
    Rendered {
        samples: vec![0.0; 480],
        level: 0.0,
    }
}
