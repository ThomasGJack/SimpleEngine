//! Calcul de la lumière d'un décor fixe : quels objets de la scène ne bougent pas, le calcul par
//! tranches, et les fichiers `.selight`. Répond aux demandes de [`LightBake`].

use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use glam::{DVec3, Mat4};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::{LightBake, LightBakeOrder, LightBakeQuality, LightBakeState, Model3d};
use se_render::{BakeSettings, BakedLight, Baker, OffscreenRenderer, Solids};

use crate::view3d::{SceneModels, load_model_data, with_offscreen_frame};

/// Image du calcul : elle ne sert qu'à charger la scène.
const VIEW: (u32, u32) = (64, 36);

/// Composants d'un objet qui peut bouger en jeu : il n'entre pas dans le décor fixe.
const MOVERS: &[&str] = &[
    "ActiveRagdoll",
    "Aircraft",
    "AnimGraph",
    "Animator",
    "Bag",
    "BuildPiece",
    "Character",
    "CharacterController",
    "CinePlayback",
    "Cloth",
    "CreatureBody",
    "Door",
    "Flesh",
    "Grabbable",
    "Held",
    "MachineMotion",
    "MachinePart",
    "MachineTurn",
    "NavAgent",
    "NavDoor",
    "NavElevator",
    "Pickup",
    "Player",
    "RaceCar",
    "Ragdoll",
    "Script",
    "SoftBody",
    "Spaceship",
    "Stroll",
    "TrafficCar",
    "TrailPlayback",
    "Vehicle",
    "VehicleDebris",
    "Weapon",
    "WindCloth",
];

/// Ce que l'image d'un calcul garde de la scène, et ce qu'elle a dessiné.
#[derive(Default)]
pub(crate) struct StillScene {
    keep: HashSet<Entity>,
    /// Lampes portées par des objets qui bougent.
    lamps_off: Vec<DVec3>,
    /// Entité de chaque objet dessiné.
    drawn: Vec<Entity>,
}

impl StillScene {
    /// Retire d'une scène rassemblée tout ce qui n'est pas le décor fixe.
    pub(crate) fn strip(&mut self, scene: &mut crate::view3d::Scene3d) {
        let keep: Vec<bool> = (scene.entities.iter())
            .map(|e| self.keep.contains(e))
            .collect();
        // Les listes qui nomment un objet par sa place suivent le tri.
        let mut places = Vec::with_capacity(keep.len());
        let mut next = 0;
        for kept in &keep {
            places.push(kept.then_some(next));
            next += usize::from(*kept);
        }
        // Liste neuve : sa référence ne doit pas passer pour celle des images du jeu.
        scene.instances = (scene.instances.iter().zip(&keep))
            .filter_map(|(instance, kept)| kept.then_some(*instance))
            .collect();
        scene.entities.retain(|e| self.keep.contains(e));
        scene.shader_requests = std::mem::take(&mut scene.shader_requests)
            .into_iter()
            .filter_map(|(i, path)| Some(((*places.get(i)?)?, path)))
            .collect();
        scene.animations.clear();
        scene.characters.clear();
        scene.part_labels.clear();
        // Cette liste triée ne doit pas resservir à une image du jeu.
        scene.revision = u64::MAX;
        scene.billboards.clear();
        let mut cars = vec![false; scene.point_lights.len()];
        for (i, ..) in scene.car_lamps.drain(..) {
            if let Some(car) = cars.get_mut(i) {
                *car = true;
            }
        }
        let origin = scene.origin;
        let mut row = cars.iter();
        scene.point_lights.retain(|l| {
            let at = l.position.as_dvec3() + origin;
            !row.next().copied().unwrap_or(false)
                && !self.lamps_off.iter().any(|p| p.distance(at) < 1e-2)
        });
        scene.particles.clear();
        scene.volumes.clear();
        scene.swarms.clear();
        scene.wheels.clear();
        self.drawn.clone_from(&scene.entities);
    }
}

