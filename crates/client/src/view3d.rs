//! Passage du monde ECS à une image 3D (phase 17), réglages HDR et post-traitement (phase 19),
//! lumières ponctuelles et sonde de réflexion (phase 20).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use glam::{DVec3, Vec3};
use se_core::interpolated_transform3d;
use se_ecs::archetype::ArchetypeId;
use se_ecs::change_detection::DetectChangesMut;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    Animator, Billboard, BillboardMode, ComponentRegistry, Maille, Model3d, RenderInfo,
    RenderQuality, RenderSettings, ScatterField, Transform3d,
};
use se_render::{
    AnimationPose, Camera3d, DirectionalLight, FieldId, FieldSettings, FrameStatus, GpuContext,
    GrassPatch, ImageData, InstanceList, ModelData, ModelId, ModelInstance, OffscreenRenderer,
    PointLight, PostSettings, Quality, ReflectionProbe, RenderError, Renderer3d, ScatterInstance,
    ScatterSettings, Sky, WaterSurface, WindowRenderer,
};
use se_render2d::{Facing, billboard_matrix};

use crate::view_quality::{self, ViewQuality};

/// Modèles chargés, par chemin `.glb` de la scène, et champs d'occurrences massifs.
pub struct SceneModels {
    pub(crate) asset_root: PathBuf,
    by_path: HashMap<String, ModelId>,
    missing: crate::view::Missing,
    /// Cartes du sol de l'herbe, déjà lues (`None` : illisible, l'erreur a été dite).
    grass_maps: HashMap<String, Option<Arc<se_render::GrassMap>>>,
    /// Matières Patine (phase 172).
    patines: crate::patine_view::Patines,
    /// Tenues des personnages posés os par os.
    outfits: crate::outfit_view::Outfits,
    /// Date du fichier de chaque modèle chargé : un `.glb` refait sous le même nom est relu.
    dates: crate::model_dates::ModelDates,
    /// Chemin foule (phase 33) : personnages animés, réglages `crowd.toml`.
    pub crowd: crate::crowd_view::CrowdView,
    /// Objets brisés et corps mous (phase 119).
    pub rubble: se_look::RubbleViews,
    /// Formes de collision affichées.
    pub collisions: crate::collision_view::CollisionViews,
    /// Arête du champ d'une caméra observée ([`crate::sort_view`]).
    pub(crate) field_beam: Option<ModelId>,
    /// Charge de chaque roue, sous les voitures.
    pub(crate) wheels: crate::wheel_view::WheelViews,
    /// Cordes, câbles et chaînes de l'image précédente (phase 205).
    ropes: crate::rope_view::RopeViews,
    flocks: crate::flock_view::FlockViews,
    /// Regards et paroles en cours (phase 200).
    faces: crate::face_view::Faces,
    /// Phase 209 : pièces de machine de l'image précédente.
    machines: crate::machine_view::MachineViews,
    /// Œil (depuis l'origine de l'image) imposé par une capture, à la place de la caméra de la scène.
    watched_from: Option<Vec3>,
    /// Boîtes à relever dans la prochaine image isolée, par entité (phase 186, luxmètre).
    pub(crate) boxes: BTreeMap<Entity, Option<(Vec3, Vec3)>>,
    /// Voitures : roues qui tournent, tôle pliée, pièces tombées.
    cars: crate::damage_view::CarViews,
    /// Morceaux de terrain usés par l'eau (phase 161).
    pub(crate) ground: crate::ground_view::GroundViews,
    /// Décor fixe seul, pendant le calcul de sa lumière.
    pub(crate) still: Option<crate::light_bake::StillScene>,
    /// Lumières précalculées déjà lues.
    lights: crate::light_bake::LightFiles,
    /// Catalogue des pièces de personnage (phase 32), lu à la première demande.
    catalog: Option<se_character::Catalog>,
    /// Champs `ScatterField` envoyés au moteur 3D : entité → (description, champ).
    fields: HashMap<Entity, (String, Vec<FieldId>)>,
    /// Phase 72 : modèles découpés pour Maille, par chemin.
    maille_meshes: HashMap<String, std::sync::Arc<se_render::MailleMesh>>,
    /// Phase 72 : lots Maille envoyés au moteur 3D : (modèle, seuil, logiciel) → (lot,
    /// occurrences envoyées).
    maille: HashMap<String, (se_render::MailleModelId, Vec<glam::Mat4>)>,
    /// Phase 72 : Maille indisponible sur ce GPU (prévenu une fois).
    maille_warned: bool,
    /// Shaders de matériaux (phase 23), relus à chaud.
    shaders: crate::effects3d::ShaderCache,
    /// Profils IES des lampes (phase 121), relus à chaud.
    lamps: crate::lamp_view::ProfileCache,
    /// Cartes d'usure des objets (phase 206).
    wear: crate::wear_view::WearAtlas,
    /// Résolution dynamique (phase 24) et instant de la dernière image à l'écran.
    dynamic: Option<(se_render::DynamicResolution, std::time::Instant)>,
    /// Nombre d'entités `Model3d` vues au dernier préchargement (phase 101) : on ne
    /// réexamine la scène que s'il change.
    preload_seen: Option<usize>,
    /// Modèles lus à côté du jeu ; `None` : lus au moment du dessin.
    arrivals: Option<crate::arrivals::Arrivals>,
    /// Phase 84 : modèles dessinés en plus de la scène, sans entité (mains et casque des
    /// joueurs VR, repère de téléportation) ; jamais sauvegardés avec elle.
    pub overlay: Vec<OverlayModel>,
    /// Phase 84 : entité à ne pas dessiner (son propre corps, vu depuis sa tête).
    pub hidden: Option<Entity>,
    /// Chair des personnages (phase 181).
    pub(crate) flesh: crate::flesh_view::FleshView,
    /// Modèles de l'image précédente (phase 146).
    pub(crate) kept: crate::model_cache::ModelCache,
    /// Phase 124 : entités en mouvement à l'image précédente.
    moved_before: MovingSet,
    /// Phase 113 : origine de l'image, voir [`Self::origin`].
    origin: DVec3,
    /// Point de vue imposé à cette image (éditeur, capture).
    eye: Option<DVec3>,
    /// Plan lointain qu'il faut pour voir les astres (phase 170).
    pub(crate) far: Option<f32>,
    /// Phase 159 : cartes de nuages gardées d'une image à l'autre.
    living: se_look::LivingView,
    /// Phase 194 : eau au sol montrée.
    rain: crate::rain_view::RainView,
    /// Phase 162 : plantations affichées.
    plants: crate::plants_view::PlantsView,
    /// Phase 178 : arbres qui bougent au vent.
    trees: crate::tree_view::TreeView,
    /// Phase 144 : images des écrans posés dans la scène.
    pub(crate) panels: crate::world_panels::PanelImages,
    /// Noms des pièces de mécanique (phase 183).
    pub(crate) part_labels: crate::part_labels::LabelImages,
}

/// Modèle dessiné en plus de la scène (voir [`SceneModels::overlay`]).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayModel {
    /// Chemin d'un modèle ou modèle intégré (`@cube`).
    pub model: String,
    /// Placement dans le monde.
    pub transform: glam::Mat4,
    /// Teinte RGBA.
    pub tint: [f32; 4],
}

/// Bilan d'un préchargement des modèles d'une scène (phase 101).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreloadReport {
    /// Modèles décodés puis envoyés au GPU.
    pub loaded: usize,
    /// Modèles en échec (laissés au chargement à la demande, qui donnera l'erreur détaillée).
    pub failed: usize,
    /// Temps de décodage sur les fils de travail, en millisecondes.
    pub decode_ms: f64,
    /// Temps d'envoi au GPU, en millisecondes.
    pub upload_ms: f64,
}

/// Modèle de la scène, dessiné d'un bloc : comme [`load_model_data`], ses petits maillages réunis.
pub(crate) fn load_scene_model(path: &Path) -> Result<ModelData, se_render::RenderError> {
    load_model_data(path).map(ModelData::joined)
}

/// Décode en parallèle (fils de [`se_core::par_map`]) les modèles `paths`, dans l'ordre.
/// Les textures passent par le cache des assets préparés s'il est actif.
#[must_use]
pub fn decode_models_parallel(paths: &[PathBuf]) -> Vec<Result<ModelData, se_render::RenderError>> {
    se_core::par_map(paths, 1, |_, path| load_scene_model(path))
}

/// Moteur de rendu qui accepte des champs d'occurrences (fenêtre ou hors écran).
pub trait FieldHost {
    /// Ajoute un champ.
    ///
    /// # Errors
    /// Modèle vide, erreur GPU.
    fn add_field(
        &mut self,
        model: &ModelData,
        instances: Vec<ScatterInstance>,
        settings: FieldSettings,
    ) -> Result<FieldId, RenderError>;
    /// Retire un champ.
    fn remove_field(&mut self, id: FieldId);
    /// GPU et champs massifs : pour préparer un modèle une fois et le semer dans plusieurs champs.
    ///
    /// # Errors
    /// Le moteur 3D n'a pas pu démarrer.
    fn gpu_and_massive(
        &mut self,
    ) -> Result<(&se_render::GpuContext, &mut se_render::MassiveRenderer), RenderError>;
    /// Champs massifs (phase 162) ; `None` si le moteur 3D n'a pas pu démarrer.
    fn massive(&mut self) -> Option<&mut se_render::MassiveRenderer>;
    /// Phase 73 : Maille fonctionne (les `ScatterField` à `maille: true` lui reviennent).
    fn maille_supported(&mut self) -> bool;
}

macro_rules! field_host {
    ($t:ty) => {
        impl FieldHost for $t {
            fn add_field(
                &mut self,
                model: &ModelData,
                instances: Vec<ScatterInstance>,
                settings: FieldSettings,
            ) -> Result<FieldId, RenderError> {
                <$t>::add_field(self, model, instances, settings)
            }
            fn remove_field(&mut self, id: FieldId) {
                if let Ok(three) = self.renderer_3d() {
                    three.massive_mut().remove_field(id);
                }
            }
            fn gpu_and_massive(
                &mut self,
            ) -> Result<(&se_render::GpuContext, &mut se_render::MassiveRenderer), RenderError>
            {
                let (gpu, three) = self.gpu_and_renderer_3d()?;
                Ok((gpu, three.massive_mut()))
            }
            fn massive(&mut self) -> Option<&mut se_render::MassiveRenderer> {
                self.renderer_3d().ok().map(|three| three.massive_mut())
            }
            fn maille_supported(&mut self) -> bool {
                self.renderer_3d()
                    .is_ok_and(|three| three.maille().is_supported())
            }
        }
    };
}
field_host!(WindowRenderer);
field_host!(OffscreenRenderer);

/// Phase 72 : envoie à Maille les entités `Maille` du monde, regroupées par (modèle, seuil,
/// logiciel) : un lot par groupe, une occurrence par `Transform3d`. Les `.glb` sont découpés
/// en clusters au premier usage (import automatique). Renvoie le nombre d'occurrences.
///
/// # Errors
/// Réglages invalides ([`Maille::validate`]) ou modèle introuvable.
pub fn sync_maille(
    world: &mut World,
    models: &mut SceneModels,
    gpu: &GpuContext,
    three: &mut Renderer3d,
) -> Result<usize> {
    models.wear.update(world, three);
    sync_ground(world, models, gpu, three)?;
    let origin = models.origin;
    let mut groups: std::collections::BTreeMap<String, (Maille, Vec<glam::Mat4>)> =
        std::collections::BTreeMap::new();
    let mut entities: Vec<(Entity, Maille, glam::Mat4)> = world
        .query::<(Entity, &Maille, Option<&Transform3d>)>()
        .iter(world)
        .map(|(e, m, t)| {
            (
                e,
                m.clone(),
                t.copied().unwrap_or_default().seen_from(origin).matrix(),
            )
        })
        .collect();
    entities.sort_by_key(|(e, _, _)| *e);
    let count = entities.len();
    for (entity, maille, matrix) in entities {
        maille
            .validate()
            .map_err(|e| anyhow::anyhow!("entité {entity} : {e}"))?;
        let key = format!("{}|{}|{}", maille.model, maille.threshold, maille.software);
        groups
            .entry(key)
            .or_insert_with(|| (maille, Vec::new()))
            .1
            .push(matrix);
    }
    // Phase 73 : forêts `ScatterField { maille: true }` → un lot Maille par champ (arbres en
    // vraie géométrie, volume au loin, vent, ombres).
    let forests: Vec<(Entity, ScatterField, DVec3)> = if three.maille().is_supported() {
        let mut v: Vec<_> = world
            .query::<(Entity, &ScatterField, Option<&Transform3d>)>()
            .iter(world)
            .filter(|(_, f, _)| f.maille)
            .map(|(e, f, t)| (e, f.clone(), t.map_or(DVec3::ZERO, Transform3d::position)))
            .collect();
        v.sort_by_key(|(e, _, _)| *e);
        v
    } else {
        Vec::new()
    };
    let mut forest_keys = std::collections::HashSet::new();
    for (entity, field, center) in forests {
        field
            .validate()
            .map_err(|e| anyhow::anyhow!("entité {entity} : {e}"))?;
        let key = format!(
            "forêt {entity} {}@{center}/{origin}",
            serde_json::to_string(&field).unwrap_or_default()
        );
        forest_keys.insert(key.clone());
        if models.maille.contains_key(&key) {
            continue;
        }
        let mesh_key = format!("{}#volume", field.model);
        let mesh = match models.maille_meshes.get(&mesh_key) {
            Some(mesh) => mesh.clone(),
            None => {
                let path = if field.model.starts_with('@') {
                    PathBuf::from(&field.model)
                } else {
                    se_core::asset_path(&models.asset_root, &field.model)
                };
                let data = load_model_data(&path).with_context(|| {
                    format!(
                        "ScatterField (Maille) de l'entité {entity} : modèle « {} »",
                        field.model
                    )
                })?;
                let mesh = std::sync::Arc::new(
                    se_render::MailleMesh::from_lod_mesh_with_volume(
                        &se_render::LodMesh::from_model(&data),
                        &data.origin,
                    )
                    .with_context(|| format!("modèle « {} » sans triangle", field.model))?,
                );
                models.maille_meshes.insert(mesh_key, mesh.clone());
                mesh
            }
        };
        let instances: Vec<se_render::MailleInstance> = ScatterSettings {
            count: field.count as usize,
            center: (center - origin).as_vec3(),
            area: glam::Vec2::from(field.area),
            seed: field.seed,
            scale: (field.scale[0], field.scale[1]),
        }
        .generate()
        .iter()
        .map(|i| se_render::MailleInstance::new(i.position, i.yaw, i.scale))
        .collect();
        let height = (mesh.bounds.0.y + mesh.bounds.1).max(0.5);
        let settings = se_render::MailleSettings {
            max_distance: forest_maille_distance(&field),
            // Feuillage : 2 px d'erreur ne se voient pas et divisent le coût.
            threshold: 2.0,
            visible_capacity: 1 << 21,
            wind: 0.04,
            wind_height: height,
            volume_radius: 4.0,
            // Feuilles en cartes : visibles des deux côtés.
            double_sided: true,
            ..se_render::MailleSettings::default()
        };
        let id = three
            .maille_mut()
            .add_model(gpu, mesh, instances, settings)?;
        models.maille.insert(key, (id, Vec::new()));
    }
    let gone: Vec<String> = models
        .maille
        .keys()
        .filter(|k| !groups.contains_key(*k) && !forest_keys.contains(*k))
        .cloned()
        .collect();
    for key in gone {
        if let Some((id, _)) = models.maille.remove(&key) {
            three.maille_mut().remove_model(id);
        }
    }
    if groups.is_empty() {
        return Ok(count);
    }
    if !three.maille().is_supported() {
        if !models.maille_warned {
            eprintln!(
                "[rendu] Maille indisponible sur ce GPU (tampons de stockage insuffisants) : \
                 {count} entité(s) Maille non dessinée(s) ; utilisez Model3d à la place"
            );
            models.maille_warned = true;
        }
        return Ok(0);
    }
    for (key, (maille, matrices)) in groups {
        let instances: Vec<se_render::MailleInstance> = matrices
            .iter()
            .map(|m| se_render::MailleInstance { transform: *m })
            .collect();
        if let Some((id, sent)) = models.maille.get_mut(&key) {
            if *sent != matrices {
                three.maille_mut().set_instances(gpu, *id, instances)?;
                *sent = matrices;
            }
            continue;
        }
        let mesh = match models.maille_meshes.get(&maille.model) {
            Some(mesh) => mesh.clone(),
            None => {
                let path = if maille.model.starts_with('@') {
                    PathBuf::from(&maille.model)
                } else {
                    se_core::asset_path(&models.asset_root, &maille.model)
                };
                let data = load_model_data(&path).with_context(|| {
                    format!(
                        "Maille : modèle « {} » (dossier d'assets : « {} »)",
                        maille.model,
                        models.asset_root.display()
                    )
                })?;
                let mesh = std::sync::Arc::new(se_render::MailleMesh::build(&data).with_context(
                    || format!("Maille : modèle « {} » sans triangle", maille.model),
                )?);
                models
                    .maille_meshes
                    .insert(maille.model.clone(), mesh.clone());
                mesh
            }
        };
        let settings = se_render::MailleSettings {
            threshold: maille.threshold,
            software_radius: if maille.software { 10.0 } else { 0.0 },
            ..se_render::MailleSettings::default()
        };
        let id = three
            .maille_mut()
            .add_model(gpu, mesh, instances, settings)?;
        models.maille.insert(key, (id, matrices));
    }
    Ok(count)
}

/// Phase 73 : distance (mètres) jusqu'à laquelle une forêt `maille: true` est en vraie
/// géométrie ; au-delà, imposteurs de la phase 21. `impostor_distance` du champ, sinon 60 m.
#[must_use]
pub fn forest_maille_distance(field: &ScatterField) -> f32 {
    field.impostor_distance.unwrap_or(60.0)
}

/// Modèles d'un champ : un seul, ou les arbres différents d'une même famille (phase 178).
fn field_models(path: &Path, variants: u32) -> Result<Vec<ModelData>, RenderError> {
    let text = path.to_string_lossy();
    match se_look::tree_shape(&text, || std::fs::read_to_string(path)) {
        Some(shape) => {
            let count = if variants == 0 {
                se_look::TREE_VARIANTS
            } else {
                variants
            };
            se_look::tree_family(&shape?, count, false)
        }
        None => Ok(vec![load_model_data(path)?]),
    }
}

/// Répartit des occurrences entre `count` modèles, sans motif visible.
fn share_out(instances: Vec<ScatterInstance>, count: usize) -> Vec<Vec<ScatterInstance>> {
    if count <= 1 {
        return vec![instances];
    }
    let mut out = vec![Vec::with_capacity(instances.len() / count + 1); count];
    for (i, instance) in instances.into_iter().enumerate() {
        out[se_tree::pick(i as u64, count)].push(instance);
    }
    out
}

/// Envoie au moteur 3D les `ScatterField` du monde : ajout des nouveaux, remplacement des
/// modifiés (graine, nombre, position…), retrait des disparus. Renvoie le nombre de champs.
///
/// # Errors
/// Champ invalide (message de [`ScatterField::validate`]) ou modèle introuvable.
pub fn sync_fields(
    world: &mut World,
    models: &mut SceneModels,
    host: &mut impl FieldHost,
) -> Result<usize> {
    // Phase 73 : les champs `maille: true` sont hybrides quand le GPU le permet : Maille
    // (`sync_maille`) en deçà de `forest_maille_distance`, imposteurs d'ici au-delà ; sinon
    // tout reste ici (LOD + imposteurs de la phase 21).
    let to_maille = host.maille_supported();
    let origin = models.origin;
    let mut current: Vec<(Entity, ScatterField, DVec3)> = world
        .query::<(Entity, &ScatterField, Option<&Transform3d>)>()
        .iter(world)
        .map(|(e, f, t)| (e, f.clone(), t.map_or(DVec3::ZERO, Transform3d::position)))
        .collect();
    current.sort_by_key(|(e, _, _)| *e);
    let alive: std::collections::HashSet<Entity> = current.iter().map(|(e, _, _)| *e).collect();
    let gone: Vec<Entity> = models
        .fields
        .keys()
        .filter(|e| !alive.contains(e))
        .copied()
        .collect();
    for entity in gone {
        for id in models.fields.remove(&entity).map_or(Vec::new(), |f| f.1) {
            host.remove_field(id);
        }
    }
    for (entity, field, center) in current {
        let key = format!(
            "{}@{center}{}",
            serde_json::to_string(&field).unwrap_or_default(),
            if field.maille && to_maille {
                "+maille"
            } else {
                ""
            }
        );
        if models.fields.get(&entity).is_some_and(|(k, _)| *k == key) {
            continue;
        }
        for old in models.fields.remove(&entity).map_or(Vec::new(), |f| f.1) {
            host.remove_field(old);
        }
        field
            .validate()
            .map_err(|e| anyhow::anyhow!("entité {entity} : {e}"))?;
        let path = if field.model.starts_with('@') {
            PathBuf::from(&field.model)
        } else {
            se_core::asset_path(&models.asset_root, &field.model)
        };
        let family = field_models(&path, field.variants).with_context(|| {
            format!(
                "ScatterField de l'entité {entity} : modèle « {} » (dossier d'assets : « {} »)",
                field.model,
                models.asset_root.display()
            )
        })?;
        let instances = ScatterSettings {
            count: field.count as usize,
            center: (center - origin).as_vec3(),
            area: glam::Vec2::from(field.area),
            seed: field.seed,
            scale: (field.scale[0], field.scale[1]),
        }
        .generate();
        let mut settings = FieldSettings {
            draw_distance: field.draw_distance,
            cell_size: field.cell_size,
            lod1_distance: field.lod1_distance,
            impostor_distance: field.impostor_distance,
            origin,
            ..FieldSettings::default()
        };
        if field.maille && to_maille {
            let cutoff = forest_maille_distance(&field);
            settings.impostor_distance = Some(cutoff);
            settings.near_cutoff = cutoff;
        }
        if se_look::is_tree(&field.model)
            && let Some(first) = family.first()
        {
            let top = (first.meshes.iter().flat_map(|m| &m.vertices))
                .fold(0.0f32, |top, v| top.max(v.position[1]));
            let (simple, picture, thinner) = se_look::tree_distances(top * field.scale[1]);
            settings.lod1_distance = settings.lod1_distance.or(Some(simple));
            if settings.impostor_distance.is_none() {
                settings.impostor_distance = Some(picture);
                settings.thin_distance = Some(thinner);
            }
        }
        // Autant de champs que d'arbres différents, dans des cellules plus grandes : chacune garde
        // assez d'occurrences pour remplir ses pages.
        settings.cell_size *= (family.len() as f32).sqrt();
        let mut ids = Vec::with_capacity(family.len());
        for (model, instances) in family.iter().zip(share_out(instances, family.len())) {
            ids.push(host.add_field(model, instances, settings)?);
        }
        models.fields.insert(entity, (key, ids));
    }
    Ok(models.fields.len())
}

