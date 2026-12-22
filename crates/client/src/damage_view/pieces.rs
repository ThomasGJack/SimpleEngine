//! Pièces d'une voiture prêtes à dessiner : le modèle découpé d'après les noms de ses objets.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use se_render::{MeshData, ModelData, Skeleton, Vertex3d};
use se_vehicle::damage::details::detail;
use se_vehicle::damage::parts::{named, usual_place};
use se_vehicle::damage::{Axle, Detail, Lamp, Named, Role};

use super::lamps::Sockets;

/// Ce que devient une pièce dans l'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Slot {
    /// Tout ce qui suit la caisse.
    Body,
    /// Vitres de la caisse, dessinées en verre de près.
    Glass,
    /// Roue, qui tourne et braque.
    Wheel(usize),
    /// Étrier ou moyeu, qui braque.
    Hub(usize),
    /// Volant ou aiguille.
    Turning(Detail),
    /// Écran ou feu, plus ou moins allumé.
    Glowing(Detail),
}

struct Piece {
    role: Role,
    hub: Option<usize>,
    detail: Option<Detail>,
    mesh: MeshData,
}

/// Roue d'un modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wheel {
    pub(super) center: Vec3,
    pub(super) radius: f32,
}

/// Modèle d'une voiture, découpé.
pub(super) struct CarModel {
    pieces: Vec<Piece>,
    /// Matériaux et images du fichier.
    data: ModelData,
    glass: Vec<bool>,
    pub(super) wheels: [Option<Wheel>; 4],
    /// Axes du volant et des aiguilles.
    pub(super) axles: BTreeMap<Detail, Axle>,
    /// D'où part la lumière des feux.
    pub(super) sockets: Sockets,
    /// Le modèle a des surfaces lumineuses à part.
    pub(super) lamps: bool,
}

fn bounds(vertices: &[Vertex3d]) -> Option<(Vec3, Vec3)> {
    vertices
        .iter()
        .map(|v| Vec3::from(v.position))
        .fold(None, |b: Option<(Vec3, Vec3)>, p| match b {
            Some((l, h)) => Some((l.min(p), h.max(p))),
            None => Some((p, p)),
        })
}

/// Points d'où part la lumière : les feux du modèle, sinon leur place habituelle.
fn sockets(pieces: &[Piece], (low, high): (Vec3, Vec3)) -> Sockets {
    let middle = (low.x + high.x) * 0.5;
    let find = |left: bool, wanted: &dyn Fn(&Piece) -> bool| {
        pieces
            .iter()
            .filter(|p| wanted(p))
            .filter_map(|p| bounds(&p.mesh.vertices))
            .filter(|(l, h)| ((l.x + h.x) * 0.5 < middle) == left)
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    };
    let place = |role: Role, main: Lamp, ahead: bool| {
        let left = matches!(role, Role::HeadlightL | Role::TaillightL);
        let (l, h) = find(left, &|p| p.detail == Some(Detail::Lamp(main)))
            .or_else(|| find(left, &|p| p.role == role))
            .unwrap_or_else(|| {
                let usual = usual_place(role, low, high);
                (usual.low, usual.high)
            });
        let c = (l + h) * 0.5;
        // Juste devant la surface, pour que la tôle ne fasse pas d'ombre à sa propre lampe.
        let z = if ahead { l.z - 0.06 } else { h.z + 0.2 };
        Vec3::new(c.x, c.y, z)
    };
    Sockets {
        front: [Role::HeadlightL, Role::HeadlightR].map(|r| place(r, Lamp::Low, true)),
        rear: [Role::TaillightL, Role::TaillightR].map(|r| place(r, Lamp::Tail, false)),
    }
}

