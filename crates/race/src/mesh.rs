//! Modèles `.glb` de la route et du terrain, calculés d'après le sol de la physique.

use glam::{Vec2, Vec3};
use se_gen::{Material, Mesh, Model, value_noise};
use se_vehicle::Ground;

use crate::ground::{RaceGround, natural_height, shore_height, smooth};
use crate::settings::{Landscape, RaceGame, RaceMode};
use crate::sim::{finish_line, grid_place, start_line};
use crate::track::{SHOULDER, Sample, Track};

/// Côté de la texture du terrain (pixels).
const TEXTURE: u32 = 1024;
/// Bande de terrain fin de chaque côté de la route (m au-delà du bord roulable).
const VERGE: f32 = 12.0;

/// Matériau simple.
#[must_use]
pub fn material(name: &str, srgb: [u8; 3], roughness: f32, metallic: f32) -> Material {
    let l = srgb.map(linear);
    Material {
        name: name.to_owned(),
        base_color: [l[0], l[1], l[2], 1.0],
        roughness,
        metallic,
        emissive: [0.0; 3],
        texture: None,
    }
}

/// Matériau qui éclaire de sa propre couleur ; `strength` de 0 à 1.
#[must_use]
pub fn glowing(name: &str, srgb: [u8; 3], strength: f32) -> Material {
    let base = material(name, srgb, 0.3, 0.0);
    let [r, g, b, _] = base.base_color;
    Material {
        emissive: [r, g, b].map(|v| v * strength),
        ..base
    }
}

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Ajoute un quadrilatère `[a, b, c, d]` (sens trigonométrique vu de `up`).
fn quad(mesh: &mut Mesh, corners: [Vec3; 4], up: Vec3) {
    let base = mesh.positions.len() as u32;
    let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
    let flip = normal.dot(up) < 0.0;
    let normal = if flip { -normal } else { normal }.normalize_or(up);
    for c in corners {
        mesh.positions.push(c.into());
        mesh.normals.push(normal.into());
    }
    let order = if flip {
        [0, 2, 1, 0, 3, 2]
    } else {
        [0, 1, 2, 0, 2, 3]
    };
    mesh.indices.extend(order.map(|i| base + i));
}

/// Ruban le long de la route entre deux écarts latéraux, posé `lift` m au-dessus.
struct Ribbon<'a> {
    track: &'a Track,
    from: f32,
    to: f32,
}

impl Ribbon<'_> {
    /// Échantillons du ruban, tous les pas de la route, bouts compris.
    fn samples(&self) -> Vec<Sample> {
        let step = self.track.step();
        let count = ((self.to - self.from) / step).round().max(1.0) as usize;
        (0..=count)
            .map(|i| {
                self.track
                    .sample(self.from + (self.to - self.from) * i as f32 / count as f32)
            })
            .collect()
    }

    fn mesh(&self, side: impl Fn(&Sample) -> (f32, f32), lift: f32) -> Mesh {
        let mut m = Mesh::default();
        let samples = self.samples();
        for s in &samples {
            let (a, b) = side(s);
            let along = Vec3::new(s.dir.x, 0.0, s.dir.y);
            let across = s.at(1.0) - s.position;
            let normal = across.cross(along).normalize_or(Vec3::Y);
            for lateral in [a, b] {
                m.positions.push((s.at(lateral) + Vec3::Y * lift).into());
                m.normals.push(normal.into());
            }
        }
        for i in 0..samples.len() as u32 - 1 {
            let k = i * 2;
            m.indices
                .extend_from_slice(&[k, k + 1, k + 2, k + 1, k + 3, k + 2]);
        }
        m
    }
}

/// Longueur à couvrir : le tour complet d'un circuit (le dernier point rejoint le premier).
fn whole(track: &Track) -> Ribbon<'_> {
    Ribbon {
        track,
        from: 0.0,
        // `sample` ramène la longueur exacte à 0 : la route se referme sans trou.
        to: track.length,
    }
}

/// Écart entre deux bouées d'une ligne droite (m) ; moitié moins en virage.
const BUOY_GAP: f32 = 16.0;

