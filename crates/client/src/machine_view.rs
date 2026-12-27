//! Machines à l'écran (phase 209) : roues, arbres, courroies, chaînes, bielles et tuyaux.
//!
//! Le serveur n'envoie que le mouvement de chaque machine ([`MachineMotion`]), et seulement quand il
//! change ; l'angle de chaque pièce s'en déduit au moment montré, le même chez tous. Une pièce qui a
//! son propre modèle, ou qui porte d'autres objets, est montrée tournée ; les autres sont dessinées
//! d'après leurs mesures.

use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

use glam::{DQuat, DVec3, Mat3, Mat4, Quat, Vec2, Vec3};
use se_ecs::change_detection::{DetectChanges, Ref, Tick};
use se_ecs::entity::Entity;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{
    EntityId, LinkKind, MachineMotion, MachinePart, MachineTurn, Model3d, Parent, PartKind, Port,
    ToolKind, Transform3d,
};
use se_net::NetId;
use se_render::{MaterialOverride, ModelId, ModelInstance, PartView, machine_model};

/// Une chaîne a ses maillons, un tuyau sa courbe, tant qu'on les voit de moins loin (m).
const CLOSE: f32 = 40.0;
/// Maillons d'une chaîne au plus.
const LINKS: usize = 1500;
/// Une grande roue est en bois si rien n'est dit (rayon, m) : la règle du calcul.
const WOODEN: f32 = 0.6;

/// Modèles communs à toutes les machines.
#[derive(Clone, Copy)]
pub(crate) struct Pieces {
    pub cord: ModelId,
    pub link: ModelId,
    pub cube: ModelId,
}

struct Kept {
    seen: Tick,
    slides: bool,
    models: Vec<(PartView, ModelId)>,
    wood: bool,
}

/// Modèles déjà choisis pour chaque pièce.
#[derive(Default)]
pub(crate) struct MachineViews {
    kept: HashMap<Entity, Kept>,
}

pub(crate) fn any(world: &mut World) -> bool {
    let mut query = world.query::<&MachinePart>();
    query.iter(world).next().is_some()
}

/// Numéro par lequel les autres pièces citent une entité : en ligne, son identifiant réseau.
fn cited(id: Option<&EntityId>, net: Option<&NetId>) -> Option<EntityId> {
    net.map(|net| EntityId(u64::from(net.0))).or(id.copied())
}

/// Tick montré, avec sa fraction, et durée d'un tick (s).
fn clock(world: &World, alpha: f32) -> (f64, f64) {
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| f64::from(s.0));
    let now = match world.get_resource::<crate::space_view::ShownTick>() {
        Some(shown) => shown.0,
        None => {
            let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
            tick as f64 + f64::from(alpha) - 1.0
        }
    };
    (now, step)
}

/// Mouvement d'une pièce au moment montré.
#[derive(Clone, Copy, Default)]
struct Pose {
    /// Angle (rad) ou place (m).
    at: f64,
    /// Angle du porte-satellites.
    carrier: f64,
    /// Battement d'horloge en cours, avec sa fraction.
    beat: f64,
    slides: bool,
}

fn pose(turn: &MachineTurn, motion: &MachineMotion, (now, step): (f64, f64)) -> Pose {
    let angle = motion.angle(turn.group as usize, now, step);
    let carrier = turn.carrier.map_or(0.0, |c| {
        c.start + c.ratio * motion.angle(c.group as usize, now, step)
    });
    Pose {
        at: turn.place(angle),
        carrier,
        beat: turn.beat.map_or(0.0, |b| angle / b),
        slides: turn.slides,
    }
}

/// Place d'une pièce une fois tournée ou glissée.
fn moved(t: &Transform3d, pose: &Pose) -> Transform3d {
    let mut out = *t;
    let q = t.quat();
    if pose.slides {
        out.translation += q * Vec3::X * pose.at as f32;
    } else {
        let turn = DQuat::from_rotation_z(pose.at.rem_euclid(std::f64::consts::TAU));
        let (y, x, z) = (q.as_dquat() * turn)
            .as_quat()
            .to_euler(glam::EulerRot::YXZ);
        out.rotation = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
    }
    out
}

