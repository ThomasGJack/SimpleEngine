//! Ce que les pneus soulèvent et laissent derrière eux : fumée de gomme, poussière, cailloux,
//! mottes, brins d'herbe, eau, et traces au sol.
//!
//! Tout part de la mesure de chaque roue ([`Tyres`]) : la puissance perdue en glissement chauffe
//! la gomme, qui fume ; un sol meuble est arraché et part avec elle. Rien n'est gardé dans la
//! scène, rien ne passe sur le réseau.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::{DVec3, Mat4, Quat, Vec3};
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_render::{DecalInstance, DecalKind, EmitterKind, ParticleParams, ParticleSystem};
use se_vehicle::{Puddles, Surface, TyreContact, TyreEffects, Tyres};

use crate::view3d::Scene3d;

/// Distance à l'œil (m) au-delà de laquelle un véhicule ne soulève plus rien, et véhicules
/// montrés à la fois.
const FARTHEST: f32 = 140.0;
const MOST: usize = 16;
/// Puissance de glissement (W) où la gomme commence à fumer, et celle d'une fumée épaisse.
const SMOKES: f32 = 5_000.0;
const THICK: f32 = 42_000.0;
/// Temps que met la bande de roulement à chauffer, puis à refroidir (s).
const WARMING: f32 = 0.25;
const COOLING: f32 = 0.6;
/// Une source vide reste le temps que ses dernières bouffées s'effacent (s).
const FADING: f32 = 5.0;
/// Bouts de trace gardés, longueur d'un bout (m) et temps avant qu'une trace s'efface (s).
const MARKS: usize = 700;
const PIECE: f32 = 0.6;
const OLD: f32 = 90.0;

/// Sorte de projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Kind {
    Smoke,
    Dust,
    /// Cailloux ou mottes.
    Clods,
    Blades,
    Spray,
}

const KINDS: [Kind; 5] = [
    Kind::Smoke,
    Kind::Dust,
    Kind::Clods,
    Kind::Blades,
    Kind::Spray,
];

/// Une source de particules, d'une image à l'autre.
#[derive(Debug, Clone)]
struct Source {
    at: DVec3,
    trail: Vec3,
    /// Dernière forme connue : une bouffée garde ses couleurs quand la roue change de sol.
    params: ParticleParams,
    idle: f32,
}

/// Bout de trace au sol.
#[derive(Debug, Clone, Copy)]
struct Mark {
    from: DVec3,
    to: DVec3,
    width: f32,
    color: [f32; 4],
    seed: u32,
    born: f32,
}

/// Une roue suivie.
#[derive(Debug, Clone, Copy, Default)]
struct Wheel {
    heat: f32,
    /// Rang (absolu) du bout de trace en cours et son sol.
    mark: Option<(u64, Surface)>,
}

/// Mémoire des effets de pneus.
#[derive(Resource, Default)]
pub(crate) struct TyreView {
    time: Option<f32>,
    sources: HashMap<(Entity, usize, Kind), Source>,
    wheels: HashMap<(Entity, usize), Wheel>,
    marks: VecDeque<Mark>,
    /// Bouts déjà oubliés.
    dropped: u64,
    strips: u32,
}

/// Ajoute à `scene` ce que les pneus soulèvent, vu de `eye` (repère de l'image).
pub(crate) fn show(world: &mut World, scene: &mut Scene3d, eye: Vec3, alpha: f32) {
    se_vehicle::refresh_tyres(world);
    let mut view = world.remove_resource::<TyreView>().unwrap_or_default();
    let mut near: Vec<(f32, Entity)> = world
        .query::<(Entity, &Tyres, &Transform3d)>()
        .iter(world)
        .map(|(e, _, t)| (t.seen_from(scene.origin).translation.distance(eye), e))
        .filter(|(d, _)| *d < FARTHEST)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.truncate(MOST);
    let dt = view.time.map_or(0.0, |t| scene.time - t);
    // Partie recommencée ou longue coupure : on repart de rien.
    if !(0.0..=3.0).contains(&dt) {
        view = TyreView::default();
    }
    if view.time != Some(scene.time) {
        view.time = Some(scene.time);
        view.advance(world, &near, dt.max(0.0), alpha, scene.time);
    }
    view.draw(scene);
    world.insert_resource(view);
}

