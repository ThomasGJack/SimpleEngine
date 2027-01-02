//! Présence en mémoire vidéo : besoins des modèles, chargement et déchargement.

use super::*;

/// Mémoire d'un modèle chargé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelMemory {
    /// Fichier, ou nom de la forme.
    pub origin: String,
    /// Octets en mémoire vive : maillages et images gardés pour les renvoyer à la carte.
    pub ram: u64,
    /// Octets en mémoire vidéo.
    pub video: u64,
}

impl Renderer3d {
    /// Mémoire de chaque modèle chargé. Une image commune compte pour le premier qui la porte.
    #[must_use]
    pub fn model_memory(&self) -> Vec<ModelMemory> {
        let mut counted = std::collections::HashSet::new();
        (self.models.iter().zip(&self.sources).enumerate())
            .map(|(i, (model, source))| {
                let mut ram = 0;
                if let Some(source) = source {
                    ram += mesh_bytes(&source.data);
                    let smaller = source.pyramids.iter().flat_map(|p| p.iter());
                    for image in source.data.images.iter().chain(smaller) {
                        if counted.insert(image.key()) {
                            ram += image.ram_bytes();
                        }
                    }
                }
                ModelMemory {
                    origin: model.origin.clone(),
                    ram,
                    video: self.residency.bytes(i as u32),
                }
            })
            .collect()
    }

    /// Phase 94 : suit un modèle juste chargé (résident au niveau 0) et garde sa copie CPU
    /// si le streaming est actif.
    pub(super) fn track_model(
        &mut self,
        features: wgpu::Features,
        model: &ModelData,
        resident: bool,
    ) {
        // Phase 172 : des images déjà comptées pour un autre modèle ne prennent rien de plus.
        let mut all_shared = !model.images.is_empty();
        let source = self.streaming_on.then(|| ModelSource {
            pyramids: (model.images.iter())
                .map(|image| {
                    let (pyramid, known) = self.shared_images.pyramid(image);
                    all_shared &= known;
                    pyramid
                })
                .collect(),
            data: model.clone(),
        });
        let side = model
            .images
            .iter()
            .map(|i| i.width().max(i.height()))
            .max()
            .unwrap_or(0);
        let tex = match &source {
            Some(src) if all_shared => vec![0; src.texture_bytes(features).len()],
            Some(src) => src.texture_bytes(features),
            None => vec![image_bytes(&model.images, &MapUses::new(model), features)],
        };
        let pinned = source.is_none();
        self.residency
            .add((mesh_bytes(model), tex, side), pinned, resident);
        self.sources.push(source);
    }

    /// Phase 94 : suit un modèle toujours résident (HLOD), sans copie CPU.
    pub(super) fn track_pinned(&mut self, features: wgpu::Features, model: &ModelData) {
        let tex = vec![image_bytes(&model.images, &MapUses::new(model), features)];
        self.residency.add((mesh_bytes(model), tex, 0), true, true);
        self.sources.push(None);
    }

    /// Phase 94 : note ce que l'image demande à chaque modèle (vus par la caméra, proches).
    pub(super) fn note_model_needs(
        &mut self,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        (order, spheres, visible): (&[&ModelInstance], &[Sphere], &[u32]),
        focal: f32,
    ) {
        let st = &settings.streaming;
        let eye = frame.camera.position;
        let pixels = |s: &Sphere| {
            let d = (s.center.distance(eye) - s.radius).max(0.05);
            focal * s.radius.max(0.0) / d
        };
        for &i in visible {
            let (Some(instance), Some(sphere)) = (order.get(i as usize), spheres.get(i as usize))
            else {
                continue;
            };
            self.residency.need(
                instance.model.0,
                ModelNeed {
                    visible: true,
                    pixels: pixels(sphere),
                },
            );
        }
        // Proches mais hors champ : gardés ou préchargés (demi-tour, approche).
        let near = st.prefetch_m;
        if near > 0.0 {
            for (instance, sphere) in order.iter().zip(spheres) {
                if sphere.radius >= 0.0 && sphere.center.distance(eye) - sphere.radius < near {
                    self.residency.need(
                        instance.model.0,
                        ModelNeed {
                            visible: false,
                            pixels: pixels(sphere),
                        },
                    );
                }
            }
        }
    }

    /// Phase 94 : planifie et applique les envois et déchargements sous le budget ;
    /// streaming coupé : tout revient. Un modèle renvoyé après le tri a plus de maillages
    /// que d'entrées indirectes (phase 93) : celles qui manquent sont sautées au dessin.
    ///
    /// Image isolée (`continuous` faux) : pas d'image suivante pour affiner, donc tout ce qui
    /// tient dans le budget est envoyé tout de suite, en pleine résolution.
    pub(super) fn apply_streaming(
        &mut self,
        gpu: &GpuContext,
        settings: &PostSettings,
        continuous: bool,
    ) {
        let st = &settings.streaming;
        let actions = if st.enabled {
            let budget = u64::from(st.budget_mb) * 1024 * 1024;
            let limits = ResidencyLimits {
                budget,
                upload_per_frame: if continuous {
                    (st.upload_mb * 1024.0 * 1024.0) as u64
                } else {
                    u64::MAX
                },
                keep_seconds: f64::from(st.keep_seconds),
            };
            let mut actions = self.residency.plan(self.clock, limits);
            if !continuous && self.residency.total_full_bytes() <= budget {
                actions = self.residency.restore_all();
            }
            actions
        } else if self.streaming_on {
            self.residency.restore_all()
        } else {
            Vec::new()
        };
        for action in actions {
            match self.apply_residency(gpu, action) {
                Ok(()) => self.residency.applied(action),
                Err(e) => eprintln!("[rendu] streaming du modèle impossible : {e}"),
            }
        }
    }

    /// Phase 94 : applique une action du planificateur sur le GPU.
    pub(super) fn apply_residency(
        &mut self,
        gpu: &GpuContext,
        action: ResidencyAction,
    ) -> Result<(), RenderError> {
        match action {
            ResidencyAction::Evict { model } => {
                if let Some(m) = self.models.get_mut(model as usize) {
                    m.meshes.clear();
                    m.materials.clear();
                    m.textures.clear();
                }
                Ok(())
            }
            ResidencyAction::Load { model, level } => {
                let Some(Some(source)) = self.sources.get(model as usize) else {
                    return Ok(());
                };
                let images: Vec<&ImageData> = (0..source.data.images.len())
                    .filter_map(|i| source.image(i, level))
                    .collect();
                let (textures, materials) = self.upload_materials(
                    gpu,
                    &source.data,
                    &images,
                    // Images réduites déjà calculées sous ce niveau.
                    |i| {
                        source
                            .pyramids
                            .get(i)
                            .and_then(|p| p.get(level as usize..))
                            .map_or_else(Vec::new, <[ImageData]>::to_vec)
                    },
                )?;
                let meshes = match self.models.get(model as usize) {
                    Some(m) if m.meshes.is_empty() => Some(self.upload_meshes(
                        gpu,
                        &source.data,
                        &m.morph_names,
                        materials.len(),
                        Vec::new(),
                    )?),
                    _ => None,
                };
                if let Some(m) = self.models.get_mut(model as usize) {
                    m.textures = textures;
                    m.materials = materials;
                    if let Some(meshes) = meshes {
                        m.meshes = meshes;
                    }
                }
                Ok(())
            }
        }
    }
}
