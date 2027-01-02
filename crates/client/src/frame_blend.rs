//! Phase 122 : images intermédiaires entre la dernière image dessinée et l'état du tick déjà
//! calculé, sans relire le monde ECS (il est occupé par le tick en cours).

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Quat, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_render::{
    Camera2d, Camera3d, CrowdAgent, FrameStatus, InstanceList, RenderError, Sprite, WindowRenderer,
};
use se_render2d::{Renderer2d, Sprite2d};

use crate::damage_view::Rolling;
use crate::split_view::ActiveView;
use crate::view2d::World2d;
use crate::view3d::{Scene3d, WindowFrame};

/// Placement décomposé : la rotation s'interpole sans écraser l'objet.
#[derive(Debug, Clone, Copy)]
struct Placement {
    scale: Vec3,
    rotation: Quat,
    translation: Vec3,
}

impl Placement {
    fn new(m: &Mat4) -> Self {
        let (scale, rotation, translation) = m.to_scale_rotation_translation();
        Self {
            scale,
            rotation,
            translation,
        }
    }

    fn between(&self, to: &Self, t: f32) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.scale.lerp(to.scale, t),
            self.rotation.slerp(to.rotation, t),
            self.translation.lerp(to.translation, t),
        )
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix_matrix(a: &Mat4, b: &Mat4, t: f32) -> Mat4 {
    *a + (*b - *a) * t
}

fn mix_camera(a: &Camera3d, b: &Camera3d, t: f32) -> Camera3d {
    Camera3d {
        position: a.position.lerp(b.position, t),
        target: a.target.lerp(b.target, t),
        fov_y: mix(a.fov_y, b.fov_y, t),
        ..*a
    }
}

/// Panneau de la scène entre ses deux états, avec la caméra qu'il montre.
pub(crate) fn mix_panel(
    a: &se_render::Panel3d,
    b: &se_render::Panel3d,
    t: f32,
) -> se_render::Panel3d {
    se_render::Panel3d {
        transform: mix_matrix(&a.transform, &b.transform, t),
        feed: match (a.feed, b.feed) {
            (Some(from), Some(to)) => Some(se_render::PanelFeed {
                camera: mix_camera(&from.camera, &to.camera, t),
                mirror: to.mirror,
            }),
            (_, to) => to,
        },
        ..*b
    }
}

/// Ce qui bouge entre une image 3D et l'état suivant.
pub(crate) struct Blend3d {
    objects: Vec<(usize, Placement, Placement)>,
    /// Matrice exacte de chaque objet de `objects` dans l'image lue ([`Self::put_back`]).
    exact: Vec<Mat4>,
    /// Objet, temps dans le clip au départ et à l'arrivée.
    poses: Vec<(usize, f32, f32)>,
    /// Roues : objet, moyeu au départ et à l'arrivée, tour au départ et à l'arrivée, siège.
    wheels: Vec<Turned>,
    palette: Vec<(Mat4, Mat4)>,
    morphs: Vec<(f32, f32)>,
    agents: Vec<(usize, Placement, Placement, f32, f32)>,
    /// Indice, position (sprites 2.5D, déjà orientés vers la caméra).
    billboards: Vec<(usize, Vec3, Vec3)>,
    /// Lampes : place dans la liste, départ, arrivée.
    lights: Vec<(usize, Beam, Beam)>,
    cameras: Vec<(Camera3d, Camera3d)>,
    /// Instants des deux états (s).
    instants: (f64, f64),
}

/// Pièce qui tourne : rang de l'objet, moyeux et angles des deux états, siège, axe.
type Turned = (usize, [Placement; 2], [f64; 2], Vec3, Vec3);

