//! Côté client : le décor de la ville, calculé sur place d'après les réglages du serveur.

use std::path::Path;
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::{ComponentRegistry, MapMarker, Model3d, Name, Transform3d};
use se_physics::Physics3d;
use se_populate::{Flight, TrafficParams, TrafficSim, default_kit_models};
use se_vehicle::GroundResource;

use crate::ground::SharedGround;
use crate::{CityGround, LivingCity, LivingCityError, LivingPlan, ShopSpot, spawn_forest};

/// Modèle des avions.
const PLANE_MODEL: &str = "models/vehicles/plane.glb";
/// Composants de décor gardés : le reste (navigation, repères) ne sert qu'au serveur.
const SHOWN: [&str; 4] = ["Name", "Transform3d", "Model3d", "DirectionalLight"];

/// Décor affiché dans le monde miroir d'un client.
pub struct Decor {
    /// Plan de la ville (celui du serveur).
    pub plan: LivingPlan,
    /// Sol et murs, pour la prédiction et la caméra.
    pub ground: Arc<CityGround>,
    entities: Vec<Entity>,
    planes: Vec<(Entity, Flight)>,
    /// Arbres de la forêt.
    pub trees: u64,
}

/// Écrit dans `assets` les modèles du kit de ville qui y manquent.
///
/// # Errors
/// Dossier d'assets protégé en écriture ou disque plein.
pub fn ensure_kit_models(assets: &Path) -> Result<(), LivingCityError> {
    let io = |path: &Path, e: &std::io::Error| LivingCityError::Io {
        path: path.display().to_string(),
        reason: e.to_string(),
    };
    for (rel, bytes) in default_kit_models() {
        let path = assets.join(rel);
        if path.is_file() {
            continue;
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io(dir, &e))?;
        }
        std::fs::write(&path, bytes).map_err(|e| io(&path, &e))?;
    }
    Ok(())
}

impl Decor {
    /// Crée les entités du décor dans `world` et y branche le sol des véhicules.
    ///
    /// # Errors
    /// Réglages hors limites, composant refusé.
    pub fn build(
        world: &mut World,
        registry: &ComponentRegistry,
        settings: &LivingCity,
    ) -> Result<Self, LivingCityError> {
        let plan = LivingPlan::new(settings)?;
        let ground = Arc::new(CityGround::new(&plan));
        let mut entities = Vec::new();
        for components in plan.city.entities(&plan.kit)? {
            // Racines de bâtiment et repères : rien à afficher.
            if !components.contains_key("Model3d") && !components.contains_key("DirectionalLight") {
                continue;
            }
            let mut entity = world.spawn_empty();
            for (name, value) in components {
                if SHOWN.contains(&name.as_str()) {
                    registry.insert(&mut entity, &name, value)?;
                }
            }
            entities.push(entity.id());
        }
        for shop in &plan.shops {
            let sign = (
                Name(shop.name.clone()),
                Model3d {
                    tint: shop.color,
                    ..Model3d::new("@cube")
                },
                shop.sign(),
                // Phase 144 : sur la minimap et la carte.
                MapMarker {
                    label: shop.name.clone(),
                    color: [0.96, 0.72, 0.24, 1.0],
                    size: 7.0,
                    category: "shops".to_owned(),
                    ..MapMarker::default()
                },
            );
            entities.push(world.spawn(sign).id());
        }
        let (forest, trees) = spawn_forest(world, &plan.city, settings.trees);
        entities.extend(forest);
        let flights = TrafficSim::new(
            &plan.city,
            TrafficParams {
                seed: settings.seed,
                cars: 0,
                planes: settings.planes,
                ..TrafficParams::default()
            },
        )?
        .flights;
        let planes = flights
            .into_iter()
            .map(|flight| {
                let entity = world
                    .spawn((Model3d::new(PLANE_MODEL), plane_transform(&flight)))
                    .id();
                (entity, flight)
            })
            .collect();
        // Mêmes murs et même sol que le serveur : la prédiction donne le même résultat.
        let solid = world.spawn(Name("Ville solide".to_owned())).id();
        entities.push(solid);
        ground.make_solid(world, solid)?;
        world.insert_resource(GroundResource::new(SharedGround(ground.clone())).owned_by(solid));
        Ok(Self {
            plan,
            ground,
            entities,
            planes,
            trees,
        })
    }

    /// Nombre d'objets de décor (arbres compris).
    #[must_use]
    pub fn objects(&self) -> u64 {
        (self.entities.len() + self.planes.len()) as u64 + self.trees
    }

    /// Place les avions à l'instant `time` (s, horloge du serveur : tous les joueurs voient
    /// les mêmes).
    pub fn update(&self, world: &mut World, time: f32) {
        for (entity, flight) in &self.planes {
            if let Some(mut transform) = world.get_mut::<Transform3d>(*entity) {
                *transform = plane_transform(&flight.after(time));
            }
        }
    }

    /// Commerce à portée d'achat de `(x, z)`.
    #[must_use]
    pub fn shop_near(&self, at: Vec2) -> Option<&ShopSpot> {
        crate::server::nearest_shop(&self.plan, at).map(|(_, s)| s)
    }

    /// Retire le décor du monde.
    pub fn remove(self, world: &mut World) {
        for entity in self
            .entities
            .into_iter()
            .chain(self.planes.into_iter().map(|(e, _)| e))
        {
            if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
                physics.remove_statics(entity);
            }
            world.despawn(entity);
        }
        world.remove_resource::<GroundResource>();
    }
}

fn plane_transform(flight: &Flight) -> Transform3d {
    let pose = flight.pose();
    Transform3d {
        translation: pose.position,
        rotation: Vec3::new(0.0, pose.yaw_degrees, pose.roll_degrees),
        scale: Vec3::splat(2.5),
        ..Transform3d::IDENTITY
    }
}