/// Refait les morceaux de terrain que l'eau a usés (phase 161).
fn sync_ground(
    world: &mut World,
    models: &mut SceneModels,
    gpu: &GpuContext,
    three: &mut Renderer3d,
) -> Result<()> {
    let mut ground = std::mem::take(&mut models.ground);
    let known = &models.by_path;
    let changed = ground.sync(world, (gpu, three), &models.asset_root, |path| {
        known.get(path).copied()
    });
    models.ground = ground;
    let changed = changed?;
    if !changed.is_empty() {
        models.by_path.extend(changed);
        models.kept = crate::model_cache::ModelCache::default();
    }
    Ok(())
}

/// Affiche les plantations vivantes (phase 162) ; `dt` : voir
/// [`crate::plants_view::PlantsView::sync`].
///
/// # Errors
/// Espèce inconnue, erreur GPU.
pub fn sync_plants(
    world: &mut World,
    models: &mut SceneModels,
    host: &mut impl FieldHost,
    dt: Option<f32>,
) -> Result<()> {
    models.plants.sync(world, host, dt)
}

/// Réglages et liquides de la scène, dont dépendent ses shaders.
pub(crate) type ShaderPlan = (PostSettings, se_render::LiquidKinds);

/// Travail du moteur 3D pendant l'écran d'attente, à faire sur un autre fil : un grand modèle ou
/// la préparation des shaders prennent plus de temps qu'une image.
pub(crate) struct Delivery {
    shaders: Option<ShaderPlan>,
    first: Option<crate::arrivals::Arrival>,
    ready: Option<crate::arrivals::Ready>,
}

/// Modèle passé par [`Delivery::send`].
pub(crate) struct Sent {
    name: String,
    file: PathBuf,
    /// Le fichier a été lu.
    read: bool,
    /// `None` : le chargement ordinaire réessaiera et dira pourquoi.
    id: Option<ModelId>,
}

impl Delivery {
    /// Au-delà, le moteur 3D est rendu : la barre avance avec les modèles envoyés.
    const TIME: std::time::Duration = std::time::Duration::from_millis(100);

    pub(crate) fn send(mut self, gpu: &GpuContext, three: &mut Renderer3d) -> Vec<Sent> {
        if let Some((post, liquids)) = &self.shaders {
            crate::warmup::page::batch(true);
            three.begin_pipelines(gpu, post, *liquids);
            crate::warmup::page::batch(false);
        }
        let start = std::time::Instant::now();
        let mut sent = Vec::new();
        while let Some(arrival) = self
            .first
            .take()
            .or_else(|| self.ready.as_ref().and_then(|r| r.next()))
        {
            sent.push(Sent {
                read: arrival.model.is_some(),
                id: arrival
                    .model
                    .and_then(|(model, prep)| three.load_prepared_model(gpu, &model, prep).ok()),
                name: arrival.name,
                file: arrival.file,
            });
            if start.elapsed() >= Self::TIME {
                break;
            }
        }
        sent
    }
}

impl SceneModels {
    /// Phase 113 : point du monde d'où sont mesurées les positions envoyées au moteur de rendu.
    /// Il suit la caméra loin du centre du monde ([`se_render::render_origin`]).
    #[must_use]
    pub fn origin(&self) -> DVec3 {
        self.origin
    }

    /// Place l'origine de l'image pour l'œil `eye`, ou pour la caméra de la scène.
    pub(crate) fn follow_eye(&mut self, world: &mut World, alpha: f32, eye: Option<DVec3>) {
        self.eye = eye;
        if let Some(eye) = eye.or_else(|| scene_eye(world, alpha)) {
            self.origin = se_render::render_origin(eye, self.origin);
        }
    }

    /// Carte du sol d'une zone d'herbe, lue une seule fois. `None` : zone plate, ou carte illisible.
    fn grass_map(&mut self, grass: &se_ecs::GrassField) -> Option<Arc<se_render::GrassMap>> {
        let ground = grass.ground.as_ref()?;
        let key = format!("{}|{}|{}", ground.map, ground.low, ground.high);
        if let Some(known) = self.grass_maps.get(&key) {
            return known.clone();
        }
        let path = se_core::asset_path(&self.asset_root, &ground.map);
        let map = match ImageData::from_png_file(&path) {
            Ok(image) => Some(Arc::new(se_render::GrassMap::new(
                image,
                ground.low,
                ground.high,
            ))),
            Err(e) => {
                eprintln!("[rendu] herbe : carte du sol « {} » : {e}", ground.map);
                None
            }
        };
        self.grass_maps.insert(key, map.clone());
        map
    }

    /// Cache vide ; les modèles sont cherchés dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        let asset_root = asset_root.into();
        Self {
            crowd: crate::crowd_view::CrowdView::new(asset_root.clone()),
            lamps: crate::lamp_view::ProfileCache::new(asset_root.clone()),
            wear: crate::wear_view::WearAtlas::default(),
            rubble: se_look::RubbleViews::default(),
            collisions: crate::collision_view::CollisionViews::default(),
            field_beam: None,
            wheels: crate::wheel_view::WheelViews::default(),
            cars: crate::damage_view::CarViews::default(),
            ropes: crate::rope_view::RopeViews::default(),
            flocks: crate::flock_view::FlockViews::default(),
            faces: crate::face_view::Faces::default(),
            machines: crate::machine_view::MachineViews::default(),
            watched_from: None,
            boxes: BTreeMap::new(),
            ground: crate::ground_view::GroundViews::default(),
            shaders: crate::effects3d::ShaderCache::new(asset_root.clone()),
            asset_root,
            by_path: HashMap::new(),
            dates: crate::model_dates::ModelDates::default(),
            missing: crate::view::Missing::default(),
            grass_maps: HashMap::new(),
            still: None,
            lights: crate::light_bake::LightFiles::default(),
            patines: crate::patine_view::Patines::default(),
            outfits: crate::outfit_view::Outfits::default(),
            kept: crate::model_cache::ModelCache::default(),
            catalog: None,
            fields: HashMap::new(),
            maille_meshes: HashMap::new(),
            maille: HashMap::new(),
            maille_warned: false,
            dynamic: None,
            preload_seen: None,
            arrivals: None,
            overlay: Vec::new(),
            flesh: crate::flesh_view::FleshView::default(),
            hidden: None,
            eye: None,
            far: None,
            origin: DVec3::ZERO,
            moved_before: MovingSet::default(),
            living: se_look::LivingView::default(),
            rain: crate::rain_view::RainView::default(),
            plants: crate::plants_view::PlantsView::default(),
            trees: crate::tree_view::TreeView::default(),
            panels: crate::world_panels::PanelImages::default(),
            part_labels: crate::part_labels::LabelImages::default(),
        }
    }

    /// Le GPU a été perdu (phase 120) : tout ce qui vivait dans l'ancien moteur 3D sera
    /// rechargé au prochain dessin. Ce qui est en mémoire centrale (découpage Maille,
    /// catalogue) est gardé.
    pub fn gpu_lost(&mut self) {
        let new = if self.arrivals.is_some() {
            Self::beside_game(self.asset_root.clone())
        } else {
            Self::new(self.asset_root.clone())
        };
        let old = std::mem::replace(self, new);
        self.catalog = old.catalog;
        self.maille_meshes = old.maille_meshes;
        self.overlay = old.overlay;
        self.hidden = old.hidden;
    }

    /// Cache d'un jeu dans une fenêtre : les modèles et les personnages de foule sont lus et
    /// préparés sur d'autres fils. Un objet apparaît quand son modèle est prêt, sans figer
    /// l'image. Une capture, elle, attend tout : [`Self::new`].
    #[must_use]
    pub fn beside_game(asset_root: impl Into<PathBuf>) -> Self {
        let mut models = Self::new(asset_root);
        models.arrivals = Some(crate::arrivals::Arrivals::default());
        models.crowd.load_beside_game();
        models
    }

    /// (arrivés, demandés) tant que des modèles ou des foules de la scène sont lus à côté ;
    /// `None` : tout ce qui est demandé est montré.
    #[must_use]
    pub fn coming(&self) -> Option<(usize, usize)> {
        let waiting = self.arrivals.as_ref().map_or(0, |a| a.waiting());
        (waiting > 0 || self.crowd.loading()).then(|| self.models_count())
    }

    /// Modèles lus à côté du jeu ([`Self::beside_game`]).
    pub(crate) fn is_beside(&self) -> bool {
        self.arrivals.is_some()
    }

    /// `true` si le modèle `path` est en route : son objet n'est pas encore montré.
    fn arriving(&mut self, path: &str) -> bool {
        if self.by_path.contains_key(path) || self.missing.contains(path) {
            return false;
        }
        let root = &self.asset_root;
        self.arrivals.as_mut().is_some_and(|arrivals| {
            // Un arbre entaillé va tomber : sa souche et son houppier poussent d'avance.
            for name in crate::tree_view::next_pieces(path) {
                if !self.by_path.contains_key(&name) {
                    arrivals.expect(&name, || PathBuf::from(&name));
                }
            }
            arrivals.expect(path, || {
                if path.starts_with('@') {
                    PathBuf::from(path)
                } else {
                    se_core::asset_path(root, path)
                }
            })
        })
    }

    /// Commande les modèles de la scène qui manquent encore, sans toucher au moteur 3D. `hurry` :
    /// presque tous les cœurs y travaillent.
    pub(crate) fn look_ahead(&mut self, world: &mut World, hurry: bool) {
        if self.arrivals.is_none() {
            return;
        }
        for path in self.missing_models(world).unwrap_or_default() {
            self.arriving(&path);
        }
        if let Some(arrivals) = &mut self.arrivals {
            arrivals.work(hurry);
        }
    }

    /// Lit un modèle sans attendre l'image suivante ; `true` s'il en reste à lire.
    #[cfg(target_os = "wasi")]
    pub(crate) fn read_next(&mut self, world: &mut World) -> bool {
        self.look_ahead(world, true);
        self.arrivals.as_ref().is_some_and(|a| a.can_read())
    }

    /// Envoie au GPU des modèles préparés à côté du jeu, pendant `time` environ ; `hurry` : voir
    /// [`Self::look_ahead`].
    pub(crate) fn receive(
        &mut self,
        world: &mut World,
        mut send: impl FnMut(&ModelData, se_render::ModelPrep) -> Result<ModelId>,
        time: std::time::Duration,
        hurry: bool,
    ) -> Result<()> {
        self.look_ahead(world, hurry);
        let Some(arrivals) = &mut self.arrivals else {
            return Ok(());
        };
        let start = std::time::Instant::now();
        let mut received = false;
        while let Some(arrival) = arrivals.next() {
            received = true;
            if let Some((model, prep)) = arrival.model {
                // En échec, le chargement ordinaire réessaiera et dira pourquoi.
                if let Ok(id) = send(&model, prep) {
                    self.trees.loaded(&arrival.name, &arrival.file, id);
                    if self.by_path.insert(arrival.name.clone(), id).is_some() {
                        // Fichier refait : sa date est celle du moment où on l'a remarqué.
                        self.ground.forget(&arrival.name);
                    } else {
                        self.dates.loaded(&arrival.name, &arrival.file);
                    }
                }
            } else {
                // Un fichier refait mais illisible : l'ancien modèle laisse voir l'erreur.
                self.by_path.remove(&arrival.name);
            }
            if start.elapsed() >= time {
                break;
            }
        }
        if received {
            self.kept.forget();
        }
        Ok(())
    }

    /// Ce qui est à envoyer au GPU derrière l'écran d'attente : les modèles prêts et `shaders`.
    /// `None` : rien pour l'instant.
    pub(crate) fn delivery(&self, shaders: Option<ShaderPlan>) -> Option<Delivery> {
        let ready = self.arrivals.as_ref().map(|a| a.ready());
        let first = ready.as_ref().and_then(|r| r.next());
        (first.is_some() || shaders.is_some()).then_some(Delivery {
            shaders,
            first,
            ready,
        })
    }

    /// Range les modèles envoyés par [`Delivery::send`].
    pub(crate) fn delivered(&mut self, sent: Vec<Sent>) {
        if !sent.is_empty() {
            self.kept.forget();
        }
        for Sent {
            name,
            file,
            read,
            id,
        } in sent
        {
            if let Some(arrivals) = &mut self.arrivals {
                arrivals.received(&name, read);
            }
            if let Some(id) = id {
                self.dates.loaded(&name, &file);
                self.trees.loaded(&name, &file, id);
                self.by_path.insert(name, id);
            }
        }
    }

    /// Prépare ce que la scène montre, derrière l'écran d'attente, une fois les modèles envoyés
    /// ([`Self::delivery`]). `true` quand tout est prêt.
    ///
    /// # Errors
    /// Moteur 3D impossible à créer.
    pub(crate) fn settle(
        &mut self,
        world: &mut World,
        renderer: &mut WindowRenderer,
    ) -> Result<bool> {
        self.look_ahead(world, true);
        let (gpu, three) = renderer.gpu_and_renderer_3d()?;
        self.crowd.expect(world, gpu, three);
        self.crowd.receive(gpu, three);
        self.plants.sync(world, renderer, Some(0.0))?;
        let waiting = self.arrivals.as_ref().map_or(0, |a| a.waiting());
        Ok(waiting == 0 && !self.crowd.loading() && !self.plants.loading())
    }

    /// Nouveau chargement : [`Self::models_count`] repart de zéro.
    pub(crate) fn recount(&mut self) {
        if let Some(arrivals) = &mut self.arrivals {
            arrivals.recount();
        }
        self.preload_seen = None;
    }

    /// Modèles (lus, demandés) depuis [`Self::recount`].
    pub(crate) fn models_count(&self) -> (usize, usize) {
        self.arrivals.as_ref().map_or((0, 0), |a| a.count())
    }

    /// Modèles de la scène dont le fichier manque ou est abîmé, triés.
    pub(crate) fn failed_models(&mut self, world: &mut World) -> Vec<String> {
        let failed: std::collections::HashSet<&str> =
            self.arrivals.iter().flat_map(|a| a.failed()).collect();
        if failed.is_empty() {
            return Vec::new();
        }
        let mut names: Vec<String> = world
            .query::<&Model3d>()
            .iter(world)
            .filter(|m| failed.contains(m.model.as_str()))
            .map(|m| m.model.clone())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Relit les modèles manquants : le joueur a demandé un nouvel essai.
    pub(crate) fn retry_failed(&mut self) {
        let Some(arrivals) = &mut self.arrivals else {
            return;
        };
        for name in arrivals.failed() {
            // Dessiné entre-temps, il a pris l'apparence du modèle de remplacement.
            self.by_path.remove(name);
            self.missing.found(name);
        }
        arrivals.forget_failed();
        self.preload_seen = None;
        self.kept.forget();
    }

    /// Shaders à compiler avec les réglages de la scène, pendant que ses modèles se lisent.
    /// `None` : ces réglages ne sont pas encore arrivés ; `anyway` : ne les attend plus.
    ///
    /// # Errors
    /// Moteur 3D impossible à créer.
    pub(crate) fn plan_shaders(
        &self,
        world: &mut World,
        renderer: &mut WindowRenderer,
        anyway: bool,
    ) -> Result<Option<ShaderPlan>> {
        let settings = world.query::<&RenderSettings>().iter(world).next().cloned();
        if settings.is_none() && !anyway {
            return Ok(None);
        }
        let quality = world
            .query::<&se_ecs::AdvancedRendering>()
            .iter(world)
            .last()
            .copied();
        let liquids = se_render::LiquidKinds {
            seas: world.query::<&se_ecs::Sea>().iter(world).next().is_some(),
            still: world.query::<&se_ecs::Water>().iter(world).next().is_some(),
            flowing: world
                .query::<&se_ecs::LiquidFlow>()
                .iter(world)
                .next()
                .is_some(),
            tanks: world
                .query::<&se_ecs::LiquidTank>()
                .iter(world)
                .next()
                .is_some(),
        };
        let screen = renderer.size();
        let (gpu, three) = renderer.gpu_and_renderer_3d()?;
        let chosen = (settings.as_ref(), quality.as_ref());
        let post = prepare_post(world, gpu, three, &self.asset_root, chosen, screen);
        Ok(Some((post, liquids)))
    }

    /// Chemins `Model3d` de la scène pas encore chargés, triés et sans doublon (`None` si le
    /// nombre d'entités `Model3d` n'a pas changé depuis le dernier appel : rien à faire).
    pub fn missing_models(&mut self, world: &mut World) -> Option<Vec<String>> {
        // Remorques, wagons, bras et voies : des modèles déduits de l'état (phase 167).
        se_vehicle::land::refresh(world);
        let mut query = world.query::<(&Model3d, Option<&se_ecs::Material3d>)>();
        let count = query.iter(world).len();
        if self.preload_seen == Some(count) {
            return None;
        }
        self.preload_seen = Some(count);
        let mut missing: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (model, material) in query.iter(world) {
            // Un objet habillé a son propre modèle, fait à partir de celui-ci.
            if material.is_some_and(|m| m.patine.is_some()) {
                continue;
            }
            let path = model.model.as_str();
            if !self.by_path.contains_key(path) && seen.insert(path) {
                missing.push(path.to_owned());
            }
        }
        missing.sort_unstable();
        Some(missing)
    }

    /// Précharge les modèles de la scène (phase 101) : tous les `.glb` manquants sont décodés
    /// en même temps sur plusieurs fils, puis envoyés au GPU avec `upload`. Sans effet si la
    /// scène n'a pas gagné ou perdu de `Model3d` depuis l'appel précédent. Les échecs sont
    /// laissés au chargement à la demande (message d'erreur complet au moment du dessin).
    pub fn preload<E>(
        &mut self,
        world: &mut World,
        mut upload: impl FnMut(&ModelData) -> Result<ModelId, E>,
    ) -> PreloadReport {
        let Some(missing) = self.missing_models(world) else {
            return PreloadReport::default();
        };
        if missing.is_empty() {
            return PreloadReport::default();
        }
        let full: Vec<PathBuf> = missing
            .iter()
            .map(|p| {
                if p.starts_with('@') {
                    PathBuf::from(p)
                } else {
                    se_core::asset_path(&self.asset_root, p)
                }
            })
            .collect();
        let started = std::time::Instant::now();
        let decoded = decode_models_parallel(&full);
        let decode_ms = started.elapsed().as_secs_f64() * 1000.0;
        let started = std::time::Instant::now();
        let mut report = PreloadReport {
            decode_ms,
            ..PreloadReport::default()
        };
        for ((path, model), full) in missing.into_iter().zip(decoded).zip(&full) {
            match model.ok().map(|m| upload(&m)) {
                Some(Ok(id)) => {
                    self.dates.loaded(&path, full);
                    self.trees.loaded(&path, full, id);
                    self.by_path.insert(path, id);
                    report.loaded += 1;
                }
                _ => report.failed += 1,
            }
        }
        report.upload_ms = started.elapsed().as_secs_f64() * 1000.0;
        report
    }

    /// Agrandissement de l'image suivante à l'écran : échelle fixe, ou ajustée au temps des
    /// images précédentes si `target_fps` > 0 (phase 24).
    pub fn upscaling_for(
        &mut self,
        quality: Option<&se_ecs::AdvancedRendering>,
    ) -> se_render::Upscaling {
        let Some(q) = quality else {
            self.dynamic = None;
            return se_render::Upscaling::default();
        };
        if q.target_fps <= 0.0 || q.upscaler == se_ecs::Upscaler::Off {
            self.dynamic = None;
            return crate::effects3d::upscaling(q, None);
        }
        let now = std::time::Instant::now();
        let (dr, last) = self.dynamic.get_or_insert_with(|| {
            let mut dr = se_render::DynamicResolution::for_fps(q.target_fps);
            dr.scale = q.render_scale;
            (dr, now)
        });
        dr.target_ms = 1000.0 / q.target_fps;
        dr.min_scale = q.min_scale;
        dr.update((now - *last).as_secs_f32() * 1000.0);
        *last = now;
        crate::effects3d::upscaling(q, Some(dr.scale))
    }

    /// Phase 122 : une image a été montrée hors de [`render_window`] ; la résolution dynamique
    /// mesure le temps depuis celle-ci.
    pub fn image_shown(&mut self, at: std::time::Instant) {
        if let Some((_, last)) = &mut self.dynamic {
            *last = at;
        }
    }

    /// Catalogue des pièces de personnage (`characters/catalog.json`), lu une fois.
    ///
    /// # Errors
    /// Catalogue absent ou invalide.
    pub fn catalog(&mut self) -> Result<&se_character::Catalog> {
        if self.catalog.is_none() {
            self.catalog = Some(se_character::Catalog::load(&self.asset_root)?);
        }
        self.catalog
            .as_ref()
            .context("catalogue des personnages indisponible")
    }

    /// Catalogue des personnages ; absent, l'erreur est dite une fois et le reste de la scène
    /// s'affiche.
    fn catalog_or_missing(&mut self) -> Option<se_character::Catalog> {
        const FILE: &str = "characters/catalog.json";
        match self.catalog().cloned() {
            Ok(catalog) => {
                self.missing.found(FILE);
                Some(catalog)
            }
            Err(e) => {
                if !self.missing.contains(FILE) {
                    let path = self.asset_root.join(FILE);
                    self.missing.fail(FILE, &path, e.to_string());
                }
                None
            }
        }
    }

    /// Nombre de modèles chargés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_path.len()
    }

    /// Rend la scène après le dessin : sa liste de modèles resservira à l'image suivante si rien
    /// ne change (phase 146). Facultatif : sans cet appel, la liste est refaite.
    pub fn recycle(&mut self, mut scene: Scene3d) {
        scene.instances.truncate(scene.entities.len());
        self.kept
            .give_back(scene.revision, scene.instances, scene.entities);
    }

    /// La liste de modèles n'aura plus de places vides.
    pub(crate) fn refuse_holes(&mut self) {
        self.kept.whole = true;
    }

    /// Change chaque fois qu'un `Model3d` de la scène change ou bouge.
    #[must_use]
    pub fn model_revision(&self) -> u64 {
        self.kept.revision()
    }

    /// Places des modèles déplacés depuis la révision `known`, si rien d'autre n'a changé.
    pub(crate) fn moved_since(&self, known: Option<u64>) -> Option<&[u32]> {
        self.kept.moved_since(known)
    }

    /// `true` si `scene` ne contient que des `Model3d` (ni personnage, ni modèle ajouté).
    pub(crate) fn only_models(&self, scene: &Scene3d) -> bool {
        scene.entities.len() == self.kept.len()
    }

    /// `true` si aucun modèle n'est chargé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_path.is_empty()
    }

    /// Oublie les modèles dont le fichier a changé depuis leur chargement : ils seront relus au
    /// prochain dessin. `every` : tous les fichiers (capture) ; sinon quelques-uns par image.
    pub(crate) fn notice_new_files(&mut self, every: bool) {
        for path in self.dates.changed(&self.asset_root, every) {
            if let Some(arrivals) = &mut self.arrivals {
                // L'ancien modèle reste montré jusqu'à l'arrivée du nouveau.
                arrivals.forget_failed();
                let file = || se_core::asset_path(&self.asset_root, &path);
                arrivals.expect(&path, file);
                continue;
            }
            self.by_path.remove(&path);
            self.ground.forget(&path);
            self.kept.forget();
        }
    }

    fn any_repaired(&self) -> bool {
        self.missing.names().any(|path| self.repaired(path))
    }

    /// `true` si le fichier d'un modèle remplacé vient d'apparaître ou de changer.
    fn repaired(&self, path: &str) -> bool {
        self.missing.contains(path)
            && !self
                .missing
                .still(path, &se_core::asset_path(&self.asset_root, path))
    }

    /// Voitures de l'image : roues, tôle pliée, pièces tombées, fumée.
    pub(crate) fn dress_cars(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        gpu: (&GpuContext, &mut Renderer3d),
        look: crate::damage_view::Look,
    ) {
        let seen = crate::damage_view::Seen {
            asset_root: &self.asset_root,
            kept: &mut self.kept,
        };
        self.cars.extract(scene, world, gpu, seen, look);
    }

    /// Modèle `path`, chargé avec `load` à la première demande.
    ///
    /// # Errors
    /// Un fichier absent ou illisible est remplacé par [`se_render::MISSING_MODEL`] ; erreur
    /// seulement si ce remplaçant ne se charge pas non plus.
    pub fn get_or_load<E>(
        &mut self,
        path: &str,
        load: &mut impl FnMut(&Path) -> Result<ModelId, E>,
    ) -> Result<ModelId>
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        if let Some(id) = self.by_path.get(path)
            && (self.missing.is_empty() || !self.repaired(path))
        {
            return Ok(*id);
        }
        let full = if path.starts_with('@') {
            PathBuf::from(path)
        } else {
            se_core::asset_path(&self.asset_root, path)
        };
        let id = match load(&full) {
            Ok(id) => {
                self.missing.found(path);
                self.dates.loaded(path, &full);
                id
            }
            Err(e) => {
                let message = se_core::missing_asset_message(
                    &self.asset_root,
                    "modèle",
                    path,
                    &e.to_string(),
                );
                let drawn =
                    load(Path::new(se_render::MISSING_MODEL)).with_context(|| message.clone())?;
                self.missing.fail(path, &full, message);
                drawn
            }
        };
        self.trees.loaded(path, &full, id);
        self.by_path.insert(path.to_owned(), id);
        Ok(id)
    }
}