impl Blend3d {
    /// `None` si la scène a changé d'objets entre les deux : l'image garde son état.
    pub(crate) fn new(
        (a, (objects_a, len), agents_a, cameras): (
            &Scene3d,
            (&InstanceList, usize),
            &[CrowdAgent],
            &[Camera3d],
        ),
        (b, agents_b): (&Scene3d, &[CrowdAgent]),
    ) -> Option<Self> {
        if a.entities != b.entities || len != b.instances.len() {
            return None;
        }
        let mut objects = Vec::new();
        let mut exact = Vec::new();
        let mut poses = Vec::new();
        let turning = wheels_of(b);
        let wheels = (a.wheels.iter())
            .filter_map(|w| Some(turn_between(w, *turning.get(&w.index)?, |m| *m)))
            .collect();
        let compared = objects_a.may_differ(&b.instances).map(|mut places| {
            places.retain(|i| (*i as usize) < len);
            places
        });
        let compared = compared.unwrap_or_else(|| {
            moving_places(len, |i| {
                let (x, y) = (&objects_a[i], &b.instances[i]);
                x.transform != y.transform || x.pose.is_some()
            })
        });
        for i in compared {
            let i = i as usize;
            let (x, y) = (&objects_a[i], &b.instances[i]);
            if turning.contains_key(&i) {
                continue;
            }
            if x.transform != y.transform {
                exact.push(x.transform);
                objects.push((
                    i,
                    Placement::new(&x.transform),
                    Placement::new(&y.transform),
                ));
            }
            if let (Some(p), Some(q)) = (x.pose, y.pose)
                && p.clip == q.clip
                && p.time != q.time
            {
                poses.push((i, p.time, q.time));
            }
        }
        let palette = if a.joint_palette.len() == b.joint_palette.len() {
            pairs(&a.joint_palette, &b.joint_palette)
        } else {
            Vec::new()
        };
        let morphs = if a.morph_weights.len() == b.morph_weights.len() {
            pairs(&a.morph_weights, &b.morph_weights)
        } else {
            Vec::new()
        };
        let agents = agents_a
            .iter()
            .zip(agents_b)
            .enumerate()
            .filter(|(_, (x, y))| x.key == y.key && x.model == y.model)
            .map(|(i, (x, y))| {
                let time = if x.clip == y.clip { y.time } else { x.time };
                (
                    i,
                    Placement::new(&x.transform),
                    Placement::new(&y.transform),
                    x.time,
                    time,
                )
            })
            .collect();
        let billboards = a
            .billboards
            .iter()
            .zip(&b.billboards)
            .enumerate()
            .filter(|(_, (x, y))| x.entity == y.entity)
            .map(|(i, (x, y))| (len + i, x.position, y.position))
            .collect();
        let lights = lamps_between(a, b, Vec3::ZERO);
        let cameras = cameras
            .iter()
            .enumerate()
            .map(|(i, camera)| {
                let next = b
                    .views
                    .get(i)
                    .map(|v| v.1)
                    .or(b.camera.filter(|_| b.views.is_empty()));
                // Sans caméra dans la scène, le cadrage automatique ne bouge pas.
                (
                    *camera,
                    next.filter(|_| a.camera.is_some()).unwrap_or(*camera),
                )
            })
            .collect();
        Some(Self {
            objects,
            exact,
            poses,
            wheels,
            palette,
            morphs,
            agents,
            billboards,
            lights,
            cameras,
            instants: (a.instant, b.instant),
        })
    }

    /// Phase 122, jeu en réseau : de l'image montrée vers la suivante, dont la liste d'objets
    /// peut différer. Un objet nouveau apparaît à sa place ; un objet disparu n'est plus là.
    pub(crate) fn following(
        (a, shown, agents_a, cameras_a): (&Scene3d, &[InstanceList], &[CrowdAgent], &[Camera3d]),
        (b, (objects_b, len_b), agents_b, cameras_b): (
            &Scene3d,
            (&InstanceList, usize),
            &[CrowdAgent],
            &[Camera3d],
        ),
    ) -> Self {
        // Les deux images peuvent être mesurées depuis deux points du monde (phase 113).
        let shift = (a.origin - b.origin).as_vec3();
        let moved = |m: &Mat4| Mat4 {
            w_axis: m.w_axis + shift.extend(0.0),
            ..*m
        };
        // État montré : les listes des vues, que `apply` déplace.
        let shown = shown.first().unwrap_or(&a.instances);
        let origins = Origins::new(&a.entities, &b.entities);
        let mut objects = Vec::new();
        let mut exact = Vec::new();
        let mut poses = Vec::new();
        let (turned, turning) = (wheels_of(a), wheels_of(b));
        let mut wheels = Vec::new();
        let mut palette = pairs(&b.joint_palette, &b.joint_palette);
        let mut morphs = pairs(&b.morph_weights, &b.morph_weights);
        // Même liste, mesurée du même point : seuls les objets changés sont comparés.
        let compared = (a.entities == b.entities && shift == Vec3::ZERO)
            .then(|| shown.may_differ(objects_b))
            .flatten();
        let count = len_b.min(b.entities.len());
        let compared = compared.unwrap_or_else(|| {
            moving_places(count, |i| {
                let y = &objects_b[i];
                let x = origins.of(i).and_then(|k| shown.get(k));
                x.is_some_and(|x| {
                    moved(&x.transform) != y.transform
                        || y.pose.is_some()
                        || y.joints.is_some()
                        || y.morph_weights.is_some()
                })
            })
        });
        for i in compared {
            let i = i as usize;
            if i >= count {
                continue;
            }
            let (Some(k), y) = (origins.of(i), &objects_b[i]) else {
                continue;
            };
            let Some(x) = shown.get(k).filter(|x| x.model == y.model) else {
                continue;
            };
            if let (Some(from), Some(to)) = (turned.get(&k), turning.get(&i)) {
                wheels.push(turn_between(from, to, moved));
                continue;
            }
            let from = moved(&x.transform);
            if from != y.transform {
                exact.push(y.transform);
                objects.push((i, Placement::new(&from), Placement::new(&y.transform)));
            }
            if let (Some(p), Some(q)) = (x.pose, y.pose)
                && p.clip == q.clip
                && p.time < q.time
            {
                poses.push((i, p.time, q.time));
            }
            start_from(&mut palette, &a.joint_palette, x.joints, y.joints);
            start_from(
                &mut morphs,
                &a.morph_weights,
                x.morph_weights,
                y.morph_weights,
            );
        }
        let known: HashMap<_, &CrowdAgent> = agents_a.iter().map(|x| (x.key, x)).collect();
        let agents = agents_b
            .iter()
            .enumerate()
            .filter_map(|(i, y)| {
                let x = known.get(&y.key).filter(|x| x.model == y.model)?;
                let time = if x.clip == y.clip { x.time } else { y.time };
                Some((
                    i,
                    Placement::new(&moved(&x.transform)),
                    Placement::new(&y.transform),
                    time,
                    y.time,
                ))
            })
            .collect();
        let sprites: HashMap<_, Vec3> = a
            .billboards
            .iter()
            .enumerate()
            .map(|(k, x)| {
                let at = shown.get(a.instances.len() + k);
                (
                    x.entity,
                    at.map_or(x.position, |o| o.transform.w_axis.truncate()) + shift,
                )
            })
            .collect();
        let billboards = b
            .billboards
            .iter()
            .enumerate()
            .filter_map(|(i, y)| Some((len_b + i, *sprites.get(&y.entity)?, y.position)))
            .collect();
        let lights = lamps_between(a, b, shift);
        let cameras = if cameras_a.len() == cameras_b.len() {
            cameras_a
                .iter()
                .zip(cameras_b)
                .map(|(x, y)| (x.moved(shift), *y))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            objects,
            exact,
            poses,
            wheels,
            palette,
            morphs,
            agents,
            billboards,
            lights,
            cameras,
            instants: (a.instant, b.instant),
        }
    }

