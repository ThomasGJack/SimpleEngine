//! Modèles 3D côté CPU : lecture des fichiers `.glb` (glTF 2.0 binaire) et formes simples.
//!
//! Repère : Y vers le haut, 1 unité = 1 mètre — le même que glTF et que l'export Blender
//! (« +Y Up » coché par défaut), donc aucune conversion n'est nécessaire.

use std::path::Path;

use glam::{Mat3, Mat4, Vec3};

use se_anim::clip_store::GlbFile;

use super::animation::{Skeleton, read_skeleton};
use super::gltf_material::{read_material, take_common_place};
use super::living::Nature;
use super::maps::{DetailVertex, ExtraAttributes, MaterialMaps};
use crate::{ImageData, RenderError};

/// Sommet d'un maillage 3D, tel qu'envoyé au GPU.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex3d {
    /// Position en mètres, dans le repère du maillage.
    pub position: [f32; 3],
    /// Normale (unitaire).
    pub normal: [f32; 3],
    /// Coordonnées de texture (0,0 = coin haut gauche de l'image, comme glTF).
    pub uv: [f32; 2],
}

/// Influence des os sur un sommet (maillages animés).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkinVertex {
    /// Indices des os dans la pose complète du modèle (toutes peaux à la suite).
    pub joints: [u32; 4],
    /// Poids (somme = 1).
    pub weights: [f32; 4],
}

/// Type MIME d'une texture KTX2 placée dans un `.glb` par le build.
pub const KTX2_MIME: &str = "image/ktx2";

/// Matériau PBR « metallic-roughness » simplifié (celui de glTF et du Principled BSDF de Blender).
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialData {
    /// Nom du matériau dans le fichier (messages, éditeur).
    pub name: String,
    /// Couleur de base RGBA linéaire, multipliée par la texture.
    pub base_color: [f32; 4],
    /// Indice dans [`ModelData::images`] de la texture de couleur, s'il y en a une.
    pub base_color_texture: Option<usize>,
    /// 0 = diélectrique (bois, plastique), 1 = métal.
    pub metallic: f32,
    /// 0 = miroir, 1 = complètement mat.
    pub roughness: f32,
    /// Émission RGB linéaire (s'ajoute à l'éclairage).
    pub emissive: [f32; 3],
    /// Relief, occlusion, rugosité, métal, émission, vernis, verre et découpe.
    pub maps: MaterialMaps,
}

impl Default for MaterialData {
    fn default() -> Self {
        Self {
            name: "défaut".to_owned(),
            base_color: [0.8, 0.8, 0.8, 1.0],
            base_color_texture: None,
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            maps: MaterialMaps::default(),
        }
    }
}

/// Maillage triangulé, déjà placé dans le repère du modèle (transformations des nœuds appliquées).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshData {
    /// Nom du nœud ou du maillage d'origine.
    pub name: String,
    /// Sommets.
    pub vertices: Vec<Vertex3d>,
    /// Triangles (3 indices par triangle).
    pub indices: Vec<u32>,
    /// Indice dans [`ModelData::materials`].
    pub material: usize,
    /// Influences des os, une par sommet ; vide si le maillage n'est pas animé.
    pub skin: Vec<SkinVertex>,
    /// Blend shapes (morph targets glTF) : décalages par sommet, appliqués sur le GPU avec un
    /// poids par instance (phase 32).
    pub morph_targets: Vec<MorphTarget>,
    /// Tangente, couleur et second jeu de coordonnées de chaque sommet ; vide si la matière
    /// n'a ni carte ni couleur de sommet.
    pub detail: Vec<DetailVertex>,
}

/// Blend shape (« shape key » de Blender, « morph target » de glTF) d'un maillage.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphTarget {
    /// Nom (ex. « sourire ») : `extras.targetNames` du maillage glTF, sinon « morph N ».
    pub name: String,
    /// Décalage de position de chaque sommet (mètres).
    pub positions: Vec<[f32; 3]>,
    /// Décalage de normale de chaque sommet (zéros si absent du fichier).
    pub normals: Vec<[f32; 3]>,
}

