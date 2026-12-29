//! Phase 212 : lumière concentrée par le verre, l'eau et le métal poli, face aux lois de l'optique :
//! cercle de ciel vu sous l'eau, distance focale d'une loupe, couleurs d'un prisme, énergie au fond
//! d'une eau calme puis agitée.
//!
//! Sert au tableau de fidélité et aux tests, avec les mêmes objets et les mêmes calculs.

use std::f32::consts::PI;

use glam::{Mat4, Quat, Vec2, Vec3};
use se_fidelity::{Ask, Probe, ProbeError, Reading};
use se_render::{
    AntiAliasing, Camera3d, DirectionalLight, Frame3d, LightProbe, LiquidLook, MaterialOverride,
    MeterSettings, ModelData, ModelInstance, OffscreenRenderer, PathTraceSettings, PostSettings,
    ProbeLight, Quality, RenderError, ShadingModel, Tonemap, Vertex3d, WaterSurface,
};

/// Indice d'un verre ordinaire (BK7, raie d).
pub const CROWN: f32 = 1.5168;
/// Indice de l'eau.
pub const WATER: f32 = 1.333;

/// Côté des images de ces essais (pixels).
pub const PIXELS: u32 = 96;

/// Une valeur mesurée dans l'image de référence, et celle de la loi.
#[derive(Debug, Clone, PartialEq)]
pub struct Law {
    /// Nom de la mesure dans le tableau.
    pub name: &'static str,
    /// Valeur du moteur.
    pub value: f32,
    /// Valeur de la loi.
    pub expected: f32,
}

impl Law {
    /// Écart relatif à la loi.
    #[must_use]
    pub fn gap(&self) -> f32 {
        (self.value / self.expected - 1.0).abs()
    }
}

/// Fond d'une piscine.
#[derive(Debug, Clone, PartialEq)]
pub struct PoolFloor {
    /// Énergie reçue, en eau trouble, calme puis agitée.
    pub laws: Vec<Law>,
    /// Contraste du dessin au fond, en eau calme puis agitée.
    pub contrasts: [f32; 2],
}

/// Aucun traitement après l'éclairage, soleil sans largeur.
#[must_use]
pub fn raw_post() -> PostSettings {
    let mut s = PostSettings::preset(Quality::High);
    s.tonemap = Tonemap::None;
    s.exposure.auto = false;
    s.exposure.compensation = 0.0;
    s.bloom.enabled = false;
    s.anti_aliasing = AntiAliasing::None;
    s.vignette.enabled = false;
    s.ray_tracing.shadow_softness = 0.0;
    s
}

#[must_use]
pub fn sun(direction: Vec3, intensity: f32) -> DirectionalLight {
    DirectionalLight {
        direction: direction.normalize(),
        color: Vec3::ONE,
        intensity,
        ambient: Vec3::ZERO,
        ..DirectionalLight::default()
    }
}

#[must_use]
pub fn frame<'a>(instances: &'a [ModelInstance], camera: Camera3d, sky: f64) -> Frame3d<'a> {
    Frame3d {
        light: sun(Vec3::NEG_Y, 0.0),
        clear_color: [sky, sky, sky, 1.0],
        post: raw_post(),
        ..Frame3d::new(camera, instances)
    }
}

#[must_use]
pub fn camera(position: Vec3, target: Vec3) -> Camera3d {
    Camera3d {
        position,
        target,
        ..Camera3d::default()
    }
}

#[must_use]
pub fn white(color: f32) -> MaterialOverride {
    MaterialOverride {
        base_color: [color, color, color, 1.0],
        metallic: 0.0,
        roughness: 1.0,
        ..MaterialOverride::default()
    }
}

#[must_use]
pub fn glass(ior: f32) -> MaterialOverride {
    MaterialOverride {
        shading: ShadingModel::Glass,
        base_color: [1.0; 4],
        metallic: 0.0,
        roughness: 0.0,
        opacity: 0.0,
        ior,
        ..MaterialOverride::default()
    }
}