    /// Remet dans `list` la place exacte des objets, telle que lue dans le monde.
    pub(crate) fn put_back(&self, list: &mut InstanceList) {
        for ((i, ..), exact) in self.objects.iter().zip(&self.exact) {
            if let Some(o) = list.get_mut(*i) {
                o.transform = *exact;
            }
        }
    }

    /// Place l'image à `t` (0 : comme dessinée, 1 : état suivant).
    pub(crate) fn apply(
        &self,
        t: f32,
        scene: &mut Scene3d,
        agents: &mut [CrowdAgent],
        views: &mut [(se_render::ViewRect, Camera3d)],
        instances: &mut [InstanceList],
    ) {
        for list in instances {
            for (i, a, b) in &self.objects {
                if let Some(o) = list.get_mut(*i) {
                    o.transform = a.between(b, t);
                }
            }
            for (i, hubs, turns, seat, axis) in &self.wheels {
                if let Some(o) = list.get_mut(*i) {
                    let hub = hubs[0].between(&hubs[1], t);
                    o.transform = Rolling::pose(&hub, mix_turn(turns, t), *seat, *axis);
                }
            }
            for (i, a, b) in &self.poses {
                if let Some(pose) = list.get_mut(*i).and_then(|o| o.pose.as_mut()) {
                    pose.time = mix(*a, *b, t);
                }
            }
            for (i, a, b) in &self.billboards {
                if let Some(o) = list.get_mut(*i) {
                    o.transform.w_axis = a.lerp(*b, t).extend(1.0);
                }
            }
        }
        // L'image suivante repart d'ici.
        for (i, hubs, turns, ..) in &self.wheels {
            if let Some(w) = scene.wheels.iter_mut().find(|w| w.index == *i) {
                w.hub = hubs[0].between(&hubs[1], t);
                w.turn = mix_turn(turns, t);
            }
        }
        for (m, (a, b)) in scene.joint_palette.iter_mut().zip(&self.palette) {
            *m = mix_matrix(a, b, t);
        }
        for (w, (a, b)) in scene.morph_weights.iter_mut().zip(&self.morphs) {
            *w = mix(*a, *b, t);
        }
        // Un clignement ou un « p » dure moins de deux ticks : le mélange des poids le manquerait. Le
        // visage se calcule à l'instant même de l'image.
        let now = self.instants.0 + (self.instants.1 - self.instants.0) * f64::from(t);
        for face in scene.characters.iter().filter_map(|c| c.face.as_ref()) {
            face.write(now, &mut scene.morph_weights);
        }
        for (i, a, b) in &self.lights {
            if let Some(light) = scene.point_lights.get_mut(*i) {
                light.position = a.0.lerp(b.0, t);
                light.shape.axis = a.1.lerp(b.1, t).normalize_or(b.1);
            }
        }
        for (i, a, b, from, to) in &self.agents {
            if let Some(agent) = agents.get_mut(*i) {
                agent.transform = a.between(b, t);
                agent.time = mix(*from, *to, t);
            }
        }
        for ((_, camera), (a, b)) in views.iter_mut().zip(&self.cameras) {
            *camera = mix_camera(a, b, t);
        }
    }
}

/// Places de `0..count` qui remplissent `test`, dans l'ordre, lues sur tous les cœurs.
fn moving_places(count: usize, test: impl Fn(usize) -> bool + Sync) -> Vec<u32> {
    const PART: usize = 4096;
    let parts: Vec<usize> = (0..count).step_by(PART).collect();
    se_core::par_map(&parts, 1, |_, &start| {
        let places = start..(start + PART).min(count);
        places
            .filter(|&i| test(i))
            .map(|i| i as u32)
            .collect::<Vec<_>>()
    })
    .concat()
}