/// Montre tournées les pièces qui ont leur propre modèle ou qui portent des objets. À appeler après
/// chaque tick, ou à chaque image d'un client en réseau.
pub(crate) fn turn_carried(world: &mut World) {
    let mut query = world.query::<(Entity, &MachineTurn, &Transform3d, Option<&Model3d>)>();
    if query.iter(world).next().is_none() {
        return;
    }
    // Le tick en cours finit une unité plus loin que son numéro.
    let clock = clock(world, 2.0);
    let mut holders = world.query::<&Parent>();
    let carried: HashSet<u64> = holders.iter(world).map(|p| p.id.0).collect();
    let mut ids = world.query::<&EntityId>();
    let mut motions = world.query::<(Option<&EntityId>, Option<&NetId>, &MachineMotion)>();
    let motions: HashMap<EntityId, &MachineMotion> = motions
        .iter(world)
        .filter_map(|(id, net, m)| Some((cited(id, net)?, m)))
        .collect();
    let list: Vec<(Entity, Transform3d)> = query
        .iter(world)
        .filter(|(e, _, _, model)| {
            model.is_some() || ids.get(world, *e).is_ok_and(|id| carried.contains(&id.0))
        })
        .filter_map(|(e, turn, t, _)| {
            let pose = pose(turn, motions.get(&turn.lead)?, clock);
            Some((e, moved(t, &pose)))
        })
        .collect();
    for (entity, shown) in list {
        se_core::show_at(world, entity, Some(shown));
    }
}

/// Montre tournées, après chaque tick, les pièces qui portent des objets.
pub fn install(engine: &mut se_core::Engine) {
    engine.add_fixed_systems(
        turn_carried
            .after(se_machine::machines_step)
            .after(se_physics::physics3d_step),
    );
}

/// Une pièce de l'image, prête à être reliée aux autres.
struct Shown {
    entity: Entity,
    /// Place mesurée depuis l'origine de l'image, sans son mouvement.
    at: Vec3,
    turn: Quat,
    pose: Pose,
    wood: bool,
}

struct Brush<'a> {
    pieces: Pieces,
    out: &'a mut Vec<ModelInstance>,
}

fn look(color: [f32; 3], metallic: f32, roughness: f32) -> MaterialOverride {
    let [r, g, b] = color;
    MaterialOverride {
        base_color: [r, g, b, 1.0],
        metallic,
        roughness,
        ..MaterialOverride::default()
    }
}

fn steel() -> MaterialOverride {
    look([0.42, 0.43, 0.45], 1.0, 0.4)
}

fn oak() -> MaterialOverride {
    look([0.36, 0.21, 0.1], 0.0, 0.8)
}

fn rubber() -> MaterialOverride {
    look([0.02, 0.02, 0.022], 0.0, 0.75)
}

fn leather() -> MaterialOverride {
    look([0.2, 0.09, 0.035], 0.0, 0.7)
}

impl Brush<'_> {
    fn put(&mut self, model: ModelId, frame: Mat3, size: Vec3, at: Vec3, look: MaterialOverride) {
        let m = Mat3::from_cols(
            frame.x_axis * size.x,
            frame.y_axis * size.y,
            frame.z_axis * size.z,
        );
        self.out.push(ModelInstance {
            material: Some(look),
            ..ModelInstance::new(model, Mat4::from_translation(at) * Mat4::from_mat3(m))
        });
    }

    fn pipe(&mut self, a: Vec3, b: Vec3, width: f32, look: MaterialOverride) {
        let along = (b - a).normalize_or(Vec3::X);
        let y = along.any_orthonormal_vector();
        let frame = Mat3::from_cols(along, y, along.cross(y));
        let size = Vec3::new(a.distance(b), width, width);
        self.put(self.pieces.cord, frame, size, a.midpoint(b), look);
    }

    /// Bande plate de `a` à `b`, large dans le sens de `axis`.
    fn band(
        &mut self,
        [a, b]: [Vec3; 2],
        axis: Vec3,
        [wide, thick]: [f32; 2],
        look: MaterialOverride,
    ) {
        let along = (b - a).normalize_or(Vec3::X);
        let frame = Mat3::from_cols(along, axis.cross(along), axis);
        let size = Vec3::new(a.distance(b) + 0.6 * thick, thick, wide);
        self.put(self.pieces.cube, frame, size, a.midpoint(b), look);
    }
}