/// Eau claire : `sigma` par mètre.
#[must_use]
pub fn water(center: Vec3, size: Vec2, depth: f32, waves: f32, sigma: f32) -> WaterSurface {
    WaterSurface {
        center,
        size,
        river: false,
        wave_height: waves,
        flow: Vec2::ZERO,
        depth,
        ice: 0.0,
        look: LiquidLook::new(WATER, |d| [(-d * sigma).exp(); 3], |_| [0.0; 3], None),
        wakes: None,
        flowing: None,
        sea: None,
    }
}

/// Modèle d'un seul maillage.
fn model(name: &str, vertices: Vec<Vertex3d>, indices: Vec<u32>) -> ModelData {
    let mut m = ModelData::cube(1.0, [1.0; 4]);
    name.clone_into(&mut m.origin);
    m.meshes[0].vertices = vertices;
    m.meshes[0].indices = indices;
    m
}

/// Surface de révolution autour de Y ; chaque morceau : rayon, hauteur, normale (rayon, Y).
fn turned(name: &str, pieces: &[Vec<[f32; 4]>], sides: u32) -> ModelData {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for piece in pieces {
        let start = vertices.len() as u32;
        for [r, y, nr, ny] in piece {
            for k in 0..=sides {
                let (s, c) = (2.0 * PI * k as f32 / sides as f32).sin_cos();
                vertices.push(Vertex3d {
                    position: [r * c, *y, r * s],
                    normal: [nr * c, *ny, nr * s],
                    uv: [0.0, 0.0],
                });
            }
        }
        for i in 0..piece.len() as u32 - 1 {
            for k in 0..sides {
                let a = start + i * (sides + 1) + k;
                let b = a + sides + 1;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    model(name, vertices, indices)
}

/// Loupe biconvexe : rayon de ses faces, demi-largeur.
#[must_use]
pub fn lens(radius: f32, half: f32) -> ModelData {
    let steps = 48;
    let edge = (radius * radius - half * half).sqrt();
    let top: Vec<[f32; 4]> = (0..=steps)
        .map(|i| {
            let r = half * (1.0 - i as f32 / steps as f32);
            let y = (radius * radius - r * r).sqrt();
            [r, y - edge, r / radius, y / radius]
        })
        .collect();
    let bottom: Vec<[f32; 4]> = top
        .iter()
        .rev()
        .map(|[r, y, a, b]| [*r, -y, *a, -b])
        .collect();
    turned("loupe", &[bottom, top], 96)
}

/// Prisme équilatéral, arête vers le haut, le long de Z.
#[must_use]
pub fn prism(side: f32, length: f32) -> ModelData {
    let h = side * 3f32.sqrt() / 2.0;
    let p = [
        Vec2::new(-side / 2.0, -h / 3.0),
        Vec2::new(side / 2.0, -h / 3.0),
        Vec2::new(0.0, 2.0 * h / 3.0),
    ];
    let (mut v, mut t) = (Vec::new(), Vec::new());
    let mut push = |corners: &[Vec3], n: Vec3| {
        let at = v.len() as u32;
        v.extend(corners.iter().map(|c| Vertex3d {
            position: c.to_array(),
            normal: n.to_array(),
            uv: [0.0; 2],
        }));
        for k in 1..corners.len() as u32 - 1 {
            t.extend([at, at + k, at + k + 1]);
        }
    };
    let z = length / 2.0;
    for k in 0..3 {
        let (a, b) = (p[k], p[(k + 1) % 3]);
        let n = Vec3::new(b.y - a.y, a.x - b.x, 0.0).normalize();
        push(&[a.extend(-z), b.extend(-z), b.extend(z), a.extend(z)], n);
    }
    push(&[p[0].extend(z), p[1].extend(z), p[2].extend(z)], Vec3::Z);
    push(
        &[p[2].extend(-z), p[1].extend(-z), p[0].extend(-z)],
        Vec3::NEG_Z,
    );
    let mut m = model("prisme", v, t);
    // Faces tournées vers l'extérieur, quel que soit le sens choisi plus haut.
    let mesh = &mut m.meshes[0];
    for t in mesh.indices.chunks_mut(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize]);
        let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position));
        if (q - p).cross(r - p).dot(Vec3::from(a.normal)) < 0.0 {
            t.swap(1, 2);
        }
    }
    m
}