/// D'où vient chaque objet de la liste `b` dans la liste `a` : la même entité, et le même rang
/// parmi ses pièces. Une table ne sert que pour les entités qui n'ont plus leur place.
struct Origins {
    /// Objets semblables au début, puis place où commence la fin semblable de `b`.
    start: usize,
    end: usize,
    /// Places de `a` moins places de `b`, à la fin.
    shift: isize,
    /// Places de `b` à chercher dans la table (un bit par place, à partir de `start`).
    listed: Vec<u64>,
    table: HashMap<usize, usize>,
}

impl Origins {
    fn new(a: &[Entity], b: &[Entity]) -> Self {
        let hole = crate::model_cache::HOLE;
        let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let (rest_a, rest_b) = (&a[start..], &b[start..]);
        let same = (rest_a.iter().rev().zip(rest_b.iter().rev()))
            .take_while(|(x, y)| x == y)
            .count();
        let (end_a, end_b) = (a.len() - same, b.len() - same);
        let mut origins = Self {
            start,
            end: end_b,
            shift: end_a as isize - end_b as isize,
            listed: Vec::new(),
            table: HashMap::new(),
        };
        // Entités qui ont changé de place au milieu. Les autres y gardent la même des deux côtés.
        let (middle_a, middle_b) = (&a[start..end_a], &b[start..end_b]);
        let common = middle_a.len().min(middle_b.len());
        let mut moved: HashSet<Entity> = HashSet::new();
        for (x, y) in middle_a.iter().zip(middle_b).filter(|(x, y)| x != y) {
            moved.extend([*x, *y]);
        }
        moved.extend(&middle_a[common..]);
        moved.extend(&middle_b[common..]);
        if moved.is_empty() {
            return origins;
        }
        // Une entité a plusieurs pièces : si leur nombre change au milieu, leurs rangs changent
        // aussi à la fin. Toutes les pièces des entités déplacées passent donc par la table.
        let bit = |e: &Entity| 1_u64 << (e.index_u32() % 64);
        let bits = moved.iter().fold(0, |bits, e| bits | bit(e));
        let ranked = |list: &[Entity]| {
            let mut seen: HashMap<Entity, u32> = HashMap::new();
            let mut ranks = Vec::new();
            for (i, e) in list.iter().enumerate() {
                if bits & bit(e) != 0 && moved.contains(e) {
                    let rank = seen.entry(*e).or_default();
                    ranks.push(((*e, *rank), start + i));
                    *rank += 1;
                }
            }
            ranks
        };
        let before: HashMap<(Entity, u32), usize> = (ranked(rest_a).into_iter())
            .filter(|((e, _), _)| *e != hole)
            .collect();
        origins.listed = vec![0; rest_b.len().div_ceil(64)];
        for (key, i) in ranked(rest_b) {
            origins.listed[(i - start) / 64] |= 1 << ((i - start) % 64);
            if let Some(from) = before.get(&key) {
                origins.table.insert(i, *from);
            }
        }
        origins
    }

    fn of(&self, i: usize) -> Option<usize> {
        let Some(place) = i.checked_sub(self.start) else {
            return Some(i);
        };
        let listed = self.listed.get(place / 64);
        if listed.is_some_and(|bits| bits & (1 << (place % 64)) != 0) {
            self.table.get(&i).copied()
        } else if i >= self.end {
            i.checked_add_signed(self.shift)
        } else {
            Some(i)
        }
    }
}

/// Position et direction d'une lampe.
type Beam = (Vec3, Vec3);

/// Lampes de `b` et d'où elles partent dans `a`, décalées de `shift`. Celles des voitures se
/// suivent par voiture : les plus proches changent sans cesse. Les autres, dans leur ordre.
fn lamps_between(a: &Scene3d, b: &Scene3d, shift: Vec3) -> Vec<(usize, Beam, Beam)> {
    let pair = |i: usize, j: usize| {
        let (x, y) = (a.point_lights.get(i)?, b.point_lights.get(j)?);
        let from = (x.position + shift, x.shape.axis);
        Some((j, from, (y.position, y.shape.axis)))
    };
    let mut before: HashMap<(Entity, u8), usize> = HashMap::new();
    before.extend(a.car_lamps.iter().map(|(i, car, rank)| ((*car, *rank), *i)));
    let cars = b
        .car_lamps
        .iter()
        .filter_map(|(j, car, rank)| pair(*before.get(&(*car, *rank))?, *j));
    let others = |scene: &Scene3d| -> Vec<usize> {
        let ours: Vec<usize> = scene.car_lamps.iter().map(|l| l.0).collect();
        (0..scene.point_lights.len())
            .filter(|i| !ours.contains(i))
            .collect()
    };
    let (x, y) = (others(a), others(b));
    let fixed = if x.len() == y.len() { x } else { Vec::new() };
    let fixed = fixed.into_iter().zip(y).filter_map(|(i, j)| pair(i, j));
    cars.chain(fixed).collect()
}

/// Fait partir le bloc `y` de `pairs` des valeurs du bloc `x` de `from` (os, blend shapes d'un
/// même objet), s'ils ont la même taille. Un bloc : `[début, nombre]`.
fn start_from<T: Copy>(pairs: &mut [(T, T)], from: &[T], x: Option<[u32; 2]>, y: Option<[u32; 2]>) {
    let (Some([x, n]), Some([y, m])) = (x, y) else {
        return;
    };
    let range = |start: u32| start as usize..(start + n) as usize;
    if n == m
        && let (Some(from), Some(to)) = (from.get(range(x)), pairs.get_mut(range(y)))
    {
        for (value, (start, _)) in from.iter().zip(to) {
            *start = *value;
        }
    }
}

