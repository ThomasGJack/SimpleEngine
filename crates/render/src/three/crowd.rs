//! Foules (phase 33), partie CPU : agents, réglages, textures d'animation pré-calculées,
//! choix du niveau de détail (taille à l'écran + hystérésis + budget + amis), fusion des
//! équipements et simplification de maillage.
//!
//! La partie GPU (pipelines, imposteurs, appels de dessin) est dans `crowd_gpu.rs`.
//!
//! Principe : un personnage de foule ne coûte au CPU que quelques opérations par image
//! (distance, test de champ, deux indices d'image d'animation). Les matrices d'os sont lues
//! par le vertex shader dans une texture calculée une seule fois au chargement.

use std::collections::HashMap;

use glam::{Mat4, Vec3, Vec4};

use super::{ModelData, Skeleton};
use crate::RenderError;

/// Nombre de niveaux : LOD 0 (complet), LOD 1 (simplifié), LOD 2 (très simplifié), imposteur.
pub const CROWD_LEVELS: usize = 4;
/// Indice du niveau « imposteur ».
pub const IMPOSTOR_LEVEL: usize = 3;
/// Images par seconde des textures d'animation.
pub const BAKE_FPS: f32 = 30.0;
/// Angles de vue pré-rendus dans l'atlas d'imposteurs.
pub const IMPOSTOR_ANGLES: u32 = 8;
/// Images par clip dans l'atlas d'imposteurs.
pub const IMPOSTOR_FRAMES: u32 = 8;
/// Hauteur (m) du personnage de référence des distances de LOD.
const REFERENCE_HEIGHT: f32 = 1.8;
/// Champ vertical (degrés) de référence des distances de LOD.
const REFERENCE_FOV_DEG: f32 = 50.0;

/// Identifiant d'un modèle de foule chargé (voir `Renderer3d::load_crowd_model`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CrowdModelId(pub u32);

/// Un personnage de foule pour une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowdAgent {
    /// Modèle de foule (LOD, imposteurs).
    pub model: CrowdModelId,
    /// Identité stable (ID d'entité) : hystérésis du LOD et décalage des mises à jour.
    pub key: u64,
    /// Placement (modèle → monde).
    pub transform: Mat4,
    /// Teinte RGBA.
    pub tint: [f32; 4],
    /// Clip (indice, voir `CrowdRenderer::clip_index`) ; `None` = pose de repos.
    pub clip: Option<usize>,
    /// Temps dans le clip, en secondes.
    pub time: f32,
    /// Rejoue en boucle.
    pub looping: bool,
    /// Ami ou membre du groupe : LOD 0 et animation pleine fréquence, jamais d'imposteur.
    pub priority: bool,
    /// Phase 81 (Cohue) : couleur des emplacements peau, haut, bas, cheveux (voir
    /// [`pack_look_color`] ; 0 = couleur du modèle). Appliquée aux maillages et aux imposteurs.
    pub colors: [u32; 4],
}

/// Emplacement de recoloration (1 à 4, 0 = aucun) d'un matériau d'après son nom : peau
/// (peau, visage, skin), haut (chemise, veste, robe…), bas (pantalon, jupe…), cheveux et
/// chapeau.
#[must_use]
pub fn look_slot_of(material: &str) -> u32 {
    let name = material.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["peau", "visage", "skin", "face", "body", "corps"]) {
        1
    } else if has(&[
        "chemise", "haut", "veste", "pull", "robe", "manteau", "shirt", "top", "jacket", "coat",
        "dress",
    ]) {
        2
    } else if has(&[
        "pantalon", "bas", "jupe", "short", "jean", "pants", "trousers", "skirt",
    ]) {
        3
    } else if has(&[
        "cheveu",
        "chapeau",
        "casquette",
        "bonnet",
        "hair",
        "hat",
        "cap",
    ]) {
        4
    } else {
        0
    }
}

/// Couleur sRGB 0..1 → entier RGBA8 (alpha 255) pour [`CrowdAgent::colors`].
#[must_use]
pub fn pack_look_color(rgb: [f32; 3]) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    q(rgb[0]) | (q(rgb[1]) << 8) | (q(rgb[2]) << 16) | (255 << 24)
}