/// Modèle 3D complet en mémoire : maillages, matériaux, images.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelData {
    /// Origine (chemin du fichier ou nom de la forme), pour les messages.
    pub origin: String,
    /// Maillages.
    pub meshes: Vec<MeshData>,
    /// Matériaux (au moins un).
    pub materials: Vec<MaterialData>,
    /// Images référencées par les matériaux (sRGB).
    pub images: Vec<ImageData>,
    /// Squelette et animations (vide pour un modèle statique).
    pub skeleton: Skeleton,
    /// Ce que le fichier contient et que le moteur ne montre pas, une phrase par point.
    pub notes: Vec<String>,
    /// Niveaux de détail livrés avec le modèle (arbres, phase 178) ; vide : le moteur les calcule.
    pub lods: Vec<super::simplify::LodLevel>,
}

impl ModelData {
    /// Lit un fichier `.glb`.
    ///
    /// # Errors
    /// [`RenderError::Model`] : fichier absent, pas un `.glb`, données invalides,
    /// texture qui n'est pas un PNG…
    pub fn from_glb_file(path: impl AsRef<Path>) -> Result<Self, RenderError> {
        let path = path.as_ref();
        let origin = path.display().to_string();
        let bytes = std::fs::read(path).map_err(|e| RenderError::Model {
            origin: origin.clone(),
            message: format!("lecture impossible ({e})"),
        })?;
        // Phase 126 : les courbes des clips seront lues dans ce fichier au premier usage.
        Self::read_glb(&bytes, &origin, GlbFile::new(path, &bytes))
    }

    /// Lit un `.glb` en mémoire. `origin` sert aux messages d'erreur.
    ///
    /// # Errors
    /// Voir [`Self::from_glb_file`].
    pub fn from_glb_bytes(bytes: &[u8], origin: &str) -> Result<Self, RenderError> {
        Self::read_glb(bytes, origin, None)
    }