impl TyreView {
    fn advance(&mut self, world: &World, near: &[(f32, Entity)], dt: f32, alpha: f32, time: f32) {
        for source in self.sources.values_mut() {
            source.idle += dt;
            source.params.rate = 0.0;
            source.trail = Vec3::ZERO;
        }
        let mut seen = HashSet::new();
        for (_, entity) in near {
            let Some(tyres) = world.get::<Tyres>(*entity) else {
                continue;
            };
            let effects = world
                .get::<TyreEffects>(*entity)
                .copied()
                .unwrap_or_default()
                .safe();
            // La voiture affichée est entre ses deux dernières places.
            let shift = match (
                world.get::<Transform3d>(*entity),
                world.get::<se_core::PreviousTransform3d>(*entity),
            ) {
                (Some(now), Some(before)) => {
                    let shown = before.0.lerp(now, alpha.clamp(0.0, 1.0)).position();
                    shown - now.position()
                }
                _ => DVec3::ZERO,
            };
            for (i, wheel) in tyres.wheels.iter().enumerate() {
                seen.insert((*entity, i));
                let mut contact = *wheel;
                contact.at += shift;
                let state = self.wheels.entry((*entity, i)).or_default();
                let wanted = contact.heat();
                let pace = if wanted > state.heat {
                    WARMING
                } else {
                    COOLING
                };
                state.heat += (wanted - state.heat) * (1.0 - (-dt / pace).exp());
                let heat = state.heat;
                if contact.touches {
                    let rained = lifts_rain(world, &contact);
                    for kind in KINDS {
                        if kind == Kind::Spray && rained {
                            continue;
                        }
                        if let Some(params) = thrown(kind, &contact, heat, tyres, &effects) {
                            self.emit((*entity, i, kind), &contact, params, tyres.radius);
                        }
                    }
                }
                self.trace(
                    (*entity, i),
                    &contact,
                    tyres.width,
                    effects.marks,
                    (time, dt),
                );
            }
        }
        self.wheels.retain(|k, _| seen.contains(k));
        self.sources.retain(|_, s| s.idle < FADING);
        while self
            .marks
            .front()
            .is_some_and(|m| self.marks.len() > MARKS || time - m.born > OLD)
        {
            self.marks.pop_front();
            self.dropped += 1;
        }
    }

    fn emit(
        &mut self,
        key: (Entity, usize, Kind),
        contact: &TyreContact,
        params: ParticleParams,
        radius: f32,
    ) {
        // La fumée sort de l'arrière du contact, là où la gomme quitte le sol.
        let behind = contact.velocity.normalize_or_zero() * -0.4 * radius;
        let lift = if key.2 == Kind::Smoke { 0.12 } else { 0.05 };
        let at = contact.at + (behind + Vec3::Y * lift).as_dvec3();
        let source = self.sources.entry(key).or_insert_with(|| Source {
            at,
            trail: Vec3::ZERO,
            // Une source neuve naît vide : le moteur de rendu préchauffe celles qui soufflent déjà.
            params: ParticleParams {
                rate: 0.0,
                ..params
            },
            idle: 0.0,
        });
        let back = (source.at - at).as_vec3();
        source.trail = if back.length() < 8.0 {
            back
        } else {
            Vec3::ZERO
        };
        source.at = at;
        source.idle = 0.0;
        source.params = params;
    }

