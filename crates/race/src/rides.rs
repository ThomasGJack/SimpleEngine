//! Motos et bateaux de la grille, avec leur pilote. La machine d'une moto est dessinée d'après
//! ses pièces (`se_vehicle::workshop`) ; la coque d'un bateau suit la longueur, la largeur et le
//! creux de sa pièce « coque ». L'avant regarde vers −Z, l'origine est celle de la physique.

use glam::Vec3;
use se_gen::{Material, Mesh, Model, read_glb, shapes};
use se_vehicle::Built;
use se_vehicle::workshop::{PartKind, glb};

use crate::RaceError;
use crate::cars::loft;
use crate::mesh::{glowing, material};
use crate::settings::{CarSpec, CarStyle, Family};

/// Modèle de `spec`, dont la physique est `built`.
///
/// # Errors
/// Couleur illisible, ou dessin de l'atelier illisible.
pub fn ride_model(spec: &CarSpec, built: &Built) -> Result<Model, RaceError> {
    let rgb = spec.rgb()?;
    if spec.style.family() == Family::Boat {
        return Ok(boat(spec.style, rgb, built));
    }
    let mut design = built.design.clone();
    design.color.clone_from(&spec.color);
    let name = format!("moto_{}", spec.style.name());
    let mut model = read_glb(&glb(&name, &design)).map_err(RaceError::Settings)?;
    model.name = name;
    let seat = design
        .parts
        .iter()
        .find(|p| p.kind == PartKind::Seat)
        .map_or(Vec3::new(0.0, 0.8, 0.12), |p| Vec3::from(p.position));
    // Selle et guidon tels que l'atelier les dessine sous et devant le siège.
    let at = |x: f32, y: f32, z: f32| seat + Vec3::new(x, y, z);
    let (crouch, legs) = match spec.style {
        CarStyle::Scooter => (0.0, [(-0.3, -0.38), (-0.72, -0.3)]),
        CarStyle::MotoCross => (0.35, [(-0.3, -0.3), (-0.62, 0.06)]),
        _ => (1.0, [(-0.27, -0.27), (-0.56, 0.2)]),
    };
    let pose = Pose {
        hips: at(0.0, -0.2, 0.14),
        neck: at(0.0, 0.32 - 0.12 * crouch, -0.02 - 0.2 * crouch),
        hand: at(0.3, -0.1, -0.49),
        knee: at(0.22, legs[0].0, legs[0].1),
        foot: at(0.17, legs[1].0, legs[1].1),
        helmet: true,
    };
    rider(&mut model, rgb, &pose);
    Ok(model)
}

/// Posture d'un pilote : le côté gauche est le miroir du côté droit.
struct Pose {
    hips: Vec3,
    neck: Vec3,
    hand: Vec3,
    knee: Vec3,
    foot: Vec3,
    helmet: bool,
}

/// Membre : tronc de cône arrondi aux deux bouts, de `a` (rayon `ra`) à `b` (rayon `rb`).
fn limb(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Mesh {
    const SIDES: usize = 12;
    const CAP: usize = 4;
    let axis = (b - a).normalize_or(Vec3::Y);
    let (u, v) = axis.any_orthonormal_pair();
    let mut m = Mesh::default();
    let mut ring = |center: Vec3, radius: f32| {
        for i in 0..SIDES {
            let t = i as f32 / SIDES as f32 * std::f32::consts::TAU;
            let p = center + (u * t.cos() + v * t.sin()) * radius;
            m.positions.push(p.to_array());
        }
    };
    let turn = |k: usize| k as f32 / CAP as f32 * std::f32::consts::FRAC_PI_2;
    for k in 0..=CAP {
        ring(a - axis * ra * turn(k).cos(), ra * turn(k).sin().max(0.01));
    }
    for k in 0..=CAP {
        ring(b + axis * rb * turn(k).sin(), rb * turn(k).cos().max(0.01));
    }
    let n = SIDES as u32;
    for r in 0..(2 * CAP + 1) as u32 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (p, q) = (r * n + i, r * n + j);
            m.indices.extend_from_slice(&[p, q, p + n, q, q + n, p + n]);
        }
    }
    m.smooth_normals();
    m
}