impl ModelData {
    /// Donne à chaque pièce la couleur de son emplacement (0 = celle du modèle), comme le fait la
    /// foule sur le GPU : un personnage qui la quitte garde ainsi sa tenue.
    pub fn recolor(&mut self, colors: [u32; 4]) {
        for material in &mut self.materials {
            let slot = look_slot_of(&material.name) as usize;
            let Some(color) = slot.checked_sub(1).and_then(|i| colors.get(i)) else {
                continue;
            };
            let [r, g, b, set] = color.to_le_bytes();
            if set == 0 {
                continue;
            }
            // Même courbe que `look_color` dans `crowd_common.wgsl`.
            let linear = |c: u8| (f32::from(c) / 255.0).powf(2.2);
            let alpha = material.base_color[3];
            material.base_color = [linear(r), linear(g), linear(b), alpha];
            material.base_color_texture = None;
        }
    }
}

impl CrowdAgent {
    /// Agent en pose de repos, sans teinte ni priorité.
    #[must_use]
    pub fn new(model: CrowdModelId, key: u64, transform: Mat4) -> Self {
        Self {
            model,
            key,
            transform,
            tint: [1.0; 4],
            clip: None,
            time: 0.0,
            looping: true,
            priority: false,
            colors: [0; 4],
        }
    }
}

/// Réglages du chemin foule (équivalent de `se_ecs::CrowdSettings`, sans dépendre de l'ECS).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowdConfig {
    /// Distances (m, personnage de 1,8 m, champ de 50°) des LOD 1 et 2.
    pub lod_distances: [f32; 2],
    /// Distance de passage à l'imposteur.
    pub impostor_distance: f32,
    /// Imposteurs actifs.
    pub impostors: bool,
    /// Hystérésis relative.
    pub hysteresis: f32,
    /// Demi-largeur relative du fondu maillage ↔ imposteur.
    pub fade_band: f32,
    /// Personnages au LOD 0 au maximum (hors prioritaires).
    pub detailed_budget: u32,
    /// Fréquence d'animation (Hz) par niveau ; 0 = chaque image.
    pub anim_rates: [f32; 4],
    /// Distance de disparition.
    pub max_distance: f32,
    /// Ombres portées des maillages de foule.
    pub shadows: bool,
    /// Couleurs de débogage par niveau.
    pub debug_colors: bool,
}

impl Default for CrowdConfig {
    fn default() -> Self {
        Self {
            lod_distances: [15.0, 35.0],
            impostor_distance: 70.0,
            impostors: true,
            hysteresis: 0.1,
            fade_band: 0.08,
            detailed_budget: 100,
            anim_rates: [0.0, 30.0, 15.0, 10.0],
            max_distance: 400.0,
            shadows: true,
            debug_colors: false,
        }
    }
}

/// Couleurs de débogage : LOD 0 vert, LOD 1 jaune, LOD 2 orange, imposteur rouge.
pub const DEBUG_LEVEL_COLORS: [[f32; 4]; 4] = [
    [0.2, 0.9, 0.2, 1.0],
    [0.95, 0.9, 0.15, 1.0],
    [1.0, 0.5, 0.1, 1.0],
    [0.95, 0.15, 0.15, 1.0],
];
/// Couleur de débogage des amis (bleu).
pub const DEBUG_FRIEND_COLOR: [f32; 4] = [0.2, 0.45, 1.0, 1.0];

/// Statistiques d'une image du chemin foule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CrowdFrameStats {
    /// Agents soumis.
    pub total: u32,
    /// Hors champ ou trop loin.
    pub culled: u32,
    /// Instances par niveau (un agent en fondu compte au niveau maillage et à l'imposteur).
    pub per_level: [u32; CROWD_LEVELS],
    /// Agents prioritaires (amis, groupe) dessinés.
    pub friends: u32,
    /// Agents rétrogradés du LOD 0 faute de budget.
    pub over_budget: u32,
    /// Appels de dessin du chemin foule (ombre comprise).
    pub draw_calls: u32,
    /// Triangles de la passe principale.
    pub triangles: u64,
    /// Poses calculées sur le CPU par le chemin foule (toujours 0).
    pub cpu_pose_samples: u64,
    /// Temps CPU de préparation (ms).
    pub cpu_ms: f32,
}

/// Lignes d'un clip dans la texture d'animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BakedClip {
    /// Première ligne (image 0).
    pub first_row: u32,
    /// Nombre d'images (la dernière est à `duration` exactement).
    pub frames: u32,
    /// Durée du clip (s).
    pub duration: f32,
    /// Première ligne du clip dans l'atlas d'imposteurs ; `None` : pas de place, pose de repos.
    pub impostor_row: Option<u32>,
}

