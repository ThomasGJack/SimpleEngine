//! Tri des objets par vue : visibilité, niveaux de détail et groupes de dessin.

use super::*;

/// Rang du premier carré fusionné (HLOD) : au-dessus de tous les modèles du jeu.
pub(super) const HLOD_RANK: u32 = 1 << 31;

/// Groupe de dessin : instances contiguës qui partagent modèle, shader et passe.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DrawGroup {
    pub(super) model: ModelId,
    pub(super) shader: Option<ShaderId>,
    pub(super) transparent: bool,
    /// Voile : son pipeline à lui.
    pub(super) veil: bool,
    pub(super) outline: bool,
    /// Surface d'une lampe : absente des ombres et des captures (sa lumière est calculée).
    pub(super) lamp: bool,
    /// Couches ou style de matériau (phases 74 et 76) : pipelines complets.
    pub(super) layers_and_style: bool,
    /// Rien ne se voit à travers ses instances, si leur modèle est lui-même opaque.
    pub(super) opaque: bool,
    /// Niveau de détail (0 = modèle complet, phase 92).
    pub(super) lod: u8,
    pub(super) range: std::ops::Range<u32>,
    /// Maillages rangés par cases : ce que la vue en touche (rang du maillage, indices).
    pub(super) parts: Vec<(usize, Vec<std::ops::Range<u32>>)>,
}

/// Phase 91 — Tamis : groupes de dessin de chaque vue, après le tri.
#[derive(Default)]
pub(super) struct CulledViews {
    /// Phase 94 : instances (indices dans l'ordre trié) vues par la caméra.
    pub(super) visible: Vec<u32>,
    /// Phase 95 : cartes d'ombre gardées de l'image précédente, et morceaux à y refaire.
    pub(super) kept: ShadowWork,
    /// Caméra principale.
    pub(super) main: Vec<DrawGroup>,
    /// Passes d'ombre, par emplacement (cascades puis faces des lumières ponctuelles).
    pub(super) shadows: HashMap<u32, Vec<DrawGroup>>,
    /// Faces des sondes (GI et reflets), par emplacement de vue.
    pub(super) captures: HashMap<u32, Vec<DrawGroup>>,
    /// Phase 93 : occlusion de la caméra (vide sans occlusion).
    pub(super) occlusion: Option<MainOcclusion>,
}

/// Phase 93 : travail d'occlusion de la caméra pour une image.
pub(super) struct MainOcclusion {
    /// Par groupe de `CulledViews::main` : première entrée de dessin indirect et nombre
    /// d'entrées (groupes opaques testés sur le GPU), `None` pour les autres (verre).
    pub(super) first_entry: Vec<Option<(u32, u32)>>,
    pub(super) candidates: Vec<Candidate>,
    pub(super) group_starts: Vec<u32>,
    /// Premier candidat de chaque groupe testé.
    pub(super) group_first: Vec<u32>,
    /// Par groupe testé : (instances, triangles par instance).
    pub(super) group_sizes: Vec<(u32, u64)>,
    pub(super) entries: Vec<ArgEntry>,
    /// Occulteurs de la pré-passe (segment à part du tampon d'instances).
    pub(super) occluders: Vec<DrawGroup>,
    /// Instances du segment de la caméra (au début du tampon d'instances).
    pub(super) main_len: u32,
}

/// Phase 93 : l'occlusion se met en pause quand elle cache moins d'une instance testée
/// sur `OCCLUSION_MIN_SHARE` (scène dense sans grand mur : la pré-passe coûte plus qu'elle
/// ne rapporte), pendant `OCCLUSION_PAUSE_FRAMES` images continues, puis réessaie.
pub(super) const OCCLUSION_MIN_SHARE: u32 = 10;
pub(super) const OCCLUSION_PAUSE_FRAMES: u32 = 120;

/// Phase 93 : occulteurs au plus par image (les plus gros à l'écran).
pub(super) const MAX_OCCLUDERS: usize = 1024;
/// Phase 93 : diamètre minimal à l'écran d'un occulteur, en pixels de l'image de sortie.
pub(super) const OCCLUDER_MIN_PX: f32 = 48.0;

impl CulledViews {
    pub(super) fn shadow(&self, slot: u32) -> &[DrawGroup] {
        self.shadows.get(&slot).map_or(&[], Vec::as_slice)
    }