fn pairs<T: Copy>(a: &[T], b: &[T]) -> Vec<(T, T)> {
    a.iter().copied().zip(b.iter().copied()).collect()
}

fn wheels_of(scene: &Scene3d) -> HashMap<usize, &Rolling> {
    scene.wheels.iter().map(|w| (w.index, w)).collect()
}

/// De la roue `a` à la roue `b`, dont l'objet garde sa place dans la liste.
fn turn_between(a: &Rolling, b: &Rolling, moved: impl Fn(&Mat4) -> Mat4) -> Turned {
    let hubs = [Placement::new(&moved(&a.hub)), Placement::new(&b.hub)];
    (b.index, hubs, [a.turn, b.turn], b.seat, b.axis)
}

/// Le tour d'une roue ne prend pas le plus court chemin : elle peut en faire plus d'un entre
/// deux images.
fn mix_turn([a, b]: &[f64; 2], t: f32) -> f64 {
    a + (b - a) * f64::from(t)
}

/// Rotation par le plus court chemin.
fn mix_angle(a: f32, b: f32, t: f32) -> f32 {
    let turn = std::f32::consts::TAU;
    a + ((b - a + turn * 0.5).rem_euclid(turn) - turn * 0.5) * t
}

/// Taille interpolée, sauf quand l'image se retourne (taille négative) : pas de passage à 0.
fn mix_size(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    if a.signum() == b.signum() {
        a.lerp(b, t)
    } else {
        a
    }
}

fn same_images(a: &[Sprite], b: &[Sprite]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.texture == y.texture)
}

/// Sprites entre deux listes ; `a` seul si elles n'ont pas les mêmes images.
pub(crate) fn mix_sprites(a: &[Sprite], b: &[Sprite], t: f32) -> Vec<Sprite> {
    if !same_images(a, b) {
        return a.to_vec();
    }
    a.iter()
        .zip(b)
        .map(|(x, y)| Sprite {
            position: x.position.lerp(y.position, t),
            size: mix_size(x.size, y.size, t),
            rotation: mix_angle(x.rotation, y.rotation, t),
            ..*x
        })
        .collect()
}

/// Sprite 2D éclairé entre deux états.
pub(crate) fn mix_sprite2d(a: &Sprite2d, b: &Sprite2d, t: f32) -> Sprite2d {
    if a.texture != b.texture {
        return *a;
    }
    Sprite2d {
        position: a.position.lerp(b.position, t),
        size: mix_size(a.size, b.size, t),
        rotation: mix_angle(a.rotation, b.rotation, t),
        ..*a
    }
}

/// Caméra 2D entre deux états.
pub(crate) fn mix_camera2d(a: &Camera2d, b: &Camera2d, t: f32) -> Camera2d {
    Camera2d::new(
        a.position.lerp(b.position, t),
        mix(a.view_height, b.view_height, t),
    )
}

/// Interface posée pour la caméra `from`, replacée pour la caméra `to` : elle ne bouge pas à
/// l'écran quand la caméra avance.
pub(crate) fn follow_camera(ui: &[Sprite], from: &Camera2d, to: &Camera2d) -> Vec<Sprite> {
    let zoom = to.view_height / from.view_height.max(1e-6);
    ui.iter()
        .map(|s| Sprite {
            position: to.position + (s.position - from.position) * zoom,
            size: s.size * zoom,
            arc: s.arc.map(|a| se_render::SpriteArc {
                width: a.width * zoom,
                ..a
            }),
            ..*s
        })
        .collect()
}

/// Image 2D montrée : contenu, caméra et caméras des joueurs en écran partagé.
pub struct View2dState<T> {
    /// Sprites ou contenu éclairé.
    pub content: T,
    /// Caméra (sans écran partagé).
    pub camera: Camera2d,
    /// Vues des joueurs ; vide : une seule vue.
    pub views: Vec<(ActiveView, Camera2d)>,
}

impl<T> View2dState<T> {
    fn cameras(&self, next: Option<&Self>, t: f32) -> (Camera2d, Vec<Camera2d>) {
        let Some(next) = next else {
            return (self.camera, self.views.iter().map(|v| v.1).collect());
        };
        let views = self
            .views
            .iter()
            .enumerate()
            .map(|(i, (_, camera))| match next.views.get(i) {
                Some((_, to)) => mix_camera2d(camera, to, t),
                None => *camera,
            })
            .collect();
        (mix_camera2d(&self.camera, &next.camera, t), views)
    }

    fn rects(&self) -> Vec<se_render::ViewRect> {
        self.views.iter().map(|(v, _)| v.rect).collect()
    }
}

