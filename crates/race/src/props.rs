//! Décor : modèles (palmiers, sapins, rochers, immeubles, tribune, arche…) et leur
//! disposition autour de la route.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use se_gen::{Material, Mesh, Model, Rng, shapes};
use se_vehicle::Ground;

use crate::ground::RaceGround;
use crate::mesh::{glowing, material};
use crate::settings::{Landscape, RaceGame, RaceMode};
use crate::sim::{finish_line, start_line};
use crate::track::{SHOULDER, right_of, yaw_of};

/// Objets de décor au plus dans une scène.
pub const MAX_PROPS: usize = 900;

/// Lampadaire allumé.
pub const LAMP_LIT: &str = "lampadaire_allume";
/// Ampoule d'un lampadaire, dans le repère du modèle.
pub const LAMP_BULB: Vec3 = Vec3::new(1.6, 6.6, 0.0);

/// Objet posé.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// Modèle (nom dans [`PROP_NAMES`]).
    pub model: &'static str,
    /// Position au sol.
    pub position: Vec3,
    /// Lacet (radians).
    pub yaw: f32,
    /// Échelle.
    pub scale: Vec3,
    /// Rayon solide au sol (m), 0 : on passe au travers.
    pub solid: f32,
}

/// Modèles de décor du moteur.
pub const PROP_NAMES: [&str; 21] = [
    "palmier",
    "palmier_penche",
    "sapin",
    "sapin_haut",
    "feuillu",
    "buisson",
    "cactus",
    "rocher",
    "rocher_plat",
    "immeuble_a",
    "immeuble_b",
    "immeuble_c",
    "lampadaire",
    LAMP_LIT,
    "immeuble_a_nuit",
    "immeuble_b_nuit",
    "immeuble_c_nuit",
    "arche",
    "tribune",
    "panneau_virage",
    "pneus",
];

fn at(mesh: Mesh, x: f32, y: f32, z: f32) -> Mesh {
    mesh.placed([x, y, z], [1.0; 3], 0.0)
}

fn boxed(w: f32, h: f32, d: f32, x: f32, y: f32, z: f32) -> Mesh {
    at(shapes::cuboid([w, h, d]), x, y + h * 0.5, z)
}

/// Bosselle une forme lisse, à la même place pour les sommets confondus.
fn rough(mut mesh: Mesh, seed: u64, amount: f32) -> Mesh {
    for p in &mut mesh.positions {
        let key = p.map(|v| (v * 100.0).round() as i64 as u64);
        let mut rng = Rng::new(
            seed ^ key[0].wrapping_mul(73_856_093)
                ^ key[1].wrapping_mul(19_349_663)
                ^ key[2].wrapping_mul(83_492_791),
        );
        let f = 1.0 + rng.range(-amount, amount);
        *p = p.map(|v| v * f);
    }
    mesh.smooth_normals();
    mesh
}