/// Sépare un maillage en morceaux qui ne se touchent pas, puis les regroupe par pièce.
fn split(mesh: &MeshData, which: impl Fn(Vec3) -> Role) -> Vec<(Role, MeshData)> {
    // Les sommets sont doublés aux arêtes vives : on relie par la place.
    let mut same: HashMap<[u32; 3], u32> = HashMap::new();
    let mut root: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    fn find(root: &mut [u32], mut i: u32) -> u32 {
        while root[i as usize] != i {
            root[i as usize] = root[root[i as usize] as usize];
            i = root[i as usize];
        }
        i
    }
    for (i, v) in (0u32..).zip(&mesh.vertices) {
        let key = v.position.map(|c| (c + 0.0).to_bits());
        let first = *same.entry(key).or_insert(i);
        root[i as usize] = first;
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let a = find(&mut root, t[0]);
        for &i in &t[1..] {
            let b = find(&mut root, i);
            root[b as usize] = a;
        }
    }
    let mut boxes: HashMap<u32, (Vec3, Vec3)> = HashMap::new();
    for (i, v) in (0u32..).zip(&mesh.vertices) {
        let p = Vec3::from(v.position);
        let b = boxes.entry(find(&mut root, i)).or_insert((p, p));
        *b = (b.0.min(p), b.1.max(p));
    }
    let mut parts: Vec<(Role, MeshData, HashMap<u32, u32>)> = Vec::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let (low, high) = boxes[&find(&mut root, t[0])];
        let role = which((low + high) * 0.5);
        let k = parts.iter().position(|p| p.0 == role).unwrap_or_else(|| {
            let empty = MeshData {
                vertices: Vec::new(),
                indices: Vec::new(),
                skin: Vec::new(),
                morph_targets: Vec::new(),
                name: mesh.name.clone(),
                material: mesh.material,
            };
            parts.push((role, empty, HashMap::new()));
            parts.len() - 1
        });
        let (_, out, seen) = &mut parts[k];
        for i in t {
            let new = *seen.entry(*i).or_insert_with(|| {
                out.vertices.push(mesh.vertices[*i as usize]);
                out.vertices.len() as u32 - 1
            });
            out.indices.push(new);
        }
    }
    parts.into_iter().map(|(role, m, _)| (role, m)).collect()
}

impl CarModel {
    /// Découpe `data` ; `None` s'il n'a pas de roue nommée ou s'il est animé (squelette, tissu).
    /// `axles` : axes lus dans le fichier, complétés d'après la forme des objets.
    pub(super) fn new(mut data: ModelData, mut axles: BTreeMap<Detail, Axle>) -> Option<Self> {
        let animated = |m: &MeshData| !m.skin.is_empty() || !m.morph_targets.is_empty();
        if data.meshes.iter().any(animated) {
            return None;
        }
        let (low, high) = data.bounds()?;
        let mut pieces = Vec::new();
        for mesh in std::mem::take(&mut data.meshes) {
            let sound = mesh
                .indices
                .iter()
                .all(|i| (*i as usize) < mesh.vertices.len());
            let (Some((l, h)), true) = (bounds(&mesh.vertices), sound) else {
                continue;
            };
            let detail = detail(&mesh.name);
            if let Some(detail) = detail.filter(|d| d.turns()) {
                axles.entry(detail).or_insert_with(|| Axle::of_box(l, h));
            }
            let mut push = |role, hub, mesh: MeshData| {
                pieces.push(Piece {
                    role,
                    hub,
                    detail,
                    mesh,
                });
            };
            match named(&mesh.name) {
                None => push(Role::Body, None, mesh),
                Some(Named::One(role)) => push(role, None, mesh),
                Some(Named::Hub(i)) => push(Role::Body, Some(i), mesh),
                Some(Named::Several(group)) => {
                    if (h - l).x < 0.45 * (high - low).x {
                        push(group.at((l + h) * 0.5, (low, high)), None, mesh);
                    } else {
                        for (role, part) in split(&mesh, |at| group.at(at, (low, high))) {
                            push(role, None, part);
                        }
                    }
                }
            }
        }
        let wheels = Role::WHEELS.map(|role| {
            let own = pieces.iter().filter(|p| p.hub.is_none() && p.role == role);
            let (low, high) = own
                .filter_map(|p| bounds(&p.mesh.vertices))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
            Some(Wheel {
                center: (low + high) * 0.5,
                radius: ((high.y - low.y) * 0.5).max(0.05),
            })
        });
        if wheels.iter().all(Option::is_none) {
            return None;
        }
        let glass = data
            .materials
            .iter()
            .map(|m| m.base_color[3] < 0.95)
            .collect();
        let lamps = pieces
            .iter()
            .any(|p| matches!(p.detail, Some(Detail::Lamp(_))));
        Some(Self {
            sockets: sockets(&pieces, (low, high)),
            pieces,
            data,
            glass,
            wheels,
            axles,
            lamps,
        })
    }