/// Pilote : combinaison à la couleur de l'engin, gants, bottes, casque et visière.
fn rider(model: &mut Model, rgb: [u8; 3], pose: &Pose) {
    let suit = material("combinaison", [34, 36, 42], 0.7, 0.0);
    let vest = material("gilet", rgb, 0.55, 0.0);
    let leather = material("gants", [20, 20, 22], 0.6, 0.0);
    let shell = material("casque", rgb, 0.2, 0.1);
    let visor = material("visiere", [14, 16, 20], 0.05, 0.0);
    let spine = pose.neck - pose.hips;
    let chest = pose.hips + spine * 0.72;
    model.add(&suit, &limb(pose.hips, pose.hips + spine * 0.4, 0.15, 0.14));
    model.add(&vest, &limb(pose.hips + spine * 0.35, chest, 0.145, 0.165));
    for side in [-1.0, 1.0] {
        let m = |p: Vec3| Vec3::new(p.x * side, p.y, p.z);
        let across = Vec3::X * side;
        let shoulder = chest + spine * 0.08 + across * 0.18;
        let hand = m(pose.hand);
        // Coude fléchi, un peu dehors et vers le bas.
        let elbow = (shoulder + hand) * 0.5 + across * 0.08 - Vec3::Y * 0.07;
        model.add(&vest, &limb(shoulder, elbow, 0.068, 0.05));
        model.add(&suit, &limb(elbow, hand, 0.05, 0.036));
        model.add(&leather, &limb(hand, hand + Vec3::Z * -0.03, 0.045, 0.045));
        let hip = pose.hips + across * 0.1;
        let (knee, foot) = (m(pose.knee), m(pose.foot));
        model.add(&suit, &limb(hip, knee, 0.095, 0.066));
        model.add(&suit, &limb(knee, foot, 0.066, 0.05));
        let sole = foot - Vec3::Y * 0.03;
        model.add(
            &leather,
            &limb(sole + Vec3::Z * 0.04, sole - Vec3::Z * 0.15, 0.052, 0.045),
        );
    }
    let head = pose.neck + Vec3::new(0.0, 0.15, -0.05);
    model.add(&suit, &limb(chest, head, 0.07, 0.06));
    let ball = |r: [f32; 3], at: Vec3| shapes::sphere(1.0, 14, 20).placed(at.to_array(), r, 0.0);
    if pose.helmet {
        model.add(&shell, &ball([0.135, 0.15, 0.16], head));
        model.add(
            &visor,
            &ball([0.128, 0.066, 0.125], head + Vec3::new(0.0, 0.025, -0.048)),
        );
        model.add(
            &shell,
            &ball([0.115, 0.085, 0.135], head + Vec3::new(0.0, -0.066, -0.038)),
        );
    } else {
        let skin = material("peau", [196, 150, 122], 0.6, 0.0);
        let hair = material("cheveux", [58, 42, 32], 0.85, 0.0);
        model.add(&skin, &ball([0.095, 0.125, 0.11], head));
        model.add(
            &hair,
            &ball([0.103, 0.1, 0.115], head + Vec3::new(0.0, 0.05, 0.02)),
        );
    }
}

/// Pavé posé sur `base` (centre de sa face du bas).
fn block(size: [f32; 3], [x, y, z]: [f32; 3]) -> Mesh {
    shapes::cuboid(size).placed([x, y + size[1] * 0.5, z], [1.0; 3], 0.0)
}