/// Circuit sur l'eau : deux lignes de bouées, plus serrées et plus grosses en virage, et un
/// boudin flottant là où passent les glissières d'une route.
fn channel_model(ground: &RaceGround, game: &RaceGame) -> Model {
    let track = &ground.track;
    let mut model = Model {
        name: "circuit".to_owned(),
        ..Model::default()
    };
    let red = material("bouee_rouge", [214, 42, 30], 0.42, 0.0);
    let green = material("bouee_verte", [26, 140, 74], 0.42, 0.0);
    let yellow = material("bouee_jaune", [246, 186, 26], 0.42, 0.0);
    let white = material("bouee_blanche", [240, 240, 236], 0.42, 0.0);
    // Bouée conique et son collier ; la grosse, en virage, est un cylindre gonflé.
    let cone = |p: Vec3| {
        let mut body = se_gen::shapes::frustum(0.42, 0.14, 1.15, 14);
        body.append(&se_gen::shapes::sphere(0.14, 5, 10).placed([0.0, 1.15, 0.0], [1.0; 3], 0.0));
        body.placed([p.x, -0.25, p.z], [1.0; 3], 0.0)
    };
    let collar =
        |p: Vec3| se_gen::shapes::cylinder(0.5, 0.16, 14).placed([p.x, -0.02, p.z], [1.0; 3], 0.0);
    let big = |p: Vec3, y: f32, tall: f32| {
        se_gen::shapes::cylinder(0.75, tall, 18).placed([p.x, y, p.z], [1.0; 3], 0.0)
    };
    // Rouge à gauche, vert à droite, comme un chenal ; jaune dans les virages.
    for (side, paint) in [(-1.0f32, &red), (1.0, &green)] {
        let mut s = 0.0;
        while s < track.length - BUOY_GAP * 0.25 {
            let sample = track.sample(s);
            let p = sample.at(side * sample.half);
            if sample.curvature.abs() > 1.0 / 90.0 {
                model.add(&yellow, &big(p, -0.4, 1.0));
                model.add(&white, &big(p, 0.6, 0.35));
                model.add(&yellow, &big(p, 0.95, 0.5));
                s += BUOY_GAP * 0.5;
            } else {
                model.add(paint, &cone(p));
                model.add(&white, &collar(p));
                s += BUOY_GAP;
            }
        }
    }
    if game.barriers {
        let samples = whole(track).samples();
        for side in [-1.0f32, 1.0] {
            for (i, w) in samples.windows(2).enumerate() {
                let line = |s: &Sample| {
                    let p = s.at(side * RaceGround::barrier_line(s.half));
                    Vec3::new(p.x, 0.0, p.z)
                };
                let (a, b) = (line(&w[0]), line(&w[1]));
                let length = a.distance(b);
                if length < 0.05 {
                    continue;
                }
                let middle = (a + b) * 0.5;
                let yaw = (b.x - a.x).atan2(b.z - a.z);
                let tube = se_gen::shapes::cylinder(0.24, length * 0.96, 10)
                    .rotated(0, std::f32::consts::FRAC_PI_2)
                    .placed([0.0, 0.0, -length * 0.48], [1.0; 3], 0.0)
                    .placed([middle.x, 0.06, middle.z], [1.0; 3], yaw);
                model.add(if i % 4 < 2 { &yellow } else { &white }, &tube);
            }
        }
    }
    model
}