    /// Prolonge la trace de la roue, ou la termine.
    fn trace(
        &mut self,
        key: (Entity, usize),
        contact: &TyreContact,
        width: f32,
        strength: f32,
        (time, dt): (f32, f32),
    ) {
        let color = trace_color(contact).filter(|_| contact.touches && strength > 0.0);
        let Some(state) = self.wheels.get_mut(&key) else {
            return;
        };
        let Some(mut color) = color else {
            state.mark = None;
            return;
        };
        color[3] *= strength;
        let ground = contact.ground();
        let last = state
            .mark
            .filter(|(_, on)| *on == ground)
            .and_then(|(rank, _)| rank.checked_sub(self.dropped))
            .map(|i| i as usize);
        let next = self.marks.len();
        if let Some(mark) = last.and_then(|i| self.marks.get_mut(i)) {
            let step = (contact.at - mark.to).as_vec3();
            if step.length() < 0.02 {
                return;
            }
            // Trop loin d'un coup : la roue a été replacée ailleurs.
            if step.length() < 2.0 + 1.5 * dt * contact.velocity.length() {
                let line = (mark.to - mark.from).as_vec3();
                let straight =
                    line.length() < 0.05 || line.normalize().dot(step.normalize()) > 0.998;
                if line.length() < PIECE && straight {
                    mark.to = contact.at;
                    mark.color[3] = mark.color[3].max(color[3]);
                    return;
                }
                let (from, seed) = (mark.to, mark.seed);
                self.marks.push_back(Mark {
                    from,
                    to: contact.at,
                    width,
                    color,
                    seed,
                    born: time,
                });
                state.mark = Some((self.dropped + next as u64, ground));
                return;
            }
        }
        self.strips = self.strips.wrapping_add(1);
        self.marks.push_back(Mark {
            from: contact.at,
            to: contact.at,
            width,
            color,
            seed: self.strips % 997,
            born: time,
        });
        state.mark = Some((self.dropped + next as u64, ground));
    }

    fn draw(&self, scene: &mut Scene3d) {
        let mut keys: Vec<_> = self.sources.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let source = &self.sources[&key];
            let at = (source.at - scene.origin).as_vec3();
            let mut params = source.params;
            params.trail = source.trail;
            if let Some(wind) = &scene.wind {
                let above = source.at.as_vec3() + Vec3::Y * 0.5;
                params.wind = wind.at(above);
                params.wind_above = wind.at(above + Vec3::Y * 8.0);
            }
            let (entity, wheel, kind) = key;
            scene.particles.push(ParticleSystem {
                // Le bit de poids fort sépare ces sources des émetteurs de la scène.
                key: (1 << 63)
                    | (u64::from(entity.index_u32()) << 8)
                    | ((wheel as u64) << 4)
                    | kind as u64,
                transform: Mat4::from_translation(at),
                params,
            });
        }
        for mark in &self.marks {
            let line = (mark.to - mark.from).as_vec3();
            let length = line.length();
            if length < 0.03 {
                continue;
            }
            let middle = ((mark.from - scene.origin).as_vec3()) + line * 0.5;
            let turn = Quat::from_rotation_arc(Vec3::Z, line / length);
            let age = scene.time - mark.born;
            let mut color = mark.color;
            color[3] *= ((OLD - age) / 15.0).clamp(0.0, 1.0);
            scene.decals.push(DecalInstance {
                transform: Mat4::from_scale_rotation_translation(
                    Vec3::new(mark.width, 0.3, length),
                    turn,
                    middle,
                ),
                color,
                shape: DecalKind::Track,
                seed: mark.seed,
            });
        }
    }
}

/// L'eau de pluie sous cette roue est connue : `rain_view` en dessine déjà la gerbe et la brume,
/// d'après l'eau vraiment déplacée. Une rivière ou un temps sans ciel vivant restent à nous.
fn lifts_rain(world: &World, c: &TyreContact) -> bool {
    c.depth <= 0.004
        && world
            .get_resource::<Puddles>()
            .and_then(|p| p.at(c.at + DVec3::Y * 0.2))
            .is_some_and(|under| under.film > 0.0 || under.depth > 0.0)
}