/// Nappe entre des lignes de points de même longueur, lissée ; `both` la rend visible des deux
/// côtés. La face visible est celle d'où les points d'une ligne vont de gauche à droite quand
/// les lignes s'éloignent.
fn sheet(rows: &[Vec<Vec3>], both: bool) -> Mesh {
    let mut m = Mesh::default();
    let n = rows.first().map_or(0, Vec::len) as u32;
    for p in rows.iter().flatten() {
        m.positions.push(p.to_array());
    }
    for r in 0..(rows.len() as u32).saturating_sub(1) {
        for i in 0..n.saturating_sub(1) {
            let a = r * n + i;
            m.indices
                .extend_from_slice(&[a, a + 1, a + n, a + 1, a + n + 1, a + n]);
        }
    }
    m.smooth_normals();
    if both {
        let mut back = m.clone();
        for t in back.indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
        for v in &mut back.normals {
            *v = v.map(|c| -c);
        }
        m.append(&back);
    }
    m
}

/// Forme d'une coque en V : longueur, demi-largeur, demi-creux.
struct Hull {
    length: f32,
    half: f32,
    deep: f32,
}

impl Hull {
    /// Section à la place `t` (0 : étrave, 1 : tableau arrière) : demi-largeur et hauteur du
    /// pont, demi-largeur et hauteur du bouchain, hauteur de la quille.
    fn at(&self, t: f32) -> [f32; 5] {
        let beam = (t * 1.55).min(1.0);
        let full = (1.0 - (1.0 - beam).powi(2)).sqrt() * (1.0 - 0.1 * (t - 0.6).max(0.0) / 0.4);
        let rise = (1.0 - t / 0.55).max(0.0);
        [
            self.half * full.max(0.015),
            self.deep * (0.72 + 0.4 * rise.powf(1.4)),
            self.half * 0.86 * (full - 0.35 * rise).max(0.01),
            self.deep * (-0.35 + 0.95 * rise.powi(2)),
            self.deep * (-1.0 + 1.75 * rise.powi(3)),
        ]
    }

    fn z(&self, t: f32) -> f32 {
        (t - 0.5) * self.length
    }

    /// Bande de coque entre deux profils, des deux côtés ; `line(section, côté)` place un bord.
    fn band(
        &self,
        from: f32,
        to: f32,
        a: impl Fn([f32; 5]) -> [f32; 2],
        b: impl Fn([f32; 5]) -> [f32; 2],
    ) -> Mesh {
        const STEPS: usize = 24;
        let mut mesh = Mesh::default();
        for side in [-1.0f32, 1.0] {
            let rows: Vec<Vec<Vec3>> = (0..=STEPS)
                .map(|i| {
                    // Le bord droit se parcourt à l'envers : la face visible reste dehors.
                    let k = i as f32 / STEPS as f32;
                    let t = from + (to - from) * if side > 0.0 { k } else { 1.0 - k };
                    let s = self.at(t);
                    [a(s), b(s)]
                        .map(|[x, y]| Vec3::new(x * side, y, self.z(t)))
                        .to_vec()
                })
                .collect();
            mesh.append(&sheet(&rows, false));
        }
        mesh
    }
}