/// Trie la scène : décor fixe d'un côté, objets qui peuvent bouger de l'autre. Renvoie aussi leur
/// nombre et le modèle de chaque objet fixe.
fn sort_scene(
    engine: &mut Engine,
    moving: &[u64],
) -> Result<(StillScene, BTreeMap<Entity, String>, u32), String> {
    let world = &mut engine.world;
    let mut query = world
        .query_filtered::<Entity, se_ecs::query::Or<(With<Model3d>, With<se_ecs::PointLight>)>>();
    let all: Vec<Entity> = query.iter(world).collect();
    let mut movers: HashSet<Entity> = HashSet::new();
    for id in moving {
        let entity = se_command::entity_by_id(world, EntityId(*id)).map_err(|e| e.to_string())?;
        movers.insert(entity);
    }
    for entity in &all {
        let parts = (engine.registry)
            .serialize_entity(world, *entity)
            .map_err(|e| e.to_string())?;
        let falls = parts.iter().any(|(name, value)| {
            name == "RigidBody3d" && value.get("kind").and_then(|k| k.as_str()) != Some("fixed")
        });
        if falls || parts.iter().any(|(n, _)| MOVERS.contains(&n.as_str())) {
            movers.insert(*entity);
        }
    }
    // Ce qui est attaché à un objet mobile bouge avec lui, même si l'objet n'a pas de modèle.
    let mut parents = world.query_filtered::<Entity, With<se_ecs::Parent>>();
    let attached: Vec<Entity> = parents.iter(world).collect();
    for entity in attached {
        let mut at = entity;
        for _ in 0..64 {
            let Some(up) = se_ecs::parent_of(world, at) else {
                break;
            };
            let parts = (engine.registry)
                .serialize_entity(world, up)
                .map_err(|e| e.to_string())?;
            if movers.contains(&up) || parts.iter().any(|(n, _)| MOVERS.contains(&n.as_str())) {
                movers.insert(entity);
                break;
            }
            at = up;
        }
    }
    let mut scene = StillScene::default();
    let mut models = BTreeMap::new();
    let mut left_out = 0;
    for entity in all {
        let model = world.get::<Model3d>(entity).map(|m| m.model.clone());
        if movers.contains(&entity) {
            left_out += u32::from(model.is_some());
            if let (Some(t), true) = (
                world.get::<se_ecs::Transform3d>(entity),
                world.get::<se_ecs::PointLight>(entity).is_some(),
            ) {
                scene.lamps_off.push(t.position());
            }
            continue;
        }
        scene.keep.insert(entity);
        if let Some(model) = model {
            models.insert(entity, model);
        }
    }
    Ok((scene, models, left_out))
}

fn settings_of(order: &LightBakeOrder) -> BakeSettings {
    let base = BakeSettings {
        max_megabytes: order.max_megabytes,
        ..BakeSettings::default()
    };
    match order.quality {
        LightBakeQuality::Draft => BakeSettings {
            bounces: 8,
            precision: 0.04,
            tolerance: 0.1,
            detail: 3,
            air_points: 1500,
            ..base
        },
        LightBakeQuality::Normal => base,
        LightBakeQuality::Fine => BakeSettings {
            bounces: 32,
            precision: 0.008,
            tolerance: 0.04,
            detail: 5,
            air_points: 12_000,
            ..base
        },
    }
}

/// Calcul commencé.
struct Job {
    /// Empreinte de la scène et de la demande : si l'une change, tout est à refaire.
    mark: u64,
    baker: Baker,
    spent: f32,
}

/// Calcul de lumière en cours, d'une tranche à l'autre.
#[derive(Default)]
pub struct LightBaker {
    job: Option<Job>,
}

impl LightBaker {
    /// Avance le calcul demandé dans [`LightBake`] et y pose la réponse.
    pub(crate) fn answer(
        &mut self,
        renderer: &mut OffscreenRenderer,
        engine: &mut Engine,
        models: &mut SceneModels,
    ) {
        let Some(order) =
            (engine.world.get_resource_mut::<LightBake>()).and_then(|mut bake| bake.order.take())
        else {
            return;
        };
        let answer = self.advance(renderer, engine, models, &order);
        if answer.is_err() {
            self.job = None;
        }
        let mut bake = engine.world.get_resource_or_insert_with(LightBake::default);
        bake.answer = Some(answer);
    }

    fn advance(
        &mut self,
        renderer: &mut OffscreenRenderer,
        engine: &mut Engine,
        models: &mut SceneModels,
        order: &LightBakeOrder,
    ) -> Result<LightBakeState, String> {
        let started = Instant::now();
        let support = renderer.gpu().ray_tracing();
        if !support.ray_query {
            return Err(format!(
                "calcul impossible sur cette machine : {} ; le faire sur un PC dont la carte graphique lance des rayons, puis copier les deux fichiers de lumière : ils se lisent partout",
                support.reason
            ));
        }
        let (still, paths, left_out) = sort_scene(engine, &order.moving)?;
        if paths.is_empty() {
            return Err(
                "aucun décor immobile à éclairer : il faut au moins un objet avec un modèle 3D qui ne bouge pas"
                    .to_owned(),
            );
        }
        models.still = Some(still);
        let result = self.slice(renderer, engine, models, (order, &paths, started));
        models.still = None;
        let (done, points, spent, light) = result?;
        let mut state = LightBakeState {
            file: order.file.clone(),
            done,
            finished: light.is_some(),
            still: paths.len() as u32,
            left_out,
            points,
            megabytes: 0.0,
            seconds: spent,
        };
        if let Some(light) = light {
            state.megabytes = light.bytes() as f32 / 1e6;
            write(&models.asset_root, order, &light)?;
        }
        Ok(state)
    }