/// Animations d'un squelette pré-calculées : matrices d'os par clip et par image.
///
/// Disposition : 3 texels RGBA32F par os (lignes de la matrice affine), os à la suite,
/// images à la suite ; l'index linéaire est replié sur la largeur de la texture.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedAnimation {
    /// Os par pose.
    pub joint_count: u32,
    /// Largeur de la texture (texels).
    pub width: u32,
    /// Hauteur de la texture (texels).
    pub height: u32,
    /// Contenu, `width × height` texels.
    pub texels: Vec<[f32; 4]>,
    /// Clips (la ligne 0 est la pose de repos).
    pub clips: Vec<BakedClip>,
    /// Lignes de l'atlas d'imposteurs (repos + clips qui tiennent).
    pub impostor_rows: u32,
}

/// Instant dans un clip (même règle que `Skeleton::sample_pose`).
fn clip_time(time: f32, duration: f32, looping: bool) -> f32 {
    if duration <= 0.0 || !time.is_finite() {
        return 0.0;
    }
    if looping {
        time.rem_euclid(duration)
    } else {
        time.clamp(0.0, duration)
    }
}

impl BakedAnimation {
    /// Pré-calcule toutes les poses de `skeleton` à [`BAKE_FPS`] images par seconde.
    /// `max_width` : côté maximal d'une texture ; `max_impostor_rows` : lignes d'atlas
    /// disponibles.
    ///
    /// # Errors
    /// [`RenderError::Model`] si le squelette est vide ou si la texture dépasserait la taille
    /// maximale du GPU (avec les chiffres).
    pub fn bake(
        skeleton: &Skeleton,
        max_width: u32,
        max_impostor_rows: u32,
    ) -> Result<Self, RenderError> {
        let joint_count = skeleton.joint_count() as u32;
        if joint_count == 0 {
            return Err(RenderError::Model {
                origin: "foule".to_owned(),
                message: "le modèle n'a pas de squelette : le chemin foule anime des \
                          personnages riggés (peau glTF)"
                    .to_owned(),
            });
        }
        let mut poses: Vec<Mat4> = Vec::new();
        skeleton.sample_pose(None, 0.0, true, &mut poses);
        let mut clips = Vec::with_capacity(skeleton.clips.len());
        let mut row = 1u32;
        let mut impostor_row = 1u32;
        for (index, clip) in skeleton.clips.iter().enumerate() {
            let frames = if clip.duration > 0.0 {
                ((clip.duration * BAKE_FPS).round() as u32).max(1) + 1
            } else {
                1
            };
            for f in 0..frames {
                let t = if frames > 1 {
                    clip.duration * f as f32 / (frames - 1) as f32
                } else {
                    0.0
                };
                skeleton.sample_pose(Some(index), t, false, &mut poses);
            }
            let fits = impostor_row + IMPOSTOR_FRAMES <= max_impostor_rows;
            clips.push(BakedClip {
                first_row: row,
                frames,
                duration: clip.duration,
                impostor_row: fits.then_some(impostor_row),
            });
            if fits {
                impostor_row += IMPOSTOR_FRAMES;
            }
            row += frames;
        }
        let total = poses.len() * 3;
        let width = (total as u32).clamp(1, max_width.clamp(3, 4096));
        let height = (total as u32).div_ceil(width);
        if height > max_width {
            return Err(RenderError::Model {
                origin: "foule".to_owned(),
                message: format!(
                    "animations trop longues pour une texture : {} images × {joint_count} os \
                     = {total} texels, maximum {} ; raccourcir ou retirer des clips",
                    row,
                    u64::from(max_width) * u64::from(max_width)
                ),
            });
        }
        let mut texels = Vec::with_capacity((width * height) as usize);
        for m in &poses {
            let rows = m.transpose();
            texels.push(rows.x_axis.to_array());
            texels.push(rows.y_axis.to_array());
            texels.push(rows.z_axis.to_array());
        }
        texels.resize((width * height) as usize, [0.0; 4]);
        Ok(Self {
            joint_count,
            width,
            height,
            texels,
            clips,
            impostor_rows: impostor_row,
        })
    }

