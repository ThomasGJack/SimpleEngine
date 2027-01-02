//! Présence en mémoire vidéo : besoins des modèles, chargement et déchargement.

use std::sync::OnceLock;

use super::*;

/// Marge sur la finesse demandée aux textures.
const EDGE: f32 = 1.5;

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
                    for (image, smaller) in source.data.images.iter().zip(&source.pyramids) {
                        if counted.insert(image.key()) {
                            ram += image.ram_bytes();
                            // Compressées, elles partagent les données de l'image.
                            if let Some(p) = smaller.get().filter(|_| !image.is_light()) {
                                ram += p.iter().map(ImageData::ram_bytes).sum::<u64>();
                            }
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
        let source = self.streaming_on.then(|| {
            let mut data = model.clone();
            for image in &mut data.images {
                *image = image.light();
            }
            ModelSource {
                fineness: Fineness::of(model),
                pyramids: data.images.iter().map(|_| OnceLock::new()).collect(),
                owned: (data.images.iter())
                    .map(|i| self.shared_images.count(i))
                    .collect(),
                data,
            }
        });
        let density = source.as_ref().map_or(0.0, |s| s.fineness.density);
        let tex = match &source {
            Some(src) => src.texture_bytes(features),
            None => vec![self.own_image_bytes(features, model)],
        };
        let pinned = source.is_none();
        self.residency
            .add((mesh_bytes(model), tex, density), pinned, resident);
        self.sources.push(source);
    }

    /// Octets des images que `model` est le premier à porter.
    fn own_image_bytes(&self, features: wgpu::Features, model: &ModelData) -> u64 {
        let images = (model.images.iter().enumerate()).filter(|(_, i)| self.shared_images.count(i));
        image_bytes(images, &MapUses::new(model), features)
    }

    /// Phase 94 : suit un modèle toujours résident (HLOD), sans copie CPU. `dressed` : ses matières
    /// sont celles d'un autre modèle, déjà comptées.
    pub(super) fn track_pinned(
        &mut self,
        features: wgpu::Features,
        model: &ModelData,
        dressed: bool,
    ) {
        let tex = if dressed {
            vec![0]
        } else {
            vec![self.own_image_bytes(features, model)]
        };
        self.residency
            .add((mesh_bytes(model), tex, 0.0), true, true);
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
        let models = &self.models;
        // Bords de l'image, réglage d'échelle et lissage demandent un peu plus que le centre.
        let sharp = focal * EDGE;
        let per_meter = |instance: &ModelInstance, s: &Sphere| {
            let m = &instance.transform;
            let mut d = s.center.distance(eye) - s.radius;
            // Un décor long a une grande sphère : sa boîte dit mieux s'il est proche.
            if d < s.radius
                && let Some(model) = models.get(instance.model.0 as usize)
                && model.skeleton.is_none()
            {
                let (lo, hi) = world_box(m, model.bounds);
                d = d.max(eye.clamp(lo, hi).distance(eye));
            }
            let scale = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate().length());
            sharp * scale.into_iter().fold(0.0, f32::max) / d.max(0.05)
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
                    per_meter: per_meter(instance, sphere),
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
                            per_meter: per_meter(instance, sphere),
                        },
                    );
                }
            }
        }
    }

    /// Remplace les images de quelques modèles par leur version compressée, arrivée pendant le jeu
    /// ([`crate::images`]) : quatre fois moins de mémoire, sans attendre le prochain lancement.
    fn lighten_models(&mut self, gpu: &GpuContext) {
        /// Modèles échangés par image : un envoi de textures reste court.
        const AT_ONCE: usize = 1;
        let count = crate::images::lightened();
        if count == self.lightened {
            return;
        }
        let features = gpu.device.features();
        let mut left = AT_ONCE;
        for i in 0..self.sources.len() {
            let Some(source) = self.sources.get_mut(i).and_then(Option::as_mut) else {
                continue;
            };
            if !source.data.images.iter().any(ImageData::can_lighten) {
                continue;
            }
            if left == 0 {
                return;
            }
            left -= 1;
            for (image, smaller) in source.data.images.iter_mut().zip(&mut source.pyramids) {
                if image.can_lighten() {
                    *image = image.light();
                    *smaller = OnceLock::new();
                }
            }
            let model = i as u32;
            self.residency.resize(model, source.texture_bytes(features));
            let Some(level) = self.residency.resident(model) else {
                continue;
            };
            if let Err(e) = self.apply_residency(gpu, ResidencyAction::Load { model, level }) {
                eprintln!("[rendu] image compressée non envoyée : {e}");
            }
        }
        self.lightened = count;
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
        self.lighten_models(gpu);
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
                    .filter_map(|i| source.image(i, level, &self.shared_images))
                    .collect();
                let (textures, materials) = self.upload_materials(
                    gpu,
                    &source.data,
                    &images,
                    // Images réduites déjà calculées sous ce niveau.
                    |i| {
                        // Sans niveau réduit, les images suivantes se calculent à l'envoi.
                        (source.pyramids.get(i).and_then(OnceLock::get))
                            .and_then(|p| p.get(source.fineness.level(i, level) as usize..))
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
