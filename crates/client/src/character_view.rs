//! Dessin des personnages modulaires (phase 32) : chaque pièce est un modèle à part, toutes
//! partagent **une seule palette d'os** (calculée une fois depuis le squelette du corps et
//! désignée par `ModelInstance::joints`), avec les poids de blend shapes propres à l'instance
//! (`ModelInstance::morph_weights`) : traits du personnage et visage du moment
//! ([`crate::face_view::Face`]).

use glam::{Mat4, Quat, Vec3};
use std::path::Path;

use se_character::{Catalog, Character, Figure, LipSync, PartDraw};
use se_render::{InstanceList, LivingLook, ModelId, ModelInstance, Renderer3d};

use crate::face_view::Face;

/// Images rassemblées dans un aperçu.
const PREVIEW_IMAGES: u32 = 8;

/// Un personnage en attente de sa palette d'os (rempli par `collect_3d`).
#[derive(Debug, Clone)]
pub struct CharacterSlot {
    /// Première instance (le corps) dans `Scene3d::instances`.
    pub first: usize,
    /// Nombre d'instances (pièces).
    pub count: usize,
    /// Pièces, dans l'ordre des instances.
    pub parts: Vec<PartDraw>,
    /// Clip, temps, boucle (`Animator`) ; `None` = pose de repos.
    pub clip: Option<(String, f32, bool)>,
    /// Visage du moment ; `None` : au repos, ou trop loin pour qu'on le voie.
    pub face: Option<Face>,
    /// Centres des yeux dans la tête, gauche puis droit (m).
    pub eye_centers: [Vec3; 2],
    /// Échelle de l'os « tete ».
    pub head_scale: f32,
    /// Entité du personnage (vêtements simulés).
    pub entity: Option<se_ecs::entity::Entity>,
    /// Vêtement simulé (composant `Cloth`).
    pub cloth: Option<se_character::Cloth>,
    /// Pièces souples que le vent soulève en plus (cheveux longs, jupe, cape).
    pub flowing: Vec<se_character::Cloth>,
    /// Coiffure et barbe à faire pousser (phase 193).
    pub hairdo: Option<crate::people_view::Hairdo>,
    /// Âge (ans) et réglage de la pupille (0,5 au naturel).
    pub age: f32,
    /// Voir [`Self::age`].
    pub pupil: f32,
}

/// Prépare les instances d'un personnage (une par pièce, sans palette pour l'instant).
///
/// # Errors
/// Pièce dont le modèle ne se charge pas (`load`).
pub fn push_character(
    instances: &mut InstanceList,
    catalog: &Catalog,
    character: &Character,
    transform: Mat4,
    (figure, lip): (Option<&Figure>, Option<&LipSync>),
    (looks, asset_root): (&mut Vec<LivingLook>, &Path),
    load: &mut dyn FnMut(&str) -> anyhow::Result<ModelId>,
) -> anyhow::Result<CharacterSlot> {
    let parts = character.draw_parts(catalog);
    let p = character.proportions;
    let scaled = transform * Mat4::from_scale(Vec3::new(p.largeur, p.taille, p.largeur));
    let first = instances.len();
    let look = looks.len() as u32;
    let eye_centers = catalog
        .eyes
        .as_ref()
        .map_or([crate::face_view::EYES; 2], |e| {
            let traits = parts.iter().find(|p| p.slot == "tete").map(|p| &p.morphs);
            e.at(traits.unwrap_or(&character.morphs)).map(Vec3::from)
        });
    let face = lip.map(|lip| Face::still(Some(lip), None, 0.0));
    let hairdo = crate::people_view::hairdo(&parts, character, figure, asset_root);
    let mut own = crate::people_view::look(character, figure);
    if let Some(style) = (hairdo.as_ref()).and_then(|h| h.hair.or(h.beard)) {
        own.fibers = style.crossings();
    }
    looks.push(own);
    for part in &parts {
        let model = load(&part.model)?;
        instances.push(ModelInstance {
            tint: part.tint,
            living: Some(look),
            ..ModelInstance::new(model, scaled)
        });
    }
    Ok(CharacterSlot {
        first,
        count: parts.len(),
        parts,
        clip: None,
        face,
        eye_centers,
        head_scale: p.tete,
        entity: None,
        cloth: None,
        flowing: Vec::new(),
        hairdo,
        age: figure.map_or(30.0, |f| f.age as f32),
        pupil: figure.map_or(0.5, |f| f.eyes.pupille),
    })
}