/// Bateau de course : coque en V, pont, cockpit ou selle, moteur et pilote.
fn boat(style: CarStyle, rgb: [u8; 3], built: &Built) -> Model {
    let size = built
        .design
        .parts
        .iter()
        .find(|p| p.kind == PartKind::Hull)
        .map_or(Vec3::new(2.2, 0.9, 6.0), |p| Vec3::from(p.size));
    let hull = Hull {
        length: size.z,
        half: size.x * 0.5,
        deep: size.y * 0.5,
    };
    let mut model = Model {
        name: format!("bateau_{}", style.name()),
        ..Model::default()
    };
    let paint = material("coque", rgb, 0.2, 0.1);
    let white = material("carene", [236, 238, 240], 0.3, 0.0);
    let trim = material("liston", [28, 30, 34], 0.55, 0.0);
    // Flancs peints, carène blanche, liston.
    model.add(
        &paint,
        &hull.band(0.0, 1.0, |s| [s[0], s[1]], |s| [s[2], s[3]]),
    );
    model.add(
        &white,
        &hull.band(0.0, 1.0, |s| [s[2], s[3]], |s| [0.0, s[4]]),
    );
    model.add(
        &trim,
        &hull.band(
            0.0,
            1.0,
            |s| [s[0] + 0.03, s[1] + 0.01],
            |s| [s[0] + 0.02, s[1] - 0.08],
        ),
    );
    let [beam, deck, low, chine, keel] = hull.at(1.0);
    let back = hull.z(1.0);
    let transom = [
        vec![
            Vec3::new(-beam, deck, back),
            Vec3::new(0.0, deck, back),
            Vec3::new(beam, deck, back),
        ],
        vec![
            Vec3::new(-low, chine, back),
            Vec3::new(0.0, keel, back),
            Vec3::new(low, chine, back),
        ],
    ];
    model.add(&paint, &sheet(&transom, true));
    if style == CarStyle::JetSki {
        saddle_craft(&mut model, &hull, rgb, [&paint, &white, &trim]);
    } else {
        cockpit(
            &mut model,
            &hull,
            rgb,
            style == CarStyle::Launch,
            [&paint, &white, &trim],
        );
    }
    model
}

/// Jet-ski : pont fermé, capot et selle au milieu, guidon, pilote à califourchon.
fn saddle_craft(
    model: &mut Model,
    hull: &Hull,
    rgb: [u8; 3],
    [paint, white, trim]: [&Material; 3],
) {
    model.add(
        white,
        &hull.band(0.0, 1.0, |s| [0.0, s[1]], |s| [s[0] + 0.03, s[1] + 0.01]),
    );
    let deck = hull.deep * 0.72;
    let hood = [
        (hull.z(0.1), 0.1, deck - 0.1, deck + 0.12),
        (hull.z(0.25), hull.half * 0.5, deck - 0.1, deck + 0.32),
        (hull.z(0.4), hull.half * 0.48, deck - 0.1, deck + 0.5),
        (hull.z(0.47), hull.half * 0.36, deck - 0.1, deck + 0.42),
        (hull.z(0.55), 0.2, deck - 0.1, deck + 0.36),
        (hull.z(0.88), 0.22, deck - 0.1, deck + 0.38),
        (hull.z(0.94), 0.16, deck - 0.1, deck + 0.2),
    ];
    model.add(paint, &loft(&hood, 2.8));
    let seat = [
        (hull.z(0.5), 0.12, deck + 0.3, deck + 0.41),
        (hull.z(0.6), 0.19, deck + 0.3, deck + 0.42),
        (hull.z(0.86), 0.2, deck + 0.3, deck + 0.46),
        (hull.z(0.9), 0.14, deck + 0.3, deck + 0.42),
    ];
    model.add(trim, &loft(&seat, 3.0));
    let bar = Vec3::new(0.0, deck + 0.68, hull.z(0.41));
    model.add(
        trim,
        &limb(bar - Vec3::new(0.0, 0.25, 0.08), bar, 0.05, 0.04),
    );
    for side in [-1.0, 1.0] {
        let grip = bar + Vec3::new(side * 0.36, 0.02, 0.08);
        model.add(trim, &limb(bar, grip, 0.018, 0.022));
        let mirror = Vec3::new(side * hull.half * 0.5, deck + 0.5, hull.z(0.33));
        model.add(
            paint,
            &limb(mirror, mirror + Vec3::X * side * 0.12, 0.05, 0.045),
        );
    }
    let hips = Vec3::new(0.0, deck + 0.56, hull.z(0.61));
    let pose = Pose {
        hips,
        neck: hips + Vec3::new(0.0, 0.52, -0.16),
        hand: bar + Vec3::new(0.32, 0.03, 0.08),
        knee: hips + Vec3::new(0.3, -0.12, -0.38),
        foot: Vec3::new(0.34, deck + 0.08, hips.z - 0.1),
        helmet: true,
    };
    rider(model, rgb, &pose);
}