    /// Morceaux à refaire d'une cascade gardée.
    pub(super) fn pieces(&self, cascade: u32) -> &[SunPiece] {
        let list = &self.kept.pieces;
        let from = list.partition_point(|p| p.cascade < cascade);
        let to = list.partition_point(|p| p.cascade <= cascade);
        &list[from..to]
    }

    pub(super) fn capture(&self, slot: u32) -> &[DrawGroup] {
        self.captures.get(&slot).map_or(&[], Vec::as_slice)
    }
}

/// Une vue à trier : emplacement, pyramide, seuil de taille.
#[derive(Clone, Copy)]
pub(super) struct CullView {
    pub(super) kind: ViewKind,
    pub(super) slot: u32,
    pub(super) frustum: Frustum,
    pub(super) size: SizeTest,
    /// Choix du niveau de détail dans cette vue (phase 92).
    pub(super) lod: LodMetric,
}

/// Phase 92 : comment l'écart d'un niveau de détail se mesure dans une vue.
#[derive(Clone, Copy)]
pub(super) enum LodMetric {
    /// Toujours le modèle complet.
    Full,
    /// Perspective : pixels = écart × focale / distance ; seuil en pixels.
    Perspective {
        eye: Vec3,
        focal: f32,
        tolerance: f32,
    },
    /// Face d'ombre d'une lampe : `Perspective` en texels, pour les formes seules ; le modèle
    /// complet sinon.
    Lamp { eye: Vec3, focal: f32 },
    /// Orthographique (cascades) : texels = écart / taille d'un texel ; seuil en texels.
    Ortho { texel: f32, tolerance: f32 },
}