/// Contenu 3D d'une scène, prêt à dessiner.
pub struct Scene3d {
    /// Caméra de la scène (`None` : aucune entité `Camera3d`, cadrer automatiquement).
    pub camera: Option<Camera3d>,
    /// Phase 131 : vues des joueurs en écran partagé (vide : une seule vue, `camera`).
    pub views: Vec<(se_render::ViewRect, Camera3d)>,
    /// Phase 210 : appareil photo réel porté par la caméra de la scène.
    pub photo: Option<se_ecs::PhotoCamera>,
    /// Soleil (celui par défaut si la scène n'a pas de `DirectionalLight`).
    pub light: DirectionalLight,
    /// Modèles à dessiner, dans l'ordre de la scène.
    pub instances: InstanceList,
    /// Réglages de rendu de la scène (premier composant `RenderSettings` trouvé).
    pub settings: Option<RenderSettings>,
    /// Animations demandées : (indice dans `instances`, clip, temps, boucle).
    pub animations: Vec<(usize, String, f32, bool)>,
    /// Entité de chaque instance (même ordre que `instances`).
    pub entities: Vec<se_ecs::entity::Entity>,
    /// Phase 124 : entités qui bougent ou s'animent (anticrénelage, flou de mouvement).
    pub moving: MovingSet,
    /// Phase 113 : point du monde d'où sont mesurées les positions ci-dessus.
    pub origin: DVec3,
    /// Boîte englobante des personnages passés au chemin foule (cadrage automatique).
    pub crowd_bounds: Option<(Vec3, Vec3)>,
    /// Personnages modulaires (phase 32) : instances à relier à leur palette d'os.
    pub characters: Vec<crate::character_view::CharacterSlot>,
    /// Peau, yeux et cheveux de ces personnages (`Frame3d::living`, phase 193).
    pub people: Vec<se_render::LivingLook>,
    /// Palette d'os partagée par les pièces d'un même personnage (`Frame3d::joint_palette`).
    pub joint_palette: Vec<glam::Mat4>,
    /// Chair des personnages (phase 181).
    pub flesh: crate::flesh_view::FleshFrame,
    /// Roues de `instances` qui tournent.
    pub(crate) wheels: Vec<crate::damage_view::Rolling>,
    /// Noms des pièces de mécanique à écrire sur l'image (phase 183).
    pub part_labels: Vec<crate::damage_view::PartLabel>,
    /// Lampes de `point_lights` portées par une voiture : place, voiture, rang sur elle.
    pub(crate) car_lamps: Vec<(usize, se_ecs::entity::Entity, u8)>,
    /// Poids de blend shapes (`Frame3d::morph_weights`).
    pub morph_weights: Vec<f32>,
    /// Sprites 2.5D (phase 25), orientés vers la caméra au moment du dessin.
    pub billboards: Vec<BillboardItem>,
    /// Ciel et météo (phase 22), si la scène a un `Environment`.
    pub sky: Option<Sky>,
    /// Ciel vivant (phase 159) de la même entité, et l'environnement où il évolue.
    pub(crate) living: Option<(se_ecs::LivingSky, se_ecs::Environment)>,
    /// Phase 194 : essuie-glaces en mouvement près de la caméra.
    pub wipers: Vec<se_render::WiperArm>,
    /// Phase 194 : du monde vers la boîte (−1 à 1) de la voiture où est la caméra.
    pub cabin: Option<glam::Mat4>,
    /// Nuages vus par la caméra, tirés de `living` (voir [`Self::look_up`]).
    pub clouds: Option<se_render::CloudScene>,
    /// Étendues d'eau.
    pub water: Vec<WaterSurface>,
    /// Cuves de liquide (phase 153).
    pub tanks: Vec<se_render::TankSurface>,
    /// Zones d'herbe.
    pub grass: Vec<GrassPatch>,
    /// Oiseaux et poissons des nuées et des bancs (phase 199).
    pub swarms: Vec<se_render::SwarmBody>,
    /// Temps de la scène en secondes (particules, shaders animés).
    pub time: f32,
    /// Shaders de matériaux à résoudre : (indice dans `instances`, chemin `.wgsl`).
    pub shader_requests: Vec<(usize, String)>,
    /// Émetteurs de particules (phase 23).
    pub particles: Vec<se_render::ParticleSystem>,
    /// Fumées et feux simulés (phase 123).
    pub volumes: Vec<se_render::VolumeSystem>,
    /// Objets solides que les effets ne traversent pas (phase 123).
    pub obstacles: Vec<se_render::Obstacle>,
    /// Sol du terrain sous chaque effet (phase 123).
    pub grounds: Vec<se_render::GroundPatch>,
    /// Décals (phase 23).
    pub decals: Vec<se_render::DecalInstance>,
    /// Style de l'image (phase 23).
    pub style: se_render::StyleSettings,
    /// Qualité du rendu (phase 24 : upscaling, résolution dynamique, ray tracing).
    pub quality: Option<se_ecs::AdvancedRendering>,
    /// Lumières ponctuelles (composants `PointLight`, position du `Transform3d`, phase 20).
    pub point_lights: Vec<PointLight>,
    /// Lampes dont le profil IES reste à charger (phase 121).
    pub profile_requests: Vec<crate::lamp_view::ProfileRequest>,
    /// Sonde de réflexion (premier composant `ReflectionProbe`, phase 20).
    pub reflection_probe: Option<ReflectionProbe>,
    /// Lumière précalculée du décor (premier composant `BakedLighting` en service).
    pub(crate) baked: Option<Arc<se_render::BakedLight>>,
    /// Vent réel à l'instant affiché (phase 158).
    pub wind: Option<se_wind::WindField>,
    /// Grille de vent autour de la caméra, pour l'herbe, les arbres et la pluie.
    pub wind_map: Option<se_render::WindMap>,
    /// Drapeaux, rideaux et voiles (phase 158).
    pub flags: Vec<crate::flag_view::Flag>,
    /// Instant affiché (s), celui du vent et des tissus.
    pub instant: f64,
    /// Part du tick en cours déjà passée, de 0 à 1.
    pub alpha: f32,
    /// Révision de la liste des modèles (voir [`crate::model_cache`]).
    pub(crate) revision: u64,
    /// Des modèles de la liste gardée viennent d'apparaître ou de changer.
    pub(crate) edited: bool,
}

/// Phase 124 : ensemble d'entités, un bit par indice : tester 200 000 objets par image doit
/// rester gratuit.
#[derive(Debug, Clone, Default)]
pub struct MovingSet(Vec<u64>);

impl MovingSet {
    pub(crate) fn insert(&mut self, entity: Entity) {
        let index = entity.index_u32() as usize;
        if self.0.len() <= index / 64 {
            self.0.resize(index / 64 + 1, 0);
        }
        self.0[index / 64] |= 1 << (index % 64);
    }

    fn merge(&mut self, other: &Self) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a |= b;
        }
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }

    pub(crate) fn contains(&self, entity: Entity) -> bool {
        let index = entity.index_u32() as usize;
        self.0
            .get(index / 64)
            .is_some_and(|w| w >> (index % 64) & 1 == 1)
    }
}

/// Sprite 2.5D à placer face à la caméra.
#[derive(Debug, Clone, Copy)]
pub struct BillboardItem {
    /// Entité affichée.
    pub entity: Entity,
    /// Modèle (silhouette du sprite).
    pub model: ModelId,
    /// Bas du sprite.
    pub position: Vec3,
    /// Taille en mètres.
    pub size: [f32; 2],
    /// Orientation.
    pub facing: Facing,
    /// Rotation du `Transform3d` (mode fixe).
    pub rotation: glam::Quat,
    /// Teinte.
    pub tint: [f32; 4],
}

/// Le moteur sait-il dessiner ce nom réservé (`@cube`, véhicule de l'atelier, matière, tenue) ?
#[must_use]
pub fn is_builtin_look(name: &str) -> bool {
    name.starts_with(se_vehicle::workshop::edit::MODEL_PREFIX)
        || name.starts_with(crate::patine_view::PREFIX)
        || name.starts_with(crate::outfit_view::PREFIX)
        || name == crate::view::BUILTIN_WHITE
        || se_render::BUILTIN_MODELS.contains(&name)
}

/// Charge un modèle : intégré (`@sapin`, `@arbre`…), `.png` = sprite 2.5D (silhouette),
/// sinon fichier `.glb`.
///
/// # Errors
/// Fichier absent ou invalide, image entièrement transparente, nom intégré inconnu (la
/// liste des noms possibles est donnée).
pub fn load_model_data(path: &Path) -> Result<ModelData, se_render::RenderError> {
    let text = path.to_string_lossy();
    if text.starts_with(se_vehicle::workshop::edit::MODEL_PREFIX) {
        // Véhicule de l'atelier : sa forme vient de ses pièces, sans fichier.
        let glb = se_vehicle::workshop::model_glb(&text).ok_or_else(|| RenderError::Model {
            origin: text.to_string(),
            message: "forme de véhicule inconnue : aucun véhicule de la scène n'a ces pièces"
                .to_owned(),
        })?;
        return ModelData::from_glb_bytes(&glb, &text);
    }
    if text.starts_with(crate::patine_view::PREFIX) {
        return crate::patine_view::load(&text);
    }
    if text.starts_with(crate::outfit_view::PREFIX) {
        return crate::outfit_view::load(&text);
    }
    if let Some(shape) = se_look::tree_shape(&text, || std::fs::read_to_string(path)) {
        // Arbre de la phase 178 : il pousse ici, à partir de sa recette.
        return se_look::tree_model(&shape?, se_tree::Detail::Near, &text);
    }
    if text.starts_with('@') {
        return ModelData::builtin(&text).ok_or_else(|| RenderError::Model {
            origin: text.to_string(),
            message: format!(
                "modèle intégré inconnu ; modèles intégrés : {}",
                se_render::BUILTIN_MODELS.join(", ")
            ),
        });
    }
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    {
        let image = se_render::ImageData::from_png_file(path)?;
        let name = path.display().to_string();
        return se_render2d::billboard_model(&image, &name)?.ok_or_else(|| {
            se_render::RenderError::Model {
                origin: name.clone(),
                message: "sprite 2.5D : image entièrement transparente, rien à afficher \
                          (pixels opaques = alpha ≥ 128)"
                    .to_owned(),
            }
        });
    }
    let model = ModelData::from_glb_file(path)?;
    crate::model_notes::record(path, &model.notes);
    Ok(model)
}

pub use se_look::sky_from_environment;
pub(crate) use se_look::to_render_camera;

/// Personnages dont les cheveux et vêtements souples bougent au vent : les plus proches.
const FLOWING_CHARACTERS: usize = 12;
/// Distance (m) au-delà de laquelle ils ne bougent plus.
const FLOWING_DISTANCE: f32 = 30.0;
/// Air (m/s) qui commence à soulever des cheveux.
const FLOWING_WIND: f32 = 1.0;

