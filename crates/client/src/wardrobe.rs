//! Vêtements prêts à porter (phase 189) : coupe sur un autre fil, une fois par corps et par
//! tenue, et maillages à dessiner.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use se_cloth::living::{Body, Fitting, Mannequin, Shape, Wear, tailor};
use se_ecs::{Clothes, Garment};
use se_render::{
    ImageData, MaterialData, MaterialMaps, MeshData, ModelData, Skeleton, SkinVertex, Vertex3d,
};

/// Maillages de plus en plus fins au-dessus de celui du patron (4 cm, puis 2 cm).
const SPLITS: usize = 1;
/// Côté (m) d'une image de trame.
const WEAVE: f32 = 0.024;
const WEAVE_PIXELS: usize = 64;

/// Corps à habiller : ses modèles, leurs formes et son échelle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Figure {
    /// Chemin relatif aux assets.
    pub model: String,
    /// Poids de chaque forme.
    pub morphs: Vec<(String, f32)>,
    pub scale: Vec3,
}

/// Une pièce à dessiner.
pub(crate) struct Look {
    /// Maillage fin, avec ses os.
    pub model: ModelData,
    /// Sommet dessiné → sommet du tissu.
    pub map: Arc<Vec<u32>>,
    /// Longueur d'onde du battement (m) ; 0 : aucun.
    pub flutter: f32,
}

/// Tenue taillée.
pub(crate) struct Cutting {
    pub body: Arc<Body>,
    pub wears: Vec<Wear>,
    pub fitting: Fitting,
    pub looks: Vec<Look>,
}

enum Order {
    Working(Receiver<Result<Cutting, String>>),
    Ready(Arc<Cutting>),
    Failed(String),
}

/// Tenues déjà taillées.
pub(crate) struct Wardrobe {
    asset_root: PathBuf,
    orders: HashMap<String, Order>,
}

/// La même tenue sans ses couleurs : elles ne changent pas la coupe.
fn plain(clothes: &Clothes) -> Clothes {
    let mut clothes = clothes.clone();
    for piece in &mut clothes.pieces {
        piece.color = None;
    }
    clothes
}

impl Wardrobe {
    pub fn new(asset_root: PathBuf) -> Self {
        Self {
            asset_root,
            orders: HashMap::new(),
        }
    }

    pub fn key(figure: &Figure, clothes: &Clothes) -> String {
        format!(
            "{figure:.3?} {}",
            serde_json::to_string(&plain(clothes)).unwrap_or_default()
        )
    }

    /// Tenue `key`, commandée au premier appel. `None` : pas encore prête ; `wait` l'attend.
    pub fn get(
        &mut self,
        key: &str,
        figure: &Figure,
        clothes: &Clothes,
        wait: bool,
    ) -> Option<Result<Arc<Cutting>, String>> {
        if !self.orders.contains_key(key) {
            let (sender, receiver) = channel();
            let (root, figure, clothes) = (self.asset_root.clone(), figure.clone(), plain(clothes));
            let work = move || {
                let cut = cut(&root, &figure, &clothes).map_err(|e| format!("{e:#}"));
                let _ = sender.send(cut);
            };
            let thread = std::thread::Builder::new().name("tailleur".to_owned());
            let order = match thread.spawn(work) {
                Ok(_) => Order::Working(receiver),
                Err(e) => Order::Failed(format!("le tailleur n'a pas pu démarrer : {e}")),
            };
            self.orders.insert(key.to_owned(), order);
        }
        let order = self.orders.get_mut(key)?;
        if let Order::Working(receiver) = order {
            let stopped = || Err("la coupe s'est arrêtée".to_owned());
            let done = if wait {
                receiver.recv().unwrap_or_else(|_| stopped())
            } else {
                match receiver.try_recv() {
                    Ok(done) => done,
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => stopped(),
                }
            };
            *order = match done {
                Ok(cutting) => Order::Ready(Arc::new(cutting)),
                Err(e) => Order::Failed(e),
            };
        }
        match order {
            Order::Ready(cutting) => Some(Ok(Arc::clone(cutting))),
            Order::Failed(e) => Some(Err(e.clone())),
            Order::Working(_) => None,
        }
    }

    /// Oublie les coupes que plus personne ne porte.
    pub fn keep(&mut self, worn: impl Fn(&str) -> bool) {
        self.orders
            .retain(|key, order| matches!(order, Order::Working(_)) || worn(key));
    }
}

