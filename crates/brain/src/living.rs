//! Mini vies (phase 69) : des besoins qui baissent avec le temps, des lieux qui les
//! comblent, et des variables [`BrainVars`] tenues à jour pour que le cerveau apprenne sa
//! routine (aller manger quand la faim monte, dormir le soir, voir du monde…).
//!
//! Tout l'état vit dans l'ECS ([`Living`], [`LivingPlace`]) : un cerveau ou un script
//! rechargé ne perd rien. Le cerveau lit `besoin_<nom>` (0 = comblé, 100 = urgent) par
//! ses sens `var` et choisit un lieu par son action `move_to`.
//!
//! API Luau (ressource officielle `mini-vie`) :
//!
//! ```lua
//! living.setup({ min = { -60, -40 }, max = { 60, 40 } })      -- navmesh de la zone
//! living.place({ entity = id, satisfies = { "faim" } })       -- un lieu (entité nommée)
//! living.spawn({ entity = id, brain = "mini-vie/data/villageois.sebrain" })
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::{EntityId, entity_by_id, existing_ids};
use se_core::FixedStep;
use se_ecs::{ComponentRegistry, EcsError, Transform, Transform3d};
use se_nav::{CrowdSettings, NavAgent, NavConfig, NavMode, build_nav_world};
use se_script::{ApiFunction, ApiSpec, ScriptExtensions, api};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::component::{Brain, BrainVars};

/// Besoins par défaut d'une mini vie.
pub const DEFAULT_NEEDS: [&str; 3] = ["faim", "energie", "social"];
/// Pertes par défaut (points par minute de jeu), dans l'ordre de [`DEFAULT_NEEDS`].
pub const DEFAULT_LOSS: [f32; 3] = [12.0, 8.0, 10.0];
/// Préfixe des variables écrites dans [`BrainVars`] (`besoin_faim`…).
pub const NEED_VAR_PREFIX: &str = "besoin_";
/// Préfixe des variables « sur place » écrites dans [`BrainVars`] (`ici_Cantine`…).
pub const HERE_VAR_PREFIX: &str = "ici_";

/// Une mini vie : besoins (0 = vide, 100 = comblé) et satisfaction accumulée.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Living {
    /// Besoin → valeur (0 à 100).
    pub needs: BTreeMap<String, f32>,
    /// Pertes par minute de jeu, par besoin (absent : [`DEFAULT_LOSS`] ou 5).
    pub loss_per_min: BTreeMap<String, f32>,
    /// Lieu où se trouve la mini vie (nom), s'il comble un de ses besoins.
    pub at: Option<String>,
    /// Satisfaction moyenne (0 à 1) cumulée × secondes : la récompense de l'apprentissage
    /// pendant la partie.
    pub reward: f32,
    /// Secondes cumulées dans `reward`.
    pub reward_time: f32,
}

impl Default for Living {
    fn default() -> Self {
        Self {
            needs: DEFAULT_NEEDS
                .iter()
                .map(|n| ((*n).to_owned(), 70.0))
                .collect(),
            loss_per_min: BTreeMap::new(),
            at: None,
            reward: 0.0,
            reward_time: 0.0,
        }
    }
}

impl Living {
    /// Perte par minute d'un besoin.
    #[must_use]
    pub fn loss_of(&self, need: &str) -> f32 {
        self.loss_per_min.get(need).copied().unwrap_or_else(|| {
            DEFAULT_NEEDS
                .iter()
                .position(|n| *n == need)
                .map_or(5.0, |i| DEFAULT_LOSS[i])
        })
    }

    /// Satisfaction (0 à 1) : moyenne de `1 − (1 − v/100)²` par besoin. Un besoin délaissé
    /// coûte bien plus qu'un besoin à moitié comblé : ignorer la faim ne paie jamais.
    #[must_use]
    pub fn satisfaction(&self) -> f32 {
        if self.needs.is_empty() {
            return 1.0;
        }
        self.needs
            .values()
            .map(|v| {
                let lack = 1.0 - v / 100.0;
                1.0 - lack * lack
            })
            .sum::<f32>()
            / self.needs.len() as f32
    }
}

/// Un lieu qui comble des besoins (son `Name` est la cible du cerveau).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LivingPlace {
    /// Besoins comblés.
    pub satisfies: Vec<String>,
    /// Gain par minute passée sur place (points).
    pub gain_per_min: f32,
    /// Rayon du lieu (m).
    pub radius: f32,
}