impl LodMetric {
    /// `solid` : rien ne se voit à travers l'objet, une forme peut remplacer son modèle dans une
    /// carte d'ombre.
    pub(super) fn pick(
        &self,
        model: &GpuModel,
        (transform, sphere): (&Mat4, &Sphere),
        solid: bool,
    ) -> u8 {
        if (model.lods.is_empty() && model.shapes.is_empty()) || sphere.radius < 0.0 {
            return 0;
        }
        // Sans la marge des modèles animés, qui les croirait plus grands.
        let slack = model.slack();
        let radius = sphere.radius / slack;
        let scale = radius / model.radius.max(1e-4);
        match *self {
            Self::Full => 0,
            Self::Perspective {
                eye,
                focal,
                tolerance,
            } => {
                let distance = if slack > 1.0 {
                    // Un personnage est haut et mince : sa sphère arrive bien avant lui.
                    let (lo, hi) = world_box(transform, model.bounds);
                    eye.clamp(lo, hi).distance(eye)
                } else {
                    sphere.center.distance(eye) - radius
                };
                model.pick_lod(scale * focal / distance.max(0.05), tolerance)
            }
            Self::Lamp { eye, focal } => {
                let distance = (sphere.center.distance(eye) - radius).max(0.05);
                if solid {
                    model.pick_shape(scale * focal / distance, f32::INFINITY, 0)
                } else {
                    0
                }
            }
            Self::Ortho { texel, tolerance } => {
                let scale = scale / texel.max(1e-6);
                let usual = model.pick_lod(scale, tolerance);
                if solid {
                    model.pick_shape(scale, tolerance, usual)
                } else {
                    usual
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewKind {
    Main,
    Shadow,
    Capture,
}

/// Clé de tri des instances (voir [`draw_key`]).
pub(super) type DrawKey = (bool, bool, Option<ShaderId>, bool, ModelId, bool);

/// Clé de tri des instances : opaques puis transparentes, par variante des pipelines (couches
/// ou style), shader, contour, modèle, lampe.
pub(super) fn draw_key(i: &ModelInstance) -> DrawKey {
    let m = i.material.as_ref();
    (
        m.is_some_and(MaterialOverride::is_transparent),
        m.is_some_and(MaterialOverride::has_layers_or_style),
        m.and_then(|m| m.shader),
        m.is_some_and(|m| m.outline > 0.0),
        i.model,
        m.is_some_and(|m| m.lamp),
    )
}

/// Phase 91 : clé compacte, sphère et boîte monde d'une instance.
/// Phase 92 : carré, empreinte, centre et rayon d'une instance fusionnable.
pub(super) type HlodInfo = ((i32, i32), u64, Vec3, f32);

pub(super) type Prepared = (u128, Sphere, Option<(Vec3, Vec3)>);

/// Phase 91 : clé de tri compacte (`draw_key` sur les bits 32 à 127, le modèle par son rang ;
/// les 32 bits bas reçoivent l'indice de l'instance).
pub(super) fn pack_key(
    (transparent, layers_and_style, shader, outline, _, lamp): DrawKey,
    rank: u32,
) -> u128 {
    (u128::from(lamp) << 100)
        | (u128::from(transparent) << 99)
        | (u128::from(layers_and_style) << 98)
        | (shader.map_or(0, |s| u128::from(s.0) + 1) << 65)
        | (u128::from(outline) << 64)
        | (u128::from(rank) << 32)
}

/// Phase 105 : range les éléments `0..n` par clé croissante, dans leur ordre d'origine à clé
/// égale : `sorted` reçoit leurs indices, `keys` leurs clés sans les 32 bits bas. Une scène a
/// peu de clés différentes (une par modèle) : les compter évite de comparer chaque objet.
pub(super) fn group_by_key(
    n: usize,
    key: impl Fn(usize) -> u128,
    sorted: &mut Vec<u32>,
    keys: &mut Vec<u128>,
) {
    // Clés rencontrées et nombre d'éléments ; `recent` évite presque toujours la table.
    let mut groups: Vec<(u128, u32)> = Vec::new();
    let mut known: HashMap<u128, u32> = HashMap::new();
    let mut recent = [u32::MAX; 256];
    let mut group_of: Vec<u32> = Vec::with_capacity(n);
    for i in 0..n {
        let k = key(i);
        let mixed = ((k >> 32) as u64 ^ (k >> 64) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let slot = &mut recent[(mixed >> 56) as usize];
        if groups.get(*slot as usize).is_none_or(|g| g.0 != k) {
            *slot = *known.entry(k).or_insert_with(|| {
                groups.push((k, 0));
                groups.len() as u32 - 1
            });
        }
        groups[*slot as usize].1 += 1;
        group_of.push(*slot);
    }
    let mut by_key: Vec<u32> = (0..groups.len() as u32).collect();
    by_key.sort_unstable_by_key(|&g| groups[g as usize].0);
    keys.clear();
    let mut next = vec![0u32; groups.len()];
    for g in by_key {
        let (k, count) = groups[g as usize];
        next[g as usize] = keys.len() as u32;
        keys.resize(keys.len() + count as usize, k >> 32);
    }
    sorted.resize(n, 0);
    for (i, &g) in group_of.iter().enumerate() {
        let place = &mut next[g as usize];
        sorted[*place as usize] = i as u32;
        *place += 1;
    }
}

/// Phase 91 : la clé compacte (sans indice) désigne-t-elle un objet transparent ?
pub(super) fn key_transparent(key: u128) -> bool {
    (key >> 67) & 1 == 1
}

/// La clé compacte (sans indice) désigne-t-elle un voile ?
pub(super) fn key_veil(key: u128) -> bool {
    (key >> 69) & 1 == 1
}

/// La clé compacte (sans indice) désigne-t-elle un objet à couches ou à style ?
pub(super) fn key_layers_and_style(key: u128) -> bool {
    (key >> 66) & 1 == 1
}

/// Phase 91 : dans chaque groupe de dessin de `list`, opaques de l'avant vers l'arrière
/// (le test de profondeur rejette les pixels cachés avant l'éclairage), transparents de
/// l'arrière vers l'avant.
pub(super) fn sort_by_depth(keys: &[u128], spheres: &[Sphere], eye: Vec3, list: &mut [u32]) {
    let mut by_depth: Vec<(u64, u32)> = Vec::new();
    let mut start = 0;
    while start < list.len() {
        let key = keys[list[start] as usize];
        let mut end = start + 1;
        while end < list.len() && keys[list[end] as usize] == key {
            end += 1;
        }
        let run = &mut list[start..end];
        // Clé entière : profondeur puis rang dans la suite (ordre d'un tri stable). Trier des
        // entiers contigus va bien plus vite que relire deux sphères par comparaison.
        let flip = if key_transparent(key) { u32::MAX } else { 0 };
        by_depth.clear();
        by_depth.extend(run.iter().enumerate().map(|(rank, &i)| {
            let depth = spheres[i as usize].center.distance_squared(eye);
            let depth = depth.to_bits() ^ flip;
            ((u64::from(depth) << 32) | rank as u64, i)
        }));
        by_depth.sort_unstable_by_key(|&(k, _)| k);
        for (slot, &(_, i)) in run.iter_mut().zip(&by_depth) {
            *slot = i;
        }
        start = end;
    }
}

/// Groupes consécutifs de `list` (indices triés dans `order`), placés à partir de `start`
/// dans le tampon d'instances.
pub(super) fn groups_of(
    order: &[&ModelInstance],
    keys: &[u128],
    (list, lods): (&[u32], &[u8]),
    start: u32,
) -> Vec<DrawGroup> {
    let mut groups: Vec<DrawGroup> = Vec::new();
    let mut last_key = None;
    for (k, &i) in list.iter().enumerate() {
        let index = start + k as u32;
        let key = keys[i as usize];
        let lod = lods.get(k).copied().unwrap_or(0);
        let instance = order[i as usize];
        let opaque = instance.tint[3] >= 1.0
            && (instance.material.as_ref()).is_none_or(|m| m.base_color[3] >= 1.0);
        match groups.last_mut() {
            Some(g) if last_key == Some(key) && g.lod == lod && g.range.end == index => {
                g.range.end = index + 1;
                g.opaque &= opaque;
            }
            _ => {
                let (transparent, _, shader, outline, model, lamp) = draw_key(instance);
                groups.push(DrawGroup {
                    model,
                    shader,
                    transparent,
                    veil: key_veil(key),
                    outline,
                    lamp,
                    // Celle de la clé : un objet dont les couches se compilent encore se dessine
                    // sans elles, au lieu d'arrêter le jeu pour les attendre.
                    layers_and_style: key_layers_and_style(key),
                    opaque,
                    lod,
                    range: index..index + 1,
                    parts: Vec::new(),
                });
                last_key = Some(key);
            }
        }
    }
    groups
}

impl Renderer3d {
    /// Phase 91 — Tamis : vues de l'image (caméra, cascades, faces des lumières et des
    /// sondes) avec leur pyramide et leur seuil de taille.
    pub(super) fn cull_views(
        &self,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        plan: &LightingPlan,
        views: &[(u32, SceneUniform)],
        (main_vp, focal): (Mat4, f32),
    ) -> Vec<CullView> {
        let c = &settings.culling;
        let lod_on = c.enabled && c.lod_error_px > 0.0;
        let coarse = c.lod_error_px * c.shadow_lod_scale;
        let mut out = vec![CullView {
            kind: ViewKind::Main,
            slot: MAIN_VIEW,
            frustum: Frustum::from_view_proj(main_vp),
            size: if c.min_screen_px > 0.0 {
                SizeTest::Perspective {
                    eye: frame.camera.position,
                    focal,
                    min_pixels: c.min_screen_px,
                }
            } else {
                SizeTest::None
            },
            lod: if lod_on {
                LodMetric::Perspective {
                    eye: frame.camera.position,
                    focal,
                    tolerance: c.lod_error_px,
                }
            } else {
                LodMetric::Full
            },
        }];
        for (i, (slot, cols)) in plan.shadow_views.iter().enumerate() {
            // Taille d'un texel des vues sans perspective : cascades et abri de la pluie.
            let texel = if *slot == COVER_SLOT {
                Some(CoverView::TEXEL)
            } else {
                ((i as u32) < plan.cascade_count).then(|| plan.uniform.cascade_texel[i.min(3)])
            };
            let size = match texel {
                Some(texel) if c.shadow_min_texels > 0.0 => SizeTest::Ortho {
                    min_size: texel * c.shadow_min_texels,
                },
                _ => SizeTest::None,
            };
            // Texels de la carte ; l'ombre d'une lampe n'a que les formes faites pour elle.
            let lamp = (plan.point_passes.iter().find(|(_, s)| s == slot))
                .and_then(|(layer, _)| plan.point_info.get(*layer as usize / 6));
            let lod = match texel {
                Some(texel) if lod_on => LodMetric::Ortho {
                    texel,
                    tolerance: coarse,
                },
                None if lod_on => lamp.map_or(LodMetric::Full, |(eye, ..)| LodMetric::Lamp {
                    eye: *eye,
                    focal: self.point_shadows.size as f32 * 0.5,
                }),
                _ => LodMetric::Full,
            };
            out.push(CullView {
                kind: ViewKind::Shadow,
                slot: *slot,
                frustum: Frustum::from_view_proj(Mat4::from_cols_array_2d(cols)),
                size,
                lod,
            });
        }
        let env_size = self.env.as_ref().map_or(64, |e| e.size);
        for (slot, uniform) in views.iter().filter(|(slot, _)| *slot != MAIN_VIEW) {
            let res = if *slot >= ENV_VIEW_BASE {
                env_size
            } else {
                GI_CAPTURE_SIZE
            };
            let [x, y, z, _] = uniform.camera_pos;
            out.push(CullView {
                kind: ViewKind::Capture,
                slot: *slot,
                frustum: Frustum::from_view_proj(Mat4::from_cols_array_2d(&uniform.view_proj)),
                // Faces à 90° : tan(45°) = 1, demi-côté en pixels = focale.
                size: SizeTest::Perspective {
                    eye: Vec3::new(x, y, z),
                    focal: res as f32 * 0.5,
                    min_pixels: 1.0,
                },
                lod: if lod_on {
                    LodMetric::Perspective {
                        eye: Vec3::new(x, y, z),
                        focal: res as f32 * 0.5,
                        tolerance: coarse,
                    }
                } else {
                    LodMetric::Full
                },
            });
        }
        out
    }
}

/// Phase 92 : niveau de détail de chaque instance de `list` dans une vue ; réordonne
/// `list` pour que, dans chaque suite de même clé, les niveaux se suivent.
pub(super) fn view_lods(
    models: &[GpuModel],
    (order, keys, spheres): (&[&ModelInstance], &[u128], &[Sphere]),
    metric: LodMetric,
    list: &mut [u32],
) -> Vec<u8> {
    if matches!(metric, LodMetric::Full) {
        return vec![0; list.len()];
    }
    let pick = |i: u32| {
        let instance = order[i as usize];
        models
            .get(instance.model.0 as usize)
            // La chair retrouve ses sommets par leur numéro : modèle complet.
            .filter(|m| {
                instance.flesh.is_none_or(|f| f.count == 0)
                    || m.skeleton.as_ref().is_none_or(|s| s.body.is_none())
            })
            .map_or(0, |m| {
                let solid = !key_transparent(keys[i as usize]);
                metric.pick(m, (&instance.transform, &spheres[i as usize]), solid)
            })
    };
    let mut lods: Vec<u8> = list.iter().map(|&i| pick(i)).collect();
    if lods.iter().all(|&l| l == 0) {
        return lods;
    }
    let mut start = 0;
    let mut pairs: Vec<(u8, u32)> = Vec::new();
    while start < list.len() {
        let key = keys[list[start] as usize];
        let mut end = start + 1;
        while end < list.len() && keys[list[end] as usize] == key {
            end += 1;
        }
        if lods[start..end].iter().any(|&l| l != lods[start]) {
            pairs.clear();
            pairs.extend(
                lods[start..end]
                    .iter()
                    .copied()
                    .zip(list[start..end].iter().copied()),
            );
            pairs.sort_by_key(|&(l, _)| l);
            for (k, (l, i)) in pairs.iter().enumerate() {
                lods[start + k] = *l;
                list[start + k] = *i;
            }
        }
        start = end;
    }
    lods
}

#[cfg(test)]
mod tests {
    use super::group_by_key;

    #[test]
    fn grouping_matches_a_stable_sort() {
        // Clés comme celles du rendu : transparence, shader, contour et rang du modèle.
        let key = |i: usize| {
            let r = (i as u128).wrapping_mul(0x9E37_79B9) >> 7;
            ((r % 2) << 98) | ((r % 5) << 65) | ((r % 700) << 32)
        };
        for n in [0, 1, 40, 20_000] {
            let mut expected: Vec<u32> = (0..n as u32).collect();
            expected.sort_by_key(|&i| key(i as usize));
            // Restes d'une image précédente plus grande.
            let (mut sorted, mut keys) = (vec![7; 30_000], vec![9; 30_000]);
            group_by_key(n, key, &mut sorted, &mut keys);
            assert_eq!(sorted, expected);
            let wanted: Vec<u128> = expected.iter().map(|&i| key(i as usize) >> 32).collect();
            assert_eq!(keys, wanted);
        }
    }
}