/// Tour d'une courroie : contour fermé autour de deux roues de rayons `r`, dans leur plan, la
/// seconde à `far` mètres sur +X. `crossed` : les brins se croisent.
fn loop_around([ra, rb]: [f32; 2], far: f32, crossed: bool) -> Vec<Vec2> {
    const FACETS: f32 = 0.16;
    let side = if crossed { ra + rb } else { ra - rb };
    let lean = (side / far.max(1e-6)).clamp(-1.0, 1.0).acos();
    let mut out = Vec::new();
    let mut arc = |center: Vec2, r: f32, from: f32, to: f32| {
        let n = ((to - from).abs() / FACETS).ceil().max(1.0) as usize;
        for i in 0..=n {
            let a = from + (to - from) * i as f32 / n as f32;
            out.push(center + Vec2::from_angle(a) * r);
        }
    };
    arc(Vec2::ZERO, ra, lean, TAU - lean);
    let b = Vec2::X * far;
    if crossed {
        arc(b, rb, PI - lean, lean - PI);
    } else {
        arc(b, rb, -lean, lean);
    }
    out
}

/// Point et direction à `s` mètres du début d'un contour fermé.
fn along(line: &[Vec2], marks: &[f32], s: f32) -> (Vec2, Vec2) {
    let i = marks.partition_point(|m| *m <= s).clamp(1, line.len()) - 1;
    let (a, b) = (line[i], line[(i + 1) % line.len()]);
    let d = b - a;
    let long = d.length().max(1e-9);
    (a + d * ((s - marks[i]) / long), d / long)
}

fn wooden(spec: &MachinePart) -> bool {
    match spec.material.as_deref() {
        Some(name) => {
            let name = name.to_lowercase();
            [
                "oak", "wood", "pine", "beech", "chêne", "chene", "bois", "sapin", "hêtre",
            ]
            .iter()
            .any(|w| name.contains(w))
        }
        None => match spec.part {
            PartKind::WaterWheel { .. } | PartKind::Windmill { .. } => true,
            PartKind::Gear { .. } => spec.part.pitch_radius() > WOODEN,
            _ => false,
        },
    }
}

fn views(part: &PartKind, slides: bool) -> Vec<PartView> {
    let mut out = match part {
        PartKind::Valve { .. } => Vec::new(),
        PartKind::Planetary { .. } => vec![PartView::Moving, PartView::Carrier, PartView::Ring],
        PartKind::Escapement { .. } => vec![PartView::Moving, PartView::Pendulum],
        PartKind::Tool {
            kind: ToolKind::Saw,
            ..
        } if slides => vec![PartView::Straight],
        _ => vec![PartView::Moving],
    };
    if se_render::has_fixed_side(part) {
        out.push(PartView::Fixed);
    }
    out
}