    /// Lignes des deux images encadrant `time` et facteur de mélange.
    #[must_use]
    pub fn frame_rows(&self, clip: Option<usize>, time: f32, looping: bool) -> (u32, u32, f32) {
        let Some(c) = clip.and_then(|i| self.clips.get(i)) else {
            return (0, 0, 0.0);
        };
        if c.frames < 2 {
            return (c.first_row, c.first_row, 0.0);
        }
        let t = clip_time(time, c.duration, looping);
        let f = t / c.duration * (c.frames - 1) as f32;
        let f0 = (f.floor() as u32).min(c.frames - 1);
        let f1 = (f0 + 1).min(c.frames - 1);
        (
            c.first_row + f0,
            c.first_row + f1,
            (f - f0 as f32).clamp(0.0, 1.0),
        )
    }

    /// Ligne de l'atlas d'imposteurs pour cet instant (0 : pose de repos).
    #[must_use]
    pub fn impostor_row(&self, clip: Option<usize>, time: f32, looping: bool) -> u32 {
        let Some(c) = clip.and_then(|i| self.clips.get(i)) else {
            return 0;
        };
        let Some(first) = c.impostor_row else {
            return 0;
        };
        if c.duration <= 0.0 {
            return first;
        }
        let t = clip_time(time, c.duration, looping) / c.duration;
        first + ((t * IMPOSTOR_FRAMES as f32) as u32).min(IMPOSTOR_FRAMES - 1)
    }

    /// Matrice de l'os `joint` à la ligne `row`, relue depuis les texels (tests, outils).
    #[must_use]
    pub fn bone(&self, row: u32, joint: u32) -> Mat4 {
        let base = ((row * self.joint_count + joint) * 3) as usize;
        let get = |i: usize| Vec4::from(self.texels.get(base + i).copied().unwrap_or([0.0; 4]));
        Mat4::from_cols(get(0), get(1), get(2), Vec4::W).transpose()
    }
}

/// Niveau de maillage (0..=2) avec hystérésis. `d_eq` : distance équivalente (m) du
/// personnage de référence.
#[must_use]
pub fn select_level(previous: Option<u8>, d_eq: f32, thresholds: [f32; 2], hysteresis: f32) -> u8 {
    let raw = if d_eq < thresholds[0] {
        0
    } else if d_eq < thresholds[1] {
        1
    } else {
        2
    };
    let Some(prev) = previous else {
        return raw;
    };
    let prev = prev.min(2);
    if raw == prev {
        return prev;
    }
    // On ne change que si l'on a franchi le seuil d'au moins `hysteresis` (relatif).
    let mut level = prev;
    while level < 2 && d_eq > thresholds[level as usize] * (1.0 + hysteresis) {
        level += 1;
    }
    while level > 0 && d_eq < thresholds[level as usize - 1] * (1.0 - hysteresis) {
        level -= 1;
    }
    level
}

/// Fondu maillage → imposteur (0 : maillage seul, 1 : imposteur seul).
#[must_use]
pub fn impostor_fade(d_eq: f32, impostor_distance: f32, band: f32) -> f32 {
    let lo = impostor_distance * (1.0 - band);
    let hi = impostor_distance * (1.0 + band);
    if d_eq <= lo {
        0.0
    } else if d_eq >= hi {
        1.0
    } else {
        let x = (d_eq - lo) / (hi - lo);
        x * x * (3.0 - 2.0 * x)
    }
}

/// Temps quantifié à `rate` Hz (0 : inchangé), décalé selon `key` pour étaler les mises à
/// jour des personnages lointains sur plusieurs images.
#[must_use]
pub fn quantize_time(time: f32, rate: f32, key: u64) -> f32 {
    if rate <= 0.0 || !time.is_finite() {
        return time;
    }
    let phase = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f32 / (1u64 << 24) as f32;
    ((time * rate + phase).floor() - phase) / rate
}

/// Forme d'un modèle de foule utile au choix du LOD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrowdShape {
    /// Hauteur (m) en pose de repos.
    pub height: f32,
    /// Centre de la sphère englobante (repère du modèle).
    pub center: Vec3,
    /// Rayon de la sphère englobante.
    pub radius: f32,
}

/// Une instance à dessiner, résultat du choix de LOD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedInstance {
    /// Indice de l'agent.
    pub agent: usize,
    /// Niveau : 0..=2 maillage, 3 imposteur.
    pub level: u8,
    /// Fondu maillage → imposteur.
    pub fade: f32,
    /// Temps d'animation (quantifié selon le niveau).
    pub time: f32,
}

/// Choix des niveaux de détail, image après image (garde le niveau précédent de chaque
/// agent pour l'hystérésis).
#[derive(Debug, Default)]
pub struct CrowdPlanner {
    previous: HashMap<u64, u8>,
}