    fn read_glb(bytes: &[u8], origin: &str, file: Option<GlbFile>) -> Result<Self, RenderError> {
        let fail = |message: String| RenderError::Model {
            origin: origin.to_owned(),
            message,
        };
        let gltf = se_anim::glb::open_glb(bytes).map_err(|e| {
            fail(format!(
                "{e}. Seul le format glTF binaire (.glb) est accepté : dans Blender, \
                 Fichier > Exporter > glTF 2.0, format « glTF Binary (.glb) »"
            ))
        })?;
        let blob = gltf.blob.as_deref();
        let buffers: Vec<&[u8]> = gltf
            .buffers()
            .map(|buffer| match buffer.source() {
                gltf::buffer::Source::Bin => blob
                    .ok_or_else(|| fail("le tampon binaire interne du .glb est absent".to_owned())),
                gltf::buffer::Source::Uri(uri) => Err(fail(format!(
                    "le tampon « {uri} » est un fichier externe ; exporter en .glb \
                     (tout dans un seul fichier)"
                ))),
            })
            .collect::<Result<_, _>>()?;

        let mut images = Vec::new();
        for (index, image) in gltf.images().enumerate() {
            let data = match image.source() {
                gltf::image::Source::View { view, mime_type } => {
                    // KTX2 : textures compressées par le build (phase 134).
                    if !matches!(mime_type, "image/png" | "image/jpeg" | KTX2_MIME) {
                        return Err(fail(format!(
                            "texture n° {index} au format « {mime_type} » ; formats acceptés : \
                             PNG et JPEG (dans Blender : export glTF > Material > Images \
                             « Automatic »)"
                        )));
                    }
                    let buffer = buffers
                        .get(view.buffer().index())
                        .ok_or_else(|| fail(format!("texture n° {index} : tampon introuvable")))?;
                    let start = view.offset();
                    let end = start + view.length();
                    buffer.get(start..end).ok_or_else(|| {
                        fail(format!("texture n° {index} : données hors du tampon"))
                    })?
                }
                gltf::image::Source::Uri { uri, .. } => {
                    return Err(fail(format!(
                        "texture n° {index} externe (« {uri} ») ; exporter en .glb"
                    )));
                }
            };
            let origin = format!("{origin}, texture n° {index}");
            images.push(if data.starts_with(&crate::ktx2::KTX2_IDENTIFIER) {
                ImageData::from_ktx2_bytes(data, &origin)?
            } else {
                ImageData::from_png_bytes(data, &origin)?
            });
        }

        let mut notes = Vec::new();
        let mut materials = Vec::new();
        let json = glb_json(bytes);
        for (index, material) in gltf.materials().enumerate() {
            let mut read = read_material(&material, index, &mut images, &mut notes)?;
            read.maps.ground = json
                .as_ref()
                .map_or(0.0, |j| ground_strength(j, index, &read.name));
            read.maps.nature = json
                .as_ref()
                .and_then(|j| j.pointer(&format!("/materials/{index}/extras/se_nature")))
                .and_then(serde_json::Value::as_str)
                .map_or(Nature::None, Nature::from_name);
            read.maps.leaf = json.as_ref().map_or(0.0, |j| {
                let cut = matches!(read.maps.alpha, super::maps::AlphaMode::Cut(_));
                leaf_strength(j, index, &read.name, cut && material.double_sided())
            });
            read.maps.relief = json.as_ref().map_or(0.0, |j| relief_depth(j, index));
            if read.maps.relief > 0.0 && read.maps.hollow() == 0.0 {
                notes.push(format!(
                    "matière « {} » : « se_relief » ignoré, il demande une image de rugosité (la \
                     hauteur dans son alpha) et une matière opaque",
                    read.name
                ));
            }
            materials.push(read);
        }
        // Image, dans l'ordre du fichier, posée de la même façon partout : le maillage la suit.
        let common: Vec<_> = materials.iter_mut().map(take_common_place).collect();
        let default_material = materials.len();
        materials.push(MaterialData::default());

        let scene = gltf
            .default_scene()
            .or_else(|| gltf.scenes().next())
            .ok_or_else(|| fail("le fichier ne contient aucune scène".to_owned()))?;
        let (skeleton, _) = read_skeleton(&gltf, &scene, &buffers, file);
        let target_names = json.as_ref().map(morph_target_names).unwrap_or_default();
        let skin_offsets: Vec<u32> = skeleton
            .skins
            .iter()
            .scan(0u32, |acc, skin| {
                let start = *acc;
                *acc += skin.joints.len() as u32;
                Some(start)
            })
            .collect();
        let mut meshes = Vec::new();
        let mut stack: Vec<(gltf::Node<'_>, Mat4)> =
            scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
        while let Some((node, parent)) = stack.pop() {
            let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            if let Some(mesh) = node.mesh() {
                let name = node
                    .name()
                    .or_else(|| mesh.name())
                    .map_or_else(|| format!("maillage {}", mesh.index()), str::to_owned);
                for primitive in mesh.primitives() {
                    if primitive.mode() != gltf::mesh::Mode::Triangles {
                        continue;
                    }
                    let reader = primitive.reader(|b| buffers.get(b.index()).copied());
                    let positions: Vec<[f32; 3]> = reader
                        .read_positions()
                        .ok_or_else(|| fail(format!("« {name} » n'a pas de positions")))?
                        .collect();
                    let normals: Option<Vec<[f32; 3]>> =
                        reader.read_normals().map(Iterator::collect);
                    let uvs: Option<Vec<[f32; 2]>> =
                        reader.read_tex_coords(0).map(|tc| tc.into_f32().collect());
                    let uv1: Option<Vec<[f32; 2]>> =
                        reader.read_tex_coords(1).map(|tc| tc.into_f32().collect());
                    let colors: Option<Vec<[f32; 4]>> = reader
                        .read_colors(0)
                        .map(|c| c.into_rgba_f32().collect())
                        // Tout blanc : rien à montrer.
                        .filter(|c: &Vec<[f32; 4]>| c.iter().flatten().any(|v| *v < 0.999));
                    let material = primitive.material().index().unwrap_or(default_material);
                    let place = common.get(material).copied().flatten();
                    let indices: Vec<u32> = match reader.read_indices() {
                        Some(indices) => indices.into_u32().collect(),
                        None => (0..positions.len() as u32).collect(),
                    };
                    if let Some(bad) = indices.iter().find(|&&i| i as usize >= positions.len()) {
                        return Err(fail(format!(
                            "« {name} » : indice {bad} pour {} sommets",
                            positions.len()
                        )));
                    }
                    let mut part = MeshData {
                        name: name.clone(),
                        vertices: positions
                            .iter()
                            .enumerate()
                            .map(|(i, p)| Vertex3d {
                                position: *p,
                                normal: normals
                                    .as_ref()
                                    .and_then(|n| n.get(i).copied())
                                    .unwrap_or([0.0, 1.0, 0.0]),
                                uv: {
                                    let own = match (place, &uv1) {
                                        (Some(p), Some(uv1)) if p.set == 1 => Some(uv1),
                                        _ => uvs.as_ref(),
                                    };
                                    let uv =
                                        own.and_then(|u| u.get(i).copied()).unwrap_or([0.0, 0.0]);
                                    place.map_or(uv, |p| p.apply(uv))
                                },
                            })
                            .collect(),
                        indices,
                        material,
                        skin: Vec::new(),
                        morph_targets: Vec::new(),
                        detail: Vec::new(),
                    };
                    if normals.is_none() {
                        part.compute_flat_normals();
                    }
                    let names = target_names.get(&mesh.index());
                    for (t, (positions, normals, _)) in reader.read_morph_targets().enumerate() {
                        let count = part.vertices.len();
                        let positions: Vec<[f32; 3]> =
                            positions.map_or_else(|| vec![[0.0; 3]; count], Iterator::collect);
                        let normals: Vec<[f32; 3]> =
                            normals.map_or_else(|| vec![[0.0; 3]; count], Iterator::collect);
                        if positions.len() != count || normals.len() != count {
                            return Err(fail(format!(
                                "« {name} » : blend shape n° {t} de {} sommets pour {count}",
                                positions.len()
                            )));
                        }
                        part.morph_targets.push(MorphTarget {
                            name: names
                                .and_then(|n| n.get(t).cloned())
                                .unwrap_or_else(|| format!("morph {t}")),
                            positions,
                            normals,
                        });
                    }
                    let skin_offset = node
                        .skin()
                        .and_then(|skin| skin_offsets.get(skin.index()).copied());
                    if let (Some(offset), Some(joints), Some(weights)) =
                        (skin_offset, reader.read_joints(0), reader.read_weights(0))
                    {
                        // Maillage animé : glTF ignore la transformation de son nœud,
                        // les os placent les sommets.
                        part.skin = joints
                            .into_u16()
                            .zip(weights.into_f32())
                            .map(|(j, w)| {
                                let sum: f32 = w.iter().sum();
                                let w = if sum > 0.0 {
                                    w.map(|x| x / sum)
                                } else {
                                    [1.0, 0.0, 0.0, 0.0]
                                };
                                SkinVertex {
                                    joints: j.map(|i| u32::from(i) + offset),
                                    weights: w,
                                }
                            })
                            .collect();
                        if part.skin.len() != part.vertices.len() {
                            return Err(fail(format!(
                                "« {name} » : {} influences d'os pour {} sommets",
                                part.skin.len(),
                                part.vertices.len()
                            )));
                        }
                    }
                    let maps = materials.get(material).map(|m| m.maps).unwrap_or_default();
                    if maps.is_active() || colors.is_some() {
                        let extra = ExtraAttributes {
                            tangents: reader.read_tangents().map(Iterator::collect),
                            colors,
                            uv1,
                        };
                        part.build_detail(&maps, extra);
                    }
                    if part.skin.is_empty() {
                        part.transform(world);
                    }
                    meshes.push(part);
                }
            }
            stack.extend(node.children().map(|child| (child, world)));
        }
        if meshes.is_empty() {
            return Err(fail(
                "aucun maillage triangulé dans la scène par défaut du fichier".to_owned(),
            ));
        }
        // Ordre stable et lisible : par nom (la pile inverse l'ordre des nœuds frères).
        meshes.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self {
            origin: origin.to_owned(),
            meshes,
            materials,
            images,
            skeleton,
            notes,
            lods: Vec::new(),
        })
    }