/// Part réfléchie (Fresnel) sous l'angle `t` en passant de `n1` à `n2`.
fn fresnel(t: f32, n1: f32, n2: f32) -> f32 {
    let s = n1 / n2 * t.sin();
    if s >= 1.0 {
        return 1.0;
    }
    let (ci, ct) = (t.cos(), (1.0 - s * s).sqrt());
    let rs = (n1 * ci - n2 * ct) / (n1 * ci + n2 * ct);
    let rp = (n1 * ct - n2 * ci) / (n1 * ct + n2 * ci);
    0.5 * (rs * rs + rp * rp)
}

/// Verre à boire plein : paroi de 3 mm, fond épais.
#[must_use]
pub fn tumbler() -> ModelData {
    let (out, inside, low, high) = (0.035f32, 0.032f32, 0.012f32, 0.11f32);
    let n = |a: [f32; 2], b: [f32; 2], nr: f32, ny: f32| {
        vec![[a[0], a[1], nr, ny], [b[0], b[1], nr, ny]]
    };
    turned(
        "verre",
        &[
            n([0.0, 0.0], [out, 0.0], 0.0, -1.0),
            n([out, 0.0], [out, high], 1.0, 0.0),
            n([out, high], [inside, high], 0.0, 1.0),
            n([inside, high], [inside, low], -1.0, 0.0),
            n([inside, low], [0.0, low], 0.0, 1.0),
        ],
        64,
    )
}

/// Anneau de métal poli : cylindre creux posé sur la table.
#[must_use]
pub fn ring() -> ModelData {
    let (out, inside, high) = (0.05f32, 0.046f32, 0.03f32);
    let n = |a: [f32; 2], b: [f32; 2], nr: f32, ny: f32| {
        vec![[a[0], a[1], nr, ny], [b[0], b[1], nr, ny]]
    };
    turned(
        "anneau",
        &[
            n([out, 0.0], [out, high], 1.0, 0.0),
            n([out, high], [inside, high], 0.0, 1.0),
            n([inside, high], [inside, 0.0], -1.0, 0.0),
            n([inside, 0.0], [out, 0.0], 0.0, -1.0),
        ],
        96,
    )
}

/// Sous l'eau, tout le ciel tient dans un cercle de 48,6° ; au-delà, la surface est un miroir.
///
/// # Errors
/// Carte graphique sans ray tracing, ou image refusée.
pub fn sky_circle(r: &mut OffscreenRenderer) -> Result<Vec<Law>, RenderError> {
    let ground = r.load_model(&ModelData::plane(60.0, [1.0; 4]))?;
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -5.0, 0.0)),
        material: Some(white(0.0)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let eye = Vec3::new(0.0, -1.0, 0.0);
    let pools = [water(Vec3::ZERO, Vec2::splat(60.0), 5.0, 0.0, 0.0)];
    let mut f = frame(&floor, camera(eye, eye + Vec3::new(0.01, 1.0, 0.0)), 1.0);
    f.water = &pools;
    let angles: Vec<f32> = (0..60).map(|k| 45.5 + 0.1 * k as f32).collect();
    let probes: Vec<LightProbe> = [10.0, 30.0]
        .iter()
        .chain(&angles)
        .map(|a: &f32| {
            let (s, c) = a.to_radians().sin_cos();
            LightProbe::Seen {
                position: eye + Vec3::new(s, c, 0.0),
                eye,
            }
        })
        .collect();
    let how = MeterSettings {
        bounces: &[1],
        precision: 0.01,
        max_samples: 1 << 15,
    };
    let read = r.measure_light(&f, &probes, &how)?;
    let mut laws = Vec::new();
    for (light, (name, a)) in read[0]
        .iter()
        .zip([("ciel/10", 10.0f32), ("ciel/30", 30.0)])
    {
        laws.push(Law {
            name,
            value: light.value(),
            expected: 1.0 - fresnel(a.to_radians(), WATER, 1.0),
        });
    }
    let edge = (read[0][2..].iter().zip(&angles))
        .filter(|(l, _)| l.value() > 0.02)
        .map(|(_, a)| *a)
        .fold(0.0, f32::max);
    laws.push(Law {
        name: "ciel/bord",
        value: edge,
        expected: (1.0 / WATER).asin().to_degrees(),
    });
    Ok(laws)
}