/// Route : chaussée, bas-côtés, lignes, vibreurs, grille de départ, glissières ; des bouées sur
/// l'eau.
#[must_use]
pub fn road_model(ground: &RaceGround, game: &RaceGame) -> Model {
    if ground.water {
        return channel_model(ground, game);
    }
    let track = &ground.track;
    let mut model = Model {
        name: "circuit".to_owned(),
        ..Model::default()
    };
    let asphalt = material("chaussee", [62, 64, 68], 0.86, 0.0);
    let gravel = match game.landscape {
        Landscape::Island => material("bas_cote", [196, 178, 138], 0.95, 0.0),
        Landscape::Desert => material("bas_cote", [186, 148, 104], 0.95, 0.0),
        Landscape::City => material("bas_cote", [150, 150, 148], 0.9, 0.0),
        _ => material("bas_cote", [128, 116, 98], 0.95, 0.0),
    };
    let white = material("peinture_blanche", [232, 232, 228], 0.9, 0.0);
    let red = material("peinture_rouge", [186, 28, 30], 0.6, 0.0);
    let yellow = material("peinture_jaune", [226, 176, 40], 0.6, 0.0);

    let road = whole(track);
    model.add(&asphalt, &road.mesh(|s| (-s.half, s.half), 0.0));
    for side in [-1.0f32, 1.0] {
        let edge = |s: &Sample, a: f32, b: f32| {
            let (a, b) = (side * (s.half + a), side * (s.half + b));
            (a.min(b), a.max(b))
        };
        model.add(&gravel, &road.mesh(|s| edge(s, 0.0, SHOULDER + 0.1), 0.0));
        model.add(&white, &road.mesh(|s| edge(s, -0.45, -0.3), 0.02));
        // Vibreurs rouges et blancs dans les virages.
        let step = track.step();
        let mut i = 0usize;
        while (i as f32) < track.length / step - 0.5 {
            let s0 = i as f32 * step;
            if track.sample(s0 + step * 0.5).curvature.abs() > 1.0 / 110.0 {
                let piece = Ribbon {
                    track,
                    from: s0,
                    to: s0 + step,
                };
                let mesh = piece.mesh(|s| edge(s, -0.25, 0.75), 0.045);
                model.add(if i.is_multiple_of(2) { &red } else { &white }, &mesh);
            }
            i += 1;
        }
    }

    // Route ordinaire : ligne discontinue au milieu.
    let ordinary = !track.closed || matches!(game.mode, RaceMode::FreeRoam | RaceMode::Pursuit);
    if ordinary {
        let mut s = 0.0;
        while s + 4.0 < track.length {
            let dash = Ribbon {
                track,
                from: s,
                to: s + 4.0,
            };
            model.add(&yellow, &dash.mesh(|_| (-0.08, 0.08), 0.02));
            s += 12.0;
        }
    }

    checkered(&mut model, track, start_line(track), &white);
    if !track.closed {
        checkered(&mut model, track, finish_line(track), &white);
    }
    // Emplacements de la grille.
    for slot in 0..game.cars.len() {
        let (s, lateral) = grid_place(track, slot);
        let front = Ribbon {
            track,
            from: track.wrap(s + 2.7),
            to: track.wrap(s + 2.7) + 0.2,
        };
        model.add(
            &white,
            &front.mesh(|_| (lateral - 1.2, lateral + 1.2), 0.02),
        );
        for x in [lateral - 1.2, lateral + 1.05] {
            let from = track.wrap(s + 0.9);
            let mark = Ribbon {
                track,
                from,
                to: from + 1.8,
            };
            model.add(&white, &mark.mesh(|_| (x, x + 0.15), 0.02));
        }
    }
    if game.barriers {
        barriers(&mut model, ground, game.landscape);
    }
    model
}

/// Damier en travers de la route.
fn checkered(model: &mut Model, track: &Track, s: f32, white: &Material) {
    let black = material("damier_noir", [24, 24, 26], 0.7, 0.0);
    let half = track.sample(s).half - 0.5;
    let columns = (half * 2.0 / 0.8).round().max(2.0) as usize;
    let width = half * 2.0 / columns as f32;
    for row in 0..3 {
        for column in 0..columns {
            let a = -half + column as f32 * width;
            let from = s + row as f32 * 0.8;
            let square = Ribbon {
                track,
                from,
                to: from + 0.8,
            };
            let paint = if (row + column).is_multiple_of(2) {
                white
            } else {
                &black
            };
            model.add(paint, &square.mesh(|_| (a, a + width), 0.025));
        }
    }
}

