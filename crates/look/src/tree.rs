//! Un arbre de `se_tree` en modèle du moteur de rendu (phase 178).

use glam::{Mat4, Quat, Vec3};
use se_render::{
    AlphaMode, DetailVertex, ImageData, LodLevel, MaterialData, MaterialMaps, MeshData, ModelData,
    NodeData, RenderError, Skeleton, SkinData, SkinVertex, TextureMap, Vertex3d,
};
use se_tree::{Detail, Part, Picture, STEPS, Shape, TreeMesh};

/// Teinte la plus vive d'un sommet : au-dessus de 1, elle perdrait sa nuance ; la matière porte
/// donc le surplus, le même à tous les niveaux de détail.
const BRIGHTEST: f32 = 1.6;

/// Modèle de l'arbre, ou du morceau d'arbre, décrit par `shape`. `origin` : son fichier ou sa phrase, pour les messages.
///
/// # Errors
/// Recette invalide.
pub fn tree_model(shape: &Shape, detail: Detail, origin: &str) -> Result<ModelData, RenderError> {
    let growth = shape.grow().map_err(|e| RenderError::Model {
        origin: origin.to_owned(),
        message: e.to_string(),
    })?;
    let mut model = tree_mesh_model(growth.mesh(detail), origin)?;
    if detail == Detail::Near {
        model.lods = (1..=STEPS)
            .map(|step| LodLevel {
                error: growth.step_error(step),
                meshes: (growth.mesh(Detail::Step(step)).parts.into_iter())
                    .filter_map(|part| {
                        // Même matière que l'arbre complet : son image, sa découpe, ses teintes.
                        let same = |m: &MaterialData| {
                            m.name == part.name && (m.maps.alpha != AlphaMode::Plain) == part.cut
                        };
                        let material = model.materials.iter().position(same)?;
                        Some(part_mesh(part, material, model.is_skinned()))
                    })
                    .collect(),
            })
            .collect();
    }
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
        let map = |image| TextureMap {
            image,
            place: se_render::UvPlace::default(),
        };
        model.materials.push(MaterialData {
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
        });
        let material = model.materials.len() - 1;
        model.meshes.push(part_mesh(part, material, bends));
    }
    Ok(model)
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
