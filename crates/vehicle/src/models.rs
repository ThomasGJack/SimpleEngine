//! Modèles `.glb` simples (assemblages de pavés colorés) des sortes de véhicules, et du
//! sol de test : écrits sans dépendance (glTF 2.0 binaire minimal), pour que le moteur et
//! l'IA aient tout de suite quelque chose à afficher. À remplacer par de vrais modèles
//! (Blender, `tools/blender/`) en changeant `model` dans le `.sevehicle`.
//!
//! Repère glTF : Y en haut, avant vers −Z, 1 unité = 1 m. L'origine est le point suivi par
//! la physique : centre de la caisse (voiture, moto, avion), ligne de flottaison (bateau),
//! sabots (cheval).

use crate::real::RealCarParams;
use glam::{Vec2, Vec3};
use serde_json::{Value, json};

use crate::ground::Ground;
use crate::params::VehicleKind;

/// Pavé aligné sur les axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    /// Centre (m).
    pub center: Vec3,
    /// Dimensions (m).
    pub size: Vec3,
    /// Couleur RGBA linéaire.
    pub color: [f32; 4],
}

fn part(center: [f32; 3], size: [f32; 3], color: [f32; 4]) -> Part {
    Part {
        center: Vec3::from(center),
        size: Vec3::from(size),
        color,
    }
}

/// Triangles d'un maillage : positions, normales, indices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Normales.
    pub normals: Vec<[f32; 3]>,
    /// Indices (3 par triangle).
    pub indices: Vec<u32>,
}