impl Default for LivingPlace {
    fn default() -> Self {
        Self {
            satisfies: Vec::new(),
            gain_per_min: 60.0,
            radius: 6.0,
        }
    }
}

/// Enregistre `Living` et `LivingPlace`.
///
/// # Errors
/// Nom déjà pris par un autre type.
pub fn register_living_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("Living") {
        registry.register::<Living>("Living")?;
    }
    if !registry.contains("LivingPlace") {
        registry.register::<LivingPlace>("LivingPlace")?;
    }
    Ok(())
}

/// Un pas de mini vie pour une entité (partagé avec l'entraînement hors ligne).
/// `dt` en secondes ; `places` : (nom, position x-z, lieu). Met à jour `living` et `vars`.
pub fn living_tick(
    living: &mut Living,
    vars: &mut BrainVars,
    pos: Vec2,
    places: &[(String, Vec2, LivingPlace)],
    dt: f32,
) {
    let minutes = dt / 60.0;
    let here = places
        .iter()
        .find(|(_, p, place)| p.distance_squared(pos) <= place.radius * place.radius);
    living.at = here.map(|(n, _, _)| n.clone());
    // `ici_<lieu>` = 1 sur place : le cerveau peut apprendre à rester jusqu'à être comblé.
    for (name, _, _) in places {
        let v = if living.at.as_deref() == Some(name.as_str()) {
            1.0
        } else {
            0.0
        };
        let key = format!("{HERE_VAR_PREFIX}{name}");
        match vars.values.get_mut(&key) {
            Some(x) => *x = v,
            None => {
                vars.values.insert(key, v);
            }
        }
    }
    let needs: Vec<String> = living.needs.keys().cloned().collect();
    for need in needs {
        let loss = living.loss_of(&need);
        let gain = here
            .filter(|(_, _, place)| place.satisfies.contains(&need))
            .map_or(0.0, |(_, _, place)| place.gain_per_min);
        if let Some(v) = living.needs.get_mut(&need) {
            *v = (*v + (gain - loss) * minutes).clamp(0.0, 100.0);
            let urgency = 100.0 - *v;
            let key = format!("{NEED_VAR_PREFIX}{need}");
            match vars.values.get_mut(&key) {
                Some(x) => *x = urgency,
                None => {
                    vars.values.insert(key, urgency);
                }
            }
        }
    }
    living.reward += living.satisfaction() * dt;
    living.reward_time += dt;
}