/// Glissières des deux côtés : lisse continue et poteaux, ou muret en ville.
fn barriers(model: &mut Model, ground: &RaceGround, landscape: Landscape) {
    let track = &ground.track;
    let city = landscape == Landscape::City;
    let rail = if city {
        material("muret", [172, 172, 168], 0.85, 0.0)
    } else {
        material("glissiere", [178, 184, 190], 0.38, 0.85)
    };
    let post = material("poteau", [92, 96, 100], 0.6, 0.4);
    let samples = whole(track).samples();
    for side in [-1.0f32, 1.0] {
        let line = |s: &Sample, out: f32| -> Vec3 {
            let p = s.at(side * (RaceGround::barrier_line(s.half) + out));
            Vec3::new(p.x, ground.height(p.x, p.z), p.z)
        };
        let (low, high, thick) = if city {
            (-0.2, 0.85, 0.35)
        } else {
            (0.42, 0.76, 0.09)
        };
        let mut mesh = Mesh::default();
        for w in samples.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            let (ia, ib) = (line(a, 0.0), line(b, 0.0));
            let (oa, ob) = (line(a, thick), line(b, thick));
            let y = |p: Vec3, h: f32| p + Vec3::Y * h;
            let out = (oa - ia).normalize_or(Vec3::X);
            quad(
                &mut mesh,
                [y(ia, low), y(ib, low), y(ib, high), y(ia, high)],
                -out,
            );
            quad(
                &mut mesh,
                [y(oa, low), y(ob, low), y(ob, high), y(oa, high)],
                out,
            );
            quad(
                &mut mesh,
                [y(ia, high), y(ib, high), y(ob, high), y(oa, high)],
                Vec3::Y,
            );
            if !city {
                quad(
                    &mut mesh,
                    [y(ia, low), y(ib, low), y(ob, low), y(oa, low)],
                    -Vec3::Y,
                );
            }
        }
        model.add(&rail, &mesh);
        if !city {
            let mut posts = Mesh::default();
            for s in samples.iter().step_by(2) {
                let p = line(s, thick + 0.06);
                posts.append(&se_gen::shapes::cuboid([0.1, 1.0, 0.1]).placed(
                    [p.x, p.y + 0.22, p.z],
                    [1.0; 3],
                    s.yaw(),
                ));
            }
            model.add(&post, &posts);
        }
    }
}

/// Teintes d'un paysage : sol plat, sol varié, pente raide, bord de route.
struct Palette {
    ground: [f32; 3],
    accent: [f32; 3],
    cliff: [f32; 3],
    edge: [f32; 3],
    far: [u8; 3],
}

fn palette(landscape: Landscape) -> Palette {
    match landscape {
        Landscape::Island => Palette {
            ground: [98.0, 128.0, 58.0],
            accent: [126.0, 142.0, 72.0],
            cliff: [142.0, 126.0, 104.0],
            edge: [150.0, 146.0, 92.0],
            far: [186, 170, 132],
        },
        Landscape::Forest => Palette {
            ground: [78.0, 106.0, 48.0],
            accent: [106.0, 118.0, 60.0],
            cliff: [116.0, 108.0, 94.0],
            edge: [112.0, 112.0, 66.0],
            far: [80, 104, 54],
        },
        Landscape::Desert => Palette {
            ground: [204.0, 164.0, 112.0],
            accent: [190.0, 142.0, 94.0],
            cliff: [160.0, 98.0, 66.0],
            edge: [196.0, 158.0, 112.0],
            far: [198, 156, 106],
        },
        Landscape::Mountain => Palette {
            ground: [94.0, 116.0, 62.0],
            accent: [122.0, 124.0, 82.0],
            cliff: [126.0, 122.0, 116.0],
            edge: [120.0, 118.0, 78.0],
            far: [112, 116, 98],
        },
        Landscape::City => Palette {
            ground: [146.0, 146.0, 142.0],
            accent: [134.0, 136.0, 134.0],
            cliff: [120.0, 120.0, 118.0],
            edge: [154.0, 152.0, 146.0],
            far: [132, 138, 120],
        },
    }
}

/// Bruit lissé précalculé sur une grille : assez rapide pour un million de pixels.
struct Lattice {
    side: usize,
    values: Vec<f32>,
}

impl Lattice {
    fn new(side: usize, seed: u64) -> Self {
        let values = (0..(side + 1) * (side + 1))
            .map(|i| {
                value_noise(
                    (i % (side + 1)) as f32,
                    (i / (side + 1)) as f32,
                    seed,
                    1 << 20,
                )
            })
            .collect();
        Self { side, values }
    }

    /// Valeur en (u, v) entre 0 et 1.
    fn at(&self, u: f32, v: f32) -> f32 {
        let (x, y) = (u * self.side as f32, v * self.side as f32);
        let ix = (x as usize).min(self.side - 1);
        let iy = (y as usize).min(self.side - 1);
        let (fx, fy) = (
            smooth(0.0, 1.0, x - ix as f32),
            smooth(0.0, 1.0, y - iy as f32),
        );
        let w = self.side + 1;
        let g = |a: usize, b: usize| self.values[(iy + b) * w + ix + a];
        let top = g(0, 0) + (g(1, 0) - g(0, 0)) * fx;
        let low = g(0, 1) + (g(1, 1) - g(0, 1)) * fx;
        top + (low - top) * fy
    }
}