impl Scene3d {
    /// De quoi ajouter les objets brisés et les corps mous à la scène.
    pub(crate) fn rubble(&mut self) -> se_look::RubbleScene<'_> {
        se_look::RubbleScene {
            origin: self.origin,
            instances: &mut self.instances,
            entities: &mut self.entities,
            shader_requests: &mut self.shader_requests,
        }
    }

    /// Résout les noms de clips des `Animator` et pose les instances.
    ///
    /// # Errors
    /// Clip inconnu ou modèle sans squelette (message avec les clips existants). Les autres
    /// animations sont quand même appliquées.
    pub fn apply_animations(&mut self, renderer: &Renderer3d) -> Result<()> {
        let mut errors = Vec::new();
        for (index, clip, time, looping) in &self.animations {
            let Some(instance) = self.instances.get_mut(*index) else {
                continue;
            };
            match renderer.clip_index(instance.model, clip) {
                Ok(clip) => {
                    instance.pose = Some(AnimationPose {
                        clip: Some(clip),
                        time: *time,
                        looping: *looping,
                    });
                }
                Err(err) => errors.push(err.to_string()),
            }
        }
        // La palette garde les poses CPU de la phase 31 ; les personnages s'ajoutent après.
        self.morph_weights.clear();
        errors.extend(crate::character_view::resolve_characters(
            renderer,
            &mut self.characters,
            &mut self.instances,
            &mut self.joint_palette,
            &mut self.morph_weights,
            self.instant,
        ));
        if errors.is_empty() {
            Ok(())
        } else {
            anyhow::bail!("Animator : {}", errors.join(" ; "))
        }
    }

    /// Phase 193 : donne aux personnages leurs mèches et leurs pupilles, après
    /// [`Self::apply_animations`]. `wait` : attendre que les cheveux aient poussé (capture).
    pub fn dress_people(
        &mut self,
        world: &mut World,
        gpu: &se_render::GpuContext,
        renderer: &mut Renderer3d,
        wait: bool,
    ) {
        if self.characters.is_empty() {
            return;
        }
        let mut system = world
            .remove_non_send::<crate::people_view::PeopleSystem>()
            .unwrap_or_default();
        let around = crate::people_view::Around {
            eye: self.camera.as_ref().map(|c| c.position),
            origin: self.origin,
            instant: self.instant,
            wind: self.wind.as_ref(),
            wait,
        };
        system.dress(
            (gpu, renderer),
            &self.characters,
            (&mut self.instances, &mut self.entities),
            &mut self.joint_palette,
            &around,
        );
        let physics = world.get_resource::<se_physics::Physics3d>();
        let lit = crate::people_view::FaceLight {
            sun: self.sky.map_or(self.light, |s| s.light()),
            lamps: &self.point_lights,
            origin: self.origin,
            physics,
        };
        system.adapt(
            &self.characters,
            &self.instances,
            &mut self.people,
            (self.instant, around.eye),
            &|at, ahead, entity| lit.luminance(at, ahead, entity),
        );
        world.insert_non_send(system);
    }

    /// Échantillonne le vent autour de `eye` : tout ce qui plie dans l'image lit cette grille.
    pub fn map_wind(&mut self, world: &mut World, eye: Vec3) {
        use se_wind::{WindPatch, height_factor};
        // Sans ciel, il n'y a ni herbe ni pluie.
        let (Some(field), Some(_)) = (&self.wind, &self.sky) else {
            return;
        };
        let mut patch = world.get_resource_or_insert_with(WindPatch::default);
        // La grille est dans le repère du monde ; l'image compte depuis son origine.
        patch.update(field, eye + self.origin.as_vec3());
        let ((low_center, low), (high_center, high)) = (patch.low(), patch.high());
        let origin = glam::DVec2::new(self.origin.x, self.origin.z).as_vec2();
        let roughness = field.roughness();
        self.wind_map = Some(se_render::WindMap {
            low_center: low_center - origin,
            low_cell: WindPatch::LOW_CELL,
            low: low.to_vec(),
            high_center: high_center - origin,
            high_cell: WindPatch::HIGH_CELL,
            high: high.to_vec(),
            low_ratio: height_factor(WindPatch::LOW_HEIGHT, roughness)
                / height_factor(WindPatch::HIGH_HEIGHT, roughness).max(1e-3),
        });
    }

    /// Avance la chair des personnages d'une scène dessinée aussitôt lue. `fresh` : image isolée.
    pub(crate) fn advance_flesh(&mut self, dt: f32, fresh: bool) {
        use crate::flesh_view::Places;
        let mut list = [&mut self.instances];
        let places = if fresh { Places::Alone } else { Places::AsRead };
        self.flesh
            .advance(&mut list, &self.joint_palette, self.origin, dt, places);
    }

    /// Boîte englobante des instances et des personnages de foule.
    #[must_use]
    pub fn bounds(&self, renderer: &Renderer3d) -> Option<(Vec3, Vec3)> {
        let classic = renderer.scene_bounds(&self.all_instances(Vec3::new(0.0, 0.0, 1e6)));
        match (classic, self.crowd_bounds) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (one, other) => one.or(other),
        }
    }

    /// Tissus simulés : vêtements, puis drapeaux et voiles (phase 158).
    pub fn simulate_cloth(
        &mut self,
        world: &mut World,
        gpu: &se_render::GpuContext,
        renderer: &mut Renderer3d,
        look: Look<'_>,
    ) {
        self.simulate_garments(world, gpu, renderer, look.capture);
        self.simulate_clothes(world, gpu, renderer, &look);
        let eye = self.camera.as_ref().map_or(Vec3::ZERO, |c| c.position);
        let instances = &mut self.instances;
        let clock = (self.instant, self.alpha);
        let from = (eye, self.origin);
        crate::loose_view::draw(world, gpu, renderer, from, clock, look.capture, instances);
        let now = (self.instant, self.origin);
        crate::soil_bench_view::draw(world, gpu, renderer, now, look.capture, instances);
        crate::rubble_view::draw(world, gpu, renderer, now, look.capture);
        self.entities
            .resize(self.instances.len(), Entity::PLACEHOLDER);
        let known = world.remove_non_send::<crate::flag_view::FlagSystem>();
        if known.is_none() && self.flags.is_empty() {
            return;
        }
        let mut system = known.unwrap_or_default();
        let eyes = self.eyes(&look);
        let moment = crate::clothes_view::Moment {
            wind: self.wind.as_ref(),
            time: self.instant,
            eyes,
            capture: look.capture,
        };
        let (flags, origin, out) = (&self.flags, self.origin, &mut self.instances);
        let shared = se_detail::with_detail(world, |_, detail| {
            system.simulate(gpu, renderer, flags, &moment, origin, detail, out);
        });
        if shared.is_none() {
            let mut own = std::mem::take(&mut system.own);
            system.simulate(gpu, renderer, flags, &moment, origin, &mut own, out);
            system.own = own;
        }
        self.entities
            .resize(self.instances.len(), Entity::PLACEHOLDER);
        world.insert_non_send(system);
    }

    /// Caméras de l'image, pour juger de ce qui se voit.
    fn eyes(&self, look: &Look<'_>) -> Vec<se_detail::Eye> {
        let tall = look.height.max(1) as f32;
        (self.view_list(look.camera).iter())
            .map(|(_, c)| {
                let at = self.origin + c.position.as_dvec3();
                // Large : un tissu qui entre dans l'image est déjà en place.
                se_detail::Eye::new(at, c.target - c.position, c.fov_y, 2.5 * tall, tall)
            })
            .collect()
    }

    /// Vêtements vivants (phase 189) : composant `Clothes`.
    fn simulate_clothes(
        &mut self,
        world: &mut World,
        gpu: &se_render::GpuContext,
        renderer: &mut Renderer3d,
        look: &Look<'_>,
    ) {
        use crate::clothes_view::{LivingClothes, Moment};
        let known = world.remove_non_send::<LivingClothes>();
        if known.is_none()
            && world
                .query::<&se_ecs::Clothes>()
                .iter(world)
                .next()
                .is_none()
        {
            return;
        }
        let mut system = known.unwrap_or_else(|| LivingClothes::new(look.asset_root));
        let eyes = self.eyes(look);
        let wind = self.wind.take();
        let moment = Moment {
            wind: wind.as_ref(),
            time: self.instant,
            eyes,
            capture: look.capture,
        };
        system.simulate(gpu, renderer, self, world, &moment);
        self.wind = wind;
        self.entities
            .resize(self.instances.len(), Entity::PLACEHOLDER);
        world.insert_non_send(system);
    }

    /// Vêtements simulés (phase 32) : si le monde a une ressource non-`Send`
    /// [`crate::cloth_view::ClothSystem`], avance le tissu des personnages qui ont un `Cloth`
    /// (temps réel écoulé depuis l'appel précédent, borné à 1/30 s), et des pièces souples que
    /// le vent soulève.
    fn simulate_garments(
        &mut self,
        world: &mut World,
        gpu: &se_render::GpuContext,
        renderer: &mut Renderer3d,
        capture: bool,
    ) {
        if self.characters.is_empty() {
            return;
        }
        let Some(mut system) = world.remove_non_send::<crate::cloth_view::ClothSystem>() else {
            return;
        };
        self.let_flow(&system, renderer);
        if (self.characters.iter()).all(|c| c.cloth.is_none() && c.flowing.is_empty()) {
            world.insert_non_send(system);
            return;
        }
        let windy = self.wind.as_ref().is_some_and(|w| !w.is_calm());
        let dt = if capture && windy {
            system.catch_up(self.instant)
        } else {
            system.tick()
        };
        system.simulate(
            gpu,
            renderer,
            &self.characters,
            &mut self.instances,
            &self.joint_palette,
            (
                self.origin,
                dt,
                self.wind.as_ref().map(|wind| (wind, self.instant)),
            ),
        );
        world.insert_non_send(system);
    }

    /// Choisit les pièces souples à simuler : celles des personnages proches dès que l'air
    /// bouge, jusqu'à ce qu'ils s'éloignent.
    fn let_flow(&mut self, system: &crate::cloth_view::ClothSystem, renderer: &Renderer3d) {
        let Some(wind) = &self.wind else {
            return;
        };
        let eye = self.camera.as_ref().map(|c| c.position);
        let mut near: Vec<(f32, usize)> = (self.characters.iter().enumerate())
            .filter(|(_, c)| c.entity.is_some() && c.parts.iter().any(|p| p.soft.is_some()))
            .filter_map(|(k, c)| {
                let at = self.instances.get(c.first)?.transform.w_axis.truncate();
                let away = eye.map_or(0.0, |eye| eye.distance(at));
                (away < FLOWING_DISTANCE).then_some((away, k))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, k) in near.into_iter().take(FLOWING_CHARACTERS) {
            let Some(at) = (self.instances.get(self.characters[k].first))
                .map(|i| i.transform.transform_point3(Vec3::Y * 1.4))
            else {
                continue;
            };
            let blown = wind.at(at + self.origin.as_vec3()).length() > FLOWING_WIND;
            let slot = &mut self.characters[k];
            let Some(entity) = slot.entity else {
                continue;
            };
            for part in &slot.parts {
                // Les mèches suivent le vent d'elles-mêmes.
                if part.slot == "cheveux" && slot.hairdo.is_some() {
                    continue;
                }
                // Un « Cloth » posé à la main garde le dernier mot, même éteint.
                let chosen = slot.cloth.as_ref().is_some_and(|c| c.garment == part.slot);
                if let Some(soft) = part.soft.as_ref().filter(|_| !chosen)
                    && (blown || system.is_flowing(renderer, entity, &part.slot))
                {
                    (slot.flowing).push(se_character::Cloth::soft(&part.slot, soft));
                }
            }
        }
    }

    /// Caméra de la scène, ou caméra qui cadre toutes les instances.
    #[must_use]
    pub fn camera_or_framing(&self, renderer: &Renderer3d, aspect: f32) -> Camera3d {
        self.camera.unwrap_or_else(|| {
            let (min, max) = self
                .bounds(renderer)
                .unwrap_or((Vec3::splat(-5.0), Vec3::splat(5.0)));
            Camera3d::framing(min, max, Vec3::new(0.9, 0.75, 1.3), aspect)
        })
    }
}

/// Le personnage sans les habits du catalogue que `clothes` remplace.
fn undressed(
    character: &se_character::Character,
    clothes: &se_ecs::Clothes,
) -> se_character::Character {
    use se_ecs::Covers;
    let mut character = character.clone();
    for info in clothes.pieces.iter().filter_map(|g| g.info().ok()) {
        let slots: &[&str] = match info.covers {
            Covers::Top => &["haut"],
            Covers::Bottom => &["bas"],
            Covers::Whole => &["haut", "bas"],
            Covers::Back => &["cape"],
        };
        for slot in slots {
            character.parts.remove(*slot);
        }
    }
    character
}

/// Point de vue de l'image pour laquelle on calcule les tissus.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    /// Dossier des assets.
    pub asset_root: &'a Path,
    /// Caméra, si la scène ne partage pas l'écran.
    pub camera: Camera3d,
    /// Hauteur de l'image (pixels).
    pub height: u32,
    /// Image isolée, qui rattrape le temps écoulé depuis la précédente.
    pub capture: bool,
}

/// Donne à chaque instance l'identifiant de son shader de matériau (chargé ou rechargé à
/// chaud), et à chaque lampe son profil mesuré. Renvoie les erreurs (chemin, ligne, colonne) ;
/// l'instance garde alors le shader du moteur, ou la dernière version valide.
pub fn resolve_shaders(
    scene: &mut Scene3d,
    models: &mut SceneModels,
    host: &mut dyn crate::effects3d::ShaderHost,
) -> Vec<String> {
    let mut errors = Vec::new();
    for (index, path) in std::mem::take(&mut scene.shader_requests) {
        match models.shaders.resolve(host, &path) {
            Ok(id) => {
                if let Some(m) = scene
                    .instances
                    .get_mut(index)
                    .and_then(|i| i.material.as_mut())
                {
                    m.shader = Some(id);
                }
            }
            Err(e) => errors.push(e),
        }
    }
    models.lamps.resolve(
        host,
        &mut scene.point_lights,
        std::mem::take(&mut scene.profile_requests),
        &mut errors,
    );
    errors.sort();
    errors.dedup();
    errors
}

impl Scene3d {
    /// Modèles + sprites 2.5D tournés vers une caméra placée en `eye`. Sans sprite 2.5D, la
    /// liste n'est pas recopiée.
    #[must_use]
    pub fn all_instances(&self, eye: Vec3) -> std::borrow::Cow<'_, InstanceList> {
        if self.billboards.is_empty() {
            return std::borrow::Cow::Borrowed(&self.instances);
        }
        let mut out = self.instances.clone();
        out.extend(self.billboards.iter().map(|b| ModelInstance {
            model: b.model,
            transform: billboard_matrix(b.position, b.size, b.facing, b.rotation, eye),
            tint: b.tint,
            pose: None,
            joints: None,
            material: None,
            morph_weights: None,
            flesh: None,
            living: None,
        }));
        std::borrow::Cow::Owned(out)
    }
}

impl Scene3d {
    /// Phase 124 : objets de [`Self::all_instances`] qui bougent, avec une identité stable :
    /// l'entité et le rang de la pièce (un personnage en a plusieurs).
    #[must_use]
    pub fn movers(&self) -> Vec<se_render::Mover> {
        let mut out = Vec::new();
        if self.moving.is_empty() {
            return out;
        }
        let mut piece = 0_u64;
        let mut last = None;
        let billboards = self.billboards.iter().map(|b| b.entity);
        // `entities` a une entrée par instance ; les sprites 2.5D viennent après.
        for (index, entity) in self.entities.iter().copied().chain(billboards).enumerate() {
            if last == Some(entity) {
                piece += 1;
            } else {
                piece = 0;
                last = Some(entity);
            }
            if self.moving.contains(entity) {
                let mut hash = Fnv::default();
                std::hash::Hasher::write_u64(&mut hash, entity.to_bits());
                std::hash::Hasher::write_u64(&mut hash, piece);
                out.push(se_render::Mover {
                    instance: index as u32,
                    key: std::hash::Hasher::finish(&hash),
                });
            }
        }
        out
    }
}

/// Réglages d'une image, communs à toutes ses vues.
pub(crate) struct FrameSettings {
    pub post: PostSettings,
    pub dt: f32,
    pub continuous: bool,
    /// Temps écoulé depuis le tick (s), ajouté à celui des effets.
    pub ahead: f32,
    pub upscaling: se_render::Upscaling,
}

/// Phase 131 : une image par vue (plein écran ou écran partagé).
impl Scene3d {
    /// Phase 123 : ce que la fumée contourne et où les étincelles rebondissent.
    pub(crate) fn gather_solids(&mut self, world: &mut World, three: &Renderer3d) {
        (self.obstacles, self.grounds) = crate::smoke_fire::gather_solids(self, world, three);
    }

    /// Phase 159 : nuages et temps qu'il fait là où est la caméra. `ahead` : temps écoulé depuis
    /// le tick (s) ; `continuous` : l'image suit la précédente.
    pub(crate) fn look_up(
        &mut self,
        (world, models): (&mut World, &mut SceneModels),
        camera: &Camera3d,
        (alpha, ahead, continuous): (f32, f32, bool),
    ) {
        let (Some((living, env)), Some(sky)) = (&mut self.living, &mut self.sky) else {
            return;
        };
        if sky.vacuum >= 0.85 {
            // Phase 170 : de l'espace, les nuages sont ceux de la planète.
            return;
        }
        if ahead > 0.0 {
            living.advance(ahead, env);
        }
        let eye = camera.position;
        let origin = self.origin;
        let seen_from = (origin + eye.as_dvec3(), origin);
        let mut clouds = models.living.scene(living, env, seen_from, continuous);
        (models.rain).pour(world, &mut clouds.water, seen_from, (alpha, continuous));
        clouds.water.wipers.clone_from(&self.wipers);
        clouds.water.cabin = self.cabin;
        se_look::weather_at(sky, (living, env), &clouds, (eye, origin));
        self.light = sky.light();
        self.clouds = Some(clouds);
    }

    fn view_list(&self, camera: Camera3d) -> Vec<(se_render::ViewRect, Camera3d)> {
        if self.views.is_empty() {
            vec![(se_render::ViewRect::FULL, camera)]
        } else {
            self.views.clone()
        }
    }

    /// Objets de chaque vue ; une seule liste s'ils ne dépendent pas de la caméra.
    pub(crate) fn view_instances(
        &self,
        views: &[(se_render::ViewRect, Camera3d)],
    ) -> Vec<std::borrow::Cow<'_, InstanceList>> {
        let shared = self.billboards.is_empty();
        views
            .iter()
            .take(if shared { 1 } else { views.len() })
            .map(|(_, camera)| self.all_instances(camera.position))
            .collect()
    }

    /// Dans l'espace, le ciel noir ne doit pas faire monter l'exposition : ce que le soleil
    /// éclaire est aussi lumineux qu'en plein jour.
    fn space_exposure(&self, mut post: PostSettings) -> PostSettings {
        if self.sky.is_some_and(|s| s.vacuum > 0.5) {
            post.exposure.min_ev = post.exposure.min_ev.max(0.0);
        }
        post
    }

    pub(crate) fn frames<'a>(
        &'a self,
        views: &[(se_render::ViewRect, Camera3d)],
        instances: &'a [std::borrow::Cow<'a, InstanceList>],
        (agents, movers): (&'a [se_render::CrowdAgent], &'a [se_render::Mover]),
        panels: &'a [Vec<se_render::Panel3d>],
        settings: &FrameSettings,
    ) -> Vec<se_render::Frame3d<'a>> {
        views
            .iter()
            .enumerate()
            .filter_map(|(i, (_, camera))| {
                let instances = instances.get(i).or_else(|| instances.first())?;
                Some(
                    se_render::Frame3d {
                        light: self.light,
                        post: self.space_exposure(settings.post.clone()),
                        dt: settings.dt,
                        continuous: settings.continuous,
                        joint_palette: &self.joint_palette,
                        flesh: self.flesh.cells(),
                        morph_weights: &self.morph_weights,
                        living: &self.people,
                        sky: self.sky,
                        clouds: self.clouds.as_ref(),
                        wind_map: self.wind_map.as_ref(),
                        water: &self.water,
                        tanks: &self.tanks,
                        grass: &self.grass,
                        crowd: agents,
                        swarms: &self.swarms,
                        movers,
                        point_lights: &self.point_lights,
                        reflection_probe: self.reflection_probe,
                        baked: self.baked.as_deref(),
                        // Dans la fenêtre, les effets avancent entre deux ticks.
                        time: self.time + settings.ahead,
                        particles: &self.particles,
                        volumes: &self.volumes,
                        obstacles: &self.obstacles,
                        grounds: &self.grounds,
                        decals: &self.decals,
                        style: self.style,
                        upscaling: settings.upscaling,
                        origin: self.origin,
                        unchanged: Some((&**instances).into()),
                        panels: panels.get(i).map_or(&[], Vec::as_slice),
                        ..se_render::Frame3d::new(*camera, instances)
                    }
                    .in_light_scale(),
                )
            })
            .collect()
    }
}

/// `true` si la scène contient au moins un `Model3d`, une `Camera3d` ou un `Billboard` ou un `Character` :
/// `true` si la scène contient au moins un `Model3d`, une `Camera3d` un `Billboard` ou un `ScatterField` :
/// elle s'affiche en 3D.
#[must_use]
pub fn has_3d(world: &mut World) -> bool {
    world
        .query_filtered::<(), se_ecs::query::Or<(
            se_ecs::query::With<Model3d>,
            se_ecs::query::With<se_ecs::Camera3d>,
            se_ecs::query::With<se_character::Character>,
            se_ecs::query::With<ScatterField>,
            se_ecs::query::With<Maille>,
            se_ecs::query::With<Billboard>,
            se_ecs::query::With<se_ecs::Environment>,
            se_ecs::query::With<se_ecs::Water>,
            se_ecs::query::With<se_ecs::LiquidTank>,
            se_ecs::query::With<se_ecs::WindCloth>,
            se_ecs::query::Or<(
                se_ecs::query::With<se_ecs::GrassField>,
                se_ecs::query::With<se_ecs::Planting>,
            )>,
            se_ecs::query::With<se_ecs::ParticleEmitter>,
            se_ecs::query::Or<(
                se_ecs::query::With<se_ecs::SmokeFire>,
                se_ecs::query::With<se_ecs::LooseDebris>,
            )>,
            se_ecs::query::With<se_ecs::Decal3d>,
            se_ecs::query::Or<(
                se_ecs::query::With<se_destruction::Breakable>,
                se_ecs::query::With<se_destruction::Rubble>,
                se_ecs::query::With<se_destruction::SoftBody>,
            )>,
        )>>()
        .iter(world)
        .next()
        .is_some()
}

/// Position de la caméra de la scène : première vue en écran partagé, sinon première caméra.
fn scene_eye(world: &mut World, alpha: f32) -> Option<DVec3> {
    let view = crate::split_view::views_3d(world).first().map(|v| v.entity);
    let entity = view.or_else(|| {
        world
            .query_filtered::<(Entity, Option<&se_core::SceneOrder>), se_ecs::query::With<se_ecs::Camera3d>>()
            .iter(world)
            .min_by_key(|(e, o)| (o.map_or(u64::MAX, |o| o.0), e.index_u32()))
            .map(|(e, _)| e)
    })?;
    let entity = world.get_entity(entity).ok()?;
    let place = interpolated_transform3d(&entity, alpha)?;
    // Une caméra à bord voit depuis son vaisseau (phase 170).
    Some(se_space::view::shown_position(world, &place).position())
}

/// Rassemble caméra, lumière et modèles (positions interpolées avec `alpha`).
///
/// # Errors
/// Modèle `.glb` introuvable ou invalide.
pub fn collect_3d<E>(
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    load: &mut impl FnMut(&Path) -> Result<ModelId, E>,
) -> Result<Scene3d>
where
    E: std::error::Error + Send + Sync + 'static,
{
    // Phase 170 : les passagers et la caméra sont montrés dans leur vaisseau.
    let aboard = se_space::view::show_aboard(world);
    let eye = models.eye.or_else(|| scene_eye(world, alpha));
    let space = eye.and_then(|eye| crate::space_view::look(world, eye, alpha));
    if let Some(space) = &space {
        models.overlay.extend(space.globes.iter().cloned());
    }
    models.far = (space.as_ref()).map(|s| if s.far { crate::space_view::FAR } else { 0.0 });
    let scene = collect_scene(world, registry, alpha, models, load);
    aboard.leave(world);
    let mut scene = scene?;
    if let Some(space) = space {
        if let Some(far) = models.far.filter(|f| *f > 0.0) {
            for camera in (scene.camera.iter_mut()).chain(scene.views.iter_mut().map(|v| &mut v.1))
            {
                camera.far = camera.far.max(far);
            }
        }
        if let Some(sky) = &mut scene.sky {
            sky.vacuum = space.vacuum;
            sky.planet = space.below;
            sky.eclipsed = space.eclipsed(sky.to_sun());
            scene.light = sky.light();
        }
    }
    Ok(scene)
}