/// Couleur (linéaire) et opacité de la trace que laisse un pneu.
fn trace_color(c: &TyreContact) -> Option<[f32; 4]> {
    let slide = (c.slide.length() / 4.0).min(1.0) * c.loose;
    let press = c.share.clamp(0.3, 1.6);
    let (rgb, most) = match c.ground() {
        // Gomme déposée ; l'eau l'en empêche.
        Surface::Asphalt | Surface::Concrete | Surface::Rock | Surface::Metal | Surface::Wood => {
            ([0.05, 0.05, 0.055], 0.75 * (1.0 - c.wet))
        }
        Surface::Grass => ([0.42, 0.30, 0.20], 0.85),
        Surface::Dirt => ([0.45, 0.40, 0.36], 0.8),
        Surface::Gravel => ([0.60, 0.57, 0.53], 0.7),
        Surface::Sand => ([0.66, 0.62, 0.56], 0.7),
        Surface::Snow => ([0.62, 0.65, 0.70], 0.8),
        Surface::Ice => return None,
    };
    let alpha = most * slide.sqrt() * press.min(1.15);
    (alpha > 0.06).then_some([rgb[0], rgb[1], rgb[2], alpha.min(0.95)])
}

/// Poussière d'un sol sec : couleur, et combien il en donne quand la gomme glisse et quand elle
/// roule.
fn dust_of(surface: Surface) -> Option<([f32; 3], f32, f32)> {
    Some(match surface {
        Surface::Gravel => ([0.52, 0.47, 0.40], 1.0, 0.30),
        Surface::Dirt => ([0.36, 0.25, 0.16], 1.0, 0.30),
        Surface::Sand => ([0.62, 0.52, 0.36], 1.1, 0.35),
        Surface::Snow => ([0.88, 0.91, 0.95], 1.0, 0.35),
        // L'herbe tient la terre : un voile, seulement en la labourant.
        Surface::Grass => ([0.30, 0.24, 0.15], 0.28, 0.0),
        _ => return None,
    })
}