    /// Cube de `size` mètres centré sur l'origine, d'une couleur donnée.
    #[must_use]
    pub fn cube(size: f32, color: [f32; 4]) -> Self {
        let h = size * 0.5;
        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        let faces = [
            (Vec3::X, Vec3::Y),
            (Vec3::NEG_X, Vec3::Y),
            (Vec3::Y, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::Z),
            (Vec3::Z, Vec3::Y),
            (Vec3::NEG_Z, Vec3::Y),
        ];
        for (normal, up) in faces {
            let right = up.cross(normal);
            let base = vertices.len() as u32;
            for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = (normal + right * u + up * v) * h;
                vertices.push(Vertex3d {
                    position: p.to_array(),
                    normal: normal.to_array(),
                    uv: [(u + 1.0) * 0.5, (1.0 - v) * 0.5],
                });
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Self::single("cube", vertices, indices, color)
    }

    /// Plan horizontal (normale +Y) de `size` mètres de côté, centré sur l'origine.
    #[must_use]
    pub fn plane(size: f32, color: [f32; 4]) -> Self {
        let h = size * 0.5;
        let vertices = [(-h, h), (h, h), (h, -h), (-h, -h)]
            .iter()
            .map(|&(x, z)| Vertex3d {
                position: [x, 0.0, z],
                normal: [0.0, 1.0, 0.0],
                uv: [(x / size) + 0.5, (z / size) + 0.5],
            })
            .collect();
        Self::single("plan", vertices, vec![0, 1, 2, 0, 2, 3], color)
    }

    /// Sphère de `size` mètres de diamètre centrée sur l'origine, à normales lissées.
    #[must_use]
    pub fn sphere(size: f32, color: [f32; 4]) -> Self {
        Self::globe(size, color, (48, 96))
    }

    /// Sphère découpée en `rings` anneaux de `sectors` faces.
    pub(super) fn globe(size: f32, color: [f32; 4], (rings, sectors): (u32, u32)) -> Self {
        let mut vertices = Vec::with_capacity(((rings + 1) * (sectors + 1)) as usize);
        let mut indices = Vec::with_capacity((rings * sectors * 6) as usize);
        for ring in 0..=rings {
            let v = ring as f32 / rings as f32;
            let (radius, height) = (v * std::f32::consts::PI).sin_cos();
            for sector in 0..=sectors {
                let u = sector as f32 / sectors as f32;
                let (sin, cos) = (u * std::f32::consts::TAU).sin_cos();
                let normal = Vec3::new(radius * cos, height, -radius * sin);
                vertices.push(Vertex3d {
                    position: (normal * size * 0.5).to_array(),
                    normal: normal.to_array(),
                    uv: [u, v],
                });
                if ring < rings && sector < sectors {
                    let a = ring * (sectors + 1) + sector;
                    let b = a + sectors + 1;
                    // Aux pôles, un des deux triangles est plat.
                    if ring > 0 {
                        indices.extend([a, b + 1, a + 1]);
                    }
                    if ring + 1 < rings {
                        indices.extend([a, b, b + 1]);
                    }
                }
            }
        }
        Self::single("sphère", vertices, indices, color)
    }

    pub(crate) fn single(
        name: &str,
        vertices: Vec<Vertex3d>,
        indices: Vec<u32>,
        color: [f32; 4],
    ) -> Self {
        Self {
            origin: name.to_owned(),
            meshes: vec![MeshData {
                name: name.to_owned(),
                vertices,
                indices,
                material: 0,
                skin: Vec::new(),
                morph_targets: Vec::new(),
                detail: Vec::new(),
            }],
            materials: vec![MaterialData {
                name: name.to_owned(),
                base_color: color,
                ..MaterialData::default()
            }],
            images: Vec::new(),
            skeleton: Skeleton::default(),
            notes: Vec::new(),
            lods: Vec::new(),
        }
    }

    /// `true` si au moins un maillage est déformé par des os.
    #[must_use]
    pub fn is_skinned(&self) -> bool {
        self.meshes.iter().any(|m| !m.skin.is_empty())
    }

    /// Réunit les maillages immobiles de même matière d'un petit objet : un seul dessin chacun, pour
    /// la même image. Les noms des objets réunis sont perdus. Un grand modèle ou un modèle
    /// détaillé reste tel quel : ses maillages hors champ ne sont pas dessinés.
    #[must_use]
    pub fn joined(mut self) -> Self {
        const VERTICES: usize = 8_000;
        const SIZE: f32 = 12.0;
        let vertices: usize = self.meshes.iter().map(|m| m.vertices.len()).sum();
        let small = |(low, high): (Vec3, Vec3)| (high - low).max_element() <= SIZE;
        if vertices > VERTICES || !self.bounds().is_some_and(small) {
            return self;
        }
        let mut kept: Vec<MeshData> = Vec::with_capacity(self.meshes.len());
        for mesh in std::mem::take(&mut self.meshes) {
            let still = |m: &MeshData| m.skin.is_empty() && m.morph_targets.is_empty();
            let same = |m: &&mut MeshData| {
                m.material == mesh.material
                    && still(m)
                    && still(&mesh)
                    && m.detail.is_empty() == mesh.detail.is_empty()
            };
            let Some(into) = kept.iter_mut().find(same) else {
                kept.push(mesh);
                continue;
            };
            let first = into.vertices.len() as u32;
            into.vertices.extend(mesh.vertices);
            into.detail.extend(mesh.detail);
            into.indices.extend(mesh.indices.iter().map(|i| i + first));
        }
        self.meshes = kept;
        self
    }

    /// Boîte englobante (min, max) en mètres ; `None` si le modèle n'a aucun sommet.
    #[must_use]
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.meshes
            .iter()
            .flat_map(|m| m.vertices.iter())
            .fold(None, |acc, v| {
                let p = Vec3::from(v.position);
                Some(match acc {
                    None => (p, p),
                    Some((min, max)) => (min.min(p), max.max(p)),
                })
            })
    }