/// Calcule la palette d'os partagée et les poids de blend shapes de chaque personnage.
/// Ajoute à `palette` / `weights` et renseigne `joints` / `morph_weights` des instances.
/// `now` : instant affiché, pour les visages. Renvoie les messages d'erreur (clip inconnu…) ; le
/// personnage est alors au repos.
pub fn resolve_characters(
    renderer: &Renderer3d,
    slots: &mut [CharacterSlot],
    instances: &mut InstanceList,
    palette: &mut Vec<Mat4>,
    weights: &mut Vec<f32>,
    now: f64,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut jobs = Vec::new();
    // Tête de chaque squelette calculé : personnage et bloc de ses yeux dans la palette.
    let mut heads: Vec<(usize, Option<usize>)> = Vec::new();
    let mut shapes = crate::face_view::KnownShapes::default();
    for (rank, slot) in slots.iter_mut().enumerate() {
        let Some(body) = instances.get(slot.first).map(|i| i.model) else {
            continue;
        };
        let joints = renderer.skeleton(body).map(|skeleton| {
            let clip = slot.clip.as_ref().and_then(|(name, time, looping)| {
                match skeleton.clip_index(name) {
                    Some(i) => Some((i, *time, *looping)),
                    None => {
                        errors.push(format!(
                            "Animator : clip « {name} » inconnu ; clips : {}",
                            skeleton.clip_names().join(", ")
                        ));
                        None
                    }
                }
            });
            let start = palette.len();
            let (clip, time, looping) = clip.map_or((None, 0.0, true), |(i, t, l)| (Some(i), t, l));
            let count = skeleton.joint_count();
            palette.resize(start + count, Mat4::IDENTITY);
            jobs.push(se_anim::PoseJob {
                skeleton,
                clip,
                time,
                looping,
                start,
            });
            heads.push((rank, None));
            [start as u32, count as u32]
        });
        for (k, part) in slot.parts.iter().enumerate() {
            let Some(instance) = instances.get_mut(slot.first + k) else {
                continue;
            };
            instance.joints = joints;
            // Les yeux ont deux os de plus que le corps : ils tournent dans la tête.
            if let (Some([_, body]), Some(own)) = (joints, renderer.skeleton(instance.model))
                && own.joint_count() == body as usize + 2
                && let Some(head) = heads.last_mut()
            {
                let start = palette.len();
                palette.resize(start + own.joint_count(), Mat4::IDENTITY);
                head.1 = Some(start);
                instance.joints = Some([start as u32, own.joint_count() as u32]);
            }
            let names = renderer.morph_names(instance.model);
            if names.is_empty() {
                continue;
            }
            let start = weights.len();
            weights.extend((names.iter()).map(|n| part.morphs.get(n).copied().unwrap_or(0.0)));
            if let Some(face) = &mut slot.face {
                let row = shapes.row(instance.model.0, names, start, &weights[start..]);
                face.rows.extend(row);
            }
            instance.morph_weights = Some([start as u32, names.len() as u32]);
        }
    }
    // Poses calculées sur tous les cœurs (phase 126), puis têtes tournées et mises à l'échelle.
    se_anim::sample_poses(&jobs, palette);
    for (job, (rank, eyes)) in jobs.iter().zip(heads) {
        let slot = &slots[rank];
        let pose = slot.face.as_ref().map(|f| f.pose(now));
        let turn =
            (slot.face.as_ref().zip(pose.as_ref())).map_or(Quat::IDENTITY, |(f, p)| f.head_turn(p));
        let count = job.skeleton.joint_count();
        let head = place_head(
            job.skeleton,
            &mut palette[job.start..job.start + count],
            slot.head_scale,
            turn,
        );
        if let Some(start) = eyes {
            palette.copy_within(job.start..job.start + count, start);
            let bones = match (slot.face.as_ref().zip(pose.as_ref()), head) {
                (Some((f, p)), Some(head)) => f.eye_bones(p, &head),
                (None, Some(head)) => [head; 2],
                (_, None) => [Mat4::IDENTITY; 2],
            };
            palette[start + count..start + count + 2].copy_from_slice(&bones);
        }
        if let Some(face) = &slot.face {
            face.write(now, weights);
        }
    }
    errors
}