fn blend(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

/// Couleur du sol vue du dessus, un pixel tous les ~80 cm.
fn terrain_texture(ground: &RaceGround, landscape: Landscape, seed: u64) -> Vec<u8> {
    let t = &ground.terrain;
    let size = t.max() - t.origin;
    let pal = palette(landscape);
    let broad = Lattice::new((size.max_element() / 60.0) as usize + 2, seed ^ 11);
    let mid = Lattice::new((size.max_element() / 11.0) as usize + 2, seed ^ 12);
    let fine = Lattice::new((size.max_element() / 2.2) as usize + 2, seed ^ 13);
    let sand = [222.0, 200.0, 152.0];
    let wet = [150.0, 134.0, 100.0];
    let snow = [236.0, 240.0, 245.0];
    let mut pixels = Vec::with_capacity((TEXTURE * TEXTURE * 3) as usize);
    for y in 0..TEXTURE {
        for x in 0..TEXTURE {
            let (u, v) = (
                (x as f32 + 0.5) / TEXTURE as f32,
                (y as f32 + 0.5) / TEXTURE as f32,
            );
            let p = t.origin + Vec2::new(u, v) * size;
            let h = t.height(p.x, p.y);
            let slope = Vec2::new(
                t.height(p.x + 2.0, p.y) - t.height(p.x - 2.0, p.y),
                t.height(p.x, p.y + 2.0) - t.height(p.x, p.y - 2.0),
            )
            .length()
                / 4.0;
            let d = t.road_distance(p.x, p.y);
            let (b, m, f) = (broad.at(u, v), mid.at(u, v), fine.at(u, v));
            let mut c = blend(pal.ground, pal.accent, b * 0.7 + m * 0.5);
            if !ground.water {
                c = blend(
                    pal.edge,
                    c,
                    smooth(SHOULDER - 0.5, SHOULDER + 5.0, d + (m - 0.5) * 3.0),
                );
            }
            let rocky = smooth(0.42, 0.7, slope + (m - 0.5) * 0.25);
            c = blend(c, pal.cliff, rocky);
            match landscape {
                Landscape::Island => {
                    let beach = 1.0 - smooth(1.6, 3.2, h + (m - 0.5) * 1.4);
                    c = blend(c, sand, beach * smooth(2.0, 10.0, d));
                    c = blend(c, wet, 1.0 - smooth(-0.3, 0.5, h));
                }
                Landscape::Mountain => {
                    let high = smooth(62.0, 84.0, h + (m - 0.5) * 24.0);
                    c = blend(c, snow, high * (1.0 - 0.6 * smooth(0.9, 1.4, slope)));
                }
                _ => {}
            }
            if ground.water {
                // Berges : sable, ou quais en ville ; vase sous la surface.
                let shore = if landscape == Landscape::City {
                    [160.0, 158.0, 152.0]
                } else {
                    sand
                };
                c = blend(c, shore, 1.0 - smooth(0.7, 1.9, h + (m - 0.5) * 0.9));
                c = blend(c, wet, 1.0 - smooth(-0.3, 0.4, h));
            }
            // Au bord de la carte, la teinte de l'horizon.
            let rim = (u.min(v)).min((1.0 - u).min(1.0 - v)) * size.max_element();
            c = blend(pal.far.map(f32::from), c, smooth(0.0, 60.0, rim));
            let shade = 0.9 + 0.12 * f + 0.08 * m;
            pixels.extend(c.map(|v| (v * shade).clamp(0.0, 255.0) as u8));
        }
    }
    let mut png = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png);
    // Une image RGB de la bonne taille s'encode toujours en mémoire.
    let _ = image::ImageEncoder::write_image(
        encoder,
        &pixels,
        TEXTURE,
        TEXTURE,
        image::ExtendedColorType::Rgb8,
    );
    png
}