/// Ce que `kind` envoie sous cette roue ; `None` : rien.
fn thrown(
    kind: Kind,
    c: &TyreContact,
    heat: f32,
    tyres: &Tyres,
    effects: &TyreEffects,
) -> Option<ParticleParams> {
    let ground = c.ground();
    let slide = c.slide.length();
    let torn = c.loose * slide;
    let dry = (1.0 - c.wet).clamp(0.0, 1.0);
    let speed = c.velocity.length();
    // Le sol arraché part avec la gomme, et se soulève.
    let away = c.slide.normalize_or_zero();
    let up = |lean: f32| (away * lean + Vec3::Y).normalize_or(Vec3::Y);
    let base = ParticleParams {
        shape: EmitterKind::Sphere,
        additive: false,
        lit: true,
        radius: 0.12,
        ..ParticleParams::default()
    };
    match kind {
        Kind::Smoke => {
            let hard = matches!(
                ground,
                Surface::Asphalt | Surface::Concrete | Surface::Rock | Surface::Metal
            );
            let thick = ((heat - SMOKES) / THICK).clamp(0.0, 1.5) * dry * effects.smoke;
            (hard && thick > 0.01).then(|| ParticleParams {
                max_particles: 480,
                rate: 40.0 + 85.0 * thick.min(1.5),
                lifetime: [1.4, 2.9],
                speed: [0.25 * slide.min(12.0), 0.15 + 0.5 * slide.min(12.0)],
                direction: up(1.6),
                spread: 30.0,
                // Chaude, elle monte ; l'air la freine aussitôt.
                gravity: Vec3::Y * 0.7,
                drag: 1.6,
                turbulence: 2.6,
                size: [0.38, 2.3 + 0.7 * thick.min(1.5)],
                color_start: [0.80, 0.81, 0.84, 0.04 + 0.15 * thick.min(1.5)],
                color_end: [0.86, 0.87, 0.90, 0.0],
                veil: true,
                soft: 0.35,
                ..base
            })
        }
        Kind::Dust => {
            let (rgb, dug, rolled) = dust_of(ground)?;
            let rolling = rolled * ((speed - 5.0) / 20.0).clamp(0.0, 1.0);
            let raised = (dug * (torn / 5.0).min(1.4)).max(rolling) * dry * effects.dust;
            (raised > 0.02).then(|| ParticleParams {
                max_particles: 320,
                rate: 18.0 + 62.0 * raised.min(1.5),
                lifetime: [1.2, 3.0],
                speed: [0.4, 1.2 + 0.4 * slide.min(10.0)],
                direction: up(1.0),
                spread: 40.0,
                gravity: Vec3::Y * -0.12,
                drag: 1.5,
                turbulence: 2.0,
                radius: 0.18,
                size: [0.35, 2.6],
                color_start: [rgb[0], rgb[1], rgb[2], 0.10 + 0.32 * raised.min(1.4)],
                color_end: [rgb[0], rgb[1], rgb[2], 0.0],
                veil: true,
                soft: 0.35,
                ..base
            })
        }
        Kind::Clods => {
            let (rgb, many, size) = match ground {
                Surface::Gravel => ([0.30, 0.28, 0.25], 1.0, 0.045),
                Surface::Dirt => ([0.10, 0.065, 0.04], 0.8, 0.07),
                Surface::Grass => ([0.085, 0.055, 0.03], 0.7, 0.075),
                Surface::Snow => ([0.85, 0.88, 0.93], 0.8, 0.08),
                Surface::Sand => ([0.50, 0.41, 0.28], 0.5, 0.04),
                _ => return None,
            };
            let flung = many * (torn / 4.0).min(1.5) * effects.dust;
            (flung > 0.05).then(|| ballistic(base, up(1.5), slide, 95.0 * flung, size, rgb, 1.0))
        }
        Kind::Blades => {
            let flung = (torn / 3.0).min(1.5) * effects.dust;
            (ground == Surface::Grass && flung > 0.05).then(|| ParticleParams {
                // Un brin plane : l'air le freine.
                drag: 2.2,
                turbulence: 5.0,
                lifetime: [0.7, 1.5],
                ..ballistic(
                    base,
                    up(0.9),
                    slide,
                    110.0 * flung,
                    0.04,
                    [0.10, 0.20, 0.035],
                    0.95,
                )
            })
        }
        Kind::Spray => {
            let water = c.wet.max((c.depth * 8.0).min(1.0));
            let pace = (speed - 3.0).max(torn * 1.5) / 16.0;
            let deep = 1.0 + 3.0 * (c.depth * 5.0).min(1.0);
            let thrown = water * pace.clamp(0.0, 1.3) * effects.dust;
            let back = (c.velocity * 0.25 + c.slide * 0.5).normalize_or_zero();
            (thrown > 0.04 && ground != Surface::Snow && ground != Surface::Ice).then(|| {
                ParticleParams {
                    max_particles: 520,
                    rate: (130.0 + 160.0 * thrown) * deep.min(1.8),
                    lifetime: [0.4, 1.0],
                    speed: [0.8, 1.5 + 0.12 * speed * deep],
                    direction: (back + Vec3::Y * 1.2).normalize_or(Vec3::Y),
                    spread: 42.0,
                    gravity: Vec3::Y * -6.0,
                    drag: 1.4,
                    turbulence: 1.0,
                    radius: tyres.width * 0.7,
                    size: [0.16, 0.85],
                    color_start: [0.80, 0.85, 0.90, 0.05 + 0.13 * thrown],
                    color_end: [0.85, 0.89, 0.93, 0.0],
                    streak: 0.05,
                    veil: true,
                    soft: 0.15,
                    ..base
                }
            })
        }
    }
}