/// Au centre de la tache d'une loupe, l'éclairement suit 1 / (1 - z / f)² : sa distance focale est
/// celle de la formule des opticiens, et la lumière y est la plus vive.
///
/// # Errors
/// Carte graphique sans ray tracing, ou image refusée.
pub fn magnifier(r: &mut OffscreenRenderer) -> Result<Vec<Law>, RenderError> {
    let (radius, half) = (1.0f32, 0.06f32);
    let ground = r.load_model(&ModelData::plane(4.0, [1.0; 4]))?;
    let loupe = r.load_model(&lens(radius, half))?;
    let thick = 2.0 * (radius - (radius * radius - half * half).sqrt());
    let n = CROWN;
    let focal = 1.0 / ((n - 1.0) * (2.0 / radius - (n - 1.0) * thick / (n * radius * radius)));
    let heights = [0.7, 1.0, 1.3];
    let mut all = vec![ModelInstance {
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let place = |k: usize| (k as f32 - 1.0) * 0.4;
    for (k, h) in heights.iter().enumerate() {
        all.push(ModelInstance {
            transform: Mat4::from_translation(Vec3::new(place(k), h * focal, 0.0)),
            material: Some(glass(n)),
            ..ModelInstance::new(loupe, Mat4::IDENTITY)
        });
    }
    let mut f = frame(&all, camera(Vec3::new(0.0, 2.0, 2.0), Vec3::ZERO), 0.0);
    f.light = sun(Vec3::NEG_Y, 1.0);
    let mut probes: Vec<LightProbe> = (0..3)
        .map(|k| LightProbe::Received {
            position: Vec3::new(place(k), 0.0, 0.0),
            normal: Vec3::Y,
        })
        .collect();
    // En plein soleil, puis dans l'ombre du bord de la loupe la plus basse.
    probes.extend(
        [0.2, -0.4 + 0.045, -0.4 - 0.045].map(|x| LightProbe::Received {
            position: Vec3::new(x, 0.0, 0.0),
            normal: Vec3::Y,
        }),
    );
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.01,
        max_samples: 1 << 18,
    };
    let read = &r.measure_light(&f, &probes, &how)?[0];
    let mut laws = vec![
        Law {
            name: "loupe/soleil",
            value: read[3].value(),
            expected: 1.0,
        },
        Law {
            name: "loupe/ombre",
            value: read[4].value().max(read[5].value()),
            expected: 0.0,
        },
    ];
    let kept = (1.0 - fresnel(0.0, 1.0, n)).powi(2);
    for (name, k, h) in [("loupe/avant", 0, 0.7f32), ("loupe/apres", 2, 1.3)] {
        let side = if h < 1.0 { -1.0 } else { 1.0 };
        laws.push(Law {
            name,
            value: h * focal / (1.0 + side * (kept / read[k].value()).sqrt()),
            expected: focal,
        });
    }
    Ok(laws)
}

/// Longueurs d'onde : comme `wave_color` et `ior_at` de `water.wgsl`.
fn colors(l: f32) -> [f32; 3] {
    let lobe = |m: f32, low: f32, high: f32| {
        let t = (l * 1000.0 - m) * if l * 1000.0 < m { low } else { high };
        (-0.5 * t * t).exp()
    };
    let x = 1.056 * lobe(599.8, 0.0264, 0.0323) + 0.362 * lobe(442.0, 0.0624, 0.0374)
        - 0.065 * lobe(501.1, 0.0490, 0.0382);
    let y = 0.821 * lobe(568.8, 0.0213, 0.0247) + 0.286 * lobe(530.9, 0.0613, 0.0322);
    let z = 1.217 * lobe(437.0, 0.0845, 0.0278) + 0.681 * lobe(459.0, 0.0385, 0.0725);
    [
        (3.2406 * x - 1.5372 * y - 0.4986 * z) * 2.341_09,
        (-0.9689 * x + 1.8758 * y + 0.0415 * z) * 2.952_35,
        (0.0557 * x - 0.2040 * y + 1.0570 * z) * 3.108_55,
    ]
}

fn bent(d: Vec3, n: Vec3, eta: f32) -> Vec3 {
    let c = -d.dot(n);
    eta * d + (eta * c - (1.0 - eta * eta * (1.0 - c * c)).sqrt()) * n
}

/// Un prisme de verre ordinaire étale les couleurs comme le disent Snell et les indices mesurés du
/// BK7 (Schott : 1,51432 dans le rouge à 656,3 nm, 1,52238 dans le bleu à 486,1 nm).
///
/// # Errors
/// Carte graphique sans ray tracing, ou image refusée.
pub fn prism_colours(r: &mut OffscreenRenderer) -> Result<Vec<Law>, RenderError> {
    let ground = r.load_model(&ModelData::plane(8.0, [1.0; 4]))?;
    let side = 0.05;
    let shape = r.load_model(&prism(side, 0.4))?;
    // Mur vertical face au rayon dévié.
    let wall = 2.0;
    let turned = Mat4::from_rotation_z(PI / 2.0);
    // Le soleil rasant se reflète sous la base et repart dans la même direction que le faisceau : une
    // plaque noire l'arrête.
    let block = r.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
    let base = -side * 3f32.sqrt() / 6.0;
    let all = [
        ModelInstance {
            transform: Mat4::from_scale_rotation_translation(
                Vec3::new(side, 0.002, 0.4),
                Quat::IDENTITY,
                Vec3::new(0.0, base - 0.002, 0.0),
            ),
            material: Some(white(0.0)),
            ..ModelInstance::new(block, Mat4::IDENTITY)
        },
        ModelInstance {
            transform: Mat4::from_translation(Vec3::new(wall, 0.0, 0.0)) * turned,
            material: Some(white(0.5)),
            ..ModelInstance::new(ground, Mat4::IDENTITY)
        },
        ModelInstance {
            material: Some(glass(CROWN)),
            ..ModelInstance::new(shape, Mat4::IDENTITY)
        },
    ];
    // Déviation minimale : le rayon traverse le prisme parallèlement à sa base.
    let inside = (CROWN * 0.5).asin();
    let slope = inside - PI / 6.0;
    let d = Vec3::new(slope.cos(), slope.sin(), 0.0);
    let (n1, n2) = (
        Vec3::new(-(PI / 6.0).cos(), 0.5, 0.0),
        Vec3::new((PI / 6.0).cos(), 0.5, 0.0),
    );
    let turn = |n: f32| {
        let out = bent(bent(d, n1, 1.0 / n), -n2, n);
        out.y / out.x
    };
    // Indice à chaque longueur d'onde, par la formule de Sellmeier du fabricant.
    let bk7 = |l: f32| {
        let s = l * l;
        (1.0 + 1.039_612 * s / (s - 0.006_000_698_7)
            + 0.231_792_34 * s / (s - 0.020_017_914)
            + 1.010_469_5 * s / (s - 103.560_65))
            .sqrt()
    };
    // Place moyenne de chaque couleur sur le mur, au point de sortie près.
    let mut sums = [[0.0f32; 2]; 3];
    for i in 0..3000 {
        let l = 0.4 + 0.3 * (i as f32 + 0.5) / 3000.0;
        for (sum, c) in sums.iter_mut().zip(colors(l)) {
            sum[0] += c;
            // Le faisceau sort au milieu de la face.
            sum[1] += c * turn(bk7(l)) * (wall - side / 4.0);
        }
    }
    let law = sums.map(|[w, y]| y / w);
    let mut f = frame(&all, camera(Vec3::new(0.0, 0.3, 2.0), Vec3::ZERO), 0.0);
    f.light = sun(d, 1.0);
    let step = 0.006;
    let height = |k: usize| law[1] + ((k % 32) as f32 - 15.5) * step;
    // Six mesures par hauteur, le long du prisme : le grain des photons s'y efface.
    let probes: Vec<LightProbe> = (0..192)
        .map(|k| LightProbe::Received {
            position: Vec3::new(wall, height(k), ((k / 32) as f32 - 2.5) * 0.02),
            normal: Vec3::NEG_X,
        })
        .collect();
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.015,
        max_samples: 1 << 18,
    };
    let read = &r.measure_light(&f, &probes, &how)?[0];
    // Le soleil qui passe sous le prisme éclaire tout le mur : on le retranche.
    let direct = read[0].color;
    let mut got = [[0.0f32; 2]; 3];
    for (k, l) in read.iter().enumerate() {
        for ((sum, c), d) in got.iter_mut().zip(l.color).zip(direct) {
            sum[0] += c - d;
            sum[1] += (c - d) * height(k);
        }
    }
    let got = got.map(|[w, y]| y / w);
    Ok(vec![Law {
        name: "prisme/couleurs",
        value: got[2] - got[0],
        expected: law[2] - law[0],
    }])
}