    /// Le modèle remplit-il à peu près sa boîte englobante (mur, caisse, sol, maison) ? Un
    /// arbre ou une clôture, non : la fumée et les étincelles passent au travers.
    #[must_use]
    pub fn fills_its_box(&self) -> bool {
        let Some((min, max)) = self.bounds() else {
            return false;
        };
        let size = max - min;
        let thin = 0.01 * size.max_element();
        if size.min_element() <= thin {
            // Panneau plat : plein dès qu'il a deux vraies dimensions.
            return size.to_array().iter().filter(|s| **s > thin).count() == 2;
        }
        let center = (min + max) * 0.5;
        let volume: f32 = self
            .meshes
            .iter()
            .map(|m| {
                let at = |i: &u32| {
                    m.vertices
                        .get(*i as usize)
                        .map_or(Vec3::ZERO, |v| Vec3::from(v.position) - center)
                };
                m.indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|[a, b, c]| at(a).dot(at(b).cross(at(c))))
                    .sum::<f32>()
            })
            .sum();
        volume.abs() / 6.0 > 0.6 * size.element_product()
    }

    /// Noms de toutes les blend shapes du modèle (union des maillages, ordre d'apparition).
    /// C'est l'ordre des poids attendus par [`super::ModelInstance::morph_weights`].
    #[must_use]
    pub fn morph_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for target in self.meshes.iter().flat_map(|m| m.morph_targets.iter()) {
            if !names.contains(&target.name) {
                names.push(target.name.clone());
            }
        }
        names
    }

    /// Nombre total de triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.indices.len() / 3).sum()
    }
}