/// Contenu d'une image montrée.
pub enum Picture {
    /// Scène 3D.
    Scene3d(Box<WindowFrame>),
    /// Sprites, et l'interface posée pour la caméra de l'image.
    Sprites {
        /// Image montrée.
        now: View2dState<Vec<Sprite>>,
        /// Interface.
        ui: Vec<Sprite>,
        /// État suivant.
        next: Option<View2dState<Vec<Sprite>>>,
    },
    /// Scène 2D éclairée.
    Lit {
        /// Image montrée.
        now: View2dState<World2d>,
        /// État suivant.
        next: Option<View2dState<World2d>>,
    },
}

/// Dernière image montrée dans la fenêtre, à redessiner pendant un tick.
pub struct Shown {
    /// Contenu.
    pub picture: Picture,
    /// Position montrée, en ticks (voir [`crate::render_thread::DisplayClock`]) ; en secondes
    /// dans un jeu en réseau.
    pub at: f64,
    /// Position de l'état suivant, s'il a été lu.
    pub goal: Option<f64>,
    /// Interface dessinée par-dessus la 3D, la 2D éclairée et les vues.
    pub overlay: Option<(Camera2d, Vec<Sprite>)>,
}

impl Shown {
    /// Rend l'image avant de lire la suivante : sa liste de modèles 3D resservira.
    pub fn recycle(self, models: &mut crate::view3d::SceneModels) {
        if let Picture::Scene3d(frame) = self.picture {
            frame.recycle(models);
        }
    }

    /// Comme [`Self::recycle`], en gardant l'image à l'écran.
    pub(crate) fn lend_copy(&self, models: &mut crate::view3d::SceneModels) {
        if let Picture::Scene3d(frame) = &self.picture {
            frame.lend_copy(models);
        }
    }

    /// Phase 122, jeu en réseau : `picture` est le nouvel état du monde, à la position `goal`.
    /// L'affichage y va depuis la position `drawn`, où l'image a été dessinée en dernier.
    ///
    /// Renvoie l'image qui était à l'écran : sa liste d'objets peut resservir.
    pub fn advance(
        &mut self,
        picture: Picture,
        overlay: Option<(Camera2d, Vec<Sprite>)>,
        drawn: f64,
        goal: f64,
    ) -> Picture {
        let t = self.progress(drawn);
        let picture = match (&self.picture, picture) {
            (Picture::Scene3d(old), Picture::Scene3d(mut new)) => {
                new.follow(old);
                Picture::Scene3d(new)
            }
            (
                Picture::Sprites { now, next, .. },
                Picture::Sprites {
                    now: new, mut ui, ..
                },
            ) if now.views.len() == new.views.len() => {
                let next = next.as_ref();
                let (camera, cameras) = now.cameras(next, t);
                let content = next.map_or_else(
                    || now.content.clone(),
                    |next| mix_sprites(&now.content, &next.content, t),
                );
                let views = now.views.iter().zip(cameras);
                let mut from = View2dState {
                    content,
                    camera,
                    views: views.map(|((v, _), camera)| (*v, camera)).collect(),
                };
                if !same_images(&from.content, &new.content) {
                    // Un sprite de plus ou de moins : le nouvel état, tout de suite.
                    from.content.clone_from(&new.content);
                }
                ui = follow_camera(&ui, &new.camera, &from.camera);
                Picture::Sprites {
                    now: from,
                    ui,
                    next: Some(new),
                }
            }
            (_, picture) => picture,
        };
        self.overlay = overlay;
        self.at = drawn;
        self.goal = Some(goal);
        std::mem::replace(&mut self.picture, picture)
    }

    /// Avancement (0 à 1) vers l'état suivant à la position `at`.
    fn progress(&self, at: f64) -> f32 {
        match self.goal {
            Some(goal) if goal > self.at => {
                ((at - self.at) / (goal - self.at)).clamp(0.0, 1.0) as f32
            }
            _ => 0.0,
        }
    }

    /// À la position `at`, l'image serait-elle différente de celle déjà dessinée en `drawn` ?
    /// Non quand l'état suivant est atteint, ou pas encore reçu : la redessiner retarderait
    /// la prochaine sans rien montrer de neuf.
    #[must_use]
    pub fn moves(&self, drawn: f64, at: f64) -> bool {
        self.progress(at) > self.progress(drawn)
    }

    /// Dessine et présente l'image à la position `at` ; `dt` : secondes depuis la précédente.
    ///
    /// # Errors
    /// Erreur GPU.
    pub fn draw(
        &mut self,
        renderer: &mut WindowRenderer,
        lit: Option<&mut Renderer2d>,
        at: f64,
        dt: f32,
    ) -> Result<FrameStatus, RenderError> {
        let t = self.progress(at);
        if let Some((camera, sprites)) = &self.overlay {
            renderer.set_overlay(*camera, sprites.clone());
        }
        match &mut self.picture {
            Picture::Scene3d(frame) => frame.draw_toward(renderer, t, dt),
            Picture::Sprites { now, ui, next } => {
                let mut sprites = match next {
                    Some(next) => mix_sprites(&now.content, &next.content, t),
                    None => now.content.clone(),
                };
                let (camera, cameras) = now.cameras(next.as_ref(), t);
                if cameras.is_empty() {
                    sprites.extend(follow_camera(ui, &now.camera, &camera));
                    return renderer.render(&camera, &sprites);
                }
                renderer.render_split(&now.rects(), &mut |view| {
                    crate::split_view::draw_sprites(&cameras[view.index], &sprites, view)
                })
            }
            Picture::Lit { now, next } => {
                let Some(r2d) = lit else {
                    return Ok(FrameStatus::Skipped);
                };
                let content = match next {
                    Some(next) => now.content.between(&next.content, t),
                    None => now.content.clone(),
                };
                let (camera, cameras) = now.cameras(next.as_ref(), t);
                if !cameras.is_empty() {
                    return renderer.render_split(&now.rects(), &mut |view| {
                        content.draw_view(r2d, &cameras[view.index], view)
                    });
                }
                draw_lit(renderer, r2d, &content, &camera)
            }
        }
    }
}