impl Mesh {
    fn push_quad(&mut self, corners: [Vec3; 4], normal: Vec3) {
        let base = self.positions.len() as u32;
        for c in corners {
            self.positions.push(c.into());
            self.normals.push(normal.into());
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn push_box(&mut self, p: &Part) {
        let h = p.size * 0.5;
        let c = p.center;
        let v = |x: f32, y: f32, z: f32| c + Vec3::new(x * h.x, y * h.y, z * h.z);
        // Six faces, sommets dans le sens trigonométrique vus de l'extérieur.
        self.push_quad(
            [
                v(1., -1., 1.),
                v(1., -1., -1.),
                v(1., 1., -1.),
                v(1., 1., 1.),
            ],
            Vec3::X,
        );
        self.push_quad(
            [
                v(-1., -1., -1.),
                v(-1., -1., 1.),
                v(-1., 1., 1.),
                v(-1., 1., -1.),
            ],
            Vec3::NEG_X,
        );
        self.push_quad(
            [
                v(-1., 1., 1.),
                v(1., 1., 1.),
                v(1., 1., -1.),
                v(-1., 1., -1.),
            ],
            Vec3::Y,
        );
        self.push_quad(
            [
                v(-1., -1., -1.),
                v(1., -1., -1.),
                v(1., -1., 1.),
                v(-1., -1., 1.),
            ],
            Vec3::NEG_Y,
        );
        self.push_quad(
            [
                v(-1., -1., 1.),
                v(1., -1., 1.),
                v(1., 1., 1.),
                v(-1., 1., 1.),
            ],
            Vec3::Z,
        );
        self.push_quad(
            [
                v(1., -1., -1.),
                v(-1., -1., -1.),
                v(-1., 1., -1.),
                v(1., 1., -1.),
            ],
            Vec3::NEG_Z,
        );
    }
}

/// Hélice ou rotor d'un modèle : objet à part, que l'image fait tourner autour de `axis`.
#[derive(Debug, Clone, PartialEq)]
pub struct Turning {
    /// Moyeu, dans le repère du modèle (m).
    pub at: Vec3,
    /// Axe de rotation.
    pub axis: Vec3,
    /// Maillages par couleur, autour du moyeu.
    pub groups: Vec<(Mesh, [f32; 4])>,
}

/// Écrit un `.glb` : un maillage par couleur (matériau PBR mat, non métallique).
#[must_use]
pub fn write_glb(name: &str, meshes: &[(Mesh, [f32; 4])]) -> Vec<u8> {
    write_glb_with(name, meshes, &[])
}

/// [`write_glb`], avec les pièces qui tournent dans des objets à part (`helice_1`…).
#[must_use]
pub fn write_glb_with(name: &str, meshes: &[(Mesh, [f32; 4])], turning: &[Turning]) -> Vec<u8> {
    let blades = (1..).zip(turning).map(|(i, t)| Object {
        name: format!("helice_{i}"),
        at: Some((t.at, Some(t.axis))),
        groups: &t.groups,
    });
    let body = Object {
        name: name.to_owned(),
        at: None,
        groups: meshes,
    };
    write_objects(
        &std::iter::once(body).chain(blades).collect::<Vec<_>>(),
        &|_| MATT,
    )
}

/// [`write_glb`], chaque couleur ayant sa part de métal et sa rugosité.
pub(crate) fn write_glb_looks(
    name: &str,
    meshes: &[(Mesh, [f32; 4])],
    look: &dyn Fn([f32; 4]) -> (f32, f32),
) -> Vec<u8> {
    let body = Object {
        name: name.to_owned(),
        at: None,
        groups: meshes,
    };
    write_objects(&[body], look)
}

/// Peinture mate : part de métal, rugosité.
const MATT: (f32, f32) = (0.0, 0.7);

/// Objet d'un `.glb`.
struct Object<'a> {
    name: String,
    /// Origine, et axe de rotation noté dans le fichier.
    at: Option<(Vec3, Option<Vec3>)>,
    /// Maillages par couleur, autour de l'origine.
    groups: &'a [(Mesh, [f32; 4])],
}

/// Le premier objet est la caisse : il reste même vide.
fn write_objects(list: &[Object<'_>], look: &dyn Fn([f32; 4]) -> (f32, f32)) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut primitives = vec![Vec::new(); list.len()];
    let mut materials = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let every = (list.iter().enumerate()).flat_map(|(i, o)| o.groups.iter().map(move |m| (i, m)));
    for (object, (mesh, color)) in every {
        if mesh.indices.is_empty() {
            continue;
        }
        let mut add_view = |bytes: &[u8], target: u32| {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            bin.extend_from_slice(bytes);
            views.push(json!({ "buffer": 0, "byteOffset": offset, "byteLength": bytes.len(), "target": target }));
            views.len() - 1
        };
        let floats = |v: &[[f32; 3]]| -> Vec<u8> {
            v.iter()
                .flat_map(|p| p.iter().flat_map(|f| f.to_le_bytes()))
                .collect()
        };
        let pos_view = add_view(&floats(&mesh.positions), 34962);
        let nrm_view = add_view(&floats(&mesh.normals), 34962);
        let idx_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let idx_view = add_view(&idx_bytes, 34963);
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for p in &mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let a = accessors.len();
        accessors.push(json!({ "bufferView": pos_view, "componentType": 5126, "count": mesh.positions.len(), "type": "VEC3", "min": min, "max": max }));
        accessors.push(json!({ "bufferView": nrm_view, "componentType": 5126, "count": mesh.normals.len(), "type": "VEC3" }));
        accessors.push(json!({ "bufferView": idx_view, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR" }));
        // Une couleur, une matière : les pièces de même matière se dessinent ensemble.
        let material = colors.iter().position(|c| *c == *color);
        let material = material.unwrap_or_else(|| {
            colors.push(*color);
            let (metal, rough) = look(*color);
        materials.push(json!({
            "name": format!("{} {}", matter_word(*color), colors.len() - 1),
            "pbrMetallicRoughness": { "baseColorFactor": color, "metallicFactor": metal, "roughnessFactor": rough }
        }));
            colors.len() - 1
        });
        primitives[object].push(json!({
            "attributes": { "POSITION": a, "NORMAL": a + 1 },
            "indices": a + 2,
            "material": material
        }));
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut nodes = Vec::new();
    let mut objects = Vec::new();
    for (i, primitives) in primitives.into_iter().enumerate() {
        // Un objet sans triangle rendrait le fichier invalide ; la caisse reste toujours là.
        if i > 0 && primitives.is_empty() {
            continue;
        }
        let mut node = json!({ "name": list[i].name, "mesh": nodes.len() });
        if let Some((at, axis)) = list[i].at {
            node["translation"] = json!(at.to_array());
            if let Some(axis) = axis {
                node["extras"] = json!({ "axis": axis.to_array() });
            }
        }
        objects.push(json!({ "name": node["name"].clone(), "primitives": primitives }));
        nodes.push(node);
    }
    let doc: Value = json!({
        "asset": { "version": "2.0", "generator": "SimpleEngine se_vehicle" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": objects,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    let mut text = serde_json::to_vec(&doc).unwrap_or_default();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

/// `.glb` d'un assemblage de pavés (regroupés par couleur).
#[must_use]
pub fn parts_glb(name: &str, parts: &[Part]) -> Vec<u8> {
    write_glb(name, &by_color(parts))
}

fn by_color(parts: &[Part]) -> Vec<(Mesh, [f32; 4])> {
    let mut groups: Vec<(Mesh, [f32; 4])> = Vec::new();
    for p in parts {
        match groups.iter_mut().find(|(_, c)| *c == p.color) {
            Some((mesh, _)) => mesh.push_box(p),
            None => {
                let mut mesh = Mesh::default();
                mesh.push_box(p);
                groups.push((mesh, p.color));
            }
        }
    }
    groups
}

/// Nom de matière d'une couleur : l'usure ne rouille ni une vitre ni un pneu.
fn matter_word(color: [f32; 4]) -> &'static str {
    let [r, g, b, _] = color;
    if color == GLASS || color == crate::workshop::shape::GLASS {
        "vitre"
    } else if r.max(g).max(b) < 0.03 {
        "caoutchouc"
    } else {
        "couleur"
    }
}

const BLACK: [f32; 4] = [0.02, 0.02, 0.02, 1.0];
const GLASS: [f32; 4] = [0.05, 0.09, 0.16, 1.0];
const WHITE: [f32; 4] = [0.85, 0.85, 0.82, 1.0];
const RIM: [f32; 4] = [0.5, 0.51, 0.53, 1.0];
const GREY: [f32; 4] = [0.35, 0.35, 0.37, 1.0];

/// Rang de l'hélice dans les pavés de l'avion par défaut.
const PLANE_BLADES: usize = 2;

/// Pavés du modèle par défaut d'une sorte.
#[must_use]
pub fn kind_parts(kind: VehicleKind) -> Vec<Part> {
    match kind {
        VehicleKind::Car => {
            let red = [0.7, 0.05, 0.04, 1.0];
            let mut p = vec![
                part([0.0, -0.05, 0.0], [1.8, 0.55, 4.4], red),
                part([0.0, 0.45, 0.3], [1.6, 0.5, 2.2], GLASS),
                part([0.0, 0.71, 0.3], [1.5, 0.04, 2.0], red),
                part(
                    [0.6, 0.02, -2.21],
                    [0.35, 0.15, 0.04],
                    [1.0, 0.95, 0.7, 1.0],
                ),
                part(
                    [-0.6, 0.02, -2.21],
                    [0.35, 0.15, 0.04],
                    [1.0, 0.95, 0.7, 1.0],
                ),
            ];
            for (x, z) in [(0.85, 1.35), (-0.85, 1.35), (0.85, -1.35), (-0.85, -1.35)] {
                p.push(part([x, -0.18, z], [0.3, 0.64, 0.64], BLACK));
            }
            p
        }
        VehicleKind::Moto => {
            let blue = [0.05, 0.2, 0.75, 1.0];
            vec![
                part([0.0, -0.12, 0.7], [0.15, 0.66, 0.66], BLACK),
                part([0.0, -0.12, -0.7], [0.15, 0.66, 0.66], BLACK),
                part([0.0, 0.1, 0.0], [0.35, 0.35, 1.3], blue),
                part([0.0, 0.32, 0.2], [0.3, 0.15, 0.7], BLACK),
                part([0.0, 0.3, -0.45], [0.32, 0.25, 0.35], blue),
                part([0.0, 0.5, -0.6], [0.7, 0.06, 0.06], GREY),
                part([0.0, 0.25, -0.62], [0.06, 0.5, 0.06], GREY),
            ]
        }
        VehicleKind::Boat => {
            let wood = [0.45, 0.27, 0.12, 1.0];
            vec![
                part([0.0, -0.2, 0.0], [2.2, 0.8, 6.0], WHITE),
                part([0.0, -0.1, -3.25], [1.3, 0.6, 0.5], WHITE),
                part([0.0, 0.22, 0.3], [1.9, 0.06, 4.6], wood),
                part([0.0, 0.65, 0.5], [1.4, 0.8, 1.6], [0.2, 0.35, 0.6, 1.0]),
                part([0.0, 0.0, 3.15], [0.4, 0.8, 0.3], GREY),
            ]
        }
        VehicleKind::Plane => {
            let yellow = [0.85, 0.6, 0.05, 1.0];
            let red = [0.7, 0.08, 0.05, 1.0];
            vec![
                part([0.0, 0.0, 0.0], [1.1, 1.1, 8.0], yellow),
                part([0.0, 0.0, -4.15], [0.45, 0.45, 0.3], GREY),
                part([0.0, 0.0, -4.35], [2.2, 0.16, 0.08], BLACK),
                part([0.0, 0.1, -0.6], [10.0, 0.15, 1.6], yellow),
                part([4.6, 0.1, -0.6], [0.8, 0.16, 1.62], red),
                part([-4.6, 0.1, -0.6], [0.8, 0.16, 1.62], red),
                part([0.0, 0.1, 3.6], [3.4, 0.1, 0.9], yellow),
                part([0.0, 0.85, 3.6], [0.12, 1.3, 1.0], red),
                part([0.0, 0.6, -1.0], [0.9, 0.4, 1.4], GLASS),
                part([1.2, -0.55, -0.8], [0.1, 0.6, 0.1], GREY),
                part([-1.2, -0.55, -0.8], [0.1, 0.6, 0.1], GREY),
                part([1.2, -0.95, -0.8], [0.2, 0.5, 0.5], BLACK),
                part([-1.2, -0.95, -0.8], [0.2, 0.5, 0.5], BLACK),
                part([0.0, -0.65, 3.6], [0.12, 0.3, 0.3], BLACK),
            ]
        }
        VehicleKind::Horse => {
            let brown = [0.32, 0.17, 0.07, 1.0];
            let dark = [0.12, 0.06, 0.03, 1.0];
            let mut p = vec![
                part([0.0, 1.25, 0.0], [0.6, 0.65, 1.7], brown),
                part([0.0, 1.65, -0.85], [0.35, 0.7, 0.4], brown),
                part([0.0, 1.95, -1.15], [0.3, 0.32, 0.6], brown),
                part([0.0, 1.95, -0.75], [0.1, 0.3, 0.45], BLACK),
                part([0.0, 1.3, 0.95], [0.12, 0.55, 0.15], BLACK),
                part([0.0, 1.6, -0.05], [0.65, 0.08, 0.6], [0.4, 0.05, 0.05, 1.0]),
            ];
            for (x, z) in [(0.2, 0.65), (-0.2, 0.65), (0.2, -0.65), (-0.2, -0.65)] {
                p.push(part([x, 0.47, z], [0.16, 0.95, 0.16], dark));
            }
            p
        }
        // Dessinés depuis leurs pièces ([`crate::workshop::glb`]).
        VehicleKind::Helicopter
        | VehicleKind::Submarine
        | VehicleKind::Spaceship
        | VehicleKind::Aerostat
        | VehicleKind::Train => Vec::new(),
    }
}

/// Pavés d'une voiture ou d'un camion réaliste, à ses vraies dimensions (roues comprises).
#[must_use]
pub fn real_car_parts(p: &RealCarParams, color: [f32; 4]) -> Vec<Part> {
    let light = [1.0, 0.95, 0.7, 1.0];
    let red = [0.6, 0.02, 0.02, 1.0];
    // Hauteurs mesurées depuis le sol, le modèle étant posé à `ride_height`.
    let up = |y: f32| y - p.ride_height;
    let front = -p.length * 0.5;
    let belt = p.height * 0.58;
    let floor = p.wheel_radius * 0.75;
    let block = |x: f32, low: f32, high: f32, from: f32, to: f32, width: f32, color| {
        part(
            [x, up((low + high) * 0.5), (from + to) * 0.5],
            [width, high - low, to - from],
            color,
        )
    };
    let mut parts = if p.is_truck() {
        let cab = front + p.length * 0.24;
        vec![
            block(0.0, floor, p.height * 0.86, front, cab, p.width, color),
            block(
                0.0,
                p.height * 0.5,
                p.height * 0.76,
                front - 0.02,
                front + 0.3,
                p.width * 0.9,
                GLASS,
            ),
            block(
                0.0,
                floor + 0.35,
                p.height,
                cab + 0.15,
                -front,
                p.width,
                WHITE,
            ),
            block(0.0, floor, floor + 0.3, cab, -front, p.width * 0.45, GREY),
            // Protections latérales, entre les roues et derrière elles.
            block(
                -0.44 * p.width,
                floor,
                floor + 0.34,
                cab + 0.15,
                -front,
                0.1 * p.width,
                GREY,
            ),
            block(
                0.44 * p.width,
                floor,
                floor + 0.34,
                cab + 0.15,
                -front,
                0.1 * p.width,
                GREY,
            ),
        ]
    } else {
        let (hood, trunk) = (front + p.length * 0.27, -front - p.length * 0.12);
        // Une vraie baie sous le capot : deux ailes, une face avant, et le vide au milieu.
        let (wing, bumper) = (p.width * 0.5 - BAY * p.width * 0.5, front + 0.16);
        let side = (p.width - wing) * 0.5;
        // Passages de roue : le pneu ne se voit pas depuis la baie.
        let inner = (p.track - wheel_width(p)) * 0.5 - 0.03;
        let arch = (p.width * 0.5 - wing - inner).max(0.01);
        let (axle, around) = (-p.wheelbase * 0.5, p.wheel_radius + 0.05);
        let house = |side: f32| {
            block(
                side * (inner + arch * 0.5),
                floor,
                (p.wheel_radius * 2.0 + 0.05).min(belt - 0.04),
                (axle - around).max(bumper),
                (axle + around).min(hood),
                arch,
                color,
            )
        };
        vec![
            house(-1.0),
            house(1.0),
            block(0.0, floor, belt, hood, -front, p.width, color),
            block(-side, floor, belt, front, hood, wing, color),
            block(side, floor, belt, front, hood, wing, color),
            block(0.0, floor, belt, front, bumper, p.width - 2.0 * wing, color),
            block(
                0.0,
                belt,
                p.height - 0.05,
                hood,
                trunk,
                p.width * 0.86,
                GLASS,
            ),
            block(
                0.0,
                p.height - 0.05,
                p.height,
                hood + p.length * 0.05,
                trunk - p.length * 0.03,
                p.width * 0.82,
                color,
            ),
        ]
    };
    for side in [-1.0, 1.0] {
        let x = side * p.width * 0.34;
        let (low, high) = (belt * 0.68, belt * 0.68 + 0.14);
        parts.push(block(x, low, high, front - 0.02, front, 0.36, light));
        parts.push(block(x, low, high, -front, 0.02 - front, 0.36, red));
    }
    // Les roues en dernier.
    for side in [-1.0, 1.0] {
        for end in [-1.0, 1.0] {
            parts.push(part(
                [
                    side * p.track * 0.5,
                    up(p.wheel_radius),
                    end * p.wheelbase * 0.5,
                ],
                [wheel_width(p), p.wheel_radius * 2.0, p.wheel_radius * 2.0],
                BLACK,
            ));
        }
    }
    parts
}

/// Largeur d'un pneu du modèle (m).
fn wheel_width(p: &RealCarParams) -> f32 {
    0.22 + 0.2 * (p.wheel_radius - 0.3).max(0.0)
}

/// Roue ronde de la place et de la taille d'un pavé : pneu, flancs et jante en creux.
fn round_wheel(place: &Part) -> Vec<(Mesh, [f32; 4])> {
    const SIDES: u32 = 24;
    let (half, radius) = (place.size.x * 0.5, place.size.y * 0.5);
    let (rim, deep) = (radius * 0.66, half * 0.75);
    // Contours, d'un bord à l'autre du pneu. Vers la voiture, tout est plat : personne ne
    // voit ce côté de près.
    let out = place.center.x.signum();
    let tyre = [
        (-half, rim),
        (-half, radius),
        (half * 0.8, radius),
        (half, radius * 0.94),
        (half, rim),
        (deep, rim),
    ];
    let discs = [
        [(-half, 0.0), (-half, rim)],
        [(deep, rim), (deep * 0.9, 0.0)],
    ];
    let bands: [Vec<_>; 2] = [
        tyre.windows(2).map(|w| (w[0], w[1])).collect(),
        discs.iter().map(|d| (d[0], d[1])).collect(),
    ];
    let mut groups = Vec::new();
    for (bands, color) in bands.iter().zip([BLACK, RIM]) {
        let mut mesh = Mesh::default();
        for &((x0, r0), (x1, r1)) in bands {
            // Le contour tourne autour de X : sa normale est à sa gauche.
            let normal = Vec2::new(r0 - r1, x1 - x0).normalize_or(Vec2::Y);
            let base = mesh.positions.len() as u32;
            for k in 0..=SIDES {
                let (s, c) = (k as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
                for (x, r) in [(x0, r0), (x1, r1)] {
                    let at = place.center + Vec3::new(out * x, r * c, r * s);
                    mesh.positions.push(at.into());
                    let n = Vec3::new(out * normal.x, normal.y * c, normal.y * s);
                    mesh.normals.push(n.into());
                }
            }
            for k in 0..SIDES {
                let a = base + k * 2;
                let (b, c, d) = (a + 1, a + 2, a + 3);
                // Au centre d'un disque, deux des quatre coins se confondent.
                let halves = [[a, c, b], [b, c, d]];
                let flat = [r0 == 0.0, r1 == 0.0];
                for ([a, b, c], _) in halves.into_iter().zip(flat).filter(|(_, flat)| !flat) {
                    let turned = if out < 0.0 { [a, c, b] } else { [a, b, c] };
                    mesh.indices.extend(turned);
                }
            }
        }
        groups.push((mesh, color));
    }
    groups
}

/// Largeur de la baie du moteur, en part de celle de la voiture.
const BAY: f32 = 0.74;

/// Capot d'une voiture réaliste : un couvercle posé sur la baie, charnières au pare-brise. `None` :
/// un camion n'en a pas.
fn real_car_hood(p: &RealCarParams, color: [f32; 4]) -> Option<Part> {
    if p.is_truck() {
        return None;
    }
    let (front, top) = (-p.length * 0.5, p.height * 0.58 - p.ride_height);
    let (from, to) = (front + 0.165, front + p.length * 0.27 - 0.005);
    Some(part(
        [0.0, top - 0.014, (from + to) * 0.5],
        [p.width * BAY - 0.01, 0.028, to - from],
        color,
    ))
}

/// `.glb` d'une voiture réaliste nommée `name` ; chaque modèle prêt à l'emploi a sa couleur.
#[must_use]
pub fn real_car_glb(name: &str, p: &RealCarParams) -> Vec<u8> {
    let color = match name {
        "berline" => [0.12, 0.16, 0.24, 1.0],
        "citadine" => [0.1, 0.35, 0.55, 1.0],
        "muscle" => [0.75, 0.3, 0.02, 1.0],
        "rallye" => [0.03, 0.12, 0.6, 1.0],
        "tout_terrain" => [0.16, 0.25, 0.12, 1.0],
        "electrique" => [0.65, 0.67, 0.7, 1.0],
        "piste" => [0.05, 0.4, 0.12, 1.0],
        "camion" => [0.6, 0.08, 0.05, 1.0],
        _ => [0.7, 0.05, 0.04, 1.0],
    };
    let mut parts = real_car_parts(p, color);
    // Les roues tournent et braquent, le capot s'ouvre : chacun est un objet.
    let mut objects = Vec::new();
    let wheels = parts.split_off(
        parts
            .iter()
            .position(|p| p.color == BLACK)
            .unwrap_or(parts.len()),
    );
    for wheel in &wheels {
        let [x, _, z] = wheel.center.to_array();
        let word = match (z < 0.0, x < 0.0) {
            (true, true) => "wheel_fl",
            (true, false) => "wheel_fr",
            (false, true) => "wheel_rl",
            (false, false) => "wheel_rr",
        };
        objects.push((word, round_wheel(wheel)));
    }
    if let Some(hood) = real_car_hood(p, color) {
        objects.push(("hood", by_color(&[hood])));
    }
    let body = by_color(&parts);
    let mut list = vec![Object {
        name: name.to_owned(),
        at: None,
        groups: &body,
    }];
    list.extend(objects.iter().map(|(name, groups)| Object {
        name: (*name).to_owned(),
        at: None,
        groups,
    }));
    write_objects(&list, &|_| MATT)
}

/// `.glb` du modèle par défaut d'une sorte.
#[must_use]
pub fn kind_glb(kind: VehicleKind) -> Vec<u8> {
    match crate::VehicleParams::default_for(kind).built() {
        Some(b) => crate::workshop::glb(kind.name(), &b.design),
        None if kind == VehicleKind::Plane => {
            let mut parts = kind_parts(kind);
            let mut blades = parts.remove(PLANE_BLADES);
            let at = std::mem::take(&mut blades.center);
            let turning = Turning {
                at,
                axis: Vec3::Z,
                groups: by_color(&[blades]),
            };
            write_glb_with(kind.name(), &by_color(&parts), &[turning])
        }
        None => parts_glb(kind.name(), &kind_parts(kind)),
    }
}

/// `.glb` d'un sol : grille de `cells` × `cells` sur [`min`, `max`] (x, z), herbe et sable
/// sous l'eau, plus la surface de l'eau des cases inondées.
#[must_use]
pub fn ground_glb(ground: &dyn Ground, min: [f32; 2], max: [f32; 2], cells: usize) -> Vec<u8> {
    let cells = cells.clamp(1, 512);
    let mut grass = Mesh::default();
    let mut sand = Mesh::default();
    let mut water = Mesh::default();
    let step = [
        (max[0] - min[0]) / cells as f32,
        (max[1] - min[1]) / cells as f32,
    ];
    let point = |i: usize, j: usize| {
        let x = min[0] + i as f32 * step[0];
        let z = min[1] + j as f32 * step[1];
        Vec3::new(x, ground.height(x, z), z)
    };
    for i in 0..cells {
        for j in 0..cells {
            let (a, b, c, d) = (
                point(i, j + 1),
                point(i + 1, j + 1),
                point(i + 1, j),
                point(i, j),
            );
            let cx = (a.x + b.x) * 0.5;
            let cz = (a.z + c.z) * 0.5;
            let normal = ground.normal(cx, cz);
            let wet = ground.water_level(cx, cz);
            let target = if wet.is_some() { &mut sand } else { &mut grass };
            target.push_quad([a, b, c, d], normal);
            if let Some(level) = wet {
                let lift = |p: Vec3| Vec3::new(p.x, level, p.z);
                water.push_quad([lift(a), lift(b), lift(c), lift(d)], Vec3::Y);
            }
        }
    }
    write_glb(
        "sol",
        &[
            (grass, [0.16, 0.36, 0.1, 1.0]),
            (sand, [0.55, 0.48, 0.3, 1.0]),
            (water, [0.03, 0.18, 0.38, 1.0]),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glb_header_is_valid() {
        for kind in VehicleKind::ALL {
            let bytes = kind_glb(kind);
            assert_eq!(&bytes[0..4], b"glTF");
            let total = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            assert_eq!(total, bytes.len());
            assert_eq!(total % 4, 0);
            let json_len =
                u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            let doc: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
            assert_eq!(doc["asset"]["version"], "2.0");
        }
    }
}