fn collect_scene<E>(
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    load: &mut impl FnMut(&Path) -> Result<ModelId, E>,
) -> Result<Scene3d>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let origin = models.origin;
    let mut scene = Scene3d {
        camera: None,
        photo: None,
        views: Vec::new(),
        light: DirectionalLight::default(),
        instances: InstanceList::default(),
        settings: None,
        billboards: Vec::new(),
        animations: Vec::new(),
        entities: Vec::new(),
        moving: MovingSet::default(),
        crowd_bounds: None,
        origin,
        characters: Vec::new(),
        people: Vec::new(),
        joint_palette: Vec::new(),
        wheels: Vec::new(),
        part_labels: Vec::new(),
        car_lamps: Vec::new(),
        morph_weights: Vec::new(),
        flesh: crate::flesh_view::FleshFrame::default(),
        sky: None,
        living: None,
        wipers: Vec::new(),
        cabin: None,
        clouds: None,
        water: Vec::new(),
        tanks: Vec::new(),
        grass: Vec::new(),
        swarms: Vec::new(),
        time: 0.0,
        shader_requests: Vec::new(),
        profile_requests: Vec::new(),
        particles: Vec::new(),
        volumes: Vec::new(),
        obstacles: Vec::new(),
        grounds: Vec::new(),
        decals: Vec::new(),
        style: se_render::StyleSettings::default(),
        quality: None,
        point_lights: Vec::new(),
        baked: None,
        reflection_probe: None,
        wind: None,
        wind_map: None,
        flags: Vec::new(),
        instant: 0.0,
        alpha,
        revision: 0,
        edited: false,
    };
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    // Client en réseau : l'heure affichée avance à chaque image ; sinon, tick par tick.
    let time = world
        .get_resource::<crate::flag_view::DisplayClock>()
        .map_or_else(|| se_core::effect_time(world), |clock| clock.0 as f32);
    scene.time = time;
    // Le champ est celui du dernier tick ; l'image montre un instant entre les deux derniers.
    scene.wind = world
        .get_resource::<se_wind::WindField>()
        .map(|field| field.later((alpha - 1.0) * step));
    scene.instant = match world.get_resource::<crate::flag_view::DisplayClock>() {
        Some(clock) => clock.0,
        None => {
            let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
            (tick as f64 + f64::from(alpha) - 1.0) * f64::from(step)
        }
    };
    let mut light_found = false;
    let effects = crate::smoke_fire::EffectClock::new(world);
    scene.volumes.extend(
        crate::smoke_fire::heat_volumes(world, effects.wind, time)
            .into_iter()
            .map(|mut fire| {
                fire.position = (fire.position.as_dvec3() - origin).as_vec3();
                fire
            }),
    );
    // Chemin rapide (phase 65) : les `Model3d` sont lus par une requête typée, sans chercher
    // une vingtaine de composants rares sur chaque entité (≈ 450 ns par entité : 23 ms par
    // image pour une ville de 50 000 pièces). Même ordre qu'avant : celui de la scène.
    let advanced = se_anim::advanced_anim_entities(world);
    // Phase 127 : objets tenus, placés d'après la pose affichée de la main.
    let held = se_anim::held_transforms(world, alpha.clamp(0.0, 1.0));
    // Lignes en colonnes ; seul l'ordre (16 octets par ligne) est trié. Matériaux et
    // animations, rares dans une grande scène, sont rangés à part.
    // Phase 146 : une liste qui n'a pas changé resert.
    models.notice_new_files(false);
    // Une pose calculée sans `Animator` change l'image sans changer de composant.
    let posed_alone = advanced.iter().any(|e| {
        world
            .get_entity(*e)
            .is_ok_and(|e| e.contains::<Model3d>() && !e.contains::<Animator>())
    });
    if posed_alone | models.any_repaired() | models.patines.changed() {
        models.kept.forget();
    }
    // Première personne : le joueur ne voit pas son propre corps.
    let own = world
        .get_resource::<se_camera::solo::HiddenBody>()
        .and_then(|h| h.0);
    let hidden = models.hidden.or(own);
    let lent = models.kept.lend(world, alpha, (hidden, origin), &held);
    let collected = lent.is_none();
    if !collected {
        for entity in models.kept.moving() {
            scene.moving.insert(*entity);
        }
    }
    let mut moving = Vec::new();
    // Modèles relus seuls, le reste de la liste resservant.
    let mut again = Vec::new();
    (scene.instances, scene.entities) = match lent {
        Some(lent) => {
            again = lent.again;
            (lent.instances, lent.entities)
        }
        None => models.kept.buffers(),
    };
    scene.edited = !again.is_empty();
    let mut order: Vec<((bool, u64, u32), u32)> = Vec::new();
    let mut rows: Vec<(Entity, ModelId, Transform3d, [f32; 4], u32, ArchetypeId)> = Vec::new();
    let mut extras: Vec<ModelExtras> = Vec::new();
    {
        type Row = (
            Entity,
            Option<&'static se_core::SceneOrder>,
            &'static Model3d,
            Option<&'static Transform3d>,
            Option<&'static se_core::PreviousTransform3d>,
            Option<&'static se_core::ShownPose>,
            Option<&'static se_ecs::Material3d>,
            Option<&'static Animator>,
            Option<(
                &'static se_ecs::Heat,
                Option<&'static se_physics::Collider3d>,
            )>,
            Option<&'static se_ecs::CrowdLook>,
            Option<&'static crate::wear_view::WornLook>,
            &'static se_ecs::archetype::Archetype,
        );
        let mut still = world.query_filtered::<Row, se_ecs::query::Without<Animator>>();
        let mut single = world.query_filtered::<Row, se_ecs::query::Without<Animator>>();
        let mut animated = world.query_filtered::<Row, se_ecs::query::With<Animator>>();
        // Les modèles animés sont relus à chaque image, après la liste gardée des autres.
        let listed = collected.then(|| still.iter(world));
        let count = listed.as_ref().map_or(0, ExactSizeIterator::len);
        order.reserve(count);
        rows.reserve(count);
        let single = single.iter_many(world, &again).flatten();
        let listed = listed.into_iter().flatten().chain(single);
        // Cache local chemin → modèle au hachage rapide (FNV).
        let mut ids: HashMap<&str, ModelId, std::hash::BuildHasherDefault<Fnv>> =
            HashMap::default();
        for (
            entity,
            scene_order,
            model,
            current,
            previous,
            shown,
            material,
            animator,
            heat,
            look,
            worn,
            archetype,
        ) in listed.chain(animated.iter(world))
        {
            if hidden == Some(entity) {
                continue;
            }
            let transform = match (held.get(&entity), current, previous) {
                (Some(t), ..) => *t,
                _ if shown.is_some() => shown
                    .map(|s| s.before.lerp(&s.now, alpha.clamp(0.0, 1.0)))
                    .unwrap_or_default(),
                (None, Some(c), Some(p)) => p.0.lerp(c, alpha.clamp(0.0, 1.0)),
                (None, Some(c), None) => *c,
                _ => Transform3d::default(),
            }
            .seen_from(origin);
            let between = crate::model_cache::is_moving(current, previous);
            if animator.is_none() && (between || held.contains_key(&entity)) {
                moving.push(entity);
            }
            if animator.is_some() || between || advanced.contains(&entity) {
                scene.moving.insert(entity);
            }
            // Phase 172 : une matière Patine habille une copie du modèle.
            let dressed = (material.and_then(|m| m.patine.as_ref())).and_then(|patine| {
                let scale = transform.scale;
                (models.patines).dressed(&models.asset_root, &model.model, patine, scale)
            });
            // Posé os par os, il quitte la foule et ses couleurs par pièce.
            let dressed = dressed.or_else(|| {
                let look = look.filter(|_| advanced.contains(&entity))?;
                (models.outfits).dressed(&models.asset_root, &model.model, look)
            });
            let id = match dressed {
                Some(name) => models.get_or_load(&name, load)?,
                None => match ids.get(model.model.as_str()) {
                    Some(id) => *id,
                    None => {
                        if models.arriving(&model.model) {
                            // Un arbre entaillé garde son ancienne forme le temps que la
                            // nouvelle pousse.
                            let Some(id) = models.trees.meanwhile(entity) else {
                                continue;
                            };
                            id
                        } else {
                            let id = models.get_or_load(&model.model, load)?;
                            ids.insert(model.model.as_str(), id);
                            id
                        }
                    }
                },
            };
            let heat = heat.and_then(|(heat, collider)| {
                crate::effects3d::heat_look(&transform, collider, heat)
            });
            let worn = worn.map(|w| w.skin);
            let some = material.is_some() || heat.is_some() || worn.is_some();
            let extra = if some || animator.is_some() {
                extras.push(ModelExtras {
                    material: crate::effects3d::hot_material(material, heat, worn),
                    animator: animator.map(|a| (a.clip.clone(), a.time, a.speed, a.looping)),
                });
                (extras.len() - 1) as u32
            } else {
                u32::MAX
            };
            order.push((
                (
                    animator.is_some(),
                    scene_order.map_or(u64::MAX, |o| o.0),
                    entity.index_u32(),
                ),
                rows.len() as u32,
            ));
            rows.push((entity, id, transform, model.tint, extra, archetype.id()));
        }
    }
    let repaired: Vec<String> = (models.missing.names())
        .filter(|name| models.patines.readable(name))
        .map(str::to_owned)
        .collect();
    for file in repaired {
        models.missing.found(&file);
    }
    for (file, path, message) in models.patines.problems() {
        let message =
            se_core::missing_asset_message(&models.asset_root, "matière", &file, &message);
        models.missing.fail(&file, &path, message);
    }
    order.sort_unstable_by_key(|o| o.0);
    let extra_time = alpha.clamp(0.0, 1.0) * step;
    let still = order.partition_point(|o| !o.0.0);
    let ranks = order[..still]
        .iter()
        .map(|((_, order, index), _)| (*order, *index));
    let ranks: Vec<crate::model_cache::Rank> = ranks.collect();
    let archetypes: Vec<ArchetypeId> = (order[..still].iter())
        .map(|(_, row)| rows[*row as usize].5)
        .collect();
    let mut lasting = !posed_alone;
    scene.instances.reserve(order.len());
    scene.entities.reserve(order.len());
    // Animation avancée (phase 31) : poses calculées sur le CPU, à l'instant affiché.
    let posed: Vec<(Entity, Transform3d)> = order
        .iter()
        .map(|(_, row)| &rows[*row as usize])
        .filter(|r| advanced.contains(&r.0))
        .map(|r| {
            let mut place = r.2;
            place.set_position(place.position() + origin);
            (r.0, place)
        })
        .collect();
    // Phase 199 : les bêtes posent leurs pas d'après la place qu'elles ont à cette image.
    let watcher =
        (models.watched_from.map(|p| p.as_dvec3() + origin)).or_else(|| scene_eye(world, alpha));
    se_anim::beast::step_beasts(world, &posed, watcher, scene.instant);
    let mut poses = se_anim::entity_palettes(world, &posed, extra_time).into_iter();
    for (k, (_, row)) in order.into_iter().enumerate() {
        let (entity, id, transform, tint, extra, archetype) = rows[row as usize];
        let mut extra = extras.get_mut(extra as usize).map(std::mem::take);
        let mut matrix = transform.matrix();
        if extra.as_ref().is_some_and(|e| e.animator.is_some())
            && !advanced.contains(&entity)
            && let Some(lean) = se_anim::gale::wind_lean(world, entity, &matrix, origin)
        {
            matrix = lean * matrix;
        }
        let joints = if advanced.contains(&entity) {
            poses
                .next()
                .flatten()
                .filter(|p| !p.is_empty())
                .and_then(|p| {
                    let start = u32::try_from(scene.joint_palette.len()).ok()?;
                    let count = u32::try_from(p.len()).ok()?;
                    scene.joint_palette.extend(p);
                    Some([start, count])
                })
        } else {
            None
        };
        let (material, shader) = match extra.as_mut().and_then(|e| e.material.take()) {
            Some((m, shader)) => (Some(m), shader),
            None => (None, None),
        };
        let instance = ModelInstance {
            tint,
            joints,
            material,
            ..ModelInstance::new(id, matrix)
        };
        let place = if !collected && k < still {
            let list = (&mut scene.instances, &mut scene.entities);
            (models.kept).put(list, (ranks[k], entity, archetype), instance)
        } else {
            scene.instances.push(instance);
            scene.entities.push(entity);
            scene.instances.len() - 1
        };
        if let Some(path) = shader {
            // Un shader change l'image sans changer de composant.
            lasting &= k >= still;
            scene.shader_requests.push((place, path));
        }
        // Sans palette CPU, le GPU échantillonne l'`Animator`.
        if joints.is_none()
            && let Some((clip, time, speed, looping)) = extra.and_then(|e| e.animator)
        {
            // Temps interpolé entre deux ticks, comme les positions.
            let time = time + extra_time * speed;
            scene.animations.push((place, clip, time, looping));
        }
    }
    if collected {
        scene.instances.settle(still);
        models
            .kept
            .remember((still, ranks, archetypes), moving, lasting);
        models.trees.refresh();
    } else if scene.edited {
        models.kept.follow_moving(moving);
        if !lasting {
            models.kept.expire();
        }
        models.trees.refresh();
    }
    scene.revision = models.kept.revision();
    // Écran partagé : caméras des joueurs. Une seule : elle devient la caméra de la scène.
    for view in crate::split_view::views_3d(world) {
        let Ok(entity) = world.get_entity(view.entity) else {
            continue;
        };
        let transform = interpolated_transform3d(&entity, alpha).unwrap_or_default();
        if let Some(camera) = entity.get::<se_ecs::Camera3d>() {
            let camera = to_render_camera(&transform, camera, origin);
            if scene.camera.is_none() {
                scene.camera = Some(camera);
                scene.photo = entity.get().cloned();
            }
            scene.views.push((view.rect, camera));
        }
    }
    if scene.views.len() < 2 {
        scene.views.clear();
    }
    for extra in std::mem::take(&mut models.overlay) {
        let id = models.get_or_load(&extra.model, load)?;
        scene.instances.push(ModelInstance {
            tint: extra.tint,
            ..ModelInstance::new(id, seen_matrix(extra.transform, origin))
        });
        scene.entities.push(Entity::PLACEHOLDER);
    }
    if let Some(eye) = models.eye.or_else(|| scene_eye(world, alpha)) {
        let eye = (eye - origin).as_vec3();
        models.trees.animate(&mut scene, &mut models.kept, eye);
    }
    // Phase 155 : une lampe éclaire selon sa tension.
    for (entity, part) in crate::electric_view::lamps(world) {
        if let Some(place) = models.kept.place(entity, &scene.entities)
            && let Some(instance) = scene.instances.get_mut(place)
        {
            if let Some(look) = world.get::<se_ecs::Material3d>(entity) {
                let mut look = crate::effects3d::material_override(look);
                look.emissive = (Vec3::from(look.emissive) * part).to_array();
                instance.material = Some(look);
            } else {
                // Sans matériau à elle, c'est la lumière dessinée dans son modèle qui baisse :
                // l'abat-jour de `@lampadaire` s'éteint avec le courant.
                let look = instance
                    .material
                    .get_or_insert(se_render::MaterialOverride {
                        keep_model_color: true,
                        ..se_render::MaterialOverride::default()
                    });
                look.glow = part.dot(Vec3::new(0.2126, 0.7152, 0.0722));
            }
        }
    }
    // Composants rares (personnages, caméra, lumières, effets…), dans l'ordre de la scène.
    let real = real_light(world, &models.asset_root);
    let rare = rare_entities(world, registry);
    let (mut waters, mut tanks) = (Vec::new(), Vec::new());
    for entity in rare {
        let Ok(entity_ref) = world.get_entity(entity) else {
            continue;
        };
        let place = held
            .get(&entity)
            .copied()
            .or_else(|| interpolated_transform3d(&entity_ref, alpha))
            .unwrap_or_default();
        let transform = place.seen_from(origin);
        if let Some(character) = entity_ref.get::<se_character::Character>()
            && hidden != Some(entity)
        {
            let Some(catalog) = models.catalog_or_missing() else {
                continue;
            };
            let asset_root = models.asset_root.clone();
            let mut load_part = |path: &str| models.get_or_load(path, load);
            let character = match entity_ref.get::<se_ecs::Clothes>() {
                Some(clothes) => std::borrow::Cow::Owned(undressed(character, clothes)),
                None => std::borrow::Cow::Borrowed(character),
            };
            let mut slot = crate::character_view::push_character(
                &mut scene.instances,
                &catalog,
                &character,
                (scene.wind.as_ref())
                    .and_then(|w| {
                        se_anim::gale::character_lean(w, &entity_ref, &transform.matrix(), origin)
                    })
                    .unwrap_or(glam::Mat4::IDENTITY)
                    * transform.matrix(),
                (
                    entity_ref.get::<se_character::Figure>(),
                    entity_ref.get::<se_character::LipSync>(),
                ),
                (&mut scene.people, &asset_root),
                &mut load_part,
            )?;
            scene.moving.insert(entity);
            // Une entité par instance : le chemin foule (phase 33) les parcourt ensemble.
            scene.entities.resize(scene.instances.len(), entity);
            slot.clip = entity_ref.get::<Animator>().map(|a| {
                let time = a.time + alpha.clamp(0.0, 1.0) * step * a.speed;
                (a.clip.clone(), time, a.looping)
            });
            slot.entity = Some(entity);
            slot.cloth = entity_ref.get::<se_character::Cloth>().cloned();
            scene.characters.push(slot);
        }
        if let Some(b) = entity_ref.get::<Billboard>()
            && !b.image.is_empty()
        {
            let id = models.get_or_load(&b.image, load)?;
            scene.moving.insert(entity);
            scene.billboards.push(BillboardItem {
                entity,
                model: id,
                position: transform.translation,
                size: [b.size[0] * transform.scale.x, b.size[1] * transform.scale.y],
                facing: match b.mode {
                    BillboardMode::Cylindrical => Facing::Cylindrical,
                    BillboardMode::Spherical => Facing::Spherical,
                    BillboardMode::Fixed => Facing::Fixed,
                },
                rotation: transform.quat(),
                tint: b.color,
            });
        }
        if scene.camera.is_none()
            && let Some(camera) = entity_ref.get::<se_ecs::Camera3d>()
        {
            scene.camera = Some(to_render_camera(&place, camera, origin));
            scene.photo = entity_ref.get().cloned();
        }
        if scene.settings.is_none()
            && let Some(settings) = entity_ref.get::<RenderSettings>()
        {
            scene.settings = Some(settings.clone());
        }
        if let Some(emitter) = entity_ref.get::<se_ecs::ParticleEmitter>() {
            let mut system =
                crate::effects3d::particle_system(entity.to_bits(), transform.matrix(), emitter);
            if let Some(wind) = &scene.wind {
                let at = place.translation + Vec3::Y * 0.5;
                system.params.wind = wind.at(at);
                system.params.wind_above = wind.at(at + Vec3::Y * 8.0);
            }
            system.params.start = effects.start(entity, entity_ref.get(), time);
            scene.particles.push(system);
        }
        if let Some(fire) = entity_ref.get::<se_ecs::SmokeFire>() {
            let start = effects.start(entity, entity_ref.get(), time);
            let stop = entity_ref
                .get::<se_ecs::EffectStart>()
                .and_then(|s| s.stop.map(|stop| stop - s.start));
            // Vent moyen du lieu, à hauteur de flamme : une image isolée rejoue tout le panache, une
            // rafale d'un instant le coucherait en entier.
            let wind = scene.wind.as_ref().map_or(effects.wind, |w| {
                w.mean_at(place.translation + Vec3::Y * 2.0)
            });
            scene.volumes.extend(crate::smoke_fire::volume_system(
                (entity.to_bits(), transform.translation),
                fire,
                (start, stop.filter(|_| !effects.shows(entity))),
                wind,
            ));
        }
        if let Some(decal) = entity_ref.get::<se_ecs::Decal3d>() {
            scene
                .decals
                .push(crate::effects3d::decal_instance(transform.matrix(), decal));
        }
        if let Some(style) = entity_ref.get::<se_ecs::RenderStyle>() {
            scene.style = crate::effects3d::style_settings(style);
        }
        if let Some(quality) = entity_ref.get::<se_ecs::AdvancedRendering>() {
            scene.quality = Some(*quality);
        }
        if scene.sky.is_none()
            && let Some(env) = entity_ref.get::<se_ecs::Environment>()
        {
            scene.sky = Some(sky_from_environment(env, time));
            scene.living = entity_ref
                .get::<se_ecs::LivingSky>()
                .map(|sky| (sky.clone(), *env));
        }
        if let Some(water) = entity_ref.get::<se_ecs::Water>() {
            let ice = entity_ref
                .get::<se_ecs::IceCover>()
                .map_or(0.0, |i| i.thickness);
            waters.push((entity, water.clone(), transform.translation, ice));
        }
        if let Some(tank) = entity_ref.get::<se_ecs::LiquidTank>() {
            tanks.push((entity, tank.clone(), transform.translation));
        }
        if let Some(cloth) = entity_ref.get::<se_ecs::WindCloth>() {
            scene.flags.push(crate::flag_view::Flag {
                entity,
                cloth: cloth.clone(),
                placement: transform.matrix(),
            });
        }
        if let Some(grass) = entity_ref.get::<se_ecs::GrassField>() {
            let mut patch = se_look::grass_patch(transform.translation, grass);
            patch.ground = models.grass_map(grass);
            // Carte absente ou abîmée : pas d'herbe plutôt qu'une nappe plate sur la route.
            if patch.ground.is_some() == grass.ground.is_some() {
                scene.grass.push(patch);
            }
        }
        if let Some(light) = entity_ref.get::<se_ecs::PointLight>() {
            let mut lamp = crate::lamp_view::lamp(light, &transform);
            let flux = if real { se_look::flux_kept(light) } else { 1.0 };
            lamp.intensity *= flux;
            // Phase 155 : une lampe branchée éclaire selon sa tension.
            if let Some(part) = crate::electric_view::lamp_light(entity_ref.get(), entity_ref.get())
            {
                lamp.color *= part;
            }
            if !light.ies.is_empty() && !lamp.shape.is_area() {
                scene
                    .profile_requests
                    .push(crate::lamp_view::ProfileRequest {
                        light: scene.point_lights.len(),
                        path: light.ies.clone(),
                        lumens: light.lumens.map(|l| l * flux),
                    });
            }
            // Ampoule, boule, lanterne : la lumière part du dedans de l'objet lumineux, qui ne lui
            // fait pas d'ombre.
            // Une lampe sans modèle n'a pas d'instance à elle : la chercher parcourrait toute la foule.
            if (entity_ref.contains::<Model3d>()
                || entity_ref.contains::<se_character::Character>())
                && let Some(place) = models.kept.place(entity, &scene.entities)
                && let Some(look) = scene
                    .instances
                    .get_mut(place)
                    .and_then(|i| i.material.as_mut())
                && Vec3::from(look.emissive).max_element() > 0.0
            {
                look.lamp = true;
            }
            if lamp.modelled {
                let mut model = |path: &str| models.get_or_load(path, load);
                crate::lamp_view::push_surface(
                    &mut scene.instances,
                    &lamp,
                    &transform,
                    &mut model,
                )?;
                scene.entities.resize(scene.instances.len(), entity);
            }
            scene.point_lights.push(lamp);
        }
        if scene.reflection_probe.is_none() && entity_ref.contains::<se_ecs::ReflectionProbe>() {
            scene.reflection_probe = Some(ReflectionProbe {
                position: transform.translation,
            });
        }
        if scene.baked.is_none()
            && models.still.is_none()
            && let Some(baked) = entity_ref.get::<se_ecs::BakedLighting>()
            && baked.enabled
        {
            scene.baked = models.lights.get(&models.asset_root, &baked.file);
        }
        if !light_found && let Some(light) = entity_ref.get::<se_ecs::DirectionalLight>() {
            light_found = true;
            scene.light = se_look::sun(light);
        }
    }
    if !scene.characters.is_empty() {
        let online = world.contains_resource::<crate::flag_view::DisplayClock>();
        let targets = crate::face_view::looked_at(world, &scene.characters, origin, online);
        let bodies: Vec<glam::Mat4> = (scene.characters.iter())
            .map(|s| {
                scene
                    .instances
                    .get(s.first)
                    .map_or(glam::Mat4::IDENTITY, |i| i.transform)
            })
            .collect();
        let moment = crate::face_view::Moment {
            now: scene.instant,
            ahead: alpha.clamp(0.0, 1.0) * step,
            eye: (models.watched_from).or(scene.camera.map(|c| c.position)),
            online,
        };
        models
            .faces
            .animate(world, (&mut scene.characters, &bodies), &targets, moment);
    }
    // L'œil n'est connu qu'une fois la caméra trouvée, sauf si une capture impose le sien.
    let eye = (models.watched_from)
        .or(scene.camera.map(|c| c.position))
        .unwrap_or_default();
    if crate::electric_view::any(world) {
        let cube = models.get_or_load("@cube", load)?;
        let (wires, lights) = crate::electric_view::wires_and_bolts(world, eye, scene.origin, cube);
        scene
            .entities
            .extend(std::iter::repeat_n(Entity::PLACEHOLDER, wires.len()));
        scene.instances.extend(wires);
        scene.point_lights.extend(lights);
    }
    if crate::rope_view::any(world) {
        let mut piece = |name: &str| models.get_or_load(name, load);
        let pieces = crate::rope_view::Pieces {
            rope: piece("@corde")?,
            cable: piece("@cable")?,
            cord: piece("@cordon")?,
            link: piece("@maillon")?,
        };
        let view = (eye, scene.origin);
        models
            .ropes
            .draw(world, view, scene.instant, pieces, &mut scene.instances);
        scene
            .entities
            .resize(scene.instances.len(), Entity::PLACEHOLDER);
    }
    if crate::flock_view::any(world) {
        (models.flocks).draw(world, (eye, scene.origin), scene.instant, &mut scene.swarms);
    }
    if crate::machine_view::any(world) {
        let mut views = std::mem::take(&mut models.machines);
        let mut piece = |name: &str| models.get_or_load(name, load);
        let pieces = crate::machine_view::Pieces {
            cord: piece("@cordon")?,
            link: piece("@maillon")?,
            cube: piece("@cube")?,
        };
        let moving = views.draw(
            world,
            (eye, scene.origin),
            alpha,
            pieces,
            &mut piece,
            &mut scene.instances,
            &mut scene.entities,
        );
        models.machines = views;
        for entity in moving? {
            scene.moving.insert(entity);
        }
    }
    crate::tyre_view::show(world, &mut scene, eye, alpha);
    let mut flows = crate::flow_view::pictures(world, (eye + origin.as_vec3(), origin), alpha);
    flows.extend(crate::drops_view::pictures(world, origin, alpha));
    let clock = crate::liquid_view::ViewClock {
        alpha,
        seconds: scene.instant,
        image: scene.time,
    };
    (scene.water, scene.tanks) =
        crate::liquid_view::surfaces(world, waters, tanks, clock, flows, &mut scene.point_lights);
    if scene.water.iter().any(|w| w.sea.is_some()) {
        let mut spray = world
            .remove_resource::<crate::spray_view::Spray>()
            .unwrap_or_default();
        let wind = scene.wind.as_ref();
        // Un casque ou un écran partagé regarde de plusieurs côtés à la fois.
        let alone = models.watched_from.is_none() && scene.views.is_empty();
        let gaze = (scene.camera.filter(|_| alone))
            .and_then(|c| crate::spray_view::Gaze::new(c.target - c.position, c.fov_y));
        spray.show(
            &scene.water,
            (eye, origin, gaze),
            |at| wind.map_or(Vec3::ZERO, |w| w.at(at)),
            scene.instant,
            &mut scene.particles,
        );
        world.insert_resource(spray);
    }
    // L'environnement décide du soleil (heure, saison, nuages).
    if let Some(sky) = &scene.sky {
        scene.light = sky.light();
    }
    // Un objet qui vient de s'arrêter a encore bougé depuis l'image précédente : il termine
    // son dernier pas interpolé.
    let moving = scene.moving.clone();
    scene
        .moving
        .merge(&std::mem::replace(&mut models.moved_before, moving));
    models.missing.publish(world);
    crate::model_notes::publish(world);
    Ok(scene)
}

