//! Habille un modèle d'images de matière (phase 172, Patine) : couleur, relief, occlusion,
//! rugosité, métal et lumière, posées à leur taille réelle ou selon les coordonnées du modèle.

use std::collections::HashMap;

use glam::Vec3;

use super::maps::{AlphaMode, ExtraAttributes, MaterialMaps, TextureMap, UvPlace};
use super::model::{MaterialData, MeshData, ModelData};
use crate::ImageData;

/// Images d'une matière.
#[derive(Debug, Clone)]
pub struct SurfaceImages {
    /// Couleur.
    pub color: ImageData,
    /// Relief, vert vers le haut.
    pub normal: Option<ImageData>,
    /// Occlusion (rouge), rugosité (vert), métal (bleu).
    pub surface: Option<ImageData>,
    /// Lumière émise.
    pub emission: Option<ImageData>,
    /// Force de la lumière émise.
    pub emission_strength: f32,
    /// Force du relief.
    pub normal_strength: f32,
    /// L'alpha de la couleur rend transparent.
    pub transparent: bool,
    /// Vrai creux, en part du côté de l'image : l'alpha de `surface` donne la hauteur (0 : aucun).
    pub relief: f32,
}

/// Façon de poser les images.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SurfacePlacement {
    /// Face par face : une image couvre `meters` mètres d'un objet agrandi de `scale`.
    Meters {
        /// Côté réel de l'image.
        meters: f32,
        /// Échelle de l'objet.
        scale: Vec3,
    },
    /// Coordonnées de texture du modèle.
    Model,
}

impl ModelData {
    /// Remplace les matériaux du modèle par une matière à images. `part` : nom du seul matériau à
    /// remplacer ; vide, tous.
    ///
    /// # Errors
    /// Aucun matériau de ce nom ; le message donne ceux du modèle.
    pub fn dress(
        &mut self,
        look: &SurfaceImages,
        placement: SurfacePlacement,
        part: &str,
    ) -> Result<(), String> {
        let chosen: Vec<bool> = (self.materials.iter())
            .map(|m| part.is_empty() || m.name == part)
            .collect();
        if !chosen.contains(&true) {
            let names: Vec<&str> = self.materials.iter().map(|m| m.name.as_str()).collect();
            return Err(format!(
                "matériau « {part} » introuvable dans « {} » ; matériaux : {}",
                self.origin,
                names.join(", ")
            ));
        }
        if part.is_empty() {
            self.images.clear();
        }
        let mut add = |image: &ImageData| {
            self.images.push(image.clone());
            self.images.len() - 1
        };
        let map = |image| TextureMap {
            image,
            place: UvPlace::default(),
        };
        let color = add(&look.color);
        let normal = look.normal.as_ref().map(&mut add).map(map);
        let surface = look.surface.as_ref().map(&mut add).map(map);
        let emissive = look.emission.as_ref().map(&mut add).map(map);
        let maps = MaterialMaps {
            normal,
            normal_scale: look.normal_strength,
            surface,
            has_roughness: surface.is_some(),
            occlusion: if surface.is_some() { 1.0 } else { 0.0 },
            emissive,
            relief: look.relief,
            alpha: if look.transparent {
                AlphaMode::Blend
            } else {
                AlphaMode::Plain
            },
            ..MaterialMaps::default()
        };
        for (material, _) in self.materials.iter_mut().zip(&chosen).filter(|m| *m.1) {
            *material = MaterialData {
                name: std::mem::take(&mut material.name),
                base_color: [1.0; 4],
                base_color_texture: Some(color),
                metallic: if surface.is_some() { 1.0 } else { 0.0 },
                roughness: if surface.is_some() { 1.0 } else { 0.8 },
                emissive: [if emissive.is_some() {
                    look.emission_strength
                } else {
                    0.0
                }; 3],
                maps,
            };
        }
        for mesh in &mut self.meshes {
            if !chosen.get(mesh.material).copied().unwrap_or(false) {
                continue;
            }
            if let SurfacePlacement::Meters { meters, scale } = placement {
                mesh.lay_flat(meters.max(1e-3), scale);
            }
            mesh.build_detail(&maps, ExtraAttributes::default());
        }
        Ok(())
    }
}

impl MeshData {
    /// Coordonnées de texture en mètres, face par face selon leur axe principal. Un sommet commun
    /// à deux faces d'axes différents est dédoublé.
    fn lay_flat(&mut self, meters: f32, scale: Vec3) {
        // Une normale suit l'inverse de l'échelle.
        let facing = |n: Vec3| {
            let n = n / scale.abs().max(Vec3::splat(1e-6));
            let a = n.abs();
            // À égalité, le même axe pour tous les triangles d'une face inclinée.
            let axis = if a.y >= a.x * 0.999 && a.y >= a.z * 0.999 {
                1
            } else if a.x >= a.z * 0.999 {
                0
            } else {
                2
            };
            (axis, n[axis] < 0.0)
        };
        let count = self.vertices.len();
        let mut placed: Vec<Option<(usize, bool)>> = vec![None; count];
        let mut copies: HashMap<(u32, (usize, bool)), u32> = HashMap::new();
        let mut sources: Vec<u32> = Vec::new();
        for corners in self.indices.as_chunks_mut::<3>().0 {
            let at = |i: u32| {
                self.vertices
                    .get(i as usize)
                    .map(|v| Vec3::from(v.position))
            };
            let [Some(a), Some(b), Some(c)] = corners.map(at) else {
                continue;
            };
            let flat = (b - a).cross(c - a);
            let normals: Vec3 = corners
                .iter()
                .filter_map(|i| self.vertices.get(*i as usize))
                .map(|v| Vec3::from(v.normal))
                .sum();
            // Le sens vient des normales : l'ordre des sommets varie d'un fichier à l'autre.
            let normal = if flat.length_squared() < 1e-20 {
                normals
            } else if flat.dot(normals) < 0.0 {
                -flat
            } else {
                flat
            };
            let side = facing(normal);
            for corner in corners {
                let i = *corner as usize;
                match placed[i] {
                    None => placed[i] = Some(side),
                    Some(known) if known == side => {}
                    Some(_) => {
                        *corner = *copies.entry((*corner, side)).or_insert_with(|| {
                            sources.push(i as u32);
                            placed.push(Some(side));
                            (count + sources.len() - 1) as u32
                        });
                    }
                }
            }
        }
        fn repeat<T: Copy>(list: &mut Vec<T>, sources: &[u32], count: usize) {
            if list.len() == count {
                list.extend(
                    sources
                        .iter()
                        .map(|s| list[*s as usize])
                        .collect::<Vec<_>>(),
                );
            }
        }
        repeat(&mut self.vertices, &sources, count);
        repeat(&mut self.skin, &sources, count);
        for t in &mut self.morph_targets {
            repeat(&mut t.positions, &sources, count);
            repeat(&mut t.normals, &sources, count);
        }
        self.detail.clear();
        for (vertex, side) in self.vertices.iter_mut().zip(placed) {
            let Some((axis, back)) = side else { continue };
            let p = Vec3::from(vertex.position) * scale / meters;
            // Vu de l'extérieur, la droite de l'image est à droite et son haut en haut.
            vertex.uv = match (axis, back) {
                (0, false) => [-p.z, -p.y],
                (0, true) => [p.z, -p.y],
                (1, false) => [p.x, p.z],
                (1, true) => [p.x, -p.z],
                (_, false) => [p.x, -p.y],
                (_, true) => [-p.x, -p.y],
            };
        }
    }
}