/// Cockpit ouvert : plage avant, plats-bords, plancher, pare-brise, sièges, pilote, hors-bord.
/// `large` ajoute le toit d'une vedette.
fn cockpit(
    model: &mut Model,
    hull: &Hull,
    rgb: [u8; 3],
    large: bool,
    [paint, white, trim]: [&Material; 3],
) {
    let glass = material("vitres", [22, 28, 34], 0.05, 0.0);
    let cushion = material("sellerie", [226, 218, 204], 0.7, 0.0);
    let floor = material("plancher", [150, 112, 78], 0.6, 0.0);
    let metal = material("inox", [196, 200, 206], 0.2, 0.95);
    let k = hull.deep / 0.45;
    let (open, end) = (0.42, 0.9);
    let inside = |s: [f32; 5]| [(s[0] - 0.24 * k).max(0.0), s[1]];
    let edge = |s: [f32; 5]| [s[0] + 0.03, s[1] + 0.01];
    let ground = -0.18 * k;
    // Plage avant, légèrement bombée au milieu, plats-bords et plage arrière.
    let crown = |s: [f32; 5]| [0.0, s[1] + s[0] * 0.09];
    model.add(white, &hull.band(0.0, open, crown, edge));
    model.add(white, &hull.band(open, end, inside, edge));
    model.add(white, &hull.band(end, 1.0, |s| [0.0, s[1]], edge));
    // Baignoire : parois, plancher, cloisons.
    model.add(
        white,
        &hull.band(open, end, |s| [inside(s)[0], ground], inside),
    );
    model.add(
        &floor,
        &hull.band(open, end, |_| [0.0, ground], |s| [inside(s)[0], ground]),
    );
    for t in [open, end] {
        let s = hull.at(t);
        let [x, y] = inside(s);
        let top = if t < end { crown(s)[1] } else { y };
        let wall = [
            vec![
                Vec3::new(-x, y, hull.z(t)),
                Vec3::new(0.0, top, hull.z(t)),
                Vec3::new(x, y, hull.z(t)),
            ],
            vec![
                Vec3::new(-x, ground, hull.z(t)),
                Vec3::new(0.0, ground, hull.z(t)),
                Vec3::new(x, ground, hull.z(t)),
            ],
        ];
        model.add(white, &sheet(&wall, true));
    }
    // Bandes de course sur la plage avant.
    for side in [-1.0f32, 1.0] {
        let rows: Vec<Vec<Vec3>> = (0..=12)
            .map(|i| {
                let t = 0.12 + (open - 0.13) * i as f32 / 12.0;
                let s = hull.at(1.0f32.min(t));
                let y = |x: f32| s[1] + (s[0] - x) * 0.09 + 0.012;
                let (a, b) = (0.05 * k, 0.2 * k);
                let (a, b) = if side > 0.0 { (a, b) } else { (-b, -a) };
                [b, a].map(|x| Vec3::new(x, y(x.abs()), hull.z(t))).to_vec()
            })
            .collect();
        model.add(paint, &sheet(&rows, true));
    }
    // Pare-brise enveloppant, incliné vers l'arrière.
    let base = hull.at(open);
    let wide = base[0] - 0.12 * k;
    let arc = |scale: f32, y: f32, z: f32| -> Vec<Vec3> {
        (0..=16)
            .map(|i| {
                let a = (i as f32 / 16.0 * 2.0 - 1.0) * 1.35;
                let x = a.sin() / 1.35f32.sin() * wide * scale;
                Vec3::new(x, y, z - (a.cos() - 0.22) * 0.62 * k)
            })
            .collect()
    };
    let (foot, rise) = (base[1] + 0.02, 0.42 * k);
    let low = arc(1.0, foot, hull.z(open) + 0.35 * k);
    let high = arc(0.88, foot + rise, hull.z(open) + 0.62 * k);
    for pair in high.windows(2) {
        model.add(&metal, &limb(pair[0], pair[1], 0.018, 0.018));
    }
    model.add(&glass, &sheet(&[low, high], true));
    // Tableau de bord, volant, sièges, banquette.
    let dash = hull.z(open) + 0.2 * k;
    model.add(
        trim,
        &shapes::cuboid([wide * 1.7, 0.3 * k, 0.4 * k]).placed(
            [0.0, base[1] - 0.24 * k, dash],
            [1.0; 3],
            0.0,
        ),
    );
    let z = hull.z(open) + 1.15 * k;
    let place = hull.half * 0.42;
    for side in [-1.0, 1.0] {
        let x = side * place;
        for (size, y, back) in [
            ([0.52, 0.16, 0.5], ground + 0.32, 0.0),
            ([0.52, 0.56, 0.13], ground + 0.44, 0.3),
        ] {
            model.add(&cushion, &block(size, [x, y, z + back]));
        }
        model.add(trim, &block([0.3, 0.32, 0.3], [x, ground, z]));
    }
    let bench = inside(hull.at(0.84))[0] * 1.9;
    model.add(
        &cushion,
        &block([bench, 0.44, 0.5], [0.0, ground, hull.z(0.84)]),
    );
    let hips = Vec3::new(place, ground + 0.58, z + 0.08);
    let wheel = Vec3::new(place, hips.y + 0.24, z - 0.42);
    for i in 0..12 {
        let at = |i: usize| {
            let a = i as f32 / 12.0 * std::f32::consts::TAU;
            wheel + Vec3::new(a.cos() * 0.17, a.sin() * 0.15, -a.sin() * 0.08)
        };
        model.add(trim, &limb(at(i), at(i + 1), 0.016, 0.016));
    }
    let mut pilot = Model::default();
    let pose = Pose {
        hips: hips - Vec3::X * place,
        neck: Vec3::new(0.0, hips.y + 0.52, z + 0.06),
        hand: Vec3::new(0.16, wheel.y + 0.02, wheel.z + 0.03),
        knee: Vec3::new(0.12, hips.y - 0.02, z - 0.36),
        foot: Vec3::new(0.12, ground + 0.08, z - 0.5),
        helmet: !large,
    };
    rider(&mut pilot, rgb, &pose);
    for part in pilot.parts {
        model.add(
            &part.material,
            &part.mesh.placed([place, 0.0, 0.0], [1.0; 3], 0.0),
        );
    }
    if large {
        // Toit rigide sur quatre montants.
        let (front, rear) = (hull.z(open) + 0.55 * k, hull.z(0.72));
        let (roof, half) = (ground + 2.05, hull.half * 0.74);
        for (x, z) in [(-half, front), (half, front), (-half, rear), (half, rear)] {
            model.add(
                &metal,
                &limb(
                    Vec3::new(x, base[1], z),
                    Vec3::new(x * 0.94, roof, z),
                    0.03,
                    0.03,
                ),
            );
        }
        let top = [
            (front - 0.3, half * 0.86, roof - 0.02, roof + 0.05),
            (front + 0.3, half * 1.1, roof - 0.03, roof + 0.11),
            (rear, half * 1.1, roof - 0.03, roof + 0.11),
            (rear + 0.3, half, roof - 0.02, roof + 0.06),
        ];
        model.add(paint, &loft(&top, 4.0));
    }
    outboard(model, hull, k, [paint, trim, &metal]);
}