/// Reflet du soleil sur le sol, devant une vitre faite d'un cube aplati : éclairement du sol, en parts de
/// celui du soleil seul.
///
/// # Errors
/// Carte graphique sans ray tracing, ou image refusée.
pub fn pane_reflection(r: &mut OffscreenRenderer) -> Result<Vec<Law>, RenderError> {
    let ground = r.load_model(&ModelData::plane(8.0, [1.0; 4]))?;
    let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
    let all = [
        ModelInstance {
            material: Some(white(0.0)),
            ..ModelInstance::new(ground, Mat4::IDENTITY)
        },
        ModelInstance {
            transform: Mat4::from_translation(Vec3::Y * 0.51)
                * Mat4::from_scale(Vec3::new(1.0, 1.0, 0.006)),
            material: Some(glass(CROWN)),
            ..ModelInstance::new(cube, Mat4::IDENTITY)
        },
    ];
    // Le soleil arrive de devant, à 45° : le reflet couvre le sol jusqu'à un mètre de la vitre.
    let d = Vec3::new(0.0, -1.0, -1.0).normalize();
    let mut f = frame(&all, camera(Vec3::new(0.0, 1.0, 3.0), Vec3::ZERO), 0.0);
    f.light = sun(d, 1.0);
    // Au milieu du reflet, puis loin de la vitre ; plusieurs mesures effacent le grain des photons.
    let probes: Vec<LightProbe> = (0..64)
        .map(|k| LightProbe::Received {
            position: Vec3::new(
                (k % 8) as f32 * 0.06 - 0.21,
                0.0,
                if k < 32 { 0.35 } else { 2.0 } + (k % 32 / 8) as f32 * 0.08,
            ),
            normal: Vec3::Y,
        })
        .collect();
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.005,
        max_samples: 1 << 16,
    };
    let read = &r.measure_light(&f, &probes, &how)?[0];
    let green: Vec<f32> = read.iter().map(|l| l.color[1]).collect();
    let sum = |part: &[f32]| part.iter().sum::<f32>();
    // Fresnel à 45° sur les deux faces, et tous les allers et retours dans le verre.
    let (cos, sin2) = (-d.z, (1.0 + d.z) * (1.0 - d.z));
    let inside = (1.0 - sin2 / (CROWN * CROWN)).sqrt();
    let s = (cos - CROWN * inside) / (cos + CROWN * inside);
    let p = (CROWN * cos - inside) / (CROWN * cos + inside);
    let both = |face: f32| 2.0 * face / (1.0 + face);
    let expected = 1.0 + 0.5 * (both(s * s) + both(p * p));
    Ok(vec![Law {
        name: "vitre/reflet du soleil",
        value: sum(&green[..32]) / sum(&green[32..]),
        expected,
    }])
}