/// Modèle de décor `name`, posé au sol.
#[must_use]
pub fn prop_model(name: &str) -> Option<Model> {
    let mut m = Model {
        name: name.to_owned(),
        ..Model::default()
    };
    let lit = name == LAMP_LIT || name.ends_with("_nuit");
    match name {
        "palmier" => palm(&mut m, 7.6, 0.6, 1),
        "palmier_penche" => palm(&mut m, 6.4, 2.4, 2),
        "sapin" => pine(&mut m, 8.0, 5, 3),
        "sapin_haut" => pine(&mut m, 13.0, 7, 4),
        "feuillu" => {
            let bark = material("ecorce", [96, 76, 58], 0.95, 0.0);
            let leaf = material("feuillage", [74, 108, 42], 0.9, 0.0);
            let light = material("feuillage_clair", [98, 130, 54], 0.9, 0.0);
            m.add(&bark, &shapes::frustum(0.28, 0.16, 3.4, 9));
            let mut rng = Rng::new(5);
            for i in 0..7 {
                let a = i as f32 * 2.4;
                let r = if i == 0 { 0.0 } else { 1.35 };
                let ball = rough(shapes::sphere(rng.range(1.25, 1.75), 7, 11), i as u64, 0.09);
                let y = 4.2 + rng.range(-0.5, 1.3);
                m.add(
                    if i % 3 == 1 { &light } else { &leaf },
                    &at(ball, a.cos() * r, y, a.sin() * r),
                );
            }
        }
        "buisson" => {
            let leaf = material("feuillage", [86, 112, 48], 0.92, 0.0);
            for i in 0..4 {
                let a = i as f32 * 1.7;
                let ball = rough(shapes::sphere(0.55 + 0.08 * i as f32, 5, 9), i, 0.12);
                m.add(&leaf, &at(ball, a.cos() * 0.45, 0.35, a.sin() * 0.45));
            }
        }
        "cactus" => {
            let green = material("cactus", [84, 122, 70], 0.8, 0.0);
            m.add(&green, &shapes::frustum(0.3, 0.26, 3.6, 12));
            m.add(&green, &at(shapes::sphere(0.27, 6, 12), 0.0, 3.6, 0.0));
            for (side, low, tall) in [(-1.0, 1.3, 1.5), (1.0, 1.9, 1.1)] {
                let arm = shapes::cylinder(0.16, 0.75, 10).rotated(2, -side * PI * 0.5);
                m.add(&green, &at(arm, 0.0, low, 0.0));
                m.add(
                    &green,
                    &at(shapes::cylinder(0.16, tall, 10), side * 0.75, low, 0.0),
                );
                let y = low + tall;
                m.add(
                    &green,
                    &at(shapes::sphere(0.16, 5, 10), side * 0.75, y, 0.0),
                );
                m.add(
                    &green,
                    &at(shapes::sphere(0.17, 5, 10), side * 0.75, low, 0.0),
                );
            }
        }
        "rocher" => {
            let stone = material("roche", [138, 128, 116], 0.93, 0.0);
            let big = rough(shapes::sphere(1.3, 7, 11), 9, 0.16);
            m.add(
                &stone,
                &big.placed([0.0, 0.55, 0.0], [1.15, 0.85, 1.0], 0.0),
            );
            let small = rough(shapes::sphere(0.6, 6, 9), 10, 0.18);
            m.add(&stone, &at(small, 1.25, 0.2, 0.5));
        }
        "rocher_plat" => {
            let stone = material("roche", [152, 134, 112], 0.93, 0.0);
            let slab = rough(shapes::sphere(1.6, 6, 12), 12, 0.13);
            m.add(
                &stone,
                &slab.placed([0.0, 0.25, 0.0], [1.4, 0.42, 1.0], 0.0),
            );
        }
        "immeuble_a" | "immeuble_a_nuit" => {
            tower(&mut m, [16.0, 26.0, 14.0], [186, 176, 160], 8, lit)
        }
        "immeuble_b" | "immeuble_b_nuit" => {
            tower(&mut m, [14.0, 40.0, 14.0], [120, 132, 146], 13, lit)
        }
        "immeuble_c" | "immeuble_c_nuit" => {
            tower(&mut m, [20.0, 15.0, 12.0], [172, 116, 92], 5, lit)
        }
        "lampadaire" | LAMP_LIT => {
            let metal = material("mat", [70, 74, 80], 0.5, 0.7);
            m.add(&metal, &shapes::frustum(0.09, 0.06, 7.0, 8));
            m.add(&metal, &boxed(1.8, 0.08, 0.08, 0.85, 6.95, 0.0));
            let glow = if lit { 1.0 } else { 0.0 };
            m.add(
                &glowing("lampe", [250, 238, 206], glow),
                &boxed(0.6, 0.07, 0.22, 1.6, 6.87, 0.0),
            );
        }
        "arche" => arch(&mut m),
        "tribune" => grandstand(&mut m),
        "panneau_virage" => {
            let red = material("panneau_rouge", [190, 26, 30], 0.6, 0.0);
            let white = material("panneau_blanc", [238, 238, 234], 0.6, 0.0);
            m.add(&material("mat", [70, 74, 80], 0.5, 0.7), &{
                let mut posts = boxed(0.08, 1.0, 0.08, -0.7, 0.0, -0.05);
                posts.append(&boxed(0.08, 1.0, 0.08, 0.7, 0.0, -0.05));
                posts
            });
            m.add(&red, &boxed(1.9, 0.75, 0.06, 0.0, 0.75, 0.0));
            // Chevron vers la gauche de celui qui regarde (l'échelle −1 en X le retourne).
            for i in 0..3 {
                for up in [1.0f32, -1.0] {
                    let bar = shapes::cuboid([0.46, 0.13, 0.02]).rotated(2, up * 0.75);
                    let x = -0.45 + i as f32 * 0.5;
                    m.add(&white, &at(bar, x, 1.125 + up * 0.145, 0.045));
                }
            }
        }
        "pneus" => {
            let black = material("pneu", [28, 28, 30], 0.92, 0.0);
            let white = material("pneu_blanc", [226, 226, 222], 0.85, 0.0);
            for i in 0..5 {
                let x = (i as f32 - 2.0) * 0.68;
                for k in 0..4 {
                    let tyre = at(shapes::cylinder(0.34, 0.25, 14), x, k as f32 * 0.26, 0.0);
                    m.add(if i % 2 == 0 { &black } else { &white }, &tyre);
                }
            }
        }
        _ => return None,
    }
    Some(m)
}

