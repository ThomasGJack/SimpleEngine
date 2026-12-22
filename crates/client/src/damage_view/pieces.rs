//! Pièces d'une voiture prêtes à dessiner : le modèle découpé d'après les noms de ses objets.

use std::collections::HashMap;

use glam::Vec3;
use se_render::{MeshData, ModelData, Skeleton, Vertex3d};
use se_vehicle::damage::parts::{Place, hinge, named};
use se_vehicle::damage::{Named, Role};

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
    /// Portière (avant gauche, avant droite, arrière gauche, arrière droite), avec son
    /// rétroviseur ; `glass` : sa vitre.
    Door { index: usize, glass: bool },
}

struct Piece {
    role: Role,
    hub: Option<usize>,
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
    /// Charnière et axe d'ouverture de chaque portière.
    pub(super) doors: [Option<(Vec3, Vec3)>; 4],
}

/// Portières, dans l'ordre des places.
const DOORS: [Role; 4] = [Role::DoorFl, Role::DoorFr, Role::DoorRl, Role::DoorRr];

fn bounds(vertices: &[Vertex3d]) -> Option<(Vec3, Vec3)> {
    vertices
        .iter()
        .map(|v| Vec3::from(v.position))
        .fold(None, |b: Option<(Vec3, Vec3)>, p| match b {
            Some((l, h)) => Some((l.min(p), h.max(p))),
            None => Some((p, p)),
        })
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
                detail: Vec::new(),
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
                out.detail.extend(mesh.detail.get(*i as usize));
                out.vertices.len() as u32 - 1
            });
            out.indices.push(new);
        }
    }
    parts.into_iter().map(|(role, m, _)| (role, m)).collect()
}

impl CarModel {
    /// Découpe `data` ; `None` s'il n'a pas de roue nommée ou s'il est animé (squelette, tissu).
    pub(super) fn new(mut data: ModelData) -> Option<Self> {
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
            let mut push = |role, hub, mesh: MeshData| {
                pieces.push(Piece { role, hub, mesh });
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
        let doors = DOORS.map(|role| {
            let own = pieces.iter().filter(|p| p.role == role);
            let (low, high) = own
                .filter_map(|p| bounds(&p.mesh.vertices))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
            let place = Place {
                low,
                high,
                pivot: None,
            };
            Some(hinge(role, &place))
        });
        let glass = data
            .materials
            .iter()
            .map(|m| m.base_color[3] < 0.95)
            .collect();
        Some(Self {
            pieces,
            data,
            glass,
            wheels,
            doors,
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
        let clear = self.glass.get(p.mesh.material).copied().unwrap_or(false);
        let door = DOORS
            .iter()
            .position(|d| p.role == *d || p.role.carrier() == Some(*d));
        if let Some(index) = door.filter(|i| self.doors[*i].is_some()) {
            return Slot::Door {
                index,
                glass: clear,
            };
        }
        if clear { Slot::Glass } else { Slot::Body }
    }

    /// Voiture intacte : caisse, verre, roues, étriers. Seules les images de la première forme
    /// sont envoyées ; les autres donnent leur moyenne aux reflets.
    pub(super) fn whole(&self) -> Vec<(Slot, ModelData)> {
        let mut out: Vec<(Slot, Vec<MeshData>)> = vec![(Slot::Body, Vec::new())];
        for p in &self.pieces {
            add(&mut out, self.slot(p), p.mesh.clone());
        }
        out.into_iter()
            .map(|(slot, meshes)| (slot, self.model(meshes)))
            .collect()
    }

    fn model(&self, meshes: Vec<MeshData>) -> ModelData {
        ModelData {
            origin: self.data.origin.clone(),
            meshes,
            materials: self.data.materials.clone(),
            images: self.data.images.clone(),
            notes: Vec::new(),
            skeleton: Skeleton::default(),
        }
    }
}

fn add(list: &mut Vec<(Slot, Vec<MeshData>)>, slot: Slot, mesh: MeshData) {
    match list.iter_mut().find(|(s, _)| *s == slot) {
        Some((_, meshes)) => {
            // Un maillage par matériau : autant d'appels de dessin en moins.
            let alike = |m: &&mut MeshData| {
                m.material == mesh.material && m.detail.is_empty() == mesh.detail.is_empty()
            };
            match meshes.iter_mut().find(alike) {
                Some(m) => {
                    let first = m.vertices.len() as u32;
                    m.vertices.extend(mesh.vertices);
                    m.detail.extend(mesh.detail);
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
        CarModel::new(data).unwrap()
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

    /// Relief et couleurs de sommets suivent chaque pièce, découpée ou regroupée.
    #[test]
    fn every_piece_keeps_its_map_data() {
        let mut car = car();
        for p in &mut car.pieces {
            let at = p.mesh.vertices.iter().map(|v| {
                let [x, y, _] = v.position;
                se_render::DetailVertex::new(Vec3::X, 1.0, [1.0; 4], [x, y])
            });
            p.mesh.detail = at.collect();
            p.mesh = split(&p.mesh, |_| p.role).remove(0).1;
        }
        for (_, model) in car.whole() {
            for m in &model.meshes {
                assert_eq!(m.detail.len(), m.vertices.len());
                for (d, v) in m.detail.iter().zip(&m.vertices) {
                    assert_eq!(d.uv, [v.position[0], v.position[1]]);
                }
            }
        }
    }

    #[test]
    fn a_model_without_wheels_stays_whole() {
        assert!(CarModel::new(ModelData::builtin("@cube").unwrap()).is_none());
    }
}
