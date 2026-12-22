//! Sons montrés à l'écran : ce qui s'entend autour du joueur, écrit là d'où ça vient.
//!
//! Chaque source (`AudioEmitter`) que le joueur entend est montrée autour du centre de l'écran,
//! du côté du son, plus visible quand elle est plus forte. Le texte est la légende de la source
//! (`caption`), la traduction `sound.<nom du fichier>` si elle existe, sinon le nom du fichier.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_audio::{AudioEmitter, AudioListener, collect_acoustics, emitter_source, find_listener};
use se_ecs::Camera3d;
use se_ui::{AccessibilitySettings, DrawCmd, Font, Rect, hex};
use serde::Serialize;

/// Volume en dessous duquel un son n'est pas montré.
const AUDIBLE: f32 = 0.02;
/// Sons montrés en même temps, les plus forts d'abord.
pub const MAX_SIGNS: usize = 5;
/// Durée d'affichage d'un son joué une seule fois (s).
const ONCE_SECS: f32 = 2.5;
/// Taille du texte.
const TEXT_SIZE: f32 = 18.0;

/// Un son montré à l'écran.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoundSign {
    /// Ce qu'on entend.
    pub text: String,
    /// Direction en degrés : 0 devant (en haut de l'écran), 90 à droite, -90 à gauche, 180
    /// derrière. `None` : le son est sur place.
    pub direction: Option<f32>,
    /// Distance (m).
    pub distance: f32,
    /// Volume entendu (0 à 1).
    pub volume: f32,
}

/// Sons montrés en ce moment (ressource du monde, tenue par le client).
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct SoundRadar {
    signs: Vec<SoundSign>,
    /// Sons joués une fois : leur source, le son, et le temps d'affichage restant.
    once: BTreeMap<Entity, (String, f32)>,
}