/// Matériau et animation d'un `Model3d` (rares : rangés à part pendant la collecte).
#[derive(Default)]
struct ModelExtras {
    material: Option<(se_render::MaterialOverride, Option<String>)>,
    animator: Option<(String, f32, f32, bool)>,
}

/// Hachage FNV-1a (chemins de modèles : courts, nombreux, sans risque d'attaque).
#[derive(Default)]
struct Fnv(u64);

impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325
        } else {
            self.0
        };
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
    }
}

/// Entités de la scène portant un composant de rendu autre que `Model3d`, dans l'ordre de
/// la scène (comme [`se_core::scene_entities`]).
fn rare_entities(world: &mut World, registry: &ComponentRegistry) -> Vec<Entity> {
    use se_ecs::query::{Or, With};
    let mut q = world.query_filtered::<(Entity, Option<&se_core::SceneOrder>), Or<(
        With<se_character::Character>,
        With<Billboard>,
        With<se_ecs::Camera3d>,
        With<RenderSettings>,
        With<se_ecs::ParticleEmitter>,
        With<se_ecs::Decal3d>,
        With<se_ecs::RenderStyle>,
        With<se_ecs::AdvancedRendering>,
        With<se_ecs::Environment>,
        With<se_ecs::Water>,
        Or<(With<se_ecs::LiquidTank>, With<se_ecs::WindCloth>)>,
        With<se_ecs::GrassField>,
        With<se_ecs::PointLight>,
        Or<(With<se_ecs::ReflectionProbe>, With<se_ecs::BakedLighting>)>,
        Or<(With<se_ecs::DirectionalLight>, With<se_ecs::SmokeFire>)>,
    )>>();
    let mut list: Vec<(u64, u32, Entity)> = q
        .iter(world)
        .map(|(e, o)| (o.map_or(u64::MAX, |o| o.0), e.index_u32(), e))
        .collect();
    list.retain(|(_, _, e)| registry.has_any(world, *e));
    list.sort_unstable();
    list.into_iter().map(|(_, _, e)| e).collect()
}

/// Matrice placée dans le monde, mesurée depuis `origin`.
fn seen_matrix(mut transform: glam::Mat4, origin: DVec3) -> glam::Mat4 {
    let at = transform.w_axis.truncate().as_dvec3() - origin;
    transform.w_axis = at.as_vec3().extend(1.0);
    transform
}

/// Niveau de qualité effectif : `auto` suit la carte graphique détectée.
fn quality_of(settings: Option<&RenderSettings>, detected: Quality) -> Quality {
    match settings.and_then(|s| s.quality).unwrap_or_default() {
        RenderQuality::Auto => detected,
        RenderQuality::Low => Quality::Low,
        RenderQuality::Medium => Quality::Medium,
        RenderQuality::High => Quality::High,
        RenderQuality::Ultra => Quality::Ultra,
    }
}

/// Dit aux liquides versés d'où l'image les regarde : ils règlent leur finesse sur la taille d'un
/// pixel. Avec plusieurs vues, chacune compte : tout reste au plus fin.
pub(crate) fn watch_liquids(
    world: &mut World,
    views: &[Camera3d],
    origin: DVec3,
    size: (u32, u32),
) {
    let eye = match views {
        [camera] => Some(se_detail::Eye::new(
            origin + camera.position.as_dvec3(),
            camera.target - camera.position,
            camera.fov_y,
            size.0.max(1) as f32,
            size.1.max(1) as f32,
        )),
        _ => None,
    };
    world.insert_resource(se_liquid::LiquidEye(eye));
}

/// Finesse des liquides versés à ce niveau : au plus bas, ils restent des gouttes.
fn liquid_detail(quality: Quality) -> se_liquid::LiquidDetail {
    let cells = match quality {
        Quality::Low => return se_liquid::LiquidDetail::Drops,
        Quality::Medium => 6_000,
        Quality::High => 16_000,
        Quality::Ultra => 40_000,
    };
    se_liquid::LiquidDetail::Full { cells, live: true }
}

/// Échelle de lumière du projet (phase 186), lue une fois dans ses assets.
pub(crate) fn project_light(
    world: &mut World,
    asset_root: &Path,
) -> Option<se_ecs::LightScaleMode> {
    let path = se_core::asset_path(asset_root, se_ecs::RENDER_FILE);
    se_ecs::ProjectRender::load(world, &path).light_scale
}

/// La scène à dessiner suit-elle la vraie échelle de lumière (phase 186) ?
fn real_light(world: &mut World, asset_root: &Path) -> bool {
    let scene = world.query::<&RenderSettings>().iter(world).next();
    let scale = match scene.and_then(|s| s.light_scale) {
        None => project_light(world, asset_root),
        own => own,
    };
    scale == Some(se_ecs::LightScaleMode::Real)
}

/// Réglages effectifs : préréglage (`auto` → `detected`) puis surcharges du composant.
///
/// # Errors
/// Surcharge incompatible avec les réglages du moteur (ne devrait pas arriver : les noms des
/// champs sont vérifiés par un test).
pub fn resolve_post(
    settings: Option<&RenderSettings>,
    detected: Quality,
) -> Result<PostSettings, String> {
    let preset = PostSettings::preset(quality_of(settings, detected));
    let Some(settings) = settings else {
        return Ok(preset);
    };
    let preset = if settings.light_scale == Some(se_ecs::LightScaleMode::Real) {
        preset.for_real_light()
    } else {
        preset
    };
    let mut base = serde_json::to_value(&preset).map_err(|e| e.to_string())?;
    let mut over = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    if let Some(map) = over.as_object_mut() {
        map.remove("quality");
    }
    merge_json(&mut base, over);
    serde_json::from_value(base).map_err(|e| format!("réglages de rendu invalides : {e}"))
}

/// Lignes calculées en 3D sur un téléphone, avant agrandissement. Un écran de 15 cm en a 1080 ou
/// plus : la différence s'y voit à peine, et le calcul est divisé par deux.
const PHONE_LINES: f32 = 720.0;
/// Temps d'image visé sur un téléphone (40 FPS) : 30 FPS restent tenus quand il chauffe.
const PHONE_FRAME_MS: f32 = 25.0;
/// Échelle la plus basse de la qualité automatique : 486 lignes sur 1080.
const PHONE_LEAST_SCALE: f32 = 0.45;

/// Réglages d'une scène sur un téléphone (phase 147) : le préréglage choisi pour un PC devient
/// « bas » ; les effets réglés un à un par le créateur restent. La 3D se calcule sur
/// [`PHONE_LINES`] lignes au plus, l'interface sur toutes celles de l'écran (`screen`), et la
/// qualité baisse toute seule si le téléphone ne suit pas, ou chauffe.
fn phone_settings(settings: &RenderSettings, screen: (u32, u32)) -> RenderSettings {
    let mut out = RenderSettings {
        quality: Some(RenderQuality::Low),
        ..settings.clone()
    };
    let lines = screen.0.min(screen.1).max(1) as f32;
    out.render_scale
        .get_or_insert((PHONE_LINES / lines).min(1.0));
    let budget = out.budget.get_or_insert_default();
    budget.enabled.get_or_insert(true);
    budget.target_ms.get_or_insert(PHONE_FRAME_MS);
    budget.min_render_scale.get_or_insert(PHONE_LEAST_SCALE);
    out
}