impl MachineViews {
    /// Dessine toutes les machines, mesurées depuis `origin` comme l'œil. Rend les pièces qui
    /// bougent. `entities` : l'entité de chaque morceau ajouté à `out`.
    #[allow(clippy::too_many_arguments, reason = "une image et ce qui la compose")]
    pub(crate) fn draw(
        &mut self,
        world: &mut World,
        (eye, origin): (Vec3, DVec3),
        alpha: f32,
        pieces: Pieces,
        load: &mut dyn FnMut(&str) -> anyhow::Result<ModelId>,
        out: &mut Vec<ModelInstance>,
        entities: &mut Vec<Entity>,
    ) -> anyhow::Result<Vec<Entity>> {
        let clock = clock(world, alpha);
        let mut query = world.query::<(
            se_ecs::world::EntityRef<'_>,
            Option<&EntityId>,
            Option<&NetId>,
            Ref<MachinePart>,
            Option<&MachineTurn>,
        )>();
        let mut motions = world.query::<(Option<&EntityId>, Option<&NetId>, &MachineMotion)>();
        let motions: HashMap<EntityId, &MachineMotion> = motions
            .iter(world)
            .filter_map(|(id, net, m)| Some((cited(id, net)?, m)))
            .collect();
        let mut shown: HashMap<EntityId, Shown> = HashMap::new();
        let mut moving = Vec::new();
        for (entity, id, net, spec, turn) in query.iter(world) {
            let Some(id) = cited(id, net) else { continue };
            let Some(place) = se_core::interpolated_transform3d(&entity, alpha) else {
                continue;
            };
            // Une pièce montrée tournée l'est déjà dans sa pose affichée : on repart de la vraie.
            let base = match (entity.contains::<se_core::ShownPose>(), entity.get()) {
                (true, Some(t)) => *t,
                _ => place,
            }
            .seen_from(origin);
            let pose = turn
                .and_then(|t| Some(pose(t, motions.get(&t.lead)?, clock)))
                .unwrap_or_default();
            let seen = spec.last_changed();
            let slides = pose.slides;
            let stale =
                (self.kept.get(&entity.id())).is_none_or(|k| k.seen != seen || k.slides != slides);
            if stale {
                let wood = wooden(&spec);
                let mut models = Vec::new();
                if !entity.contains::<Model3d>() {
                    for view in views(&spec.part, slides) {
                        models.push((view, load(&machine_model(&spec.part, view, wood))?));
                    }
                }
                let kept = Kept {
                    seen,
                    slides,
                    models,
                    wood,
                };
                self.kept.insert(entity.id(), kept);
            }
            let wood = self.kept.get(&entity.id()).is_some_and(|k| k.wood);
            let runs = turn.is_some_and(|t| {
                (motions.get(&t.lead)).is_some_and(|m| m.turns.iter().any(|t| t[1] != 0.0))
            });
            if runs {
                moving.push(entity.id());
            }
            let turn = aim(world, &spec, &base, origin).unwrap_or(base.quat());
            let part = Shown {
                entity: entity.id(),
                at: base.translation,
                turn,
                pose,
                wood,
            };
            if let Some(kept) = self.kept.get(&entity.id()) {
                body(&spec.part, &part, base.scale, &kept.models, out);
                if let PartKind::Planetary {
                    sun, ring, module, ..
                } = spec.part
                    && !kept.models.is_empty()
                {
                    planets(&part, (sun, ring, module), load, out)?;
                }
            }
            entities.resize(out.len(), entity.id());
            shown.insert(id, part);
        }
        // Ce qui relie deux pièces.
        for (_, id, net, spec, _) in query.iter(world) {
            let Some(own) = cited(id, net).and_then(|id| shown.get(&id)) else {
                continue;
            };
            for link in &spec.links {
                let other = shown.get(&link.to).and_then(|o| {
                    let spec = world.get::<MachinePart>(o.entity)?;
                    Some((o, spec))
                });
                let Some((other, second)) = other else {
                    continue;
                };
                if spec.broken || second.broken {
                    continue;
                }
                let mut brush = Brush { pieces, out };
                brush.link(link.by, (own, &spec.part), (other, &second.part), eye);
            }
            entities.resize(out.len(), own.entity);
        }
        if self.kept.len() > shown.len() {
            self.kept
                .retain(|e, _| world.get::<MachinePart>(*e).is_some());
        }
        Ok(moving)
    }
}

/// Vérin attaché à un objet à charnière : il se tourne vers l'œil de sa tige.
fn aim(world: &World, spec: &MachinePart, base: &Transform3d, origin: DVec3) -> Option<Quat> {
    let (PartKind::Cylinder { .. }, Some(hook)) = (&spec.part, spec.hook) else {
        return None;
    };
    let target = world
        .try_query::<(Entity, Option<&EntityId>, Option<&NetId>)>()
        .and_then(|mut q| {
            q.iter(world)
                .find(|(_, id, net)| cited(*id, *net).is_some_and(|id| Some(id) == spec.moves))
                .map(|(e, ..)| e)
        })?;
    let t = world.get::<Transform3d>(target)?.seen_from(origin);
    let way = (t.translation + t.quat() * hook - base.translation).normalize_or(Vec3::X);
    let q = base.quat();
    Some(Quat::from_rotation_arc((q * Vec3::X).normalize(), way) * q)
}