/// Plans de découpe (normales vers l'intérieur) de `view_proj`, profondeur 0..1.
fn frustum_planes(view_proj: Mat4) -> [Vec4; 6] {
    let r = view_proj.transpose();
    let (r0, r1, r2, r3) = (r.x_axis, r.y_axis, r.z_axis, r.w_axis);
    [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(|p| {
        let n = p.truncate().length();
        if n > 0.0 { p / n } else { p }
    })
}

impl CrowdPlanner {
    /// Oublie les niveaux de l'image précédente (image isolée : pas d'hystérésis).
    pub fn forget_levels(&mut self) {
        self.previous.clear();
    }

    /// Niveau retenu à l'image précédente pour `key`.
    #[must_use]
    pub fn previous_level(&self, key: u64) -> Option<u8> {
        self.previous.get(&key).copied()
    }

    /// Choisit niveau, fondu et temps de chaque agent visible.
    /// `shape(model)` donne la forme du modèle (`None` : agent ignoré).
    pub fn plan(
        &mut self,
        agents: &[super::CrowdAgent],
        shape: impl Fn(CrowdModelId) -> Option<CrowdShape>,
        camera: &super::Camera3d,
        aspect: f32,
        config: &CrowdConfig,
        stats: &mut CrowdFrameStats,
    ) -> Vec<PlannedInstance> {
        let planes = frustum_planes(camera.view_projection(aspect));
        let fov_factor = (camera.fov_y * 0.5).tan() / (REFERENCE_FOV_DEG.to_radians() * 0.5).tan();
        stats.total = agents.len() as u32;
        // (agent, d_eq, niveau, fondu)
        let mut chosen: Vec<(usize, f32, u8, f32)> = Vec::with_capacity(agents.len());
        let mut current: HashMap<u64, u8> = HashMap::with_capacity(agents.len());
        for (index, agent) in agents.iter().enumerate() {
            let Some(shape) = shape(agent.model) else {
                stats.culled += 1;
                continue;
            };
            let scale = agent.transform.y_axis.truncate().length().max(1e-4);
            let center = agent.transform.transform_point3(shape.center);
            let radius = shape.radius * scale;
            let visible = planes
                .iter()
                .all(|p| p.truncate().dot(center) + p.w >= -radius);
            let distance = camera.position.distance(center);
            if !visible || (!agent.priority && distance > config.max_distance) {
                stats.culled += 1;
                continue;
            }
            let d_eq = distance * REFERENCE_HEIGHT / (shape.height * scale).max(1e-3) * fov_factor;
            let (level, fade) = if agent.priority {
                (0, 0.0)
            } else {
                let level = select_level(
                    self.previous.get(&agent.key).copied(),
                    d_eq,
                    config.lod_distances,
                    config.hysteresis,
                );
                let fade = if config.impostors {
                    impostor_fade(d_eq, config.impostor_distance, config.fade_band)
                } else {
                    0.0
                };
                (level, fade)
            };
            chosen.push((index, d_eq, level, fade));
        }
        // Budget de personnages détaillés : les plus proches gardent le LOD 0.
        let mut detailed: Vec<usize> = (0..chosen.len())
            .filter(|&i| chosen[i].2 == 0 && !agents[chosen[i].0].priority)
            .collect();
        let budget = config.detailed_budget as usize;
        if detailed.len() > budget {
            detailed.sort_by(|&a, &b| chosen[a].1.total_cmp(&chosen[b].1));
            for &i in &detailed[budget..] {
                chosen[i].2 = 1;
                stats.over_budget += 1;
            }
        }
        let mut planned = Vec::with_capacity(chosen.len() + 16);
        for (index, _, level, fade) in chosen {
            let agent = &agents[index];
            current.insert(agent.key, level);
            if agent.priority {
                stats.friends += 1;
            }
            let rate = |l: usize| {
                if agent.priority {
                    0.0
                } else {
                    config.anim_rates[l]
                }
            };
            if fade < 1.0 {
                planned.push(PlannedInstance {
                    agent: index,
                    level,
                    fade,
                    time: quantize_time(agent.time, rate(level as usize), agent.key),
                });
                stats.per_level[level as usize] += 1;
            }
            if fade > 0.0 {
                planned.push(PlannedInstance {
                    agent: index,
                    level: IMPOSTOR_LEVEL as u8,
                    fade,
                    time: quantize_time(agent.time, rate(IMPOSTOR_LEVEL), agent.key),
                });
                stats.per_level[IMPOSTOR_LEVEL] += 1;
            }
        }
        self.previous = current;
        planned
    }
}

/// Noms des os d'un squelette, dans l'ordre de la pose (toutes peaux à la suite).
#[must_use]
pub fn joint_names(skeleton: &Skeleton) -> Vec<String> {
    skeleton
        .skins
        .iter()
        .flat_map(|s| s.joints.iter())
        .map(|&j| {
            skeleton
                .nodes
                .get(j)
                .map_or_else(|| format!("nœud {j}"), |n| n.name.clone())
        })
        .collect()
}

impl ModelData {
    /// Fusion des équipements : ajoute à ce corps des pièces (habits, chapeau, sac…) riggées
    /// sur le même squelette. Les os des pièces sont retrouvés **par nom** ; matériaux et
    /// images sont concaténés. Le chemin foule dessine le résultat en un seul appel.
    ///
    /// # Errors
    /// [`RenderError::Model`] : corps sans squelette, pièce non riggée, os inconnu (avec la
    /// liste des os du corps).
    pub fn merge_parts(&self, parts: &[ModelData]) -> Result<ModelData, RenderError> {
        let body_joints = joint_names(&self.skeleton);
        if body_joints.is_empty() {
            return Err(RenderError::Model {
                origin: self.origin.clone(),
                message: "le corps n'a pas de squelette : impossible d'y fusionner des pièces"
                    .to_owned(),
            });
        }
        let mut merged = self.clone();
        for part in parts {
            let part_joints = joint_names(&part.skeleton);
            let remap: Vec<u32> = part_joints
                .iter()
                .map(|name| {
                    body_joints
                        .iter()
                        .position(|b| b == name)
                        .map(|i| i as u32)
                        .ok_or_else(|| RenderError::Model {
                            origin: part.origin.clone(),
                            message: format!(
                                "os « {name} » absent du corps « {} » ; os du corps : {}",
                                self.origin,
                                body_joints.join(", ")
                            ),
                        })
                })
                .collect::<Result<_, _>>()?;
            let material_offset = merged.materials.len();
            let image_offset = merged.images.len();
            merged.images.extend(part.images.iter().cloned());
            merged
                .materials
                .extend(part.materials.iter().cloned().map(|mut m| {
                    m.base_color_texture = m.base_color_texture.map(|i| i + image_offset);
                    m
                }));
            for mesh in &part.meshes {
                if mesh.skin.is_empty() {
                    return Err(RenderError::Model {
                        origin: part.origin.clone(),
                        message: format!(
                            "le maillage « {} » n'est pas riggé : dans Blender, le lier au \
                             squelette (modificateur Armature, groupes de sommets aux noms des \
                             os : {})",
                            mesh.name,
                            body_joints.join(", ")
                        ),
                    });
                }
                let mut mesh = mesh.clone();
                mesh.name = format!("{}/{}", part.origin, mesh.name);
                mesh.material += material_offset;
                for skin in &mut mesh.skin {
                    for j in &mut skin.joints {
                        *j = remap.get(*j as usize).copied().unwrap_or(0);
                    }
                }
                merged.meshes.push(mesh);
            }
        }
        merged.origin = std::iter::once(self.origin.as_str())
            .chain(parts.iter().map(|p| p.origin.as_str()))
            .collect::<Vec<_>>()
            .join(" + ");
        Ok(merged)
    }

    /// Triangles gardés au moins par [`Self::simplified`] : un corps fait de boîtes en a 192.
    pub const FEWEST_TRIANGLES: usize = 256;

    /// Version simplifiée (regroupement de sommets sur une grille) visant `ratio` × le
    /// nombre de triangles. Les sommets ne sont regroupés qu'à l'intérieur d'un même maillage
    /// et d'un même os dominant : les membres ne se soudent pas entre eux. Sert de secours
    /// quand les LOD n'ont pas été générés avec Blender (`tools/blender/foule.py`).
    ///
    /// Jamais moins de [`Self::FEWEST_TRIANGLES`] : en dessous, un personnage perd ses membres.
    #[must_use]
    pub fn simplified(&self, ratio: f32) -> ModelData {
        let target = ((self.triangle_count() as f32 * ratio.clamp(0.01, 1.0)) as usize)
            .max(Self::FEWEST_TRIANGLES);
        let Some((min, max)) = self.bounds() else {
            return self.clone();
        };
        if self.triangle_count() <= target {
            return self.clone();
        }
        let extent = (max - min).max_element().max(1e-3);
        let mut cells = 128.0;
        let mut best = self.clone();
        while cells >= 2.0 {
            best = self.clustered(min, extent / cells);
            if best.triangle_count() <= target {
                break;
            }
            cells *= 0.7;
        }
        best.origin = format!("{} (simplifié ×{ratio})", self.origin);
        best
    }

    fn clustered(&self, origin: Vec3, cell: f32) -> ModelData {
        let mut out = self.clone();
        for (mesh, source) in out.meshes.iter_mut().zip(&self.meshes) {
            let mut keys: HashMap<(i32, i32, i32, u32), u32> = HashMap::new();
            let mut sums: Vec<(Vec3, Vec3, u32)> = Vec::new();
            let mut vertices = Vec::new();
            let mut skin = Vec::new();
            let mut remap = Vec::with_capacity(source.vertices.len());
            for (i, v) in source.vertices.iter().enumerate() {
                let p = Vec3::from(v.position);
                let c = ((p - origin) / cell).floor();
                let bone = source.skin.get(i).map_or(u32::MAX, |s| {
                    let best = (0..4)
                        .max_by(|&a, &b| s.weights[a].total_cmp(&s.weights[b]))
                        .unwrap_or(0);
                    s.joints[best]
                });
                let key = (c.x as i32, c.y as i32, c.z as i32, bone);
                let id = *keys.entry(key).or_insert_with(|| {
                    vertices.push(*v);
                    if let Some(s) = source.skin.get(i) {
                        skin.push(*s);
                    }
                    sums.push((Vec3::ZERO, Vec3::ZERO, 0));
                    (vertices.len() - 1) as u32
                });
                if let Some(sum) = sums.get_mut(id as usize) {
                    sum.0 += p;
                    sum.1 += Vec3::from(v.normal);
                    sum.2 += 1;
                }
                remap.push(id);
            }
            for (v, (p, n, count)) in vertices.iter_mut().zip(&sums) {
                v.position = (*p / (*count).max(1) as f32).to_array();
                v.normal = n.normalize_or(Vec3::Y).to_array();
            }
            let mut indices = Vec::with_capacity(source.indices.len());
            for tri in source.indices.as_chunks::<3>().0 {
                let [a, b, c] =
                    [tri[0], tri[1], tri[2]].map(|i| remap.get(i as usize).copied().unwrap_or(0));
                if a != b && b != c && a != c {
                    indices.extend([a, b, c]);
                }
            }
            mesh.vertices = vertices;
            mesh.skin = skin;
            mesh.indices = indices;
        }
        out.meshes.retain(|m| !m.indices.is_empty());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnimChannel, AnimProperty, AnimationClip, Camera3d, Interpolation, NodeData};
    use crate::{CrowdAgent, SkinData};
    use glam::Quat;

    #[test]
    fn a_body_made_of_boxes_keeps_its_limbs() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/models/personnage.glb"
        );
        let body = ModelData::from_glb_file(path).unwrap();
        for ratio in [0.3, 0.08] {
            assert_eq!(body.simplified(ratio).triangle_count(), 192);
        }
    }

    fn arm() -> Skeleton {
        Skeleton {
            hands: [None, None],
            nodes: vec![
                NodeData {
                    name: "epaule".into(),
                    parent: None,
                    translation: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                NodeData {
                    name: "coude".into(),
                    parent: Some(0),
                    translation: Vec3::X,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
            ],
            skins: vec![SkinData {
                joints: vec![0, 1],
                inverse_bind: vec![Mat4::IDENTITY, Mat4::from_translation(-Vec3::X)],
            }],
            clips: vec![AnimationClip {
                name: "lever".into(),
                duration: 1.0,
                keys: vec![AnimChannel {
                    node: 0,
                    property: AnimProperty::Rotation,
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: vec![
                        Vec4::from(Quat::IDENTITY),
                        Vec4::from(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
                    ],
                }]
                .into(),
                ..AnimationClip::default()
            }],
            body: None,
        }
    }

    #[test]
    fn baked_frames_match_cpu_sampling() {
        let skeleton = arm();
        let baked = BakedAnimation::bake(&skeleton, 4096, 64).unwrap();
        assert_eq!(baked.joint_count, 2);
        assert_eq!(baked.clips[0].frames, 31);
        // Ligne 0 : pose de repos.
        assert!(baked.bone(0, 1).abs_diff_eq(Mat4::IDENTITY, 1e-5));
        // À 0,5 s : image 15 exactement, comparée à l'échantillonnage CPU.
        let (a, b, t) = baked.frame_rows(Some(0), 0.5, false);
        assert_eq!((a, b), (16, 17));
        assert!(t.abs() < 1e-4);
        let mut cpu = Vec::new();
        skeleton.sample_pose(Some(0), 0.5, false, &mut cpu);
        assert!(baked.bone(a, 1).abs_diff_eq(cpu[1], 1e-4));
        // En boucle, 1,25 s revient à 0,25 s.
        assert_eq!(
            baked.frame_rows(Some(0), 1.25, true).0,
            baked.frame_rows(Some(0), 0.25, true).0
        );
        assert_eq!(
            baked.impostor_row(Some(0), 0.99, true),
            1 + IMPOSTOR_FRAMES - 1
        );
        assert_eq!(baked.impostor_row(None, 0.3, true), 0);
    }

    #[test]
    fn hysteresis_keeps_level_near_threshold() {
        let t = [15.0, 35.0];
        assert_eq!(select_level(None, 16.0, t, 0.1), 1);
        // Juste au-delà du seuil : on reste au LOD 0 tant qu'on n'a pas dépassé 16,5 m.
        assert_eq!(select_level(Some(0), 16.0, t, 0.1), 0);
        assert_eq!(select_level(Some(0), 17.0, t, 0.1), 1);
        // Retour : il faut repasser sous 13,5 m.
        assert_eq!(select_level(Some(1), 14.0, t, 0.1), 1);
        assert_eq!(select_level(Some(1), 13.0, t, 0.1), 0);
        // Grand saut : plusieurs niveaux d'un coup.
        assert_eq!(select_level(Some(0), 100.0, t, 0.1), 2);
    }

    #[test]
    fn fade_and_quantize() {
        assert_eq!(impostor_fade(10.0, 70.0, 0.1), 0.0);
        assert_eq!(impostor_fade(100.0, 70.0, 0.1), 1.0);
        let f = impostor_fade(70.0, 70.0, 0.1);
        assert!((f - 0.5).abs() < 1e-5);
        assert_eq!(quantize_time(1.234, 0.0, 7), 1.234);
        let q = quantize_time(1.234, 10.0, 7);
        assert!(q <= 1.234 && 1.234 - q < 0.1 + 1e-6, "{q}");
    }

    #[test]
    fn planner_applies_budget_friends_and_culling() {
        let shape = CrowdShape {
            height: 1.8,
            center: Vec3::new(0.0, 0.9, 0.0),
            radius: 1.0,
        };
        let camera = Camera3d::look_at(Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.0, 1.7, -10.0));
        let mut agents: Vec<CrowdAgent> = (0..10)
            .map(|i| {
                CrowdAgent::new(
                    CrowdModelId(0),
                    i,
                    Mat4::from_translation(Vec3::new(0.0, 0.0, -2.0 - i as f32)),
                )
            })
            .collect();
        // Derrière la caméra : éliminé.
        agents.push(CrowdAgent::new(
            CrowdModelId(0),
            99,
            Mat4::from_translation(Vec3::new(0.0, 0.0, 20.0)),
        ));
        // Ami très loin : LOD 0 quand même.
        let mut friend = CrowdAgent::new(
            CrowdModelId(0),
            100,
            Mat4::from_translation(Vec3::new(0.0, 0.0, -150.0)),
        );
        friend.priority = true;
        agents.push(friend);
        // Inconnu lointain : imposteur.
        agents.push(CrowdAgent::new(
            CrowdModelId(0),
            101,
            Mat4::from_translation(Vec3::new(0.0, 0.0, -150.0)),
        ));
        let config = CrowdConfig {
            detailed_budget: 4,
            ..CrowdConfig::default()
        };
        let mut planner = CrowdPlanner::default();
        let mut stats = CrowdFrameStats::default();
        let planned = planner.plan(&agents, |_| Some(shape), &camera, 1.0, &config, &mut stats);
        assert_eq!(stats.culled, 1);
        assert_eq!(stats.over_budget, 6);
        assert_eq!(stats.friends, 1);
        assert_eq!(stats.per_level, [5, 6, 0, 1]);
        assert_eq!(planner.previous_level(100), Some(0));
        let far = planned.iter().find(|p| p.agent == 12).unwrap();
        assert_eq!(far.level, IMPOSTOR_LEVEL as u8);
        assert_eq!(planned.len(), 12);
    }
}