impl MeshData {
    /// Applique une transformation (position et normales).
    pub fn transform(&mut self, matrix: Mat4) {
        if matrix == Mat4::IDENTITY {
            return;
        }
        let normal_matrix = Mat3::from_mat4(matrix).inverse().transpose();
        let linear = Mat3::from_mat4(matrix);
        for target in &mut self.morph_targets {
            for d in &mut target.positions {
                *d = (linear * Vec3::from(*d)).to_array();
            }
            for d in &mut target.normals {
                *d = (normal_matrix * Vec3::from(*d)).to_array();
            }
        }
        self.transform_detail(matrix);
        let flips = matrix.determinant() < 0.0;
        for v in &mut self.vertices {
            v.position = matrix.transform_point3(Vec3::from(v.position)).to_array();
            v.normal = (normal_matrix * Vec3::from(v.normal))
                .normalize_or(Vec3::Y)
                .to_array();
        }
        if flips {
            // Une échelle négative retourne les triangles : on rétablit le sens anti-horaire.
            for tri in self.indices.as_chunks_mut::<3>().0 {
                tri.swap(1, 2);
            }
        }
    }

    /// Calcule des normales par face (maillages exportés sans normales).
    pub fn compute_flat_normals(&mut self) {
        let mut normals = vec![Vec3::ZERO; self.vertices.len()];
        for tri in self.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                [tri[0], tri[1], tri[2]].map(|i| Vec3::from(self.vertices[i as usize].position));
            let n = (b - a).cross(c - a);
            for &i in tri {
                normals[i as usize] += n;
            }
        }
        for (v, n) in self.vertices.iter_mut().zip(normals) {
            v.normal = n.normalize_or(Vec3::Y).to_array();
        }
    }
}