/// Moteur hors-bord : capot galbé, embase et hélice, au tableau arrière ; feux de navigation.
fn outboard(model: &mut Model, hull: &Hull, k: f32, [paint, trim, metal]: [&Material; 3]) {
    let back = hull.z(1.0);
    let deck = hull.at(1.0)[1];
    let cowl = [
        (back - 0.06 * k, 0.15 * k, deck + 0.02 * k, deck + 0.36 * k),
        (back + 0.1 * k, 0.23 * k, deck - 0.04 * k, deck + 0.48 * k),
        (back + 0.38 * k, 0.21 * k, deck - 0.02 * k, deck + 0.42 * k),
        (back + 0.5 * k, 0.12 * k, deck + 0.06 * k, deck + 0.28 * k),
    ];
    model.add(trim, &loft(&cowl, 3.0));
    let band = [
        (back + 0.02 * k, 0.215 * k, deck + 0.16 * k, deck + 0.26 * k),
        (back + 0.14 * k, 0.24 * k, deck + 0.14 * k, deck + 0.26 * k),
        (back + 0.4 * k, 0.215 * k, deck + 0.15 * k, deck + 0.25 * k),
    ];
    model.add(paint, &loft(&band, 4.0));
    let (top, foot) = (deck, -1.3 * hull.deep);
    let leg = block(
        [0.13 * k, top - foot, 0.26 * k],
        [0.0, foot, back + 0.17 * k],
    );
    model.add(trim, &leg);
    let hub = Vec3::new(0.0, foot + 0.02, back + 0.05 * k);
    model.add(
        trim,
        &limb(hub, hub + Vec3::Z * 0.3 * k, 0.05 * k, 0.045 * k),
    );
    for i in 0..3 {
        let a = i as f32 / 3.0 * std::f32::consts::TAU;
        let tip = Vec3::new(a.sin(), a.cos(), 0.0) * 0.17 * k;
        let root = hub + Vec3::Z * 0.32 * k;
        model.add(metal, &limb(root, root + tip, 0.02 * k, 0.045 * k));
    }
    // Rouge à bâbord, vert à tribord, blanc derrière.
    let bow = hull.at(0.12);
    for (side, color) in [(-1.0, [200, 20, 24]), (1.0, [20, 170, 60])] {
        let at = Vec3::new(side * bow[0], bow[1] + 0.03, hull.z(0.12));
        model.add(
            &glowing(
                if side < 0.0 {
                    "feu babord"
                } else {
                    "feu tribord"
                },
                color,
                0.8,
            ),
            &limb(at, at, 0.045, 0.045),
        );
    }
    let mast = Vec3::new(hull.half * 0.7, deck, back - 0.12);
    model.add(metal, &limb(mast, mast + Vec3::Y * 0.7, 0.012, 0.012));
    let lamp = mast + Vec3::Y * 0.74;
    model.add(
        &glowing("feu de poupe", [250, 250, 240], 1.0),
        &limb(lamp, lamp, 0.04, 0.04),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_vehicle::VehicleParams;

    #[test]
    fn rides_match_their_physics_and_carry_a_pilot() {
        for style in CarStyle::ALL {
            if style.family() == Family::Car {
                continue;
            }
            let spec = CarSpec {
                style: *style,
                ..CarSpec::default()
            };
            let VehicleParams::Built(built) = spec.params() else {
                panic!("{style:?} : pièces attendues");
            };
            let model = ride_model(&spec, &built).unwrap();
            let (lo, hi) = model.bounds().unwrap();
            assert!(
                (hi[2] - lo[2] - built.size[2]).abs() < 0.75,
                "{style:?} {lo:?} {hi:?}"
            );
            assert!(
                (lo[1] - built.low[1]).abs() < 0.3,
                "{style:?} {lo:?} {:?}",
                built.low
            );
            assert!(
                hi[0] - lo[0] < built.size[0] + 0.45,
                "{style:?} {lo:?} {hi:?}"
            );
            // Un pilote dépasse de la machine, sans rien flotter au-dessus.
            assert!(hi[1] > 0.9 && hi[1] < 2.6, "{style:?} {hi:?}");
            assert!(
                model.triangle_count() < 40_000,
                "{style:?} {}",
                model.triangle_count()
            );
            for part in &model.parts {
                assert!(part.mesh.positions.iter().flatten().all(|v| v.is_finite()));
            }
        }
    }
}