    /// Couleur du verre, s'il y en a : part de lumière qui traverse une vitre.
    pub(super) fn glass_color(&self) -> Option<[f32; 4]> {
        let used = |i: usize| self.pieces.iter().any(|p| p.mesh.material == i);
        let i = self
            .glass
            .iter()
            .enumerate()
            .position(|(i, g)| *g && used(i))?;
        let [r, g, b, a] = self.data.materials[i].base_color;
        // Une vitre teintée garde la nuance de sa couleur ; une face laisse √couleur.
        let through = (1.0 - a).clamp(0.05, 0.98);
        let most = r.max(g).max(b).max(1e-3);
        let shade = |c: f32| (through * (0.6 + 0.4 * c / most)).powi(2);
        Some([shade(r), shade(g), shade(b), 1.0])
    }

    fn slot(&self, p: &Piece) -> Slot {
        if let Some(i) = p.hub {
            return Slot::Hub(i);
        }
        if let Some(i) = p.role.wheel() {
            return Slot::Wheel(i);
        }
        match p.detail {
            Some(d) if d.turns() => return Slot::Turning(d),
            Some(d) => return Slot::Glowing(d),
            None => {}
        }
        let clear = self.glass.get(p.mesh.material).copied().unwrap_or(false);
        if clear { Slot::Glass } else { Slot::Body }
    }

    /// Voiture intacte : caisse, verre, roues, étriers. La première forme porte les images.
    pub(super) fn whole(&self) -> Vec<(Slot, ModelData)> {
        let mut out: Vec<(Slot, Vec<MeshData>)> = vec![(Slot::Body, Vec::new())];
        for p in &self.pieces {
            add(&mut out, self.slot(p), p.mesh.clone());
        }
        (0..)
            .zip(out)
            .map(|(i, (slot, meshes))| (slot, self.model(meshes, i == 0)))
            .collect()
    }

    fn model(&self, meshes: Vec<MeshData>, images: bool) -> ModelData {
        ModelData {
            origin: self.data.origin.clone(),
            meshes,
            materials: self.data.materials.clone(),
            images: if images {
                self.data.images.clone()
            } else {
                Vec::new()
            },
            skeleton: Skeleton::default(),
        }
    }
}