fn body(
    part: &PartKind,
    shown: &Shown,
    scale: Vec3,
    models: &[(PartView, ModelId)],
    out: &mut Vec<ModelInstance>,
) {
    let still = Mat4::from_scale_rotation_translation(scale, shown.turn, shown.at);
    let turned = |a: f64| still * Mat4::from_rotation_z(a.rem_euclid(std::f64::consts::TAU) as f32);
    for (view, model) in models {
        let place = match view {
            PartView::Fixed => still,
            PartView::Moving | PartView::Straight if shown.pose.slides => {
                still * Mat4::from_translation(Vec3::X * shown.pose.at as f32)
            }
            PartView::Moving | PartView::Straight => turned(shown.pose.at),
            PartView::Carrier => turned(shown.pose.carrier),
            PartView::Ring => turned(ring_angle(part, &shown.pose)),
            PartView::Pendulum => {
                let swing = 0.05 * (shown.pose.beat * std::f64::consts::PI).cos();
                let up = Vec3::Y * 1.25 * part.reach();
                still * Mat4::from_translation(up) * Mat4::from_rotation_z(swing as f32)
            }
        };
        out.push(ModelInstance::new(*model, place));
    }
}

/// Angle de la couronne, tiré de la roue centrale et du porte-satellites.
fn ring_angle(part: &PartKind, pose: &Pose) -> f64 {
    let PartKind::Planetary {
        sun, ring, hold, ..
    } = *part
    else {
        return 0.0;
    };
    let (zs, zr) = (f64::from(sun), f64::from(ring.max(1)));
    let free = ((zs + zr) * pose.carrier - zs * pose.at) / zr;
    // Calée sur le premier satellite.
    let planet = planet_angle((sun, ring), pose, 0.0);
    let zp = 0.5 * (zr - zs);
    let there = pose.carrier;
    let snug = there + (std::f64::consts::PI - zp * (there - planet)) / zr;
    let step = std::f64::consts::TAU / zr;
    let base = if hold == Some(Port::Ring) { 0.0 } else { free };
    base + (snug - base) - ((snug - base) / step).round() * step
}

/// Angle d'un satellite posé dans la direction `theta` du porte-satellites, ses dents dans les
/// creux de la roue centrale.
fn planet_angle((sun, ring): (u32, u32), pose: &Pose, theta: f64) -> f64 {
    let zs = f64::from(sun);
    let zp = (0.5 * (f64::from(ring) - zs)).max(1.0);
    let there = pose.carrier + theta;
    let pi = std::f64::consts::PI;
    there + pi + (pi + zs * (there - pose.at)) / zp
}

fn planets(
    shown: &Shown,
    (sun, ring, module): (u32, u32, f32),
    load: &mut dyn FnMut(&str) -> anyhow::Result<ModelId>,
    out: &mut Vec<ModelInstance>,
) -> anyhow::Result<()> {
    let part = PartKind::Gear {
        teeth: (ring.saturating_sub(sun) / 2).max(6),
        module,
        width: 6.0 * module,
        bevel: 0.0,
        ring: false,
    };
    let model = load(&machine_model(&part, PartView::Moving, false))?;
    let far = 0.25 * (sun + ring) as f32 * module;
    for k in 0..3 {
        let theta = f64::from(k) / 3.0 * std::f64::consts::TAU;
        let place = (shown.pose.carrier + theta).rem_euclid(std::f64::consts::TAU) as f32;
        let spin =
            planet_angle((sun, ring), &shown.pose, theta).rem_euclid(std::f64::consts::TAU) as f32;
        let at = shown.at + shown.turn * (Vec2::from_angle(place) * far).extend(0.0);
        let turn = shown.turn * Quat::from_rotation_z(spin);
        out.push(ModelInstance::new(
            model,
            Mat4::from_rotation_translation(turn, at),
        ));
    }
    Ok(())
}

/// Épaisseur de l'arbre d'une pièce.
fn axle(part: &PartKind, wood: bool) -> f32 {
    let r = part.reach();
    match part {
        PartKind::Shaft { radius, .. } => 2.0 * radius,
        PartKind::WaterWheel { radius, .. } => 0.14 * radius,
        PartKind::Windmill { radius, .. } => (0.056 * radius).max(0.02),
        PartKind::Motor { .. } | PartKind::Engine { .. } => 0.4 * r,
        PartKind::Tool {
            kind: ToolKind::Generator,
            ..
        } => 0.36 * r,
        _ if wood => (0.24 * r).clamp(0.06, 0.3),
        _ => (0.28 * r).clamp(0.004, 0.12),
    }
}