fn merge_json(base: &mut serde_json::Value, over: serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(slot) => merge_json(slot, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

/// Prépare les réglages de l'image : résolution, LUT (chargée depuis les assets si elle
/// change), et publie [`RenderInfo`] dans le monde pour l'outil MCP `get_render_settings`.
pub(crate) fn prepare_post(
    world: &mut World,
    gpu: &GpuContext,
    three: &mut Renderer3d,
    asset_root: &Path,
    (settings, quality): (Option<&RenderSettings>, Option<&se_ecs::AdvancedRendering>),
    screen: (u32, u32),
) -> PostSettings {
    let on_phone = world
        .get_resource::<se_platform::Platform>()
        .is_some_and(|p| p.device().mobile);
    let detected = if on_phone {
        Quality::Low
    } else {
        three.detected_quality()
    };
    let mut error = None;
    let for_phone =
        on_phone.then(|| phone_settings(settings.unwrap_or(&RenderSettings::default()), screen));
    let settings = for_phone.as_ref().or(settings);
    // Le préréglage choisi par le joueur passe devant celui du jeu ; ses effets réglés un à un
    // restent. L'éditeur peut imposer le sien à sa vue.
    let view = world.get_resource::<ViewQuality>().copied();
    let walking = view.is_some_and(|v| !v.playing);
    let player = world
        .get_resource::<crate::player_options::PlayerOptions>()
        .and_then(crate::player_options::PlayerOptions::quality);
    let chosen = match view {
        Some(view) if walking => Some(view_quality::to_walk(settings, view.quality)),
        _ => player
            .or(view.map(|v| v.quality))
            .map(|quality| view_quality::as_player(settings, quality))
            // Phase 175 : réglages trouvés en mesurant cette machine.
            .or_else(|| {
                let creator = settings.cloned().unwrap_or_default();
                crate::auto_tune::settings(world)
                    .map(|tuned| crate::auto_tune::knobs::over(&creator, tuned))
            }),
    };
    let settings = chosen.as_ref().or(settings);
    let scaled = project_light(world, asset_root)
        .filter(|_| settings.is_none_or(|s| s.light_scale.is_none()))
        .map(|scale| RenderSettings {
            light_scale: Some(scale),
            ..settings.cloned().unwrap_or_default()
        });
    let settings = scaled.as_ref().or(settings);
    let detail = liquid_detail(quality_of(settings, detected));
    if let Some(mut own) = world.get_resource_mut::<se_liquid::LiquidDetail>() {
        own.set_if_neq(detail);
    }
    let mut post = resolve_post(settings, detected).unwrap_or_else(|e| {
        error = Some(e);
        PostSettings::preset(detected)
    });
    if !walking || quality.is_some_and(|q| q.raytracing == se_ecs::RayTracing::Off) {
        apply_ray_tracing_mode(&mut post, quality);
    }
    if !walking && let Some(options) = world.get_resource::<crate::player_options::PlayerOptions>()
    {
        options.adjust(&mut post);
    }
    let wanted = post.color_grading.lut.clone();
    if wanted.as_deref() != three.lut_key() {
        let result = match &wanted {
            Some(rel) => ImageData::from_png_file(se_core::asset_path(asset_root, rel))
                .and_then(|img| three.set_lut(gpu, Some(rel), Some(&img)))
                .map_err(|e| format!("LUT « {rel} » : {e}")),
            None => three.set_lut(gpu, None, None).map_err(|e| e.to_string()),
        };
        if let Err(e) = result {
            error = Some(e);
            // Évite de retenter à chaque image : la LUT fautive est ignorée.
            let _ = three.set_lut(gpu, None, None);
            post.color_grading.lut = None;
        }
    } else if wanted.is_some() && three.lut_key().is_none() {
        post.color_grading.lut = None;
    }
    player_blur(world)(&mut post);
    // Phase 144 : accessibilité du joueur, par-dessus les réglages du jeu.
    post.color_matrix = crate::accessibility::current(world).color_matrix();
    let info = RenderInfo {
        gpu: gpu.adapter_summary(),
        detected_quality: detected.name().to_owned(),
        editor_quality: view.map(|_| post.quality.name().to_owned()),
        effective: serde_json::to_value(post.sanitized()).unwrap_or_default(),
        error,
        lueur: three.lueur_stats().to_json(),
        ray_tracing: three.ray_tracing_stats().to_json(),
        profile: three.profile().to_json(),
        // Phase 97 : la cadence est publiée par la boucle de la fenêtre, après la présentation.
        cadence: world
            .get_resource::<RenderInfo>()
            .map(|i| i.cadence.clone())
            .unwrap_or_default(),
        myriade: three.myriade_stats().to_json(),
        baked_light: baked_state(three),
    };
    if world.get_resource::<RenderInfo>() != Some(&info) {
        world.insert_resource(info);
    }
    post
}

/// Ce que la dernière image a fait de la lumière précalculée.
fn baked_state(three: &se_render::Renderer3d) -> serde_json::Value {
    let status = three.baked_status();
    serde_json::json!({
        "active": status.active,
        "reason": status.reason,
        "megabytes": (status.bytes as f64 / 1e5).round() / 10.0,
    })
}

/// Flou voulu par la caméra du joueur, par-dessus les réglages de la scène ; aucun si le joueur a
/// demandé moins de mouvement (phase 144).
pub(crate) fn player_blur(world: &World) -> impl Fn(&mut PostSettings) + use<> {
    let camera = world.get_resource::<se_ecs::CameraBlur>().copied();
    let reduced = crate::accessibility::current(world).reduced_motion;
    move |post| {
        if let Some(se_ecs::CameraBlur(blur)) = camera {
            post.motion_blur.enabled = blur > 0.0;
            post.motion_blur.intensity = blur;
        }
        post.motion_blur.enabled &= !reduced;
    }
}

/// Met à jour l'état de Lueur, de Myriade et du ray tracing (outils MCP `get_lueur`,
/// `get_myriade`, `get_ray_tracing`) et le profil de l'image (phase 91, `get_render_profile`)
/// dans [`RenderInfo`] après l'image.
pub(crate) fn publish_lueur(world: &mut World, gpu: &se_render::GpuContext, three: &Renderer3d) {
    crate::smoke_fire::publish(world, gpu, three);
    let state = three.lueur_stats().to_json();
    let lights = three.myriade_stats().to_json();
    let rt = three.ray_tracing_stats().to_json();
    let profile = three.profile().to_json();
    let baked = baked_state(three);
    if let Some(mut info) = world.get_resource_mut::<RenderInfo>()
        && (info.lueur != state
            || info.myriade != lights
            || info.ray_tracing != rt
            || info.profile != profile
            || info.baked_light != baked)
    {
        info.baked_light = baked;
        info.lueur = state;
        info.myriade = lights;
        // Phase 104 : état du ray tracing (outil MCP `get_ray_tracing`).
        info.ray_tracing = rt;
        info.profile = profile;
    }
}

/// Phase 104 : le mode de ray tracing d'`AdvancedRendering` (outil `set_raytracing`) passe
/// devant le préréglage ; `auto` (défaut) laisse le préréglage et les surcharges décider.
pub(crate) fn apply_ray_tracing_mode(
    post: &mut PostSettings,
    quality: Option<&se_ecs::AdvancedRendering>,
) {
    use se_ecs::RayTracing;
    let rt = &mut post.ray_tracing;
    match quality.map_or(RayTracing::Auto, |q| q.raytracing) {
        RayTracing::Auto => {}
        RayTracing::Off => rt.enabled = false,
        RayTracing::Shadows => {
            rt.enabled = true;
            rt.shadows = true;
            rt.reflections = false;
            rt.ao = false;
            rt.path_tracing = false;
        }
        RayTracing::Full => {
            rt.enabled = true;
            rt.shadows = true;
            rt.reflections = true;
            rt.ao = true;
            rt.path_tracing = false;
        }
        RayTracing::PathTracing => {
            rt.enabled = true;
            rt.path_tracing = true;
        }
    }
}

/// Charge un `.glb` dans le moteur 3D d'une fenêtre.
fn window_loader(
    renderer: &mut WindowRenderer,
) -> impl FnMut(&Path) -> Result<ModelId, se_render::RenderError> + '_ {
    |path| load_scene_model(path).and_then(|model| renderer.load_model(&model))
}

/// Dessine la scène 3D du monde dans la fenêtre.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
///
/// `dt` : secondes depuis l'image précédente (exposition auto, flou de mouvement).
pub fn render_window(
    renderer: &mut WindowRenderer,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    dt: f32,
) -> Result<(FrameStatus, usize)> {
    let (status, frame) = render_window_kept(renderer, world, registry, alpha, models, dt)?;
    let count = frame.object_count();
    frame.recycle(models);
    Ok((status, count))
}

/// Phase 122 : tout ce qu'il faut pour redessiner une image 3D de la fenêtre sans relire le
/// monde ECS.
pub struct WindowFrame {
    scene: Scene3d,
    agents: Vec<se_render::CrowdAgent>,
    movers: Vec<se_render::Mover>,
    views: Vec<(se_render::ViewRect, Camera3d)>,
    /// Une liste par vue, que les images intermédiaires déplacent ; une seule, prise à la
    /// scène, quand les vues partagent leurs objets.
    instances: Vec<InstanceList>,
    /// Écrans posés dans la scène, une liste par vue (phase 144).
    panels: Vec<Vec<se_render::Panel3d>>,
    settings: FrameSettings,
    blend: Option<crate::frame_blend::Blend3d>,
    /// Panneaux au départ et à l'arrivée des images intermédiaires.
    panel_moves: Vec<PanelMove>,
}

/// Vue et rang d'un panneau, puis ses deux états.
type PanelMove = ((usize, usize), [se_render::Panel3d; 2]);

impl WindowFrame {
    /// Image d'une seule vue.
    pub(crate) fn of(
        scene: Scene3d,
        (agents, movers): (Vec<se_render::CrowdAgent>, Vec<se_render::Mover>),
        camera: Camera3d,
        panels: Vec<Vec<se_render::Panel3d>>,
        settings: FrameSettings,
    ) -> Self {
        let views = vec![(se_render::ViewRect::FULL, camera)];
        let instances = (scene.view_instances(&views).into_iter())
            .map(std::borrow::Cow::into_owned)
            .collect();
        Self {
            scene,
            agents,
            movers,
            views,
            instances,
            panels,
            settings,
            blend: None,
            panel_moves: Vec::new(),
        }
    }

    /// Nombre d'objets et de personnages.
    #[must_use]
    pub fn object_count(&self) -> usize {
        self.instances.first().map_or(0, |list| list.len()) + self.agents.len()
    }

    /// Objets de la scène, sans les sprites tournés vers la caméra.
    fn objects(&self) -> (&InstanceList, usize) {
        match self.instances.first() {
            Some(list) if self.scene.billboards.is_empty() => (list, self.scene.flesh.own(list)),
            _ => (&self.scene.instances, self.scene.instances.len()),
        }
    }

    /// Rend la scène avant de lire l'image suivante : sa liste de modèles resservira
    /// ([`SceneModels::recycle`]).
    pub fn recycle(mut self, models: &mut SceneModels) {
        if self.scene.billboards.is_empty()
            && let Some(mut list) = self.instances.pop()
        {
            list.truncate(self.scene.entities.len());
            if let Some(blend) = &self.blend {
                blend.put_back(&mut list);
            }
            self.scene.instances = list;
        }
        models.recycle(self.scene);
    }

    /// Comme [`Self::recycle`], avec une copie : l'image reste à l'écran pendant que la
    /// suivante est lue.
    pub(crate) fn lend_copy(&self, models: &mut SceneModels) {
        if !models.kept.wants(self.scene.revision) {
            return;
        }
        let list = match self.instances.first() {
            Some(list) if self.scene.billboards.is_empty() => {
                let mut list = models.kept.copy_of(list);
                list.truncate(self.scene.flesh.own(&list));
                if let Some(blend) = &self.blend {
                    blend.put_back(&mut list);
                }
                list
            }
            _ => models.kept.copy_of(&self.scene.instances),
        };
        models
            .kept
            .give_back(self.scene.revision, list, self.scene.entities.clone());
    }

    /// Images à dessiner, une par vue.
    fn with_frames<R>(&self, draw: impl FnOnce(&[se_render::Frame3d<'_>]) -> R) -> R {
        let instances: Vec<_> = self
            .instances
            .iter()
            .map(std::borrow::Cow::Borrowed)
            .collect();
        draw(&self.scene.frames(
            &self.views,
            &instances,
            (&self.agents, &self.movers),
            &self.panels,
            &self.settings,
        ))
    }

    /// Dessine et présente l'image.
    fn draw(&self, renderer: &mut WindowRenderer) -> Result<FrameStatus, se_render::RenderError> {
        self.with_frames(|frames| match frames {
            [frame] => renderer.render_3d(frame),
            frames => {
                let rects: Vec<_> = self.views.iter().map(|(rect, _)| *rect).collect();
                renderer.render_split_3d(&rects, frames)
            }
        })
    }

    /// Phase 147 : dessine la première vue hors écran, pour compiler ce qu'elle montre. `drawing`
    /// est appelée une fois les shaders prêts, avant de dessiner. Renvoie le temps de compilation.
    pub(crate) fn warm_up(
        &self,
        gpu: &GpuContext,
        three: &mut Renderer3d,
        size: (u32, u32),
        drawing: impl Fn(),
    ) -> Result<std::time::Duration, se_render::RenderError> {
        self.with_frames(|frames| match frames.first() {
            Some(frame) => three.warm_up_with(gpu, size, frame, &drawing),
            None => Ok(std::time::Duration::ZERO),
        })
    }

    /// Phase 122, jeu en réseau : fait partir cette image, pas encore montrée, de l'état où
    /// `shown` a été dessinée en dernier ; [`Self::draw_toward`] avance ensuite vers la sienne.
    pub(crate) fn follow(&mut self, shown: &Self) {
        let cameras: Vec<Camera3d> = shown.views.iter().map(|v| v.1).collect();
        let next: Vec<Camera3d> = self.views.iter().map(|v| v.1).collect();
        let blend = crate::frame_blend::Blend3d::following(
            (&shown.scene, &shown.instances, &shown.agents, &cameras),
            (&self.scene, self.objects(), &self.agents, &next),
        );
        self.blend = Some(blend);
        let shift = (shown.scene.origin - self.scene.origin).as_vec3();
        self.panel_moves = self.panel_moves_with(|view, to| {
            let from = shown.panels.get(view)?.iter().find(|p| p.id == to.id)?;
            let from = se_render::Panel3d {
                transform: glam::Mat4::from_translation(shift) * from.transform,
                feed: from.feed.map(|f| se_render::PanelFeed {
                    camera: f.camera.moved(shift),
                    ..f
                }),
                ..*from
            };
            Some([from, *to])
        });
    }

    /// Départ et arrivée de chaque panneau, donnés par `ends`.
    fn panel_moves_with(
        &self,
        mut ends: impl FnMut(usize, &se_render::Panel3d) -> Option<[se_render::Panel3d; 2]>,
    ) -> Vec<PanelMove> {
        let mut moves = Vec::new();
        for (view, list) in self.panels.iter().enumerate() {
            for (rank, panel) in list.iter().enumerate() {
                if let Some(pair) = ends(view, panel) {
                    moves.push(((view, rank), pair));
                }
            }
        }
        moves
    }

    /// Lit l'état du tick déjà calculé (`alpha` = 1), vers lequel [`Self::draw_toward`] avance.
    ///
    /// # Errors
    /// Modèle introuvable, erreur GPU.
    pub fn aim_at_tick(
        &mut self,
        renderer: &mut WindowRenderer,
        world: &mut World,
        registry: &ComponentRegistry,
        models: &mut SceneModels,
    ) -> Result<()> {
        self.lend_copy(models);
        let mut next = collect_3d(world, registry, 1.0, models, &mut window_loader(renderer))?;
        let (gpu, three) = renderer.gpu_and_3d()?;
        models
            .rubble
            .extract(&mut next.rubble(), world, (gpu, &mut *three), 1.0)?;
        let look = crate::damage_view::Look::of(&next, None, 1.0, false);
        models.dress_cars(&mut next, world, (gpu, &mut *three), look);
        models
            .collisions
            .extract(&mut next, world, (gpu, &mut *three), (None, 1.0))?;
        models
            .wheels
            .extract(&mut next, world, (gpu, &mut *three), 1.0)?;
        let agents = models.crowd.extract(&mut next, world, gpu, three);
        let _ = next.apply_animations(three);
        next.dress_people(world, gpu, three, false);
        models.flesh.look_ahead(&next, world, three);
        let cameras: Vec<Camera3d> = self.views.iter().map(|v| v.1).collect();
        self.blend = crate::frame_blend::Blend3d::new(
            (&self.scene, self.objects(), &self.agents, &cameras),
            (&next, &agents),
        );
        let goal = (cameras.first(), self.scene.origin, 1.0);
        let places = models.panels.aim(world, goal);
        self.panel_moves = self.panel_moves_with(|_, from| {
            let (transform, feed) = *places.get(&from.id)?;
            let to = se_render::Panel3d {
                transform,
                feed,
                ..*from
            };
            Some([*from, to])
        });
        models.recycle(next);
        Ok(())
    }

    /// Dessine une image intermédiaire : `t` = 0 pour l'image déjà montrée, 1 pour l'état lu
    /// par [`Self::aim_at_tick`] ; `dt` : secondes depuis l'image précédente.
    ///
    /// # Errors
    /// Erreur GPU.
    pub fn draw_toward(
        &mut self,
        renderer: &mut WindowRenderer,
        t: f32,
        dt: f32,
    ) -> Result<FrameStatus, se_render::RenderError> {
        self.settings.dt = dt;
        self.blend_to(t);
        self.move_flesh(dt);
        self.send_flesh(renderer)?;
        self.draw(renderer)
    }

    /// Avance la chair jusqu'à l'image qui va être dessinée.
    fn move_flesh(&mut self, dt: f32) {
        let mut lists: Vec<&mut InstanceList> = self.instances.iter_mut().collect();
        let scene = &mut self.scene;
        let places = crate::flesh_view::Places::Between;
        scene
            .flesh
            .advance(&mut lists, &scene.joint_palette, scene.origin, dt, places);
    }

    fn send_flesh(&self, renderer: &mut WindowRenderer) -> Result<(), se_render::RenderError> {
        let (gpu, three) = renderer.gpu_and_renderer_3d()?;
        self.scene.flesh.upload(gpu, three)
    }

    fn blend_to(&mut self, t: f32) {
        if let Some(blend) = &self.blend {
            blend.apply(
                t.clamp(0.0, 1.0),
                &mut self.scene,
                &mut self.agents,
                &mut self.views,
                &mut self.instances,
            );
        }
        for ((view, rank), [from, to]) in &self.panel_moves {
            if let Some(panel) = self.panels.get_mut(*view).and_then(|l| l.get_mut(*rank)) {
                *panel = crate::frame_blend::mix_panel(from, to, t.clamp(0.0, 1.0));
            }
        }
    }
}

/// Comme [`render_window`], et rend l'image extraite pour les images intermédiaires.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn render_window_kept(
    renderer: &mut WindowRenderer,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    dt: f32,
) -> Result<(FrameStatus, WindowFrame)> {
    let mut frame = extract_window(renderer, world, registry, alpha, models, dt)?;
    frame.move_flesh(dt);
    frame.send_flesh(renderer)?;
    let status = frame.draw(renderer)?;
    publish_window(renderer, world, models)?;
    Ok((status, frame))
}

/// Temps donné par image à l'envoi des modèles préparés à côté du jeu.
const ARRIVAL_TIME: std::time::Duration = std::time::Duration::from_millis(3);

/// Phase 122 : lit le monde et prépare l'image de la fenêtre, sans la dessiner.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn extract_window(
    renderer: &mut WindowRenderer,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    dt: f32,
) -> Result<WindowFrame> {
    models.follow_eye(world, alpha, None);
    sync_fields(world, models, renderer)?;
    sync_plants(world, models, renderer, Some(dt))?;
    if models.arrivals.is_some() {
        let send = |model: &ModelData, prep| {
            let (gpu, three) = renderer.gpu_and_renderer_3d()?;
            Ok(three.load_prepared_model(gpu, model, prep)?)
        };
        models.receive(world, send, ARRIVAL_TIME, false)?;
    } else {
        models.preload(world, |model| renderer.load_model(model));
    }
    {
        let (gpu, three) = renderer.gpu_and_renderer_3d()?;
        sync_maille(world, models, gpu, three)?;
    }
    let mut scene = collect_3d(world, registry, alpha, models, &mut window_loader(renderer))?;
    let agents = {
        let (gpu, three) = renderer.gpu_and_3d()?;
        models
            .rubble
            .extract(&mut scene.rubble(), world, (gpu, &mut *three), alpha)?;
        let look = crate::damage_view::Look::of(&scene, None, alpha, false);
        models.dress_cars(&mut scene, world, (gpu, &mut *three), look);
        models
            .collisions
            .extract(&mut scene, world, (gpu, &mut *three), (None, alpha))?;
        models
            .wheels
            .extract(&mut scene, world, (gpu, &mut *three), alpha)?;
        models.crowd.extract(&mut scene, world, gpu, three)
    };
    for error in resolve_shaders(&mut scene, models, renderer) {
        eprintln!("[rendu] {error}");
    }
    // Clip inconnu : pose de repos à l'écran ; l'erreur détaillée remonte par la capture MCP.
    let _ = scene.apply_animations(renderer.renderer_3d()?);
    let (gpu, three) = renderer.gpu_and_3d()?;
    scene.dress_people(world, gpu, three, false);
    let (w, h) = renderer.size();
    let aspect = w.max(1) as f32 / h.max(1) as f32;
    let (gpu, three) = renderer.gpu_and_renderer_3d()?;
    let mut camera = scene.camera_or_framing(three, aspect);
    let look = Look {
        asset_root: &models.asset_root,
        camera,
        height: h,
        capture: false,
    };
    scene.simulate_cloth(world, gpu, three, look);
    scene.map_wind(world, camera.position);
    let mut post = prepare_post(
        world,
        gpu,
        three,
        &models.asset_root,
        (scene.settings.as_ref(), scene.quality.as_ref()),
        (w, h),
    );
    // En écran partagé, chaque joueur garde une image nette.
    if scene.views.is_empty()
        && let Some(photo) = crate::photo_camera::chosen(world, &scene, true)
    {
        let lens = (&mut camera, aspect);
        crate::photo_camera::apply(world, three, &scene, &photo, lens, &mut post);
    }
    crate::detail_budget::follow(world, &mut post, three.profile());
    let settings = FrameSettings {
        post,
        dt,
        continuous: true,
        ahead: alpha.clamp(0.0, 1.0)
            * world
                .get_resource::<se_core::FixedStep>()
                .map_or(0.0, |s| s.0),
        upscaling: models.upscaling_for(scene.quality.as_ref()),
    };
    scene.gather_solids(world, renderer.renderer_3d()?);
    scene.look_up((world, models), &camera, (alpha, settings.ahead, true));
    let views = scene.view_list(camera);
    renderer.sprites_mut().color_matrix = crate::accessibility::color_matrix(world);
    let cameras: Vec<Camera3d> = views.iter().map(|(_, c)| *c).collect();
    watch_liquids(world, &cameras, scene.origin, (w, h));
    let view = (&cameras[..], scene.origin);
    crate::fire_detail::share(world, &mut scene.volumes, view, ((w, h), dt));
    models.flesh.read(
        &mut scene,
        world,
        renderer.gpu_and_renderer_3d()?,
        (&cameras, (w, h), dt),
    )?;
    let mut panels = models.panels.prepare(
        world,
        &models.asset_root,
        renderer,
        (&cameras, scene.origin, alpha),
    );
    models.part_labels.add(
        &scene.part_labels,
        world,
        &models.asset_root,
        renderer,
        (&cameras, &mut panels),
    );
    let movers = scene.movers();
    // Les images intermédiaires (phase 122) déplacent ces listes ; [`WindowFrame::recycle`]
    // remet les objets en place.
    let instances = if scene.billboards.is_empty() {
        vec![std::mem::take(&mut scene.instances)]
    } else {
        scene
            .view_instances(&views)
            .into_iter()
            .map(std::borrow::Cow::into_owned)
            .collect()
    };
    Ok(WindowFrame {
        instances,
        movers,
        panels,
        views,
        scene,
        agents,
        settings,
        blend: None,
        panel_moves: Vec::new(),
    })
}

/// Publie dans le monde les mesures de la dernière image dessinée (outils MCP).
///
/// # Errors
/// Erreur GPU.
pub fn publish_window(
    renderer: &mut WindowRenderer,
    world: &mut World,
    models: &SceneModels,
) -> Result<()> {
    let (gpu, three) = renderer.gpu_and_renderer_3d()?;
    publish_lueur(world, gpu, three);
    if models.crowd.shown() {
        let stats = models.crowd.stats(renderer.renderer_3d()?, None);
        world.insert_resource(stats);
    }
    Ok(())
}

/// Images dessinées pour une capture lissée dans le temps (TAA) : deux tours de ses huit décalages.
const CAPTURE_FRAMES: u32 = 16;

/// Rend la scène 3D du monde hors écran (capture MCP).
///
/// `eye` / `look_at` remplacent la caméra de la scène sans la modifier (point de vue libre
/// de l'IA) ; sans `look_at`, l'œil regarde le centre de la scène.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn render_offscreen(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    view: (Option<Vec3>, Option<Vec3>),
) -> Result<se_render::ImageData> {
    // Phase 210 : une pose dure. La photo d'un objet qui bouge a besoin de deux instants : la
    // scène au tick d'avant, affinée, puis une image au tick en cours.
    let blurred = {
        let world = &mut engine.world;
        let scene = world.query::<&se_ecs::PhotoCamera>().iter(world).next();
        let scene = scene.filter(|_| view.0.is_none());
        let asked = world
            .get_resource::<se_ecs::PhotoRequest>()
            .map(|r| &r.camera);
        asked.or(scene).is_some_and(|c| c.enabled && c.motion_blur)
    };
    let shot = Shot {
        moment: blurred.then_some(0.0),
        ..Shot::ISOLATED
    };
    let mut image = offscreen_frame(renderer, size, engine, models, view, shot, settled)?;
    if blurred {
        let shot = Shot {
            moment: Some(1.0),
            ..Shot::GAME
        };
        image = offscreen_frame(
            renderer,
            size,
            engine,
            models,
            view,
            shot,
            |r, rects, f| match f {
                [frame] => r.render_3d(frame),
                frames => r.render_split_3d(rects, frames),
            },
        )?;
    }
    let (gpu, three) = renderer.gpu_and_renderer_3d()?;
    crate::photo_camera::publish(&mut engine.world, gpu, three);
    Ok(image)
}

