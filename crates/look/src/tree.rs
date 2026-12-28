//! Un arbre de `se_tree` en modèle du moteur de rendu (phase 178).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AlphaMode, DetailVertex, ImageData, LodLevel, MaterialData, MaterialMaps, MeshData, ModelData,
    NodeData, RenderError, Skeleton, SkinData, SkinVertex, TextureMap, Vertex3d,
};
use se_tree::{
    DISTANT_STEPS, Detail, EXTENSION, Part, Picture, Recipe, STEPS, Season, Shape, Sway, TreeError,
    TreeMesh,
};

/// Teinte la plus vive d'un sommet : au-dessus de 1, elle perdrait sa nuance ; la matière porte
/// donc le surplus, le même à tous les niveaux de détail.
pub(crate) const BRIGHTEST: f32 = 1.6;

/// Arbres différents d'une même famille dans une forêt, si rien n'est demandé.
pub const TREE_VARIANTS: u32 = 8;

/// Branches des arbres déjà chargés, par nom de modèle.
static SWAYS: LazyLock<Mutex<HashMap<String, Arc<[Sway]>>>> = LazyLock::new(Mutex::default);

fn remember(origin: &str, sway: Arc<[Sway]>) {
    let mut known = SWAYS.lock().unwrap_or_else(PoisonError::into_inner);
    if sway.len() > 1 {
        known.insert(origin.to_owned(), sway);
    } else {
        known.remove(origin);
    }
}

/// Branches qui bougent d'un arbre déjà chargé, par le nom ou le chemin de son modèle.
#[must_use]
pub fn tree_sway(origin: &str) -> Option<Arc<[Sway]>> {
    let known = SWAYS.lock().unwrap_or_else(PoisonError::into_inner);
    known.get(origin).cloned()
}