/// Éclats qui retombent.
fn ballistic(
    base: ParticleParams,
    direction: Vec3,
    slide: f32,
    rate: f32,
    size: f32,
    rgb: [f32; 3],
    alpha: f32,
) -> ParticleParams {
    ParticleParams {
        max_particles: 200,
        rate,
        lifetime: [0.5, 1.0],
        speed: [1.0, 2.2 + 0.45 * slide.min(14.0)],
        direction,
        spread: 34.0,
        gravity: Vec3::Y * -9.81,
        drag: 0.25,
        size: [size, size * 0.8],
        color_start: [rgb[0], rgb[1], rgb[2], alpha],
        color_end: [rgb[0], rgb[1], rgb[2], alpha],
        streak: 0.008,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contact(surface: Surface, slide: f32, wet: f32) -> TyreContact {
        TyreContact {
            touches: true,
            velocity: Vec3::new(0.0, 0.0, -15.0),
            slide: Vec3::new(0.0, 0.0, -slide),
            load: 4_000.0,
            share: 1.0,
            loose: (slide / 2.0).min(1.0),
            surface,
            wet,
            ..TyreContact::default()
        }
    }

    fn kinds(c: &TyreContact) -> Vec<Kind> {
        let mut tyres = Tyres::default();
        tyres.width = 0.2;
        KINDS
            .into_iter()
            .filter(|k| thrown(*k, c, c.heat(), &tyres, &TyreEffects::default()).is_some())
            .collect()
    }

    #[test]
    fn every_ground_throws_what_it_is_made_of() {
        assert_eq!(kinds(&contact(Surface::Asphalt, 12.0, 0.0)), [Kind::Smoke]);
        assert_eq!(kinds(&contact(Surface::Asphalt, 12.0, 1.0)), [Kind::Spray]);
        let gravel = kinds(&contact(Surface::Gravel, 12.0, 0.0));
        assert_eq!(gravel, [Kind::Dust, Kind::Clods]);
        let grass = kinds(&contact(Surface::Grass, 12.0, 0.0));
        assert_eq!(grass, [Kind::Dust, Kind::Clods, Kind::Blades]);
        // Une roue qui roule ne fume pas ; sur le gravier, elle lève un peu de poussière.
        assert!(kinds(&contact(Surface::Asphalt, 0.0, 0.0)).is_empty());
        assert_eq!(kinds(&contact(Surface::Gravel, 0.0, 0.0)), [Kind::Dust]);
    }

    #[test]
    fn a_mark_follows_the_wheel_and_the_oldest_ones_go() {
        let mut world = World::new();
        let car = world.spawn_empty().id();
        let mut view = TyreView::default();
        view.wheels.insert((car, 2), Wheel::default());
        let mut c = contact(Surface::Asphalt, 8.0, 0.0);
        for i in 0..100 {
            c.at = DVec3::new(0.0, 0.0, -0.3 * f64::from(i));
            view.trace((car, 2), &c, 0.2, 1.0, (0.03 * i as f32, 0.03));
        }
        // 30 m d'un trait, en bouts qui se touchent.
        let long: f64 = view.marks.iter().map(|m| m.from.distance(m.to)).sum();
        assert!((long - 29.7).abs() < 0.01, "{long}");
        // Un bout tous les 60 cm, pas un par image.
        assert_eq!(view.marks.len(), 50);
        assert!((view.marks.iter().zip(view.marks.iter().skip(1))).all(|(a, b)| a.to == b.from));
        // Replacée ailleurs : pas de trait à travers la carte.
        c.at = DVec3::new(500.0, 0.0, 0.0);
        view.trace((car, 2), &c, 0.2, 1.0, (3.1, 0.03));
        let after: f64 = view.marks.iter().map(|m| m.from.distance(m.to)).sum();
        assert_eq!(long, after);
        view.advance(&world, &[], 0.1, 1.0, OLD + 20.0);
        assert!(view.marks.is_empty() && view.wheels.is_empty());
    }
}