/// Dessine une scène 2D éclairée dans toute la fenêtre.
///
/// # Errors
/// Voir [`Renderer2d::draw`].
pub fn draw_lit(
    renderer: &mut WindowRenderer,
    r2d: &mut Renderer2d,
    content: &World2d,
    camera: &Camera2d,
) -> Result<FrameStatus, RenderError> {
    let (w, h) = renderer.size();
    let sprites = content.sprites(camera, w.max(1) as f32 / h.max(1) as f32);
    let frame = content.frame(camera, &sprites, [0.05, 0.05, 0.08, 1.0]);
    renderer
        .render_custom(&mut |gpu, encoder, view, size| r2d.draw(gpu, encoder, view, size, &frame))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use se_render::TextureId;

    /// Rien de neuf avant le premier état suivant, ni une fois qu'il est atteint.
    #[test]
    fn an_image_is_never_shown_twice() {
        let sprites = || Picture::Sprites {
            now: View2dState {
                content: Vec::new(),
                camera: Camera2d::new(glam::Vec2::ZERO, 10.0),
                views: Vec::new(),
            },
            ui: Vec::new(),
            next: None,
        };
        let mut shown = Shown {
            picture: sprites(),
            at: 1.0,
            goal: None,
            overlay: None,
        };
        assert!(!shown.moves(1.0, 1.5));
        shown.advance(sprites(), None, 1.0, 2.0);
        assert!(shown.moves(1.0, 1.5));
        assert!(shown.moves(1.5, 2.5));
        assert!(!shown.moves(2.0, 2.5));
    }

    #[test]
    fn a_turning_object_keeps_its_size() {
        let a = Placement::new(&Mat4::IDENTITY);
        let b = Placement::new(&(Mat4::from_translation(Vec3::X) * Mat4::from_rotation_y(2.0)));
        let m = a.between(&b, 0.5);
        assert!((m.x_axis.length() - 1.0).abs() < 1e-5);
        assert!((m.w_axis.x - 0.5).abs() < 1e-5);
    }

    /// Une image intermédiaire est celle que le monde ECS aurait donnée au même instant.
    #[test]
    fn a_blended_scene_matches_the_world_at_that_time() {
        use se_core::PreviousTransform3d;
        use se_ecs::world::World;
        use se_ecs::{ComponentRegistry, Model3d, Transform3d};

        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let pose = |x: f32, turn: f32| Transform3d {
            rotation: Vec3::new(0.0, turn, 0.0),
            ..Transform3d::from_xyz(x, 1.0, 0.0)
        };
        world.spawn(Model3d::new("a.glb"));
        world.spawn((
            Model3d::new("a.glb"),
            pose(4.0, 30.0),
            PreviousTransform3d(pose(1.0, 0.0)),
        ));
        world.spawn((
            se_ecs::Camera3d::default(),
            pose(8.0, 10.0),
            PreviousTransform3d(pose(6.0, 0.0)),
        ));
        let mut models = crate::view3d::SceneModels::new("/assets");
        let mut at = |alpha: f32| {
            let mut load = |_: &std::path::Path| -> Result<se_render::ModelId, std::io::Error> {
                Ok(se_render::ModelId(3))
            };
            crate::view3d::collect_3d(&mut world, &registry, alpha, &mut models, &mut load).unwrap()
        };
        let (mut shown, next, wanted) = (at(0.2), at(1.0), at(0.6));
        let cameras = [shown.camera.unwrap()];
        let blend = Blend3d::new(
            (
                &shown,
                (&shown.instances, shown.instances.len()),
                &[],
                &cameras,
            ),
            (&next, &[]),
        )
        .unwrap();
        assert_eq!(blend.objects.len(), 1, "un seul objet bouge");
        let mut views = vec![(se_render::ViewRect::FULL, cameras[0])];
        let mut instances = vec![shown.instances.clone()];
        blend.apply(0.5, &mut shown, &mut [], &mut views, &mut instances);
        for (got, want) in instances[0].iter().zip(&wanted.instances) {
            assert!(got.transform.abs_diff_eq(want.transform, 1e-3), "{got:?}");
        }
        blend.put_back(&mut instances[0]);
        assert_eq!(instances[0], shown.instances, "remise en place exacte");
        let camera = wanted.camera.unwrap();
        assert!(views[0].1.position.abs_diff_eq(camera.position, 1e-3));
        assert!(views[0].1.target.abs_diff_eq(camera.target, 1e-2));

        // Un objet de plus : l'image garde son état au lieu de mélanger des objets différents.
        world.spawn(Model3d::new("a.glb"));
        let mut load = |_: &std::path::Path| -> Result<se_render::ModelId, std::io::Error> {
            Ok(se_render::ModelId(3))
        };
        let more =
            crate::view3d::collect_3d(&mut world, &registry, 1.0, &mut models, &mut load).unwrap();
        assert!(
            Blend3d::new(
                (
                    &shown,
                    (&shown.instances, shown.instances.len()),
                    &[],
                    &cameras
                ),
                (&more, &[])
            )
            .is_none()
        );
    }

    /// Jeu en réseau : la liste d'objets change d'un état à l'autre ; chacun repart de l'endroit
    /// où il a été montré, un nouveau apparaît à sa place.
    #[test]
    fn a_new_object_does_not_stop_the_others() {
        use se_ecs::world::World;
        use se_ecs::{ComponentRegistry, Model3d, Transform3d};

        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let gone = world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(9.0, 0.0, 0.0)));
        let gone = gone.id();
        let car = world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(1.0, 0.0, 0.0)));
        let car = car.id();
        let mut models = crate::view3d::SceneModels::new("/assets");
        let mut read = |world: &mut World| {
            let mut load = |_: &std::path::Path| -> Result<se_render::ModelId, std::io::Error> {
                Ok(se_render::ModelId(3))
            };
            crate::view3d::collect_3d(world, &registry, 1.0, &mut models, &mut load).unwrap()
        };
        let shown = read(&mut world);
        world.despawn(gone);
        world
            .entity_mut(car)
            .insert(Transform3d::from_xyz(3.0, 0.0, 0.0));
        world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(5.0, 0.0, 0.0)));
        let mut next = read(&mut world);
        // La voiture a été dessinée en x = 2 (image intermédiaire).
        let mut drawn = vec![shown.instances.clone()];
        for k in 0..drawn[0].len() {
            let o = &mut drawn[0][k];
            if o.transform.w_axis.x < 5.0 {
                o.transform.w_axis.x = 2.0;
            }
        }
        let blend = Blend3d::following(
            (&shown, &drawn, &[], &[]),
            (&next, (&next.instances, next.instances.len()), &[], &[]),
        );
        let mut instances = vec![next.instances.clone()];
        let mut place = |t: f32| {
            blend.apply(t, &mut next, &mut [], &mut [], &mut instances);
            let mut x: Vec<f32> = instances[0].iter().map(|o| o.transform.w_axis.x).collect();
            x.sort_by(f32::total_cmp);
            x
        };
        assert_eq!(place(0.0), [2.0, 5.0]);
        assert_eq!(place(0.5), [2.5, 5.0]);
        assert_eq!(place(1.0), [3.0, 5.0]);
    }

    /// Suivre les objets d'une liste à l'autre donne la même chose qu'une table complète.
    #[test]
    fn origins_are_those_of_a_full_table() {
        let mut seed = 3_u32;
        let mut draw = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        let entity = |k: usize| Entity::from_raw_u32(k as u32).unwrap();
        for _ in 0..500 {
            let mut a: Vec<Entity> = (0..20).map(|k| entity(k / (1 + k % 3))).collect();
            let mut b = a.clone();
            for _ in 0..draw(5) {
                let list = if draw(2) == 0 { &mut a } else { &mut b };
                let at = draw(list.len());
                match draw(3) {
                    0 => list.insert(at, entity(draw(25))),
                    1 => drop(list.remove(at)),
                    _ => list[at] = entity(draw(25)),
                }
            }
            let origins = Origins::new(&a, &b);
            for i in 0..b.len() {
                let rank = b[..i].iter().filter(|e| **e == b[i]).count();
                let same = (0..a.len()).filter(|k| a[*k] == b[i]);
                assert_eq!(origins.of(i), same.into_iter().nth(rank), "{a:?} {b:?} {i}");
            }
        }
    }

    #[test]
    fn sprites_move_turn_and_the_interface_stays() {
        let sprite = |x: f32, r: f32| Sprite {
            rotation: r,
            ..Sprite::new(TextureId(1), Vec2::new(x, 0.0), Vec2::ONE)
        };
        let mid = mix_sprites(&[sprite(0.0, 3.0)], &[sprite(2.0, -3.0)], 0.5);
        assert_eq!(mid[0].position.x, 1.0);
        // De 3 à −3 rad par le plus court : à travers π, pas à travers 0.
        assert!(mid[0].rotation.abs() > 3.0, "{}", mid[0].rotation);
        // Liste différente : image inchangée.
        let kept = mix_sprites(&[sprite(5.0, 0.0)], &[], 0.5);
        assert_eq!(kept[0].position.x, 5.0);

        let (from, to) = (
            Camera2d::new(Vec2::ZERO, 10.0),
            Camera2d::new(Vec2::new(4.0, 0.0), 20.0),
        );
        let moved = follow_camera(&[sprite(1.0, 0.0)], &from, &to);
        assert_eq!(moved[0].position, Vec2::new(6.0, 0.0));
        assert_eq!(moved[0].size, Vec2::splat(2.0));
    }
}