/// Tourne l'os « tete » de `turn` autour de sa base et l'agrandit de `scale` (proportion `tete`).
/// Rend sa matrice.
fn place_head(
    skeleton: &se_render::Skeleton,
    pose: &mut [Mat4],
    scale: f32,
    turn: Quat,
) -> Option<Mat4> {
    let mut found = None;
    let joints = skeleton
        .skins
        .iter()
        .flat_map(|s| s.joints.iter().zip(&s.inverse_bind));
    for ((joint, inverse_bind), m) in joints.zip(pose) {
        if skeleton.nodes.get(*joint).is_some_and(|n| n.name == "tete") {
            if (scale - 1.0).abs() > 1e-4 || turn != Quat::IDENTITY {
                let pivot = inverse_bind.inverse().transform_point3(Vec3::ZERO);
                *m = *m
                    * Mat4::from_translation(pivot)
                    * Mat4::from_scale_rotation_translation(Vec3::splat(scale), turn, Vec3::ZERO)
                    * Mat4::from_translation(-pivot);
            }
            found = Some(*m);
        }
    }
    found
}

/// Rendu hors écran de personnages seuls (aperçu MCP, planches, créateur sans fenêtre).
pub struct CharacterRenderer {
    renderer: Option<(u32, u32, se_render::OffscreenRenderer)>,
    models: crate::view3d::SceneModels,
    people: crate::people_view::PeopleSystem,
    asset_root: std::path::PathBuf,
    /// Couleur du fond (linéaire).
    pub clear_color: [f64; 4],
}

impl CharacterRenderer {
    /// Moteur d'aperçu pour les assets de `asset_root` (GPU créé à la première image).
    #[must_use]
    pub fn new(asset_root: impl Into<std::path::PathBuf>) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: None,
            people: crate::people_view::PeopleSystem::default(),
            models: crate::view3d::SceneModels::new(asset_root.clone()),
            asset_root,
            clear_color: [0.16, 0.18, 0.22, 1.0],
        }
    }

    /// Rend des personnages placés par `transform`, d'aspect `figure` s'il est donné, vus de face (cadrage automatique si
    /// `camera` est `None`). `pose` : clip et temps appliqués à tous.
    ///
    /// # Errors
    /// Pas de GPU, pièce introuvable.
    pub fn render(
        &mut self,
        size: (u32, u32),
        characters: &[(Character, Mat4, Option<LipSync>)],
        figure: Option<&Figure>,
        pose: Option<(&str, f32)>,
        camera: Option<se_render::Camera3d>,
    ) -> anyhow::Result<se_render::ImageData> {
        let faces: Vec<_> = characters
            .iter()
            .map(|(_, _, lip)| lip.as_ref().map(|l| Face::still(Some(l), None, 0.0)))
            .collect();
        self.render_faces(size, characters, &faces, (figure, pose, camera), 0.0)
    }

    /// Comme [`Self::render`], avec le visage de chacun à l'instant `now` (s).
    ///
    /// # Errors
    /// Pas de GPU, pièce introuvable.
    pub fn render_faces(
        &mut self,
        size: (u32, u32),
        characters: &[(Character, Mat4, Option<LipSync>)],
        faces: &[Option<Face>],
        (figure, pose, camera): (
            Option<&Figure>,
            Option<(&str, f32)>,
            Option<se_render::Camera3d>,
        ),
        now: f64,
    ) -> anyhow::Result<se_render::ImageData> {
        if self
            .renderer
            .as_ref()
            .is_none_or(|(w, h, _)| (*w, *h) != size)
        {
            let renderer = se_render::OffscreenRenderer::new(size.0, size.1)?;
            self.renderer = Some((size.0, size.1, renderer));
            self.people.gpu_lost();
            self.models = crate::view3d::SceneModels::new(self.asset_root.clone());
        }
        let Some((_, _, renderer)) = self.renderer.as_mut() else {
            anyhow::bail!("rendu hors écran indisponible");
        };
        let catalog = self.models.catalog()?.clone();
        let (mut instances, mut looks) = (InstanceList::default(), Vec::new());
        let mut slots = Vec::new();
        for (k, (character, transform, _)) in characters.iter().enumerate() {
            let models = &mut self.models;
            let mut load = |path: &str| {
                models.get_or_load(path, &mut |full: &std::path::Path| {
                    se_render::ModelData::from_glb_file(full).and_then(|m| renderer.load_model(&m))
                })
            };
            let mut slot = push_character(
                &mut instances,
                &catalog,
                character,
                *transform,
                (figure, None),
                (&mut looks, &self.asset_root),
                &mut load,
            )?;
            slot.clip = pose.map(|(clip, t)| (clip.to_owned(), t, true));
            slot.face = faces
                .get(k)
                .cloned()
                .flatten()
                .map(|f| f.placed(slot.eye_centers));
            slots.push(slot);
        }
        let (gpu, three) = renderer.gpu_and_renderer_3d()?;
        let (mut palette, mut weights) = (Vec::new(), Vec::new());
        let errors = resolve_characters(
            three,
            &mut slots,
            &mut instances,
            &mut palette,
            &mut weights,
            now,
        );
        if let Some(e) = errors.first() {
            anyhow::bail!("{e}");
        }
        let around = crate::people_view::Around {
            eye: camera.map(|c| c.position),
            origin: glam::DVec3::ZERO,
            instant: 0.0,
            wind: None,
            wait: true,
        };
        for (slot, look) in slots.iter().zip(&mut looks) {
            if let Some(face) = &slot.face {
                crate::face_view::paint(&face.pose(now), look);
            }
        }
        self.people.dress(
            (gpu, &mut *three),
            &slots,
            (&mut instances, &mut Vec::new()),
            &mut palette,
            &around,
        );
        let camera = camera.unwrap_or_else(|| {
            let aspect = size.0 as f32 / size.1.max(1) as f32;
            match characters {
                // Un seul personnage : portrait en pied, de face, légèrement de trois quarts.
                [(c, t, _)] => portrait_camera(c, *t, aspect),
                _ => {
                    let (min, max) = three
                        .scene_bounds(&instances)
                        .unwrap_or((Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.9, 0.5)));
                    se_render::Camera3d::framing(min, max, Vec3::new(0.25, 0.12, 1.0), aspect)
                }
            }
        });
        let mut frame = se_render::Frame3d {
            joint_palette: &palette,
            morph_weights: &weights,
            living: &looks,
            clear_color: self.clear_color,
            ..se_render::Frame3d::new(camera, &instances)
        };
        // Les mèches sont plus fines qu'un pixel : l'aperçu rassemble plusieurs images.
        frame.post.anti_aliasing = se_render::AntiAliasing::Taa;
        frame.continuous = true;
        for k in 1..PREVIEW_IMAGES {
            frame.time = k as f32 / 60.0;
            renderer.render_3d(&frame)?;
        }
        Ok(renderer.render_3d(&frame)?)
    }
}