/// Nom lisible d'un fichier son : « portes/porte_grince-02.ogg » → « Porte grince ».
#[must_use]
pub fn sound_name(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let words: Vec<&str> = stem
        .split(['_', '-', ' '])
        .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let text = words.join(" ");
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// Clé de traduction d'un son : `sound.<nom du fichier sans extension>`.
#[must_use]
pub fn sound_key(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    format!("sound.{}", file.rsplit_once('.').map_or(file, |(s, _)| s))
}

/// Texte d'une source ; `None` si le créateur a choisi de ne pas la montrer (légende vide), ou
/// si c'est de la musique ou une voix (sous-titrée autrement).
fn caption(emitter: &AudioEmitter, translate: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let text = match &emitter.caption {
        Some(text) => text.strip_prefix('@').map_or_else(
            || text.clone(),
            |k| translate(k).unwrap_or_else(|| k.into()),
        ),
        None if matches!(emitter.bus.as_str(), "music" | "voice" | "ambience") => return None,
        None => translate(&sound_key(&emitter.sound)).unwrap_or_else(|| sound_name(&emitter.sound)),
    };
    (!text.trim().is_empty()).then_some(text)
}

/// Direction d'un son vu de l'auditeur, en degrés.
fn direction(to: Vec3, right: Vec3, flat: bool) -> Option<f32> {
    // En 2D, l'écran est le plan du jeu : le haut de l'écran est « devant ».
    let forward = if flat { Vec3::Y } else { Vec3::Y.cross(right) };
    let (x, y) = (to.dot(right), to.dot(forward));
    (x.hypot(y) > 0.5).then(|| x.atan2(y).to_degrees())
}

impl SoundRadar {
    /// Relit le monde : à appeler une fois par image, `dt` secondes après la précédente.
    pub fn update(&mut self, world: &World, translate: &dyn Fn(&str) -> Option<String>, dt: f32) {
        let listener = find_listener(world);
        let (acoustics, _) = collect_acoustics(world);
        let mut flat = true;
        let mut heard = Vec::new();
        let mut playing = BTreeMap::new();
        for e in world.iter_entities() {
            if e.contains::<Camera3d>()
                || (e.contains::<AudioListener>() && e.contains::<se_ecs::Transform3d>())
            {
                flat = false;
            }
            let Some(emitter) = e.get::<AudioEmitter>().filter(|m| m.playing) else {
                continue;
            };
            let Some((position, _)) = se_audio::entity_pose(&e) else {
                continue;
            };
            if !emitter.looping {
                // Joué une fois : montré le temps de le lire, puis oublié jusqu'au prochain.
                let left = match self.once.get(&e.id()) {
                    Some((sound, left)) if *sound == emitter.sound => left - dt,
                    _ => ONCE_SECS,
                };
                playing.insert(e.id(), (emitter.sound.clone(), left));
                if left <= 0.0 {
                    continue;
                }
            }
            let hearing = acoustics.hear(&listener, &emitter_source(emitter, position));
            if hearing.gain < AUDIBLE {
                continue;
            }
            if let Some(text) = caption(emitter, translate) {
                heard.push((text, position - listener.position, hearing));
            }
        }
        self.once = playing;
        self.signs.clear();
        heard.sort_by(|a, b| b.2.gain.total_cmp(&a.2.gain).then(a.0.cmp(&b.0)));
        for (text, to, hearing) in heard {
            let sign = SoundSign {
                text,
                direction: direction(to, listener.right, flat),
                distance: hearing.distance,
                volume: hearing.gain,
            };
            // Dix pas du même côté ne font qu'une ligne.
            let same = |s: &SoundSign| {
                s.text == sign.text
                    && match (s.direction, sign.direction) {
                        (Some(a), Some(b)) => {
                            let gap = (a - b).rem_euclid(360.0);
                            gap.min(360.0 - gap) < 30.0
                        }
                        (a, b) => a == b,
                    }
            };
            if self.signs.len() < MAX_SIGNS && !self.signs.iter().any(same) {
                self.signs.push(sign);
            }
        }
    }

    /// Sons montrés, du plus fort au plus faible.
    #[must_use]
    pub fn signs(&self) -> &[SoundSign] {
        &self.signs
    }

    /// Dessin par-dessus le jeu, dans un écran de `size` unités : une étiquette du côté de
    /// chaque son, avec une flèche vers lui. Vide si le joueur n'a pas demandé les légendes.
    #[must_use]
    pub fn draw(&self, font: &Font, settings: &AccessibilitySettings, size: Vec2) -> Vec<DrawCmd> {
        let mut out = Vec::new();
        if !settings.sound_captions {
            return out;
        }
        let text_size = TEXT_SIZE * settings.subtitle_scale;
        let center = size * 0.5;
        let mut placed: Vec<Rect> = Vec::new();
        for sign in &self.signs {
            let (w, h) = font.measure(&sign.text, text_size);
            let arrow = text_size * 0.9;
            let gap = if sign.direction.is_some() {
                arrow + 10.0
            } else {
                0.0
            };
            let (bw, bh) = (w + gap + 24.0, h + 12.0);
            let angle = sign.direction.unwrap_or(180.0).to_radians();
            // Ellipse autour du centre : ni sur le viseur, ni sur les bords.
            let at = center + Vec2::new(angle.sin() * size.x * 0.32, -angle.cos() * size.y * 0.30);
            let mut rect = Rect {
                x: (at.x - bw * 0.5).clamp(8.0, (size.x - bw - 8.0).max(8.0)),
                y: at.y - bh * 0.5,
                w: bw,
                h: bh,
            };
            // Deux sons du même côté : l'un sous l'autre.
            while let Some(other) = placed.iter().find(|o| overlap(o, &rect)) {
                rect.y = other.y + other.h + 4.0;
            }
            placed.push(rect);
            // Un son faible reste lisible : seule l'opacité du fond baisse.
            let strength = (sign.volume * 2.0).clamp(0.0, 1.0);
            let back = if settings.high_contrast || settings.subtitle_background {
                0.92
            } else {
                0.55 + 0.25 * strength
            };
            out.push(DrawCmd::RoundRect {
                rect,
                color: hex(0, back),
                radius: 8.0,
            });
            let yellow = hex(0xff_e0_8a, 1.0);
            if sign.direction.is_some() {
                arrow_to(
                    &mut out,
                    Vec2::new(rect.x + 12.0 + arrow * 0.5, rect.y + bh * 0.5),
                    arrow,
                    angle,
                    0.6 + 0.4 * strength,
                );
            }
            out.push(DrawCmd::Text {
                rect: Rect {
                    x: rect.x + 12.0 + gap,
                    y: rect.y + 6.0,
                    w,
                    h,
                },
                text: sign.text.clone(),
                size: text_size,
                color: yellow,
            });
        }
        out
    }
}

/// Flèche tournée vers le son (0 : vers le haut), faite d'une hampe et de deux branches.
fn arrow_to(out: &mut Vec<DrawCmd>, center: Vec2, size: f32, angle: f32, alpha: f32) {
    let color = hex(0xff_e0_8a, alpha);
    let turn = |v: Vec2| {
        let (s, c) = angle.sin_cos();
        Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
    };
    let thick = (size * 0.16).max(2.0);
    out.push(DrawCmd::Shape {
        center,
        size: Vec2::new(thick, size),
        rotation: angle.rem_euclid(TAU),
        color,
    });
    for side in [-1.0_f32, 1.0] {
        out.push(DrawCmd::Shape {
            center: center + turn(Vec2::new(side * size * 0.17, -size * 0.32)),
            size: Vec2::new(thick, size * 0.5),
            rotation: (angle - side * PI / 4.0).rem_euclid(TAU),
            color,
        });
    }
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::{Transform, Transform3d};

    fn at(x: f32, z: f32) -> Transform3d {
        Transform3d {
            translation: Vec3::new(x, 0.0, z),
            ..Transform3d::default()
        }
    }

    fn update(radar: &mut SoundRadar, world: &World, dt: f32) {
        radar.update(
            world,
            &|k| (k == "sound.alarme").then(|| "Alarm".into()),
            dt,
        );
    }

    #[test]
    fn names_are_readable() {
        assert_eq!(sound_name("portes/porte_grince-02.ogg"), "Porte grince");
        assert_eq!(sound_name("radio.ogg"), "Radio");
        assert_eq!(sound_key("audio/alarme.ogg"), "sound.alarme");
    }

    #[test]
    fn every_side_is_right() {
        let mut world = World::new();
        world.spawn((Camera3d::default(), at(0.0, 0.0)));
        // La caméra regarde vers -Z.
        for (x, z, angle) in [
            (0.0, -5.0, 0.0),
            (5.0, 0.0, 90.0),
            (-5.0, 0.0, -90.0),
            (0.0, 5.0, 180.0),
        ] {
            let e = world
                .spawn((AudioEmitter::new("alarme.ogg"), at(x, z)))
                .id();
            let mut radar = SoundRadar::default();
            update(&mut radar, &world, 0.0);
            let [sign] = radar.signs() else {
                panic!("{:?}", radar.signs());
            };
            assert_eq!(sign.text, "Alarm");
            let got = sign.direction.unwrap();
            assert!((got - angle).abs() < 0.5, "{got} au lieu de {angle}");
            world.despawn(e);
        }
    }

    #[test]
    fn in_2d_up_is_up() {
        let mut world = World::new();
        world.spawn((AudioListener::default(), Transform::default()));
        world.spawn((
            AudioEmitter::new("cloche.ogg"),
            Transform::from_xy(0.0, 6.0),
        ));
        let mut radar = SoundRadar::default();
        update(&mut radar, &world, 0.0);
        assert!(radar.signs()[0].direction.unwrap().abs() < 0.5);
    }

    #[test]
    fn far_hidden_and_finished_sounds_are_not_shown() {
        let mut world = World::new();
        world.spawn((Camera3d::default(), at(0.0, 0.0)));
        let mut secret = AudioEmitter::new("secret.ogg");
        secret.caption = Some(String::new());
        world.spawn((secret, at(2.0, 0.0)));
        world.spawn((AudioEmitter::new("loin.ogg"), at(500.0, 0.0)));
        let mut music = AudioEmitter::new("theme.ogg");
        music.bus = "music".into();
        world.spawn((music, at(1.0, 0.0)));
        let mut shot = AudioEmitter::new("tir.ogg");
        shot.looping = false;
        let shot = world.spawn((shot, at(-3.0, 0.0))).id();
        let mut radar = SoundRadar::default();
        update(&mut radar, &world, 0.0);
        assert_eq!(radar.signs().len(), 1, "{:?}", radar.signs());
        assert_eq!(radar.signs()[0].text, "Tir");
        update(&mut radar, &world, ONCE_SECS + 0.1);
        assert!(radar.signs().is_empty(), "le tir est fini");
        // Rejoué : montré de nouveau.
        world.get_mut::<AudioEmitter>(shot).unwrap().playing = false;
        update(&mut radar, &world, 0.1);
        world.get_mut::<AudioEmitter>(shot).unwrap().playing = true;
        update(&mut radar, &world, 0.1);
        assert_eq!(radar.signs().len(), 1);
    }

    #[test]
    fn labels_do_not_cover_each_other_nor_the_center() {
        let mut world = World::new();
        world.spawn((Camera3d::default(), at(0.0, 0.0)));
        for (i, name) in ["pas.ogg", "voiture.ogg", "chien.ogg"].iter().enumerate() {
            world.spawn((AudioEmitter::new(*name), at(4.0 + i as f32 * 0.1, 0.0)));
        }
        let mut radar = SoundRadar::default();
        update(&mut radar, &world, 0.0);
        let size = Vec2::new(1280.0, 720.0);
        let font = Font::for_project(std::path::Path::new("aucun")).unwrap();
        let mut settings = AccessibilitySettings::default();
        assert!(radar.draw(&font, &settings, size).is_empty(), "sur demande");
        settings.sound_captions = true;
        let boxes: Vec<Rect> = radar
            .draw(&font, &settings, size)
            .into_iter()
            .filter_map(|c| match c {
                DrawCmd::RoundRect { rect, .. } => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(boxes.len(), 3);
        for (i, a) in boxes.iter().enumerate() {
            assert!(a.x > size.x * 0.6 && !a.contains(size * 0.5), "{a:?}");
            assert!(boxes[i + 1..].iter().all(|b| !overlap(a, b)));
        }
    }
}