/// JSON d'un `.glb` : le crate `gltf` est compilé sans la fonction « extras ».
fn glb_json(bytes: &[u8]) -> Option<serde_json::Value> {
    let read_u32 = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    // En-tête glb (12 octets) puis premier bloc : longueur, type « JSON ».
    let (len, kind) = (read_u32(12)?, read_u32(16)?);
    if kind != 0x4E4F_534A {
        return None;
    }
    serde_json::from_slice(bytes.get(20..20 + len as usize)?).ok()
}

/// Force qui demande la roche nue (`rough_rock`) au lieu du grain d'un sol.
const BARE_ROCK: f32 = 2.0;

/// Force du grain d'un sol : `extras.se_ground` de la matière, sinon celle des sols écrits par le
/// moteur (terrain, sol et route d'une course), reconnus à leur nom.
fn ground_strength(json: &serde_json::Value, index: usize, name: &str) -> f32 {
    let asked = json
        .pointer(&format!("/materials/{index}/extras/se_ground"))
        .and_then(serde_json::Value::as_f64);
    if let Some(asked) = asked {
        return asked.clamp(0.0, 1.0) as f32;
    }
    let ours = json
        .pointer("/asset/generator")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|g| g.starts_with("SimpleEngine "));
    match name {
        "terrain" | "sol" | "bas_cote" if ours => 1.0,
        "chaussee" if ours => 0.35,
        "roche_nue" if ours => BARE_ROCK,
        _ => 0.0,
    }
}

/// Lumière qui traverse une feuille : `extras.se_leaf` de la matière, sinon 1 pour une image
/// découpée à deux faces dont le nom est celui d'un feuillage. Un grillage reste opaque.
fn leaf_strength(json: &serde_json::Value, index: usize, name: &str, thin: bool) -> f32 {
    const PLANTS: [&str; 7] = [
        "feuil", "leaf", "leaves", "foliage", "aiguille", "herbe", "grass",
    ];
    let asked = json
        .pointer(&format!("/materials/{index}/extras/se_leaf"))
        .and_then(serde_json::Value::as_f64);
    if let Some(asked) = asked {
        return asked.clamp(0.0, 1.0) as f32;
    }
    let name = name.to_lowercase();
    f32::from(u8::from(thin && PLANTS.iter().any(|p| name.contains(p))))
}

/// Creux d'une matière : `extras.se_relief`, en part du côté de l'image.
fn relief_depth(json: &serde_json::Value, index: usize) -> f32 {
    json.pointer(&format!("/materials/{index}/extras/se_relief"))
        .and_then(serde_json::Value::as_f64)
        .map_or(0.0, |v| (v as f32).clamp(0.0, MaterialMaps::DEEPEST))
}