/// Caméra qui cadre un personnage en pied (face vers +Z), pour une image de rapport `aspect`.
#[must_use]
pub fn portrait_camera(character: &Character, transform: Mat4, aspect: f32) -> se_render::Camera3d {
    let height = 1.95 * character.proportions.taille;
    let fov = 30f32.to_radians();
    // Demi-hauteur visible nécessaire (avec marge), en tenant compte d'une image étroite.
    let half = (height * 0.56).max(0.45 * character.proportions.largeur / aspect.max(0.1));
    let distance = half / (fov * 0.5).tan();
    let target = transform.transform_point3(Vec3::new(0.0, height * 0.5, 0.0));
    let eye =
        target + transform.transform_vector3(Vec3::new(0.28, 0.12, 1.0).normalize() * distance);
    se_render::Camera3d {
        fov_y: fov,
        near: 0.1,
        far: distance * 4.0,
        ..se_render::Camera3d::look_at(eye, target)
    }
}

/// Range dans le monde l'aperçu et les portraits des personnages, utilisés par les outils MCP
/// `character_preview`, `character_portrait` et `face_film`.
pub fn install_preview(
    world: &mut se_ecs::world::World,
    asset_root: impl Into<std::path::PathBuf>,
) {
    let asset_root = asset_root.into();
    let mut studio = crate::portrait::PortraitStudio::new(asset_root.clone());
    world.insert_non_send(se_character::CharacterPortraitist(Box::new(
        move |character, figure, ask| {
            (studio.take(character, figure, ask))
                .map_err(|e| format!("portrait impossible : {e:#}"))
        },
    )));
    let mut faces = crate::face_film::FaceStudio::new(asset_root.clone());
    world.insert_non_send(se_character::CharacterFilmer(Box::new(
        move |character, figure, ask| {
            let mut images = Vec::with_capacity(ask.instants.len());
            (faces.film(character, figure, ask, |_, image| {
                images.push(image.rgba().to_vec());
                Ok(())
            }))
            .map_err(|e| format!("film impossible : {e:#}"))?;
            Ok(images)
        },
    )));
    let mut renderer = CharacterRenderer::new(asset_root);
    world.insert_non_send(se_character::CharacterPreviewer(Box::new(
        move |character, figure, w, h| {
            renderer
                .render(
                    (w, h),
                    &[(character.clone(), Mat4::IDENTITY, None)],
                    figure,
                    None,
                    None,
                )
                .and_then(|img| Ok(img.to_png()?))
                .map_err(|e| format!("aperçu impossible : {e:#}"))
        },
    )));
}