/// Part de la lumière d'un ciel uniforme qui entre dans un milieu d'indice `n`.
fn enters(n: f32) -> f32 {
    const STEPS: usize = 256;
    // Pondérée par le cosinus : sin² réparti également.
    (0..STEPS)
        .map(|k| ((k as f32 + 0.5) / STEPS as f32).sqrt().asin())
        .map(|angle| (1.0 - fresnel(angle, 1.0, n)) / STEPS as f32)
        .sum()
}

/// Le soleil arrive au fond moins ce que l'eau réfléchit et absorbe, et des vagues le déplacent sans
/// rien en perdre.
///
/// # Errors
/// Carte graphique sans ray tracing, ou image refusée.
pub fn pool_floor(r: &mut OffscreenRenderer) -> Result<PoolFloor, RenderError> {
    let ground = r.load_model(&ModelData::plane(20.0, [1.0; 4]))?;
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
        material: Some(white(0.5)),
        ..ModelInstance::new(ground, Mat4::IDENTITY)
    }];
    let size = Vec2::splat(6.0);
    // Soleil à 40° et eau trouble : Fresnel, Snell et Beer-Lambert.
    let tilt = 40f32.to_radians();
    let murky = [water(Vec3::ZERO, size, 1.0, 0.0, 0.3)];
    let mut f = frame(
        &floor,
        camera(Vec3::new(0.0, -0.1, 0.0), Vec3::new(0.0, -1.0, 0.01)),
        0.0,
    );
    f.light = sun(Vec3::new(tilt.sin(), -tilt.cos(), 0.0), 1.0);
    f.water = &murky;
    let probes: Vec<LightProbe> = (0..64)
        .map(|k| LightProbe::Received {
            position: Vec3::new(
                (k % 8) as f32 * 0.1 - 0.35,
                -1.0,
                (k / 8) as f32 * 0.1 - 0.35,
            ),
            normal: Vec3::Y,
        })
        .collect();
    let how = MeterSettings {
        bounces: &[0],
        precision: 0.02,
        max_samples: 1 << 18,
    };
    let read = &r.measure_light(&f, &probes, &how)?[0];
    let got = read.iter().map(ProbeLight::value).sum::<f32>() / 64.0;
    let wet = (tilt.sin() / WATER).asin();
    let law = tilt.cos() * (1.0 - fresnel(tilt, 1.0, WATER)) * (-0.3 / wet.cos()).exp();
    let mut laws = vec![Law {
        name: "piscine/trouble",
        value: got,
        expected: law,
    }];
    // Ciel uniforme : tout ce qui n'est pas réfléchi arrive au fond, resserré dans le cône de Snell.
    // Très large, pour que rien ne sorte par les côtés.
    let clear = [water(Vec3::ZERO, size * 50.0, 1.0, 0.0, 0.0)];
    let wide = [ModelInstance {
        transform: floor[0].transform * Mat4::from_scale(Vec3::splat(20.0)),
        ..floor[0]
    }];
    let mut open = frame(&wide, f.camera, 1.0);
    open.light = sun(Vec3::NEG_Y, 0.0);
    // Sans rebond : ce que le fond renvoie, et que le dessous de la surface lui rendrait, ne compte pas.
    let mut received = [0.0f32; 2];
    for (sum, water) in received.iter_mut().zip([&clear[..], &[]]) {
        open.water = water;
        let read = &r.measure_light(&open, &probes, &how)?[0];
        *sum = read.iter().map(ProbeLight::value).sum();
    }
    laws.push(Law {
        name: "piscine/ciel",
        value: received[0] / received[1],
        expected: enters(WATER),
    });
    f.water = &[];

    // Soleil au zénith, eau pure : chaque pixel couvre la même aire du fond.
    f.light = sun(Vec3::NEG_Y, 1.0);
    let how = PathTraceSettings {
        samples: 1024,
        bounces: 0,
    };
    let floor = [ModelInstance {
        transform: Mat4::from_translation(Vec3::new(0.0, -3.0, 0.0)),
        ..floor[0]
    }];
    f.instances = &floor;
    // Part que le fond renvoie, lue à sec sous un ciel uniforme de 1.
    let mut under_sky = frame(&floor, f.camera, 1.0);
    under_sky.light = sun(Vec3::NEG_Y, 0.0);
    let sky = PathTraceSettings {
        samples: 256,
        bounces: 1,
    };
    let dry = r.render_reference(&under_sky, sky)?;
    let dry = (0..9216)
        .map(|k| dry.hdr.pixel(k % 96, k / 96)[1])
        .sum::<f32>()
        / 9216.0;
    // En quittant l'eau vers l'œil, la luminance est divisée par n².
    let law = dry / PI * (1.0 - fresnel(0.0, 1.0, WATER)) / (WATER * WATER);
    let mut contrasts = [0.0; 2];
    for (k, (name, waves)) in [("piscine/calme", 0.0), ("piscine/agitee", 0.25)]
        .into_iter()
        .enumerate()
    {
        let pool = [water(Vec3::ZERO, size * 2.0, 3.0, waves, 0.0)];
        let f = Frame3d {
            water: &pool,
            time: 3.0,
            ..f.clone()
        };
        let out = r.render_reference(&f, how)?;
        let mut sum = 0.0;
        let mut squares = 0.0;

        // Par carrés de 8 pixels : le grain des photons s'y efface, pas le dessin des vagues.
        for square in 0..144 {
            let v = (0..64)
                .map(|i| {
                    out.hdr
                        .pixel(square % 12 * 8 + i % 8, square / 12 * 8 + i / 8)[1]
                        / 64.0
                })
                .sum::<f32>();
            sum += v / 144.0;
            squares += v * v / 144.0;
        }
        contrasts[k] = (squares - sum * sum).max(0.0).sqrt() / sum;
        laws.push(Law {
            name,
            value: sum,
            expected: law,
        });
    }
    Ok(PoolFloor { laws, contrasts })
}