/// Noms des blend shapes par maillage (`meshes[i].extras.targetNames`).
fn morph_target_names(value: &serde_json::Value) -> std::collections::HashMap<usize, Vec<String>> {
    let mut out = std::collections::HashMap::new();
    if let Some(meshes) = value.get("meshes").and_then(|m| m.as_array()) {
        for (i, mesh) in meshes.iter().enumerate() {
            if let Some(names) = mesh
                .pointer("/extras/targetNames")
                .and_then(|n| n.as_array())
            {
                out.insert(
                    i,
                    names
                        .iter()
                        .map(|n| n.as_str().unwrap_or_default().to_owned())
                        .collect(),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un sol écrit par le moteur a son grain, un modèle ordinaire du même nom n'en a pas ;
    /// `se_ground` décide pour n'importe quel modèle.
    #[test]
    fn only_grounds_get_a_grain() {
        let json = |generator: &str, extras: serde_json::Value| {
            serde_json::json!({
                "asset": { "generator": generator },
                "materials": [{ "name": "sol", "extras": extras }]
            })
        };
        let none = serde_json::Value::Null;
        let ours = json("SimpleEngine se_gen", none.clone());
        assert_eq!(ground_strength(&ours, 0, "sol"), 1.0);
        assert_eq!(ground_strength(&ours, 0, "poteau"), 0.0);
        assert_eq!(ground_strength(&ours, 0, "roche_nue"), BARE_ROCK);
        assert_eq!(ground_strength(&json("Blender", none), 0, "sol"), 0.0);
        let asked = json("Blender", serde_json::json!({ "se_ground": 0.6 }));
        assert_eq!(ground_strength(&asked, 0, "pelouse"), 0.6);
    }

    /// Une feuille se reconnaît à son nom et à son image découpée ; `se_leaf` décide sinon.
    #[test]
    fn only_leaves_let_light_through() {
        let json =
            |extras: serde_json::Value| serde_json::json!({ "materials": [{ "extras": extras }] });
        let none = json(serde_json::Value::Null);
        assert_eq!(leaf_strength(&none, 0, "Feuillage_clair", true), 1.0);
        assert_eq!(leaf_strength(&none, 0, "feuillage", false), 0.0);
        assert_eq!(leaf_strength(&none, 0, "grillage", true), 0.0);
        let asked = json(serde_json::json!({ "se_leaf": 0.4 }));
        assert_eq!(leaf_strength(&asked, 0, "rideau", false), 0.4);
        let off = json(serde_json::json!({ "se_leaf": 0 }));
        assert_eq!(leaf_strength(&off, 0, "feuillage", true), 0.0);
    }

    #[test]
    fn cube_has_outward_ccw_faces() {
        let cube = ModelData::cube(2.0, [1.0; 4]);
        assert_eq!(cube.triangle_count(), 12);
        let (min, max) = cube.bounds().unwrap();
        assert_eq!((min, max), (Vec3::splat(-1.0), Vec3::splat(1.0)));
        let mesh = &cube.meshes[0];
        for tri in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                [tri[0], tri[1], tri[2]].map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let face_normal = (b - a).cross(c - a).normalize();
            let center = (a + b + c) / 3.0;
            assert!(
                face_normal.dot(center) > 0.0,
                "face tournée vers l'intérieur"
            );
            assert!(
                (face_normal - Vec3::from(mesh.vertices[tri[0] as usize].normal)).length() < 1e-5
            );
        }
    }

    #[test]
    fn transform_moves_positions_and_keeps_winding_with_mirror() {
        let mut mesh = ModelData::cube(1.0, [1.0; 4]).meshes.remove(0);
        let before = mesh.indices.clone();
        mesh.transform(Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)));
        assert_ne!(mesh.indices, before);
        mesh.transform(Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0)));
        assert!(mesh.vertices.iter().all(|v| v.position[1] >= 4.5));
    }

    #[test]
    fn garbage_is_rejected_with_blender_hint() {
        let err = ModelData::from_glb_bytes(b"pas un glb", "maison.glb").unwrap_err();
        let text = err.to_string();
        assert!(
            text.contains("maison.glb") && text.contains(".glb"),
            "{text}"
        );
    }

    #[test]
    fn missing_file_names_the_path() {
        let err = ModelData::from_glb_file("introuvable/arbre.glb").unwrap_err();
        assert!(err.to_string().contains("introuvable/arbre.glb"), "{err}");
    }

    #[test]
    fn small_meshes_of_one_material_are_joined() {
        let mut model = ModelData::builtin("@cube").unwrap_or_else(|| panic!("cube"));
        let one = model.meshes[0].clone();
        let mut other = one.clone();
        other.material = 1;
        model.meshes.extend([other, one.clone()]);
        let joined = model.clone().joined();
        assert_eq!(joined.meshes.len(), 2);
        assert_eq!(joined.meshes[0].vertices.len(), 2 * one.vertices.len());
        let shift = one.vertices.len() as u32;
        assert_eq!(
            joined.meshes[0].indices[one.indices.len()],
            one.indices[0] + shift
        );
        // Un grand modèle garde ses maillages, écartés un par un hors du champ.
        model.meshes[2].vertices[0].position[0] = 50.0;
        assert_eq!(model.joined().meshes.len(), 3);
    }
}