    #[allow(clippy::type_complexity)]
    fn slice(
        &mut self,
        renderer: &mut OffscreenRenderer,
        engine: &mut Engine,
        models: &mut SceneModels,
        (order, paths, started): (&LightBakeOrder, &BTreeMap<Entity, String>, Instant),
    ) -> Result<(f32, u32, f32, Option<BakedLight>), String> {
        let readable = |e: anyhow::Error| format!("{e:#}");
        // Première image isolée : la place des objets et la lumière de la scène.
        let (origin, places, key) = with_offscreen_frame(renderer, VIEW, engine, models, |_, f| {
            let places: Vec<Mat4> = f.instances.iter().map(|i| i.transform).collect();
            Ok((f.origin, places, f.light_key()))
        })
        .map_err(readable)?;
        let drawn = (models.still.as_ref()).map_or_else(Vec::new, |s| s.drawn.clone());
        let mut hash = DefaultHasher::new();
        let mut objects = Vec::new();
        for (entity, place) in drawn.iter().zip(&places) {
            let Some(path) = paths.get(entity) else {
                continue;
            };
            let world = Mat4::from_translation(origin.as_vec3()) * *place;
            path.hash(&mut hash);
            world.to_cols_array().map(f32::to_bits).hash(&mut hash);
            objects.push((path, *place));
        }
        format!("{key:?} {:?} {}", order.quality, order.max_megabytes).hash(&mut hash);
        let mark = hash.finish();
        let kept = (self.job.take()).filter(|j| j.mark == mark && !order.restart);
        let mut job = match kept {
            Some(job) => job,
            None => {
                let mut solids = Solids::new(origin);
                let mut read: BTreeMap<&str, se_render::ModelData> = BTreeMap::new();
                for (path, place) in objects {
                    if !read.contains_key(path.as_str()) {
                        let file = if path.starts_with('@') {
                            PathBuf::from(path)
                        } else {
                            se_core::asset_path(&models.asset_root, path)
                        };
                        let model = load_model_data(&file).map_err(|e| e.to_string())?;
                        read.insert(path, model);
                    }
                    if let Some(model) = read.get(path.as_str()) {
                        solids.add(model, place);
                    }
                }
                Job {
                    mark,
                    baker: Baker::new(solids, settings_of(order))?,
                    spent: 0.0,
                }
            }
        };
        let limit = order.seconds.clamp(0.01, 600.0);
        let key = with_offscreen_frame(renderer, VIEW, engine, models, |r, frame| {
            r.bake_light(frame, &mut job.baker, &mut |_| {
                started.elapsed().as_secs_f32() < limit
            })
        })
        .map_err(readable)?;
        job.spent += started.elapsed().as_secs_f32();
        let progress = job.baker.progress();
        let spent = job.spent;
        let light = match key {
            Some(key) => Some(job.baker.finish(key)),
            None => {
                self.job = Some(job);
                None
            }
        };
        Ok((progress.done, progress.points as u32, spent, light))
    }
}

/// Chemin des données à côté de la fiche.
fn data_path(sheet: &Path) -> PathBuf {
    let mut name = sheet.as_os_str().to_owned();
    name.push(".bin");
    PathBuf::from(name)
}

fn write(root: &Path, order: &LightBakeOrder, light: &BakedLight) -> Result<(), String> {
    let sheet = root.join(&order.file);
    let (text, data) = (light.to_files(&settings_of(order))).map_err(|e| e.to_string())?;
    let failed = |e: std::io::Error| format!("écriture de « {} » impossible : {e}", order.file);
    if let Some(folder) = sheet.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    // Les données d'abord : une fiche présente a toujours les siennes.
    for (path, bytes) in [(data_path(&sheet), &data[..]), (sheet, text.as_bytes())] {
        let mut draft = path.as_os_str().to_owned();
        draft.push(".tmp");
        std::fs::write(&draft, bytes).map_err(failed)?;
        std::fs::rename(&draft, &path).map_err(failed)?;
    }
    Ok(())
}

/// Lumières précalculées déjà lues, relues si le fichier change.
#[derive(Default)]
pub(crate) struct LightFiles {
    read: BTreeMap<String, (Option<SystemTime>, Option<Arc<BakedLight>>)>,
}

impl LightFiles {
    /// Lumière de `file` ; `None` s'il manque ou ne se lit pas, avec un message à la première fois.
    pub(crate) fn get(&mut self, root: &Path, file: &str) -> Option<Arc<BakedLight>> {
        let path = se_core::asset_path(root, file);
        let date = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if let Some((known, light)) = self.read.get(file)
            && *known == date
        {
            return light.clone();
        }
        let light = std::fs::read_to_string(&path)
            .and_then(|text| {
                let data = se_core::asset_path(root, &format!("{file}.bin"));
                Ok((text, std::fs::read(data)?))
            })
            .map_err(|e| e.to_string())
            .and_then(|(text, data)| {
                BakedLight::from_files(&text, &data).map_err(|e| e.to_string())
            });
        let light = match light {
            Ok(light) => Some(Arc::new(light)),
            Err(e) => {
                eprintln!("[rendu] lumière précalculée « {file} » : {e}");
                None
            }
        };
        self.read.insert(file.to_owned(), (date, light.clone()));
        light
    }
}