/// Taille `clothes` sur `figure`.
fn cut(root: &Path, figure: &Figure, clothes: &Clothes) -> Result<Cutting> {
    clothes.validate().map_err(anyhow::Error::msg)?;
    let model = ModelData::from_glb_file(se_core::asset_path(root, &figure.model))?;
    let (mut points, mut faces, mut skin) = (Vec::new(), Vec::new(), Vec::new());
    for mesh in &model.meshes {
        if mesh.skin.len() != mesh.vertices.len() {
            continue;
        }
        let first = points.len() as u32;
        let mut own: Vec<Vec3> = (mesh.vertices.iter())
            .map(|v| Vec3::from(v.position))
            .collect();
        for target in &mesh.morph_targets {
            let weight = figure.morphs.iter().find(|m| m.0 == target.name);
            if let Some((_, weight)) = weight {
                for (p, d) in own.iter_mut().zip(&target.positions) {
                    *p += Vec3::from(*d) * *weight;
                }
            }
        }
        points.extend(own);
        skin.extend_from_slice(&mesh.skin);
        let corners = mesh.indices.as_chunks::<3>().0.iter();
        faces.extend(corners.map(|f| f.map(|i| i + first)));
    }
    if points.is_empty() {
        anyhow::bail!(
            "« {} » n'a pas de peau menée par un squelette",
            figure.model
        );
    }
    let man = Mannequin::new(&points, &faces, &skin, &model.skeleton, figure.scale)
        .with_context(|| format!("« {} » ne peut pas être habillé", figure.model))?;
    let pieces = clothes.layered();
    let (wears, fitting) = tailor(&man, &pieces, SPLITS)?;
    let joints = model.skeleton.joint_count().max(1);
    let mut all = Vec::new();
    fitting.extend(&vec![Mat4::IDENTITY; joints], &mut all);
    let sets = all.len() / joints;
    let looks = (wears.iter().zip(&pieces))
        .map(|(wear, garment)| look(wear, garment, (&model.skeleton, sets)))
        .collect::<Result<_>>()?;
    Ok(Cutting {
        body: Arc::clone(&man.body),
        wears,
        fitting,
        looks,
    })
}

/// Maillage dessiné : celui du tissu le plus fin, avec une trame posée à plat selon trois axes.
fn look(wear: &Wear, garment: &Garment, (skeleton, sets): (&Skeleton, usize)) -> Result<Look> {
    let info = garment.info().map_err(anyhow::Error::msg)?;
    let (mesh, map) = drape(&wear.shape, &wear.skin);
    let fabric = garment.fabric.as_deref().unwrap_or(info.fabric);
    let flutter = match info.name {
        "cape" => 0.9,
        "robe" | "jupe" => 0.6,
        _ => 0.0,
    };
    // Les os des vêtements suivent ceux du corps, une fois par pose du tailleur.
    let skins = (skeleton.skins.iter().cycle())
        .take(skeleton.skins.len() * sets)
        .cloned()
        .collect();
    Ok(Look {
        model: ModelData {
            origin: format!("vêtement « {} »", garment.garment),
            meshes: vec![mesh],
            materials: vec![MaterialData {
                name: fabric.to_owned(),
                base_color: [1.0; 4],
                base_color_texture: Some(0),
                roughness: roughness(fabric),
                maps: MaterialMaps {
                    fine: true,
                    ..MaterialMaps::default()
                },
                ..MaterialData::default()
            }],
            images: vec![weave(fabric)?],
            notes: Vec::new(),
            lods: Vec::new(),
            skeleton: Skeleton {
                nodes: skeleton.nodes.clone(),
                skins,
                ..Skeleton::default()
            },
        },
        map: Arc::new(map),
        flutter,
    })
}

pub(crate) fn roughness(fabric: &str) -> f32 {
    match fabric {
        "cuir" => 0.42,
        "soie" => 0.38,
        "polyester" => 0.6,
        "laine" => 0.95,
        _ => 0.85,
    }
}