/// Mesures : « ciel/… », « loupe/… », « prisme/… » et « piscine/… », chacune avec la valeur de sa loi.
pub(super) struct Caustics;

type Trial = fn(&mut OffscreenRenderer) -> Result<Vec<Law>, RenderError>;

impl Probe for Caustics {
    fn name(&self) -> &'static str {
        "caustics"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/render"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let unavailable = |e: RenderError| ProbeError::Unavailable(e.to_string());
        let mut renderer = OffscreenRenderer::new(PIXELS, PIXELS).map_err(unavailable)?;
        let support = renderer.gpu().ray_tracing();
        if !support.ray_query {
            return Err(ProbeError::Unavailable(support.reason));
        }
        let trials: [(&str, Trial); 4] = [
            ("ciel/", sky_circle),
            ("loupe/", magnifier),
            ("prisme/", prism_colours),
            ("piscine/", |r| Ok(pool_floor(r)?.laws)),
        ];
        let mut out = Vec::new();
        for (_, trial) in trials.iter().filter(|(name, _)| ask.wants(name)) {
            for law in trial(&mut renderer).map_err(super::failed)? {
                let mut reading = Reading::new(law.name, f64::from(law.value));
                reading.expected = Some(f64::from(law.expected));
                out.push(reading);
            }
        }
        Ok(out)
    }
}