/// Image isolée ; avec l'anticrénelage temporel, affinée comme devant un joueur immobile.
fn settled(
    r: &mut OffscreenRenderer,
    rects: &[se_render::ViewRect],
    frames: &[se_render::Frame3d<'_>],
) -> Result<se_render::ImageData, se_render::RenderError> {
    match frames {
        [frame] if frame.post.anti_aliasing == se_render::AntiAliasing::Taa => {
            r.draw_3d(frame)?;
            // Seule, une image n'a qu'un point par pixel : un joint de tôle devenait une ligne de
            // points. Le temps et les objets restent figés pendant la suite.
            let mut next = frame.clone();
            next.continuous = true;
            next.dt = 0.0;
            next.movers = &[];
            for _ in 2..CAPTURE_FRAMES {
                r.draw_3d(&next)?;
                r.gpu().wait_idle()?;
            }
            r.render_3d(&next)
        }
        [frame] => r.render_3d(frame),
        frames => r.render_split_3d(rects, frames),
    }
}

/// Comme [`render_offscreen`], en path tracing (phase 24 ; GPU à ray tracing matériel).
///
/// # Errors
/// Ray tracing indisponible (avec la raison), modèle introuvable, erreur GPU.
pub fn render_offscreen_path_traced(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    view: (Option<Vec3>, Option<Vec3>),
    settings: se_render::PathTraceSettings,
) -> Result<se_render::ImageData> {
    offscreen_frame(
        renderer,
        size,
        engine,
        models,
        view,
        Shot::ISOLATED,
        |r, _, f| r.render_3d_path_traced(&f[0], settings),
    )
}

/// Phase 149 : rend la scène en temps réel et en image de référence, et mesure l'écart.
///
/// # Errors
/// Ray tracing indisponible (avec la raison), modèle introuvable, erreur GPU.
pub fn compare_offscreen(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    view: (Option<Vec3>, Option<Vec3>),
    settings: se_render::PathTraceSettings,
) -> Result<se_render::ReferenceReport> {
    // Zones listées de taille comparable quelle que soit la définition.
    let compare = se_render::CompareSettings {
        region_size: (size.1 / 9).max(16),
        ..se_render::CompareSettings::default()
    };
    offscreen_frame(
        renderer,
        size,
        engine,
        models,
        view,
        Shot::ISOLATED,
        |r, _, f| r.compare_with_reference(&f[0], settings, compare),
    )
}

/// Comme [`render_offscreen`], mais dessine une image de jeu, à la suite de la précédente, sans
/// relire les pixels (mesures de performance, exemple `crowd --offscreen --bench`).
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn draw_offscreen(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
) -> Result<()> {
    let view = (None, None);
    offscreen_frame(
        renderer,
        size,
        engine,
        models,
        view,
        Shot::GAME,
        |r, _, f| r.draw_3d(&f[0]),
    )
}

/// Prête la scène extraite à `run`, qui la dessine autant de fois qu'il veut, avec ses propres
/// réglages et sa caméra (bancs de mesure, exemple `banc_ecart_lumiere`).
///
/// # Errors
/// Modèle introuvable, erreur GPU, ou erreur de `run`.
pub fn with_offscreen_frame<T>(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    run: impl FnOnce(
        &mut OffscreenRenderer,
        &se_render::Frame3d<'_>,
    ) -> Result<T, se_render::RenderError>,
) -> Result<T> {
    with_offscreen_view(renderer, size, engine, models, (None, None), run)
}

/// Comme [`with_offscreen_frame`], vue de `eye` vers `look_at` s'ils sont donnés.
pub(crate) fn with_offscreen_view<T>(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    view: (Option<Vec3>, Option<Vec3>),
    run: impl FnOnce(
        &mut OffscreenRenderer,
        &se_render::Frame3d<'_>,
    ) -> Result<T, se_render::RenderError>,
) -> Result<T> {
    offscreen_frame(
        renderer,
        size,
        engine,
        models,
        view,
        Shot::GAME,
        |r, _, f| run(r, &f[0]),
    )
}

/// Point de vue d'un joueur VR (phase 84).
#[derive(Debug, Clone, Copy)]
pub struct StereoViews {
    /// Yeux (gauche, droit) dans le monde.
    pub eyes: [se_xr::EyeView; 2],
    /// Force de la vignette de confort, 0 à 1 (elle resserre le champ pendant un mouvement).
    pub vignette: f32,
}

impl StereoViews {
    /// Caméras des deux yeux et caméra commune : milieu des yeux, champ qui les englobe tous
    /// les deux (`aspect` : rapport des images).
    #[must_use]
    pub fn cameras(&self, aspect: f32) -> ([Camera3d; 2], Camera3d) {
        let tangents = self
            .eyes
            .map(|e| [e.fov.left, e.fov.right, e.fov.up, e.fov.down].map(f32::tan));
        let widest = |sides: [usize; 2]| {
            tangents
                .iter()
                .flat_map(|t| sides.map(|i| t[i].abs()))
                .fold(0.0, f32::max)
        };
        let (horizontal, vertical) = (widest([0, 1]), widest([2, 3]));
        let fov_y = 2.0 * vertical.max(horizontal / aspect.max(1e-4)).atan();
        let camera = |position: Vec3, orientation: glam::Quat, off_axis| Camera3d {
            position,
            target: position + orientation * Vec3::NEG_Z,
            up: orientation * Vec3::Y,
            fov_y,
            near: se_xr::XR_NEAR,
            far: se_xr::XR_FAR,
            off_axis,
        };
        let [left, right] = self.eyes.map(|e| e.pose);
        let center = camera(
            (left.position + right.position) * 0.5,
            left.orientation.slerp(right.orientation, 0.5),
            None,
        );
        let eyes = [
            camera(left.position, left.orientation, Some(tangents[0])),
            camera(right.position, right.orientation, Some(tangents[1])),
        ];
        (eyes, center)
    }
}

/// Phase 84 : dessine la scène 3D du monde dans les images des deux yeux d'un casque VR
/// (`dt` : secondes depuis l'image précédente). La scène n'est lue qu'une fois ; ombres et
/// éclairage global sont communs aux deux yeux.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn draw_stereo(
    renderer: &mut OffscreenRenderer,
    images: &[se_render::EyeImage; 2],
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    views: &StereoViews,
    dt: f32,
) -> Result<()> {
    let size = images[0].size();
    let (cameras, center) = views.cameras(size.0.max(1) as f32 / size.1.max(1) as f32);
    let view = (Some(center.position), Some(center.target));
    offscreen_frame(
        renderer,
        size,
        engine,
        models,
        view,
        Shot {
            strict: false,
            ..Shot::GAME
        },
        |r, _, f| {
            let near = |c: Camera3d| c.moved((-f[0].origin).as_vec3());
            let (cameras, center) = (cameras.map(near), near(center));
            // Point de vue donné : toujours une seule vue.
            let mut frame = f[0].clone();
            frame.post = f[0].post.for_vr();
            frame.post.vignette = se_render::Vignette {
                enabled: views.vignette > 0.0,
                intensity: views.vignette,
                smoothness: 0.6,
            };
            // Pas d'accumulation temporelle : elle mélangerait les deux yeux.
            if frame.upscaling.mode == se_render::UpscaleMode::Temporal {
                frame.upscaling.mode = se_render::UpscaleMode::Fsr1;
            }
            frame.continuous = true;
            for (i, (image, camera)) in images.iter().zip(cameras).enumerate() {
                frame.camera = camera;
                frame.stereo = Some(se_render::StereoEye {
                    center,
                    second: i == 1,
                });
                // Le temps n'avance qu'une fois par image : même exposition dans les deux yeux.
                frame.dt = if i == 0 { dt } else { 0.0 };
                r.draw_3d_into(image, &frame)?;
            }
            Ok(())
        },
    )
}

/// Façon de dessiner une image hors écran.
#[derive(Debug, Clone, Copy)]
struct Shot {
    /// Une animation ou un shader fautif arrête la capture au lieu d'être ignoré.
    strict: bool,
    /// Suite de l'image précédente.
    continuous: bool,
    /// Phase 210 : instant entre les deux derniers ticks (0 à 1), pour dessiner le mouvement
    /// d'un tick entier. `None` : l'instant du moteur.
    moment: Option<f32>,
}

impl Shot {
    const ISOLATED: Self = Self {
        strict: true,
        continuous: false,
        moment: None,
    };
    const GAME: Self = Self {
        continuous: true,
        ..Self::ISOLATED
    };
}

fn offscreen_frame<T>(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    (eye, look_at): (Option<Vec3>, Option<Vec3>),
    shot: Shot,
    render: impl FnOnce(
        &mut OffscreenRenderer,
        &[se_render::ViewRect],
        &[se_render::Frame3d<'_>],
    ) -> Result<T, se_render::RenderError>,
) -> Result<T> {
    let Shot {
        strict,
        continuous,
        moment,
    } = shot;
    let alpha = moment.unwrap_or_else(|| engine.alpha());
    let dt = match moment {
        None => 1.0 / 60.0,
        Some(_) => (engine.world.get_resource::<se_core::FixedStep>()).map_or(0.05, |s| s.0),
    };
    // Un point de vue à bord est vu depuis le vaisseau (phase 170).
    let mut seen = |p: Vec3| se_space::view::free_view(&mut engine.world, p.as_dvec3(), alpha);
    let (eye, look_at) = (eye.map(&mut seen), look_at.map(&mut seen));
    let up = eye.map_or(Vec3::Y, |e| e.quat() * Vec3::Y);
    models.follow_eye(&mut engine.world, alpha, eye.map(|e| e.position()));
    let origin = models.origin;
    let near = |p: Transform3d| (p.position() - origin).as_vec3();
    let (eye, look_at) = (eye.map(near), look_at.map(near));
    sync_fields(&mut engine.world, models, renderer)?;
    sync_plants(&mut engine.world, models, renderer, None)?;
    models.notice_new_files(true);
    if models.is_beside() {
        let send = |model: &ModelData, prep| {
            let (gpu, three) = renderer.gpu_and_renderer_3d()?;
            Ok(three.load_prepared_model(gpu, model, prep)?)
        };
        models.receive(&mut engine.world, send, ARRIVAL_TIME, true)?;
    } else {
        models.preload(&mut engine.world, |model| renderer.load_model(model));
    }
    {
        let (gpu, three) = renderer.gpu_and_renderer_3d()?;
        sync_maille(&mut engine.world, models, gpu, three)?;
    }
    let mut load =
        |path: &Path| load_scene_model(path).and_then(|model| renderer.load_model(&model));
    models.watched_from = eye;
    let scene = collect_3d(
        &mut engine.world,
        &engine.registry,
        alpha,
        models,
        &mut load,
    );
    models.watched_from = None;
    let mut scene = scene?;
    let agents = {
        let (gpu, three) = renderer.gpu_and_3d()?;
        models.rubble.extract(
            &mut scene.rubble(),
            &mut engine.world,
            (gpu, &mut *three),
            alpha,
        )?;
        let look = crate::damage_view::Look::of(&scene, eye, alpha, true);
        models.dress_cars(&mut scene, &mut engine.world, (gpu, &mut *three), look);
        models.collisions.extract(
            &mut scene,
            &mut engine.world,
            (gpu, &mut *three),
            (eye, alpha),
        )?;
        models
            .wheels
            .extract(&mut scene, &mut engine.world, (gpu, &mut *three), alpha)?;
        models.crowd.extract(&mut scene, &engine.world, gpu, three)
    };
    let agents = match &mut models.still {
        None => agents,
        Some(still) => {
            still.strip(&mut scene);
            Vec::new()
        }
    };
    let shader_errors = resolve_shaders(&mut scene, models, renderer);
    if !shader_errors.is_empty() {
        if strict {
            anyhow::bail!("{}", shader_errors.join(" ; "));
        }
        eprintln!("[rendu] {}", shader_errors.join(" ; "));
    }
    let animated = scene.apply_animations(renderer.renderer_3d()?);
    if strict {
        animated?;
    }
    let (gpu, three) = renderer.gpu_and_3d()?;
    scene.dress_people(&mut engine.world, gpu, three, true);
    for (entity, found) in &mut models.boxes {
        let parts = se_ecs::descendants_of(&engine.world, *entity);
        let mine = |e: &Entity| e == entity || parts.contains(e);
        let drawn: Vec<_> = (scene.instances.iter().zip(&scene.entities))
            .filter(|(_, e)| mine(e))
            .map(|(i, _)| *i)
            .collect();
        *found = three.scene_bounds(&drawn);
    }
    let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
    let (gpu, three) = renderer.gpu_and_renderer_3d()?;
    let mut post = prepare_post(
        &mut engine.world,
        gpu,
        three,
        &models.asset_root,
        (scene.settings.as_ref(), scene.quality.as_ref()),
        size,
    );
    let mut camera = scene.camera_or_framing(three, aspect);
    if let Some(eye) = eye {
        let target = look_at.unwrap_or_else(|| {
            scene
                .bounds(three)
                .map_or(Vec3::ZERO, |(min, max)| (min + max) * 0.5)
        });
        camera = Camera3d {
            far: match models.far {
                // Avec un vaisseau en orbite, le cadrage de toute la scène irait à 400 km : trop
                // pour des ombres nettes.
                Some(far) => (eye.distance(target) * 4.0)
                    .clamp(1_000.0, 20_000.0)
                    .max(far),
                None => camera.far.max(eye.distance(target) * 4.0),
            },
            near: 0.1,
            up,
            ..Camera3d::look_at(eye, target)
        };
        // Point de vue libre : une seule vue.
        scene.views.clear();
    }
    if scene.views.is_empty()
        && let Some(photo) = crate::photo_camera::chosen(&engine.world, &scene, eye.is_none())
    {
        let (world, lens) = (&mut engine.world, (&mut camera, aspect));
        crate::photo_camera::apply(world, three, &scene, &photo, lens, &mut post);
    }
    let look = Look {
        asset_root: &models.asset_root,
        camera,
        height: size.1,
        capture: strict,
    };
    let (gpu, three) = renderer.gpu_and_3d()?;
    scene.simulate_cloth(&mut engine.world, gpu, three, look);
    scene.map_wind(&mut engine.world, camera.position);
    let frame = FrameSettings {
        post,
        dt,
        continuous,
        ahead: 0.0,
        // Capture : échelle fixe (pas de résolution dynamique hors écran).
        upscaling: scene
            .quality
            .as_ref()
            .map_or_else(se_render::Upscaling::default, |q| {
                crate::effects3d::upscaling(q, None)
            }),
    };
    scene.gather_solids(&mut engine.world, renderer.renderer_3d()?);
    // Une suite d'images garde ses cartes de nuages ; une capture isolée les recalcule.
    scene.look_up(
        (&mut engine.world, models),
        &camera,
        (alpha, 0.0, continuous),
    );
    let views = scene.view_list(camera);
    let cameras: Vec<Camera3d> = views.iter().map(|(_, c)| *c).collect();
    if continuous {
        let view = (&cameras[..], scene.origin);
        let volumes = &mut scene.volumes;
        crate::fire_detail::share(&mut engine.world, volumes, view, (size, frame.dt));
    }
    models.flesh.read(
        &mut scene,
        &mut engine.world,
        renderer.gpu_and_renderer_3d()?,
        (&cameras, size, frame.dt),
    )?;
    scene.advance_flesh(frame.dt, !continuous);
    let (gpu, three) = renderer.gpu_and_renderer_3d()?;
    scene.flesh.upload(gpu, three)?;
    let instances = scene.view_instances(&views);
    let movers = scene.movers();
    renderer.sprites_mut().color_matrix = crate::accessibility::color_matrix(&engine.world);
    crate::world_panels::sync(&mut engine.world, &engine.registry, &models.asset_root);
    // Une capture prise d'ailleurs ne change pas ce que le joueur regarde.
    if eye.is_none() {
        watch_liquids(&mut engine.world, &cameras, scene.origin, size);
    }
    let mut panels = models.panels.prepare(
        &mut engine.world,
        &models.asset_root,
        renderer,
        (&cameras, scene.origin, alpha),
    );
    models.part_labels.add(
        &scene.part_labels,
        &engine.world,
        &models.asset_root,
        renderer,
        (&cameras, &mut panels),
    );
    let frames = scene.frames(&views, &instances, (&agents, &movers), &panels, &frame);
    let rects: Vec<_> = views.iter().map(|(rect, _)| *rect).collect();
    let image = render(renderer, &rects, &frames)?;
    drop(frames);
    drop(instances);
    models.recycle(scene);
    let (gpu, three) = renderer.gpu_and_renderer_3d()?;
    publish_lueur(&mut engine.world, gpu, three);
    if models.crowd.shown() {
        let stats = models.crowd.stats(renderer.renderer_3d()?, None);
        engine.world.insert_resource(stats);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_looks_forward_without_target() {
        let transform = Transform3d {
            translation: Vec3::new(0.0, 2.0, 5.0),
            rotation: Vec3::new(0.0, 90.0, 0.0),
            ..Transform3d::IDENTITY
        };
        let cam = to_render_camera(&transform, &se_ecs::Camera3d::default(), DVec3::ZERO);
        assert!((cam.target - Vec3::new(-1.0, 2.0, 5.0)).length() < 1e-5);
        assert!((cam.fov_y - 50f32.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn scene_with_model_is_3d_and_models_load_once() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        assert!(!has_3d(&mut world));
        world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(1.0, 0.0, 0.0)));
        world.spawn(Model3d::new("a.glb"));
        assert!(has_3d(&mut world));
        let mut models = SceneModels::new("/assets");
        let mut calls = 0;
        let mut load = |_: &Path| -> Result<ModelId, std::io::Error> {
            calls += 1;
            Ok(ModelId(3))
        };
        let scene = collect_3d(&mut world, &registry, 1.0, &mut models, &mut load).unwrap();
        assert_eq!(scene.instances.len(), 2);
        assert!(scene.camera.is_none());
        assert_eq!(calls, 1);
    }

    #[test]
    fn moving_entities_are_followed_until_they_stop() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(1.0, 0.0, 0.0)));
        let car = world
            .spawn((Model3d::new("a.glb"), Transform3d::from_xyz(2.0, 0.0, 0.0)))
            .id();
        let mut models = SceneModels::new("/assets");
        let mut frame = |world: &mut World| {
            let mut load = |_: &Path| -> Result<ModelId, std::io::Error> { Ok(ModelId(3)) };
            let scene = collect_3d(world, &registry, 0.5, &mut models, &mut load).unwrap();
            scene
                .movers()
                .iter()
                .map(|m| (scene.entities[m.instance as usize], m.key))
                .collect::<Vec<_>>()
        };
        assert!(frame(&mut world).is_empty(), "rien ne bouge");
        world.entity_mut(car).insert((
            Transform3d::from_xyz(3.0, 0.0, 0.0),
            se_core::PreviousTransform3d(Transform3d::from_xyz(2.0, 0.0, 0.0)),
        ));
        let moving = frame(&mut world);
        assert_eq!(moving.len(), 1, "seule la voiture bouge : {moving:?}");
        assert_eq!(moving[0].0, car);
        // Arrêtée : encore suivie une image, pour finir son dernier déplacement.
        world
            .entity_mut(car)
            .insert(se_core::PreviousTransform3d(Transform3d::from_xyz(
                3.0, 0.0, 0.0,
            )));
        assert_eq!(
            frame(&mut world),
            moving,
            "même identité d'une image à l'autre"
        );
        assert!(frame(&mut world).is_empty(), "arrêtée");
    }

    #[test]
    fn every_engine_setting_can_be_overridden_from_the_scene() {
        // Toutes les clés de PostSettings existent dans le composant (noms identiques).
        let mut full = serde_json::to_value(PostSettings::preset(Quality::Ultra)).unwrap();
        full.as_object_mut().unwrap().remove("quality");
        full["color_grading"]["lut"] = serde_json::json!("luts/chaud.png");
        let component: RenderSettings = serde_json::from_value(full.clone()).unwrap();
        let resolved = resolve_post(Some(&component), Quality::Low).unwrap();
        let mut expected = full;
        expected["quality"] = serde_json::json!("medium");
        let mut got = serde_json::to_value(&resolved).unwrap();
        got["quality"] = serde_json::json!("medium");
        assert_eq!(got, expected);
    }

    #[test]
    fn overrides_apply_on_top_of_preset() {
        let component: RenderSettings = serde_json::from_str(
            r#"{"quality": "low", "bloom": {"intensity": 0.5}, "anti_aliasing": "taa"}"#,
        )
        .unwrap();
        let post = resolve_post(Some(&component), Quality::Ultra).unwrap();
        let low = PostSettings::preset(Quality::Low);
        assert_eq!(post.bloom.intensity, 0.5);
        assert_eq!(post.bloom.levels, low.bloom.levels);
        assert_eq!(post.anti_aliasing, se_render::AntiAliasing::Taa);
        assert!(!post.ssao.enabled);
        // `auto` suit la détection.
        let auto = resolve_post(None, Quality::High).unwrap();
        assert_eq!(auto, PostSettings::preset(Quality::High));
    }

    #[test]
    fn a_phone_starts_from_the_low_preset() {
        let scene: RenderSettings =
            serde_json::from_str(r#"{"quality": "ultra", "bloom": {"intensity": 0.5}}"#).unwrap();
        let post = |scene: &RenderSettings, screen| {
            resolve_post(Some(&phone_settings(scene, screen)), Quality::Low).unwrap()
        };
        let full = post(&scene, (2340, 1080));
        assert!(!full.ssao.enabled);
        assert_eq!(full.bloom.intensity, 0.5);
        assert!((full.render_scale - 720.0 / 1080.0).abs() < 1e-3);
        assert!(full.budget.enabled);
        // Téléphone tenu droit, puis petit écran.
        assert_eq!(post(&scene, (1080, 2340)).render_scale, full.render_scale);
        assert_eq!(post(&scene, (1280, 720)).render_scale, 1.0);
        // Le créateur a le dernier mot.
        let own: RenderSettings =
            serde_json::from_str(r#"{"render_scale": 0.9, "budget": {"enabled": false}}"#).unwrap();
        let own = post(&own, (2340, 1080));
        assert_eq!(own.render_scale, 0.9);
        assert!(!own.budget.enabled);
    }
}