fn drape(shape: &Shape, skin: &[SkinVertex]) -> (MeshData, Vec<u32>) {
    let mesh = shape.finest();
    let mut normals = vec![Vec3::ZERO; shape.rest.len()];
    for panel in &mesh.panels {
        let [a, b, c] = panel.corners.map(|i| shape.rest[i as usize]);
        for i in panel.corners {
            normals[i as usize] += (b - a).cross(c - a);
        }
    }
    let mut known: HashMap<(u32, u8), u32> = HashMap::new();
    let (mut vertices, mut indices, mut map) = (Vec::new(), Vec::new(), Vec::new());
    let mut influences = Vec::new();
    for panel in &mesh.panels {
        let [a, b, c] = panel.corners.map(|i| shape.rest[i as usize]);
        let n = (b - a).cross(c - a).abs();
        let axis: u8 = if n.y > n.x.max(n.z) {
            1
        } else {
            u8::from(n.z >= n.x) * 2
        };
        for i in panel.corners {
            let at = *known.entry((i, axis)).or_insert_with(|| {
                let p = shape.rest[i as usize];
                let uv = match axis {
                    0 => [p.z, p.y],
                    1 => [p.x, p.z],
                    _ => [p.x, p.y],
                };
                vertices.push(Vertex3d {
                    position: p.to_array(),
                    normal: normals[i as usize].normalize_or(Vec3::Y).to_array(),
                    uv: uv.map(|c| c / WEAVE),
                });
                influences.push(skin[i as usize]);
                map.push(i);
                vertices.len() as u32 - 1
            });
            indices.push(at);
        }
    }
    let mesh = MeshData {
        name: shape.name.clone(),
        vertices,
        indices,
        material: 0,
        skin: influences,
        morph_targets: Vec::new(),
        detail: Vec::new(),
    };
    (mesh, map)
}

/// Image répétée de l'étoffe : fils croisés, mailles, grain du cuir. Claire : la couleur vient de
/// la teinte.
pub(crate) fn weave(fabric: &str) -> Result<ImageData> {
    let n = WEAVE_PIXELS;
    let tau = std::f32::consts::TAU;
    let shade = |x: usize, y: usize| -> f32 {
        let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
        let thread = |count: f32, depth: f32| {
            let (a, b) = ((u * count * tau).sin(), (v * count * tau).sin());
            // Dessus, dessous : un fil sur deux passe devant.
            let over = if a * b > 0.0 { a.abs() } else { b.abs() };
            1.0 - depth * (1.0 - over.sqrt())
        };
        match fabric {
            "toile" => thread(8.0, 0.3),
            "polyester" => thread(16.0, 0.14),
            "soie" => 1.0 - 0.04 * (0.5 + 0.5 * ((u + v) * 16.0 * tau).sin()),
            "jersey" => {
                let row = (v * 16.0 + 0.35 * (u * 16.0 * tau).sin().abs()).fract();
                1.0 - 0.18 * (2.0 * row - 1.0).powi(2)
            }
            "laine" => {
                let row = (v * 5.0 + 0.8 * (2.0 * (u * 5.0).fract() - 1.0).abs()).fract();
                let column = (2.0 * (u * 5.0).fract() - 1.0).abs();
                (1.0 - 0.4 * (2.0 * row - 1.0).powi(2)) * (1.0 - 0.25 * column.powi(6))
            }
            _ => {
                // Pores du cuir : cellules au bord sombre.
                let cell = |i: i32, j: i32| {
                    let k = (i.rem_euclid(9) * 57 + j.rem_euclid(9) * 131) as f32;
                    let jitter = |s: f32| ((k + s).sin() * 43_758.547).fract().abs();
                    (i as f32 + jitter(0.3), j as f32 + jitter(1.7))
                };
                let (a, b) = (u * 9.0, v * 9.0);
                let (mut first, mut second) = (9.0f32, 9.0f32);
                for i in -1..=1 {
                    for j in -1..=1 {
                        let (x, y) = cell(a.floor() as i32 + i, b.floor() as i32 + j);
                        let d = (x - a).hypot(y - b);
                        if d < first {
                            (first, second) = (d, first);
                        } else {
                            second = second.min(d);
                        }
                    }
                }
                0.72 + 0.28 * ((second - first) * 5.0).min(1.0)
            }
        }
    };
    let pixels = (0..n * n)
        .flat_map(|k| {
            let c = (shade(k % n, k / n).clamp(0.0, 1.0) * 255.0).round() as u8;
            [c, c, c, 255]
        })
        .collect();
    Ok(ImageData::from_rgba(n as u32, n as u32, pixels)?)
}

/// Os du corps `pose` (repère du modèle) portés dans le repère de la tenue : le corps est taillé à
/// l'échelle `scale`, que `place` (rotation et position) ne porte plus.
pub(crate) fn carried(pose: &[Mat4], place: &Mat4, scale: Vec3) -> Vec<Mat4> {
    let (grow, shrink) = (Mat4::from_scale(scale), Mat4::from_scale(scale.recip()));
    pose.iter().map(|m| *place * grow * *m * shrink).collect()
}