/// Terrain autour de la route et horizon.
#[must_use]
pub fn terrain_model(ground: &RaceGround, game: &RaceGame) -> Model {
    let t = &ground.terrain;
    let size = t.max() - t.origin;
    let uv = |p: Vec2| -> [f32; 2] { ((p - t.origin) / size).into() };
    let mut land = Mesh::default();
    // Sous la route et ses bords, la grille s'efface : la bande fine prend le relais.
    let sunk = if ground.water {
        f32::NEG_INFINITY
    } else {
        SHOULDER + 2.5
    };
    for (i, h) in t.heights.iter().enumerate() {
        let p = t.origin + Vec2::new((i % t.nx) as f32, (i / t.nx) as f32) * t.cell;
        let y = if t.distances[i] < sunk { h - 0.8 } else { *h };
        land.positions.push([p.x, y, p.y]);
        land.uvs.push(uv(p));
    }
    for z in 0..t.nz as u32 - 1 {
        for x in 0..t.nx as u32 - 1 {
            let a = z * t.nx as u32 + x;
            let (b, c, d) = (a + 1, a + t.nx as u32, a + t.nx as u32 + 1);
            // Diagonale b–c, comme `Terrain::height`.
            land.indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    land.smooth_normals();

    // Bande fine : suit exactement le sol de la physique de part et d'autre de la route.
    let track = &ground.track;
    let samples = if ground.water {
        Vec::new()
    } else {
        whole(track).samples()
    };
    let steps = 9u32;
    let mut verge = Mesh::default();
    for side in [-1.0f32, 1.0] {
        let base = verge.positions.len() as u32;
        for s in &samples {
            for k in 0..=steps {
                let f = k as f32 / steps as f32;
                let p = s.at(side * (s.half + SHOULDER + VERGE * f));
                // Fondu avec la grille au bout de la bande.
                let y = ground.height(p.x, p.z) + 0.02 * (1.0 - f);
                verge.positions.push([p.x, y, p.z]);
                verge.normals.push(ground.normal(p.x, p.z).into());
                verge.uvs.push(uv(Vec2::new(p.x, p.z)));
            }
        }
        let w = steps + 1;
        for i in 0..(samples.len() as u32).saturating_sub(1) {
            for k in 0..steps {
                let a = base + i * w + k;
                let (b, c, d) = (a + 1, a + w, a + w + 1);
                // Dans l'intérieur d'un virage serré, la bande se replie : on ne garde que
                // les morceaux tournés vers le haut.
                for tri in [[a, b, c], [b, d, c]] {
                    let p = tri.map(|i| Vec3::from(verge.positions[i as usize]));
                    let n = (p[1] - p[0]).cross(p[2] - p[0]);
                    if side > 0.0 && n.y > 0.0 {
                        verge.indices.extend(tri);
                    } else if side < 0.0 && n.y < 0.0 {
                        verge.indices.extend([tri[0], tri[2], tri[1]]);
                    }
                }
            }
        }
    }
    land.append(&verge);

    let mut model = Model {
        name: "terrain".to_owned(),
        ..Model::default()
    };
    let mut paint = material("sol", [255; 3], 0.94, 0.0);
    paint.texture = Some(terrain_texture(ground, game.landscape, game.seed));
    model.add(&paint, &land);
    horizon(&mut model, ground, game);
    model
}

/// Anneaux de plus en plus larges autour de la carte : le paysage ne s'arrête pas net.
fn horizon(model: &mut Model, ground: &RaceGround, game: &RaceGame) {
    let t = &ground.terrain;
    let center = (t.origin + t.max()) * 0.5;
    let (nx, nz) = (t.nx, t.nz);
    let mut rim: Vec<usize> = (0..nx).collect();
    rim.extend((1..nz).map(|z| z * nx + nx - 1));
    rim.extend((0..nx - 1).rev().map(|x| (nz - 1) * nx + x));
    rim.extend((1..nz - 1).rev().map(|z| z * nx));
    let scales = [1.0f32, 1.12, 1.3, 1.6, 2.1, 2.9, 4.2, 6.5];
    let mut mesh = Mesh::default();
    for &i in &rim {
        let p = t.origin + Vec2::new((i % nx) as f32, (i / nx) as f32) * t.cell;
        for (k, scale) in scales.iter().enumerate() {
            let q = center + (p - center) * *scale;
            let y = if k == 0 {
                t.heights[i]
            } else {
                let natural = if ground.water {
                    shore_height
                } else {
                    natural_height
                };
                natural(game.landscape, game.seed, q, 10_000.0)
            };
            mesh.positions.push([q.x, y, q.y]);
        }
    }
    let w = scales.len() as u32;
    let count = rim.len() as u32;
    for i in 0..count {
        let j = (i + 1) % count;
        for k in 0..w - 1 {
            let (a, b) = (i * w + k, i * w + k + 1);
            let (c, d) = (j * w + k, j * w + k + 1);
            mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    mesh.smooth_normals();
    let far = palette(game.landscape).far;
    model.add(&material("horizon", far, 0.95, 0.0), &mesh);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::tests::circle;

    fn ground(landscape: Landscape) -> (RaceGround, RaceGame) {
        let game = RaceGame {
            landscape,
            ..RaceGame::default()
        };
        (RaceGround::new(circle(160.0), landscape, 3, true), game)
    }

    fn check(model: &Model) {
        for part in &model.parts {
            let m = &part.mesh;
            assert!(!m.indices.is_empty(), "{} vide", part.name);
            assert_eq!(m.positions.len(), m.normals.len(), "{}", part.name);
            assert!(m.indices.iter().all(|i| (*i as usize) < m.positions.len()));
            assert!(m.positions.iter().flatten().all(|v| v.is_finite()));
        }
    }

    /// Part des triangles tournés vers le haut.
    fn upward(mesh: &Mesh) -> f32 {
        let up = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| {
                let p = [0, 1, 2].map(|i| Vec3::from(mesh.positions[t[i] as usize]));
                (p[1] - p[0]).cross(p[2] - p[0]).y > 0.0
            })
            .count();
        up as f32 / (mesh.indices.len() / 3) as f32
    }

    #[test]
    fn road_and_terrain_are_clean_and_face_the_sky() {
        for landscape in Landscape::ALL {
            let (g, game) = ground(*landscape);
            let road = road_model(&g, &game);
            check(&road);
            for name in ["chaussee", "bas_cote", "peinture_blanche"] {
                let part = road
                    .parts
                    .iter()
                    .find(|p| p.material.name == name)
                    .unwrap_or_else(|| panic!("{name} absent"));
                assert!(upward(&part.mesh) > 0.999, "{name}");
            }
            let terrain = terrain_model(&g, &game);
            check(&terrain);
            assert!(upward(&terrain.parts[0].mesh) > 0.999);
            assert!(upward(&terrain.parts[1].mesh) > 0.95, "horizon");
            assert!(terrain.triangle_count() < 400_000);
        }
    }

    #[test]
    fn a_water_course_has_buoys_and_dry_shores() {
        for landscape in Landscape::ALL {
            let game = RaceGame {
                landscape: *landscape,
                cars: crate::settings::default_grid(4, crate::settings::Family::Boat),
                ..RaceGame::default()
            };
            let g = RaceGround::on_water(circle(160.0), *landscape, 3, true);
            let course = road_model(&g, &game);
            check(&course);
            assert!(course.triangle_count() < 150_000);
            let (lo, hi) = course.bounds().unwrap();
            assert!(lo[1] > -1.0 && hi[1] < 2.0, "{lo:?} {hi:?}");
            let terrain = terrain_model(&g, &game);
            check(&terrain);
            // L'eau couvre le parcours, la terre est visible autour.
            assert!(g.terrain.heights.iter().any(|h| *h > 2.0), "{landscape:?}");
            for s in 0..40 {
                let p = g.track.sample(s as f32 * 20.0).position;
                assert!(g.height(p.x, p.z) < -3.0, "{landscape:?}");
            }
        }
    }

    #[test]
    fn the_grid_never_pokes_through_the_road() {
        let (g, game) = ground(Landscape::Mountain);
        let model = terrain_model(&g, &game);
        let grid = g.terrain.nx * g.terrain.nz;
        for p in &model.parts[0].mesh.positions[..grid] {
            let proj = g.track.project(Vec2::new(p[0], p[2]));
            if proj.distance < proj.sample.half + SHOULDER {
                let road = proj.sample.at(proj.lateral).y;
                assert!(p[1] < road, "sommet {p:?} au-dessus de la route ({road})");
            }
        }
    }
}