impl Brush<'_> {
    fn link(
        &mut self,
        by: LinkKind,
        (a, pa): (&Shown, &PartKind),
        (b, pb): (&Shown, &PartKind),
        eye: Vec3,
    ) {
        let axis = a.turn * Vec3::Z;
        match by {
            LinkKind::Shaft if a.at.distance(b.at) > 0.01 && !a.pose.slides => {
                let wide = axle(pa, a.wood).min(axle(pb, b.wood));
                let wood = a.wood && b.wood;
                self.pipe(a.at, b.at, wide, if wood { oak() } else { steel() });
            }
            LinkKind::Belt | LinkKind::CrossedBelt | LinkKind::Chain => {
                let far = b.at - a.at;
                let far = far - axis * far.dot(axis);
                let u = far.normalize_or(a.turn * Vec3::X);
                let v = axis.cross(u);
                let r = [pa, pb].map(|p| match p.pitch_radius() {
                    0.0 => p.reach(),
                    r => r,
                });
                let line = loop_around(r, far.length(), by == LinkKind::CrossedBelt);
                let world = |p: Vec2| a.at + u * p.x + v * p.y;
                let mut marks = vec![0.0];
                for (i, p) in line.iter().enumerate() {
                    marks.push(marks[i] + p.distance(line[(i + 1) % line.len()]));
                }
                let total = marks[line.len()];
                // Le contour tourne dans le sens direct : il suit la première roue.
                let travel = a.pose.at * f64::from(r[0]);
                let pitch = match (pa, pb) {
                    (PartKind::Sprocket { pitch, .. }, _)
                    | (_, PartKind::Sprocket { pitch, .. }) => *pitch,
                    _ => 0.03,
                };
                let count = (total / (2.0 * pitch)).round() as usize * 2;
                let near = eye.distance(a.at) < CLOSE * (pitch / 0.0127).max(0.3);
                if by == LinkKind::Chain && near && (4..LINKS).contains(&count) {
                    let step = total / count as f32;
                    let shift = travel.rem_euclid(f64::from(2.0 * step)) as f32;
                    for k in 0..count {
                        let s = (k as f32 * step + shift).rem_euclid(total);
                        let (p, d) = along(&line, &marks, s);
                        let along = u * d.x + v * d.y;
                        let out = axis.cross(along);
                        let frame = if k % 2 == 0 {
                            Mat3::from_cols(along, axis, -out)
                        } else {
                            Mat3::from_cols(along, out, axis)
                        };
                        let size = Vec3::splat(step / se_render::LINK_PITCH);
                        self.put(self.pieces.link, frame, size, world(p), steel());
                    }
                    return;
                }
                let (wide, thick, skin) = if by == LinkKind::Chain {
                    (0.5 * pitch, 0.5 * pitch, steel())
                } else {
                    let width = |p: &PartKind| match p {
                        PartKind::Wheel { width, .. } => *width,
                        _ => 0.05,
                    };
                    let wide = 0.9 * width(pa).min(width(pb));
                    let skin = if a.wood || b.wood {
                        leather()
                    } else {
                        rubber()
                    };
                    (wide, (0.03 * r[0].min(r[1])).clamp(0.002, 0.012), skin)
                };
                for i in 0..line.len() {
                    let (p, q) = (line[i], line[(i + 1) % line.len()]);
                    if p.distance(q) > 1e-5 {
                        // Un brin croisé passe à côté de l'autre.
                        let long = p.distance(q) > 0.5 * r[0].min(r[1]);
                        let aside = if by == LinkKind::CrossedBelt && long {
                            axis * thick * if p.y > q.y { 0.6 } else { -0.6 }
                        } else {
                            Vec3::ZERO
                        };
                        let ends = [world(p) + aside, world(q) + aside];
                        self.band(ends, axis, [wide, thick], skin);
                    }
                }
                // L'agrafe de la courroie, qui passe : on voit qu'elle tourne.
                let s = travel.rem_euclid(f64::from(total.max(1e-3))) as f32;
                let (p, d) = along(&line, &marks, s);
                let half = (u * d.x + v * d.y) * 1.5 * thick;
                let ends = [world(p) - half, world(p) + half];
                self.band(ends, axis, [0.9 * wide, 1.5 * thick], steel());
            }
            LinkKind::Rod => {
                let (crank, pc, slider) = match (pa, pb) {
                    (PartKind::Crank { .. }, _) => (a, pa, b),
                    _ => (b, pb, a),
                };
                let PartKind::Crank { radius, .. } = *pc else {
                    return;
                };
                let spin = crank.pose.at.rem_euclid(std::f64::consts::TAU) as f32;
                let lift = 2.0 * (0.14 * radius).max(0.01);
                let pin = crank.at + crank.turn * (Vec2::from_angle(spin) * radius).extend(lift);
                let eye = slider.at
                    + slider.turn * Vec3::X * slider.pose.at as f32
                    + crank.turn * Vec3::Z * lift;
                let wide = (0.2 * radius).max(0.016);
                self.band(
                    [pin, eye],
                    crank.turn * Vec3::Z,
                    [0.5 * wide, wide],
                    steel(),
                );
            }
            LinkKind::Hose => {
                let port = |s: &Shown, p: &PartKind| match p {
                    PartKind::Pump { .. } => s.at + s.turn * Vec3::Y * 0.1,
                    PartKind::Valve { .. } => s.at + s.turn * Vec3::new(0.05, -0.07, 0.0),
                    PartKind::Cylinder { stroke, .. } => s.at + s.turn * Vec3::X * 0.15 * stroke,
                    _ => s.at,
                };
                let (p, q) = (port(a, pa), port(b, pb));
                let sag = Vec3::Y * -0.25 * p.distance(q);
                let steps = if eye.distance(p) < CLOSE { 12 } else { 3 };
                // Il pend, mais traîne au sol plutôt que de passer dessous.
                let low = p.y.min(q.y);
                let at = |i: i32| {
                    let t = i as f32 / steps as f32;
                    let hung = p.lerp(q, t) + sag * 4.0 * t * (1.0 - t);
                    hung.with_y(hung.y.max(low))
                };
                for i in 0..steps {
                    self.pipe(at(i), at(i + 1), 0.022, rubber());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_belt_hugs_both_wheels() {
        for crossed in [false, true] {
            let line = loop_around([0.3, 0.1], 1.0, crossed);
            for p in &line {
                let (a, b) = (p.length(), p.distance(Vec2::X));
                assert!((a - 0.3).abs() < 1e-4 || (b - 0.1).abs() < 1e-4, "{p}");
            }
            // Les brins droits touchent les deux roues sans les couper.
            let mut straight = 0;
            for i in 0..line.len() {
                let (p, q) = (line[i], line[(i + 1) % line.len()]);
                if p.distance(q) > 0.5 {
                    straight += 1;
                    let d = (q - p).normalize();
                    assert!(p.dot(d).abs() < 2e-3 || (p - Vec2::X).dot(d).abs() < 2e-3);
                    assert!((q - Vec2::X).dot(d).abs() < 2e-3 || q.dot(d).abs() < 2e-3);
                }
            }
            assert_eq!(straight, 2, "{crossed}");
        }
    }

    #[test]
    fn planets_mesh_with_the_sun_and_the_ring() {
        let part = PartKind::Planetary {
            sun: 18,
            ring: 54,
            module: 0.01,
            hold: Some(Port::Ring),
        };
        for k in 0..20 {
            let sun = f64::from(k) * 0.37;
            let pose = Pose {
                at: sun,
                carrier: sun * 18.0 / 72.0,
                ..Pose::default()
            };
            let ring = ring_angle(&part, &pose);
            for i in 0..3 {
                let theta = f64::from(i) / 3.0 * std::f64::consts::TAU;
                let there = pose.carrier + theta;
                let planet = planet_angle((18, 54), &pose, theta);
                // Au contact, une dent de l'un tombe dans un creux de l'autre.
                let tooth = |z: f64, a: f64| (z * a).cos();
                let inner = tooth(18.0, there - pose.at)
                    + tooth(18.0, there + std::f64::consts::PI - planet);
                let outer = tooth(18.0, there - planet) + tooth(54.0, there - ring);
                assert!(
                    inner.abs() < 1e-6 && outer.abs() < 1e-6,
                    "{k} {i} {inner} {outer}"
                );
            }
        }
    }
}