/// `true` si `path` désigne un arbre : un fichier `.setree` ou un nom `@pousse:…`.
#[must_use]
pub fn is_tree(path: &str) -> bool {
    path.starts_with(se_tree::MODEL_PREFIX)
        || Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

pub(crate) fn wrong(origin: &str, error: &TreeError) -> RenderError {
    RenderError::Model {
        origin: origin.to_owned(),
        message: error.to_string(),
    }
}

/// Arbre désigné par `path`, sans le dessiner ; `text` : contenu du fichier `.setree`, que l'on ne
/// lit que s'il en faut un. `None` si `path` n'est pas un arbre.
///
/// # Errors
/// Fichier absent ou arbre invalide.
pub fn tree_shape(
    path: &str,
    text: impl FnOnce() -> std::io::Result<String>,
) -> Option<Result<Shape, RenderError>> {
    if let Some(named) = Shape::from_model(path) {
        return Some(named.map_err(|e| wrong(path, &e)));
    }
    if !is_tree(path) {
        return None;
    }
    let read = text().map_err(|e| TreeError::Unreadable(e.to_string()));
    let recipe = read.and_then(|t| Recipe::from_json(&t));
    Some(recipe.map(Shape::from).map_err(|e| wrong(path, &e)))
}

/// Où un champ d'arbres hauts de `height` mètres passe à sa version simplifiée, à son image de
/// loin, puis commence à s'éclaircir (m). Un arbre qui a poussé porte bien plus de triangles qu'un modèle simple, et son
/// image de loin est assez fine pour prendre la suite dès cinq fois sa hauteur.
#[must_use]
pub fn tree_distances(height: f32) -> (f32, f32, f32) {
    let picture = (height * 5.0).max(20.0);
    (height * 1.6, picture, picture * 5.3)
}

/// Les `count` arbres légers d'une même famille, pour en semer des milliers. `living` : garde les
/// fleurs et les fruits que la saison de la plantation montre ou cache ; sinon, seulement ceux de
/// la saison de l'arbre.
///
/// # Errors
/// Recette invalide.
pub fn tree_family(shape: &Shape, count: u32, living: bool) -> Result<Vec<ModelData>, RenderError> {
    let kin: Vec<Shape> = (0..count.max(1))
        .map(|n| Shape {
            recipe: shape.recipe.variant(n),
            piece: shape.piece,
        })
        .collect();
    se_core::par_map(&kin, 1, |_, one| {
        let mut model = tree_model(one, Detail::Stand, &one.model())?;
        if !living {
            let season = one.recipe.season;
            let kept = |m: &MeshData| match m.name.as_str() {
                "fleurs" => season == Season::Spring,
                "fruits" => matches!(season, Season::Summer | Season::Autumn),
                _ => true,
            };
            model.meshes.retain(kept);
            for level in &mut model.lods {
                level.meshes.retain(kept);
            }
        }
        Ok(model)
    })
    .into_iter()
    .collect()
}

/// Modèle de l'arbre, ou du morceau d'arbre, décrit par `shape`. `origin` : son fichier ou sa phrase, pour les messages.
///
/// # Errors
/// Recette invalide.
pub fn tree_model(shape: &Shape, detail: Detail, origin: &str) -> Result<ModelData, RenderError> {
    let growth = shape.grow().map_err(|e| wrong(origin, &e))?;
    let mesh = growth.mesh(detail);
    let sway: Arc<[Sway]> = mesh.sway.clone().into();
    let mut model = tree_mesh_model(mesh, origin)?;
    let far = |level: Detail, least: f32| (level, (growth.height * level.far_error()).max(least));
    let levels: Vec<(Detail, f32)> = match detail {
        // Tout au loin, une feuille découpée tient dans moins d'un pixel et disparaîtrait : des
        // touffes pleines prennent la suite.
        Detail::Near => {
            let last = growth.step_error(STEPS);
            (1..=STEPS)
                .map(|step| (Detail::Step(step), growth.step_error(step)))
                .chain([
                    (Detail::Mass, (growth.height * 0.012).max(last * 1.5)),
                    far(Detail::MassFar, last * 2.5),
                ])
                .chain(
                    (1..=DISTANT_STEPS)
                        .map(|n| far(Detail::Distant(n), last * (2.5 + 0.1 * f32::from(n)))),
                )
                .collect()
        }
        Detail::Stand => vec![far(Detail::StandFar, 0.0)],
        Detail::Mass => std::iter::once(Detail::MassFar)
            .chain((1..=DISTANT_STEPS).map(Detail::Distant))
            .map(|level| far(level, 0.0))
            .collect(),
        _ => Vec::new(),
    };
    let bends = model.is_skinned();
    for (level, error) in levels {
        let mut meshes = Vec::new();
        for part in growth.mesh(level).parts {
            // Même matière que l'arbre complet : son image, sa découpe, ses teintes. Une touffe n'a
            // pas d'image, sa couleur est dans ses sommets.
            let plain =
                level != detail && detail == Detail::Near && !matches!(level, Detail::Step(_));
            let same = |m: &MaterialData| {
                m.name == part.name
                    && (m.maps.alpha != AlphaMode::Plain) == part.cut
                    && (!plain || m.base_color_texture.is_none())
            };
            let material = model.materials.iter().position(same).unwrap_or_else(|| {
                model.materials.push(material_of(&part, [None; 3]));
                model.materials.len() - 1
            });
            meshes.push(part_mesh(part, material, bends));
        }
        model.lods.push(LodLevel { error, meshes });
    }
    remember(origin, sway);
    Ok(model)
}

/// Modèle d'un maillage d'arbre déjà calculé.
///
/// # Errors
/// Image de taille invalide.
pub fn tree_mesh_model(mesh: TreeMesh, origin: &str) -> Result<ModelData, RenderError> {
    let bends = mesh.sway.len() > 1;
    let mut model = ModelData {
        origin: origin.to_owned(),
        meshes: Vec::new(),
        materials: Vec::new(),
        images: Vec::new(),
        skeleton: Skeleton::default(),
        notes: Vec::new(),
        lods: Vec::new(),
    };
    if bends {
        let pivot = |i: u32| mesh.sway[i as usize].pivot;
        for (i, joint) in mesh.sway.iter().enumerate() {
            model.skeleton.nodes.push(NodeData {
                name: format!("branche {i}"),
                parent: joint.parent.map(|p| p as usize),
                translation: joint.pivot - joint.parent.map_or(Vec3::ZERO, pivot),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            });
        }
        model.skeleton.skins.push(SkinData {
            joints: (0..mesh.sway.len()).collect(),
            inverse_bind: mesh
                .sway
                .iter()
                .map(|j| Mat4::from_translation(-j.pivot))
                .collect(),
        });
    }
    for mut part in mesh.parts {
        let mut image = |picture: Option<Picture>| -> Result<Option<usize>, RenderError> {
            let Some(p) = picture else { return Ok(None) };
            model
                .images
                .push(ImageData::from_rgba(p.width, p.height, p.rgba)?);
            Ok(Some(model.images.len() - 1))
        };
        let [color, normal, surface] = std::mem::take(&mut part.pictures);
        let (color, normal, surface) = (image(color)?, image(normal)?, image(surface)?);
        model
            .materials
            .push(material_of(&part, [color, normal, surface]));
        let material = model.materials.len() - 1;
        model.meshes.push(part_mesh(part, material, bends));
    }
    Ok(model)
}

/// Matière d'une partie, avec ses images : couleur, relief, surface.
fn material_of(part: &Part, [color, normal, surface]: [Option<usize>; 3]) -> MaterialData {
    let map = |image| TextureMap {
        image,
        place: se_render::UvPlace::default(),
    };
    MaterialData {
        name: part.name.to_owned(),
        base_color: [
            part.color[0] * BRIGHTEST,
            part.color[1] * BRIGHTEST,
            part.color[2] * BRIGHTEST,
            1.0,
        ],
        base_color_texture: color,
        metallic: 0.0,
        roughness: if surface.is_some() {
            1.0
        } else {
            part.roughness
        },
        emissive: [0.0; 3],
        maps: MaterialMaps {
            normal: normal.map(map),
            surface: surface.map(map),
            has_roughness: surface.is_some(),
            occlusion: if surface.is_some() { 1.0 } else { 0.0 },
            alpha: if part.cut {
                AlphaMode::Cut(0.45)
            } else {
                AlphaMode::Plain
            },
            leaf: part.thin,
            ..MaterialMaps::default()
        },
    }
}

/// Une matière et ses triangles, pour le moteur de rendu.
fn part_mesh(part: Part, material: usize, bends: bool) -> MeshData {
    MeshData {
        name: part.name.to_owned(),
        vertices: (part.vertices.iter())
            .map(|v| Vertex3d {
                position: v.at.to_array(),
                normal: v.normal.to_array(),
                uv: v.uv.to_array(),
            })
            .collect(),
        indices: part.indices,
        material,
        skin: if bends {
            (part.vertices.iter())
                .map(|v| SkinVertex {
                    joints: [v.joint, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                })
                .collect()
        } else {
            Vec::new()
        },
        morph_targets: Vec::new(),
        detail: (part.vertices.iter())
            .map(|v| {
                let [r, g, b] = v.tint.map(|c| c / BRIGHTEST);
                DetailVertex::new(v.tangent, 1.0, [r, g, b, 1.0], [0.0; 2])
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Une forêt se dessine par milliers : chaque arbre reste léger, encore plus au loin, et
    /// garde sa hauteur en changeant de niveau.
    #[test]
    fn forest_trees_stay_light_and_keep_their_height() {
        let triangles =
            |meshes: &[MeshData]| meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
        let top = |meshes: &[MeshData]| {
            (meshes.iter().flat_map(|m| &m.vertices)).fold(0.0f32, |t, v| t.max(v.position[1]))
        };
        for phrase in ["un vieux sapin", "un chêne", "un pommier", "un palmier"] {
            let shape = Shape::from(Recipe::from_phrase(phrase, Some(3)).unwrap());
            for tree in tree_family(&shape, 2, false).unwrap() {
                let far = &tree.lods.first().unwrap().meshes;
                let (near_cost, far_cost) = (triangles(&tree.meshes), triangles(far));
                assert!(near_cost < 32_000, "{phrase} : {near_cost} triangles");
                assert!(far_cost < 7_500, "{phrase} : {far_cost} triangles au loin");
                let (high, low) = (top(&tree.meshes), top(far));
                assert!(
                    (high - low).abs() < high * 0.08,
                    "{phrase} : {high} m puis {low} m"
                );
            }
        }
        let (simple, picture, thinner) = tree_distances(20.0);
        assert!(simple < picture && picture < thinner);
    }
}