/// Lieux du monde : (nom, position x-z, lieu), triés par nom.
fn places(world: &mut World) -> Vec<(String, Vec2, LivingPlace)> {
    let mut q = world.query::<(&se_ecs::Name, &Transform3d, &LivingPlace)>();
    let mut out: Vec<(String, Vec2, LivingPlace)> = q
        .iter(world)
        .map(|(n, t, p)| {
            (
                n.0.clone(),
                Vec2::new(t.translation.x, t.translation.z),
                p.clone(),
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Système à pas fixe : besoins, lieux, variables du cerveau ; recopie la position 3D
/// (x, z) dans le `Transform` 2D (x, −z) des mini vies dessinées en 2D vue de dessus.
pub fn living_step(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let places = places(world);
    let mut q = world.query::<(
        &mut Living,
        &mut BrainVars,
        &Transform3d,
        Option<&mut Transform>,
        Option<&se_core::SimLod>,
    )>();
    for (mut living, mut vars, t3, t2, lod) in q.iter_mut(world) {
        // LOD de simulation (phase 99) : besoins avancés du temps écoulé, moins souvent.
        let ticks = se_core::sim_ticks(lod);
        if ticks == 0 {
            continue;
        }
        let pos = Vec2::new(t3.translation.x, t3.translation.z);
        living_tick(&mut living, &mut vars, pos, &places, dt * ticks as f32);
        if let Some(mut t2) = t2 {
            let flat = Vec2::new(t3.translation.x, -t3.translation.z);
            if t2.translation != flat {
                t2.translation = flat;
            }
        }
    }
}

/// Marque : système déjà ajouté.
#[derive(bevy_ecs::resource::Resource)]
struct LivingInstalled;

/// Installe les mini vies : composants, système (après les cerveaux) et API Luau
/// `living.*`. Les cerveaux ([`crate::install_brains`]) et la navigation
/// ([`se_nav::install_nav`]) doivent être installés avant.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_living(engine: &mut se_core::Engine) -> Result<(), EcsError> {
    register_living_components(&mut engine.registry)?;
    if engine.world.get_resource::<LivingInstalled>().is_none() {
        engine.world.insert_resource(LivingInstalled);
        engine.add_fixed_systems(living_step);
    }
    install_living_script_api(&mut engine.world);
    Ok(())
}

fn entity_arg(
    world: &mut World,
    args: &Value,
    call: &str,
) -> Result<bevy_ecs::entity::Entity, String> {
    let id = args
        .get("entity")
        .and_then(Value::as_u64)
        .filter(|i| *i >= 1)
        .ok_or_else(|| format!("{call} : {{entity = id}} attendu"))?;
    entity_by_id(world, EntityId(id)).map_err(|_| {
        let ids: Vec<String> = existing_ids(world)
            .iter()
            .take(20)
            .map(|i| i.0.to_string())
            .collect();
        format!(
            "{call} : entité {id} introuvable ; IDs existants : {}",
            ids.join(", ")
        )
    })
}

fn f32_pair(v: Option<&Value>) -> Option<[f32; 2]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32])
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// `living.setup({min = {x, z}, max = {x, z}, cell = 1})` : navmesh de la zone.
fn setup(world: &mut World, args: &Value) -> Result<Value, String> {
    let (Some(min), Some(max)) = (f32_pair(args.get("min")), f32_pair(args.get("max"))) else {
        return Err("living.setup : {min = {x, z}, max = {x, z}} attendu".into());
    };
    let cell = args.get("cell").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let config = NavConfig {
        min,
        max,
        cell_size: cell.clamp(0.25, 4.0),
        ..NavConfig::default()
    };
    let stats = build_nav_world(world, config, CrowdSettings::default())
        .map_err(|e| format!("living.setup : {e}"))?;
    Ok(json!({ "walkable_cells": stats.walkable_cells, "tiles": stats.tiles }))
}

/// `living.place({entity, satisfies = {...}, gain = 45, radius = 6})`.
fn place(world: &mut World, args: &Value) -> Result<Value, String> {
    let entity = entity_arg(world, args, "living.place")?;
    let satisfies = strings(args.get("satisfies"));
    if satisfies.is_empty() {
        return Err("living.place : satisfies = {\"faim\", …} attendu".into());
    }
    let mut place = LivingPlace {
        satisfies,
        ..LivingPlace::default()
    };
    if let Some(g) = args.get("gain").and_then(Value::as_f64) {
        place.gain_per_min = g as f32;
    }
    if let Some(r) = args.get("radius").and_then(Value::as_f64) {
        place.radius = r as f32;
    }
    let mut e = world.entity_mut(entity);
    if e.get::<Transform3d>().is_none() {
        let t = e.get::<Transform>().map_or(Vec2::ZERO, |t| t.translation);
        e.insert(Transform3d {
            translation: Vec3::new(t.x, 0.0, -t.y),
            ..Default::default()
        });
    }
    e.insert(place);
    Ok(Value::Bool(true))
}

/// `living.spawn({entity, brain, speed = 1.4, needs = {faim = 70, …}})`.
fn spawn(world: &mut World, args: &Value) -> Result<Value, String> {
    let entity = entity_arg(world, args, "living.spawn")?;
    let Some(brain) = args.get("brain").and_then(Value::as_str) else {
        return Err("living.spawn : brain = \"<ressource>/data/x.sebrain\" attendu".into());
    };
    // Besoins de départ et rythme propres à chacun (déterministes, tirés de l'identifiant) :
    // sans cela, toutes les mini vies feraient la même chose au même moment.
    let id = args.get("entity").and_then(Value::as_u64).unwrap_or(0);
    let mut rng = crate::math::BrainRng::new(id.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut living = Living::default();
    for (i, need) in DEFAULT_NEEDS.iter().enumerate() {
        living
            .needs
            .insert((*need).to_owned(), 65.0 + rng.signed() * 30.0);
        living.loss_per_min.insert(
            (*need).to_owned(),
            DEFAULT_LOSS[i] * (1.0 + rng.signed() * 0.35),
        );
    }
    if let Some(Value::Object(m)) = args.get("needs") {
        for (k, v) in m {
            if let Some(v) = v.as_f64() {
                living.needs.insert(k.clone(), (v as f32).clamp(0.0, 100.0));
            }
        }
    }
    let speed = args.get("speed").and_then(Value::as_f64).unwrap_or(1.4) as f32;
    let mut e = world.entity_mut(entity);
    if e.get::<Transform3d>().is_none() {
        let t = e.get::<Transform>().map_or(Vec2::ZERO, |t| t.translation);
        e.insert(Transform3d {
            translation: Vec3::new(t.x, 0.0, -t.y),
            ..Default::default()
        });
    }
    if e.get::<NavAgent>().is_none() {
        e.insert(NavAgent {
            speed,
            mode: NavMode::Flow,
            arrive_radius: 2.0,
            ..NavAgent::default()
        });
    }
    if e.get::<BrainVars>().is_none() {
        e.insert(BrainVars::default());
    }
    match e.get_mut::<Brain>() {
        Some(mut b) if b.brain != brain => b.brain = brain.to_owned(),
        Some(_) => {}
        None => {
            e.insert(Brain::new(brain));
        }
    }
    if e.get::<Living>().is_none() {
        e.insert(living);
    }
    Ok(Value::Bool(true))
}

/// Description de `living.setup` (phase 136).
const SETUP: ApiSpec = api(
    "living",
    "setup",
    &[("args", "{min: Vec2, max: Vec2, cell: number?}")],
    "{walkable_cells: number, tiles: number}",
    "Prépare les chemins de la zone (x, z) où se promènent les mini vies. cell = précision en mètres (1 par défaut).",
    "local zone_prete = living.setup({ min = { -20, -20 }, max = { 20, 20 } })\nlog.info(\"cases\", zone_prete.walkable_cells)",
);

/// Description de `living.place` (phase 136).
const PLACE: ApiSpec = api(
    "living",
    "place",
    &[(
        "args",
        "{entity: EntityId, satisfies: {string}, gain: number?, radius: number?}",
    )],
    "boolean",
    "Fait d'une entité un lieu qui satisfait des besoins. gain = points par minute, radius = portée en mètres.",
    "local taverne = entity.create({ Name = \"Taverne\", Transform3d = { translation = { 8, 0, 0 } } })\nliving.place({ entity = taverne, satisfies = { \"faim\", \"social\" }, radius = 5 })",
);

/// Description de `living.spawn` (phase 136).
const SPAWN: ApiSpec = api(
    "living",
    "spawn",
    &[(
        "args",
        "{entity: EntityId, brain: string, speed: number?, needs: {[string]: number}?}",
    )],
    "boolean",
    "Donne à une entité une vie autonome : besoins, mini IA et déplacements.",
    "living.setup({ min = { -20, -20 }, max = { 20, 20 } })\nliving.spawn({ entity = self, brain = \"mini-vie/data/villageois.sebrain\", needs = { faim = 40 } })",
);

/// Ajoute `living.setup`, `living.place` et `living.spawn` à l'API Luau.
pub fn install_living_script_api(world: &mut World) {
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    type Call = fn(&mut World, &Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 3] = [(&SETUP, setup), (&PLACE, place), (&SPAWN, spawn)];
    for (spec, f) in calls {
        let call =
            Arc::new(move |world: &mut World, _: &ComponentRegistry, args: Value| f(world, &args));
        let _ = ext.add_described(ApiFunction::from(spec), call);
    }
    world.insert_resource(ext);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_fall_and_places_fill_them() {
        let mut l = Living::default();
        let mut v = BrainVars::default();
        let cantine = LivingPlace {
            satisfies: vec!["faim".into()],
            ..LivingPlace::default()
        };
        let places = vec![("Cantine".to_owned(), Vec2::new(10.0, 0.0), cantine)];
        // Loin : tout baisse.
        living_tick(&mut l, &mut v, Vec2::ZERO, &places, 60.0);
        assert!((l.needs["faim"] - 58.0).abs() < 1e-3);
        assert!((v.values["besoin_faim"] - 42.0).abs() < 1e-3);
        assert_eq!(l.at, None);
        // À la cantine : la faim remonte, le reste baisse.
        living_tick(&mut l, &mut v, Vec2::new(9.0, 1.0), &places, 60.0);
        assert!(l.needs["faim"] > 58.0);
        assert!(l.needs["energie"] < 70.0);
        assert_eq!(l.at.as_deref(), Some("Cantine"));
        assert!(l.reward > 0.0 && (l.reward_time - 120.0).abs() < 1e-3);
    }
}