fn palm(m: &mut Model, height: f32, lean: f32, seed: u64) {
    let bark = material("tronc_palmier", [140, 116, 86], 0.95, 0.0);
    let leaf = material("palme", [86, 124, 48], 0.7, 0.0);
    let dry = material("palme_seche", [150, 132, 72], 0.85, 0.0);
    // Tronc courbe en segments.
    let point = |t: f32| Vec3::new(lean * t * t, height * t, 0.0);
    let mut trunk = Mesh::default();
    let (rings, sides) = (10u32, 9u32);
    for i in 0..=rings {
        let t = i as f32 / rings as f32;
        let c = point(t);
        let r = 0.24 - 0.11 * t + if i % 2 == 0 { 0.018 } else { 0.0 };
        for j in 0..sides {
            let a = j as f32 / sides as f32 * TAU;
            trunk
                .positions
                .push([c.x + r * a.cos(), c.y - 0.2, c.z + r * a.sin()]);
        }
    }
    for i in 0..rings {
        for j in 0..sides {
            let k = (j + 1) % sides;
            let (a, b) = (i * sides + j, i * sides + k);
            let (c, d) = (a + sides, b + sides);
            trunk.indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    trunk.smooth_normals();
    m.add(&bark, &trunk);
    let top = point(1.0) - Vec3::Y * 0.2;
    let mut rng = Rng::new(seed);
    // Palmes : une nervure qui retombe, deux pans en V.
    for i in 0..15 {
        let a = i as f32 / 15.0 * TAU + rng.range(-0.15, 0.15);
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let side = Vec3::new(-a.sin(), 0.0, a.cos());
        let (length, rise) = (rng.range(2.5, 3.2), rng.range(0.1, 1.15));
        let mut frond = Mesh::default();
        let steps = 7;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let spine =
                top + out * (length * t) + Vec3::Y * (rise * 2.0 * t - (rise + 2.0) * t * t);
            let w = 0.42 * (1.0 - (2.0 * t - 0.75).powi(2) * 0.36).max(0.0) * (1.02 - t).sqrt();
            for (lateral, drop) in [
                (-w, 0.32 * w + 0.1 * t),
                (0.0, 0.0),
                (w, 0.32 * w + 0.1 * t),
            ] {
                frond
                    .positions
                    .push((spine + side * lateral - Vec3::Y * drop).into());
            }
        }
        for k in 0..steps {
            let b = k * 3;
            for q in [0, 1] {
                let (p0, p1, p2, p3) = (b + q, b + q + 1, b + q + 3, b + q + 4);
                frond.indices.extend_from_slice(&[p0, p1, p2, p1, p3, p2]);
            }
        }
        // Les deux faces : une palme se voit aussi par-dessous.
        let mut under = frond.clone();
        under
            .indices
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .for_each(|t| t.swap(1, 2));
        frond.smooth_normals();
        under.smooth_normals();
        frond.append(&under);
        m.add(if i % 7 == 3 { &dry } else { &leaf }, &frond);
    }
    for i in 0..4 {
        let a = i as f32 * 1.6;
        let nut = shapes::sphere(0.14, 5, 8);
        m.add(
            &bark,
            &at(nut, top.x + 0.2 * a.cos(), top.y - 0.15, 0.2 * a.sin()),
        );
    }
}

fn pine(m: &mut Model, height: f32, tiers: u32, seed: u64) {
    let bark = material("ecorce", [92, 70, 52], 0.95, 0.0);
    let needle = material("aiguilles", [44, 80, 46], 0.92, 0.0);
    let tip = material("aiguilles_claires", [62, 98, 54], 0.92, 0.0);
    m.add(
        &bark,
        &shapes::frustum(height * 0.028, 0.06, height * 0.9, 8),
    );
    let mut rng = Rng::new(seed);
    for i in 0..tiers {
        let t = i as f32 / tiers as f32;
        let y = height * (0.14 + 0.72 * t);
        let r = height * (0.23 - 0.17 * t) * rng.range(0.93, 1.07);
        let h = height * 0.27;
        // Étage dentelé : un cône dont le bord ondule.
        let mut cone = Mesh::default();
        let sides = 14u32;
        cone.positions.push([0.0, y + h, 0.0]);
        for j in 0..sides {
            let a = j as f32 / sides as f32 * TAU + i as f32;
            let rr = r * if j % 2 == 0 { 1.0 } else { 0.76 };
            let drop = if j % 2 == 0 { -0.06 * height } else { 0.0 };
            cone.positions
                .push([rr * a.cos(), y + drop * 0.5, rr * a.sin()]);
        }
        cone.positions.push([0.0, y + h * 0.2, 0.0]);
        for j in 0..sides {
            let (a, b) = (1 + j, 1 + (j + 1) % sides);
            cone.indices.extend_from_slice(&[0, b, a, sides + 1, a, b]);
        }
        cone.smooth_normals();
        m.add(if i % 2 == 0 { &needle } else { &tip }, &cone);
    }
}

fn tower(m: &mut Model, [w, h, d]: [f32; 3], wall: [u8; 3], floors: u32, lit: bool) {
    let wall = material("facade", wall, 0.85, 0.0);
    let glass = material("vitrage", [52, 70, 88], 0.1, 0.2);
    let dark = material("toiture", [84, 84, 86], 0.9, 0.0);
    m.add(&wall, &boxed(w, h + 3.0, d, 0.0, -3.0, 0.0));
    m.add(&dark, &boxed(w * 0.94, 0.5, d * 0.94, 0.0, h, 0.0));
    m.add(&dark, &boxed(w * 0.3, 2.2, d * 0.3, w * 0.15, h, 0.0));
    let step = h / floors as f32;
    let (mut windows, mut lamps) = (Mesh::default(), Mesh::default());
    for f in 0..floors {
        let y = f as f32 * step + step * 0.28;
        let tall = if f == 0 { step * 0.62 } else { step * 0.5 };
        for (span, depth, turn) in [(w, d, false), (d, w, true)] {
            let columns = (span / 2.6) as u32;
            for c in 0..columns {
                let x = (c as f32 + 0.5) / columns as f32 * span - span * 0.5;
                for side in [-1.0f32, 1.0] {
                    let pane = if turn {
                        boxed(0.1, tall, 1.5, side * depth * 0.5, y, x)
                    } else {
                        boxed(1.5, tall, 0.1, x, y, side * depth * 0.5)
                    };
                    // Une fenêtre sur trois est allumée, sans motif visible.
                    let code = f * 31 + c * 17 + u32::from(turn) * 7 + u32::from(side > 0.0) * 13;
                    if lit && (code * code + code / 3).is_multiple_of(3) {
                        lamps.append(&pane);
                    } else {
                        windows.append(&pane);
                    }
                }
            }
        }
    }
    m.add(&glass, &windows);
    if lit {
        m.add(&glowing("fenetre_allumee", [255, 206, 132], 0.8), &lamps);
    }
}

/// Arche de départ, large de 1 m (l'échelle en X l'étire à la largeur de la route).
fn arch(m: &mut Model) {
    let dark = material("arche", [30, 33, 38], 0.5, 0.3);
    let red = material("bandeau", [196, 24, 30], 0.5, 0.0);
    let white = material("damier_blanc", [240, 240, 238], 0.6, 0.0);
    let black = material("damier_noir", [22, 22, 24], 0.6, 0.0);
    for side in [-0.5, 0.5] {
        m.add(&dark, &boxed(0.05, 6.2, 0.7, side, 0.0, 0.0));
    }
    m.add(&red, &boxed(1.05, 1.1, 0.8, 0.0, 5.4, 0.0));
    for (i, x) in (0..24).map(|i| (i, (i as f32 + 0.5) / 24.0 - 0.5)) {
        for row in 0..2 {
            for z in [-0.42, 0.42] {
                m.add(
                    if (i + row) % 2 == 0 { &white } else { &black },
                    &boxed(1.0 / 24.0, 0.28, 0.04, x, 5.68 + row as f32 * 0.28, z),
                );
            }
        }
    }
}

/// Tribune couverte de 24 m, tournée vers +Z, avec son public.
fn grandstand(m: &mut Model) {
    let concrete = material("beton", [168, 168, 164], 0.9, 0.0);
    let steel = material("acier", [96, 102, 110], 0.5, 0.7);
    let roof = material("toit_tribune", [206, 210, 214], 0.5, 0.2);
    for row in 0..7 {
        let y = 0.55 * (row + 1) as f32;
        m.add(&concrete, &boxed(24.0, y, 1.0, 0.0, 0.0, -(row as f32)));
    }
    for i in 0..5 {
        let x = -11.8 + i as f32 * 5.9;
        m.add(&steel, &boxed(0.22, 8.2, 0.22, x, 0.0, -7.0));
    }
    m.add(
        &roof,
        &shapes::cuboid([24.8, 0.16, 8.6]).rotated(0, -0.09).placed(
            [0.0, 8.2, -3.4],
            [1.0; 3],
            0.0,
        ),
    );
    let shirts: Vec<Material> = [
        [206, 54, 48],
        [48, 98, 186],
        [236, 234, 226],
        [232, 180, 52],
        [62, 144, 88],
        [60, 62, 70],
    ]
    .iter()
    .enumerate()
    .map(|(i, c)| material(&format!("public_{i}"), *c, 0.9, 0.0))
    .collect();
    let skin = material("peau", [198, 150, 118], 0.8, 0.0);
    let mut rng = Rng::new(77);
    for row in 0..7 {
        for seat in 0..34 {
            if rng.unit() < 0.22 {
                continue;
            }
            let x = -11.5 + seat as f32 * 0.69 + rng.range(-0.08, 0.08);
            let (y, z) = (0.55 * (row + 1) as f32, -(row as f32));
            m.add(&shirts[rng.below(6)], &boxed(0.4, 0.62, 0.26, x, y, z));
            m.add(&skin, &boxed(0.2, 0.24, 0.2, x, y + 0.64, z));
        }
    }
}

/// Écart au milieu du parcours où la berge est au sec, à la hauteur `s` d'un circuit sur l'eau.
fn shore(ground: &RaceGround, s: f32, side: f32) -> Option<f32> {
    let sample = ground.track.sample(s);
    let line = RaceGround::barrier_line(sample.half);
    (0..60).map(|i| line + i as f32 * 2.0).find(|out| {
        [0.0, 5.0, 10.0].iter().all(|more| {
            let p = sample.at(side * (out + more));
            ground.height(p.x, p.z) > 0.9
        })
    })
}

/// Décor autour de la route : semé par le paysage, repères de course compris.
#[must_use]
pub fn place_props(ground: &RaceGround, game: &RaceGame) -> Vec<Prop> {
    let track = &ground.track;
    let mut rng = Rng::new(game.seed ^ 0x51ab_77d1);
    let mut out: Vec<Prop> = Vec::new();
    let road = |s: f32, lateral: f32| -> Vec3 {
        let p = track.sample(s).at(lateral);
        Vec3::new(p.x, ground.height(p.x, p.z), p.z)
    };

    // Arche au départ (et à l'arrivée d'une route ouverte).
    let race = game.mode != RaceMode::FreeRoam;
    let mut lines = vec![start_line(track)];
    if !track.closed {
        lines.push(finish_line(track));
    }
    for s in lines.into_iter().filter(|_| race) {
        let sample = track.sample(s);
        let span = 2.0 * (RaceGround::barrier_line(sample.half) + 0.8);
        out.push(Prop {
            model: "arche",
            position: if ground.water {
                // Ses pieds sont dans l'eau.
                sample.at(0.0) - Vec3::Y * 0.5
            } else {
                road(s, 0.0)
            },
            yaw: sample.yaw(),
            scale: Vec3::new(span, 1.0, 1.0),
            solid: 0.0,
        });
    }
    if game.decor <= 0.0 {
        return out;
    }
    // Tribunes le long de la grille, face à la route.
    if race && game.mode != RaceMode::Pursuit {
        for (offset, side) in [(-18.0, 1.0f32), (12.0, 1.0)] {
            let s = track.wrap(start_line(track) + offset);
            let sample = track.sample(s);
            let line = if ground.water {
                match shore(ground, s, side) {
                    Some(line) => line,
                    None => continue,
                }
            } else {
                RaceGround::barrier_line(sample.half)
            };
            let p = road(s, side * (line + 5.5));
            let clear = track
                .project(Vec2::new(p.x, p.z) + sample.right() * side * 4.0)
                .distance
                > sample.half + SHOULDER + 7.0;
            if clear && sample.curvature.abs() < 1.0 / 90.0 {
                let toward = -sample.right() * side;
                out.push(Prop {
                    model: "tribune",
                    position: p - Vec3::Y * 0.1,
                    // Le modèle regarde vers +Z.
                    yaw: yaw_of(-toward),
                    scale: Vec3::ONE,
                    solid: 0.0,
                });
            }
        }
    }
    // Panneaux et pneus à l'extérieur des virages serrés.
    if race && !ground.water {
        let step = track.step();
        let mut last = -100.0f32;
        for sample in &track.samples {
            if sample.curvature.abs() < 1.0 / 55.0 || sample.s - last < step * 6.0 {
                continue;
            }
            last = sample.s;
            let outside = -sample.curvature.signum();
            let p = road(
                sample.s,
                outside * (RaceGround::barrier_line(sample.half) + 1.1),
            );
            let facing = -sample.dir;
            out.push(Prop {
                model: if rng.unit() < 0.75 {
                    "panneau_virage"
                } else {
                    "pneus"
                },
                position: p,
                yaw: yaw_of(-facing) + outside * 0.55,
                scale: Vec3::new(if sample.curvature > 0.0 { -1.0 } else { 1.0 }, 1.0, 1.0),
                solid: 0.0,
            });
        }
    }

    // Semis : (modèles, écart minimal à la route, distance maximale, rayon solide, échelle).
    let (near, count): (&[(&'static str, f32, f32, f32)], f32) = match game.landscape {
        Landscape::Island => (
            &[
                ("palmier", 4.0, 0.3, 1.0),
                ("palmier_penche", 4.5, 0.3, 1.0),
                ("palmier", 9.0, 0.3, 1.2),
                ("buisson", 3.0, 0.0, 1.0),
                ("rocher", 7.0, 1.5, 1.0),
            ],
            420.0,
        ),
        Landscape::Forest => (
            &[
                ("sapin", 4.0, 0.35, 1.0),
                ("sapin_haut", 7.0, 0.45, 1.0),
                ("feuillu", 5.0, 0.35, 1.1),
                ("sapin", 10.0, 0.35, 1.2),
                ("buisson", 2.5, 0.0, 1.0),
            ],
            700.0,
        ),
        Landscape::Desert => (
            &[
                ("cactus", 4.0, 0.35, 1.0),
                ("rocher", 6.0, 1.5, 1.4),
                ("rocher_plat", 6.0, 1.9, 1.3),
                ("buisson", 3.0, 0.0, 0.7),
            ],
            260.0,
        ),
        Landscape::Mountain => (
            &[
                ("sapin", 4.0, 0.35, 1.0),
                ("sapin_haut", 6.0, 0.45, 1.0),
                ("rocher", 6.0, 1.5, 1.6),
                ("sapin", 9.0, 0.35, 1.1),
            ],
            520.0,
        ),
        Landscape::City => (&[("feuillu", 3.5, 0.35, 0.9)], 70.0),
    };
    if game.landscape == Landscape::City {
        city(ground, game, &mut rng, &mut out);
    }
    if game.lit || game.landscape == Landscape::City {
        street_lamps(ground, game, &mut out);
    }
    // Sur l'eau, la berge commence plus loin.
    let bank = if ground.water { 22.0 } else { 0.0 };
    let wanted = ((count * game.decor) as usize).min(MAX_PROPS.saturating_sub(out.len()));
    let mut taken: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    let (lo, hi) = (ground.terrain.origin + 8.0, ground.terrain.max() - 8.0);
    let mut placed = 0;
    for _ in 0..wanted * 12 {
        if placed == wanted {
            break;
        }
        let (model, gap, solid, size) = near[rng.below(near.len())];
        // Trois quarts près de la route, où on les voit ; le reste sur toute la carte.
        let p = if rng.unit() < 0.75 {
            let sample = track.sample(rng.unit() * track.length);
            let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let spread = rng.unit();
            let lateral = side * (sample.half + SHOULDER + bank + gap + 55.0 * spread * spread);
            let q = sample.at(lateral);
            Vec2::new(q.x, q.z)
        } else {
            Vec2::new(rng.range(lo.x, hi.x), rng.range(lo.y, hi.y))
        };
        let inside = p.cmpge(lo).all() && p.cmple(hi).all();
        if !inside || ground.terrain.road_distance(p.x, p.y) < SHOULDER + gap {
            continue;
        }
        let y = ground.height(p.x, p.y);
        let slope = ground.normal(p.x, p.y).y;
        let dry = ground.water_level(p.x, p.y).is_none_or(|w| y > w + 0.9);
        let snow = game.landscape == Landscape::Mountain && y > 78.0;
        if !dry || slope < 0.8 || (snow && model != "rocher") {
            continue;
        }
        if !taken.insert(((p.x / 2.5).floor() as i32, (p.y / 2.5).floor() as i32)) {
            continue;
        }
        // Rien devant les tribunes.
        if out
            .iter()
            .any(|o| o.model == "tribune" && flat(o.position).distance(p) < 16.0)
        {
            continue;
        }
        let scale = size * rng.range(0.8, 1.25);
        out.push(Prop {
            model,
            position: Vec3::new(p.x, y - 0.05, p.y),
            yaw: rng.range(-PI, PI),
            scale: Vec3::splat(scale),
            solid: solid * scale,
        });
        placed += 1;
    }
    out
}

fn flat(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}

/// Immeubles alignés sur la route.
fn city(ground: &RaceGround, game: &RaceGame, rng: &mut Rng, out: &mut Vec<Prop>) {
    let track = &ground.track;
    let models = if game.lit {
        ["immeuble_a_nuit", "immeuble_b_nuit", "immeuble_c_nuit"]
    } else {
        ["immeuble_a", "immeuble_b", "immeuble_c"]
    };
    let sizes = [(16.0, 14.0), (14.0, 14.0), (20.0, 12.0)];
    let mut blocks: Vec<(Vec2, f32)> = out
        .iter()
        .filter(|p| p.model == "tribune")
        .map(|p| (flat(p.position), 16.0))
        .collect();
    for row in 0..3 {
        for side in [-1.0f32, 1.0] {
            let mut s = 0.0;
            while s < track.length {
                let kind = rng.below(3);
                let (model, (w, d)) = (models[kind], sizes[kind]);
                let sample = track.sample(s + w * 0.5);
                s += w + rng.range(3.0, 9.0) / game.decor.max(0.2);
                let radius = Vec2::new(w, d).length() * 0.5;
                let quay = if ground.water { 30.0 } else { 0.0 };
                let out_by = sample.half + SHOULDER + 7.0 + quay + d * 0.5 + row as f32 * 24.0;
                let p = flat(sample.at(side * out_by));
                if ground.water && ground.height(p.x, p.y) < 0.9 {
                    continue;
                }
                let clear = track.project(p).distance > sample.half + SHOULDER + 4.0 + radius;
                if !clear
                    || blocks.iter().any(|(q, r)| q.distance(p) < r + radius)
                    || out.len() >= MAX_PROPS
                {
                    continue;
                }
                blocks.push((p, radius));
                out.push(Prop {
                    model,
                    position: Vec3::new(p.x, ground.height(p.x, p.y), p.y),
                    yaw: yaw_of(right_of(sample.dir) * side),
                    scale: Vec3::new(1.0, rng.range(0.8, 1.35), 1.0),
                    solid: radius,
                });
            }
        }
    }
}

/// Lampadaires, un côté puis l'autre.
fn street_lamps(ground: &RaceGround, game: &RaceGame, out: &mut Vec<Prop>) {
    let track = &ground.track;
    let mut s = 8.0;
    let mut side = 1.0f32;
    while s < track.length && out.len() < MAX_PROPS {
        let sample = track.sample(s);
        let p = sample.at(side * (RaceGround::barrier_line(sample.half) + 0.9));
        out.push(Prop {
            model: if game.lit { LAMP_LIT } else { "lampadaire" },
            position: Vec3::new(
                p.x,
                if ground.water {
                    -0.4
                } else {
                    ground.height(p.x, p.z)
                },
                p.z,
            ),
            // Le bras (vers +X du modèle) revient au-dessus de la route.
            yaw: sample.yaw() + if side > 0.0 { PI } else { 0.0 },
            scale: Vec3::ONE,
            solid: 0.1,
        });
        s += 24.0;
        side = -side;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::tests::circle;

    #[test]
    fn every_prop_has_a_model_that_stands_on_the_ground() {
        for name in PROP_NAMES {
            let model = prop_model(name).unwrap();
            let (lo, _) = model.bounds().unwrap();
            assert!((-3.1..0.05).contains(&lo[1]), "{name} : {lo:?}");
            assert!(model.triangle_count() < 9000, "{name}");
            for part in &model.parts {
                assert_eq!(part.mesh.positions.len(), part.mesh.normals.len(), "{name}");
            }
        }
        assert!(prop_model("licorne").is_none());
    }

    #[test]
    fn decor_stays_off_the_road_and_out_of_the_sea() {
        for landscape in Landscape::ALL {
            let game = RaceGame {
                landscape: *landscape,
                ..RaceGame::default()
            };
            let g = RaceGround::new(circle(170.0), *landscape, game.seed, true);
            let props = place_props(&g, &game);
            assert!(props.len() > 40, "{landscape:?} : {}", props.len());
            assert!(props.len() <= MAX_PROPS);
            assert_eq!(props, place_props(&g, &game));
            let lake = RaceGame {
                cars: crate::settings::default_grid(4, crate::settings::Family::Boat),
                lit: true,
                ..game.clone()
            };
            let w = RaceGround::on_water(circle(170.0), *landscape, game.seed, true);
            let around = place_props(&w, &lake);
            assert!(around.len() > 60, "{landscape:?} : {}", around.len());
            for p in around
                .iter()
                .filter(|p| p.model != "arche" && p.model != LAMP_LIT)
            {
                assert!(p.position.y > 0.5, "{landscape:?} : {p:?} dans l'eau");
            }
            for p in props.iter().filter(|p| p.model != "arche") {
                assert!(PROP_NAMES.contains(&p.model));
                let proj = g.track.project(flat(p.position));
                assert!(
                    proj.distance > proj.sample.half + SHOULDER + p.solid * 0.9,
                    "{landscape:?} {p:?}"
                );
                assert!(g.water_level(0.0, 0.0).is_none_or(|w| p.position.y > w));
            }
        }
    }
}