fn add(list: &mut Vec<(Slot, Vec<MeshData>)>, slot: Slot, mesh: MeshData) {
    match list.iter_mut().find(|(s, _)| *s == slot) {
        Some((_, meshes)) => {
            // Un maillage par matériau : autant d'appels de dessin en moins.
            match meshes.iter_mut().find(|m| m.material == mesh.material) {
                Some(m) => {
                    let first = m.vertices.len() as u32;
                    m.vertices.extend(mesh.vertices);
                    m.indices.extend(mesh.indices.iter().map(|i| i + first));
                }
                None => meshes.push(mesh),
            }
        }
        None => list.push((slot, vec![mesh])),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use se_render::MaterialData;

    use super::*;

    fn slab(name: &str, low: Vec3, high: Vec3, material: usize) -> MeshData {
        let mut mesh = ModelData::builtin("@cube").unwrap().meshes.remove(0);
        let (l, h) = bounds(&mesh.vertices).unwrap();
        for v in &mut mesh.vertices {
            let t = (Vec3::from(v.position) - l) / (h - l);
            v.position = (low + t * (high - low)).to_array();
        }
        mesh.name = name.to_owned();
        mesh.material = material;
        mesh
    }

    fn car() -> CarModel {
        let mut wheels = slab(
            "roues",
            Vec3::new(-0.9, 0.0, -1.6),
            Vec3::new(-0.7, 0.6, -1.0),
            0,
        );
        for (x, z) in [(1.6, 0.0), (0.0, 2.6), (1.6, 2.6)] {
            let one = slab(
                "roues",
                Vec3::new(-0.9 + x, 0.0, -1.6 + z),
                Vec3::new(-0.7 + x, 0.6, -1.0 + z),
                0,
            );
            let first = wheels.vertices.len() as u32;
            wheels.vertices.extend(one.vertices);
            wheels.indices.extend(one.indices.iter().map(|i| i + first));
        }
        let mut data = ModelData::builtin("@cube").unwrap();
        data.materials = vec![
            MaterialData::default(),
            MaterialData {
                base_color: [0.1, 0.1, 0.1, 0.4],
                ..MaterialData::default()
            },
        ];
        data.meshes = vec![
            slab(
                "body",
                Vec3::new(-0.9, 0.3, -2.0),
                Vec3::new(0.9, 0.9, 2.0),
                0,
            ),
            slab(
                "capot",
                Vec3::new(-0.8, 0.9, -1.9),
                Vec3::new(0.8, 0.95, -0.9),
                0,
            ),
            slab(
                "windshield",
                Vec3::new(-0.7, 0.9, -0.9),
                Vec3::new(0.7, 1.4, -0.8),
                1,
            ),
            slab(
                "phare_g",
                Vec3::new(-0.8, 0.6, -2.05),
                Vec3::new(-0.5, 0.8, -1.95),
                0,
            ),
            wheels,
        ];
        CarModel::new(data, BTreeMap::new()).unwrap()
    }

    #[test]
    fn four_wheels_in_one_object_become_four() {
        let car = car();
        for (i, wheel) in car.wheels.iter().enumerate() {
            let w = wheel.unwrap();
            assert!((w.radius - 0.3).abs() < 1e-4);
            assert_eq!(w.center.x > 0.0, i % 2 == 1);
            assert_eq!(w.center.z > 0.0, i > 1);
        }
        let slots: Vec<Slot> = car.whole().into_iter().map(|(s, _)| s).collect();
        assert_eq!(slots.len(), 6, "{slots:?}");
        assert!(slots.contains(&Slot::Glass));
    }

    #[test]
    fn lamps_and_needles_are_drawn_apart() {
        let mut data = car().data;
        let at = |x: f32, y: f32, z: f32, half: f32| {
            let c = Vec3::new(x, y, z);
            (c - Vec3::splat(half), c + Vec3::splat(half))
        };
        for (name, (low, high)) in [
            ("wheel_fl", at(-0.8, 0.3, -1.3, 0.3)),
            ("headlight_l.low", at(-0.6, 0.7, -2.0, 0.05)),
            ("headlight_r.low", at(0.6, 0.7, -2.0, 0.05)),
            ("taillight_l.brake", at(-0.6, 0.8, 2.0, 0.05)),
            ("interior.needle_speed_260", at(-0.4, 0.9, -0.5, 0.03)),
            ("body", at(0.0, 0.6, 0.0, 0.8)),
        ] {
            data.meshes.push(slab(name, low, high, 0));
        }
        let car = CarModel::new(data, BTreeMap::new()).unwrap();
        assert!(car.lamps);
        let slots: Vec<Slot> = car.whole().into_iter().map(|(s, _)| s).collect();
        // Les deux croisements s'allument ensemble : une seule forme.
        assert_eq!(slots.len(), 5, "{slots:?}");
        let front = car.sockets.front;
        assert!((front[0].x + 0.6).abs() < 1e-4 && (front[1].x - 0.6).abs() < 1e-4);
        assert!(front[0].z < -2.05);
        assert_eq!(car.axles.len(), 1);
    }

    #[test]
    fn a_model_without_wheels_stays_whole() {
        assert!(CarModel::new(ModelData::builtin("@cube").unwrap(), BTreeMap::new()).is_none());
    }
}
