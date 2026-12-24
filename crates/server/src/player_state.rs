//! Ce que chaque joueur garde (phase 142) : inventaire, argent, progression… relevés sur
//! l'avatar, sauvegardés avec sa session et rendus à son retour.
//!
//! Outil MCP `player_save` : lire et régler la liste, voir ce qui est gardé d'un joueur.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy_ecs::change_detection::Tick;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_ecs::{ComponentRegistry, ComponentWatch, Transform3d};
use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use se_net::{PlayerSave, PlayerStateKeeper, give_back_id, remember_id};
use se_vehicle::{Seated, enter_vehicle};
use serde_json::{Map, Value, json};

use crate::GameServer;

/// Rythme de sauvegarde des composants qui changent sans arrêt.
const PERIOD: Duration = Duration::from_secs(1);

/// Place de l'identifiant d'entité dans la sauvegarde d'un joueur (voir [`se_net::world_ids`]) :
/// à son retour, ce qui lui appartient dans le monde le désigne encore.
const IDS_KEY: &str = "@ids";

/// Place occupée dans un véhicule, dans la sauvegarde d'un joueur.
const SEAT_KEY: &str = "@seat";

/// Un joueur reprend sa place si le véhicule est resté à cette distance (m). Un avion vole
/// quelques secondes sans pilote pendant une mise à jour ; une voiture partie au loin avec
/// un autre n'attire plus son ancien conducteur.
const SEAT_REACH: f64 = 500.0;

/// Nombre de composants gardés par joueur, au plus (un bit chacun, et un pour la place).
const MAX_COMPONENTS: usize = 63;

/// Liste partagée entre l'outil MCP et le relevé fait à chaque tick.
pub type SharedPlayerSave = Arc<Mutex<PlayerSave>>;

struct Seen {
    /// Composants portés, un bit chacun (dans l'ordre de `watches`).
    present: u64,
    /// Un composant périodique a changé depuis le dernier relevé.
    late: bool,
    at: Instant,
}

/// Relevé de l'état des avatars d'après la liste `[player_save]`.
pub struct AvatarState {
    registry: ComponentRegistry,
    shared: SharedPlayerSave,
    /// Liste en cours et surveillance de ses composants (`true` : périodique).
    save: PlayerSave,
    watches: Vec<(ComponentWatch, bool)>,
    /// Tick de changement du relevé précédent.
    last: Tick,
    seen: HashMap<Entity, Seen>,
    /// Composants sauvegardés que le jeu n'a pas su relire (forme changée par une mise à
    /// jour) : rendus tels quels à la sauvegarde, au lieu d'être effacés.
    unread: HashMap<Entity, Map<String, Value>>,
    /// Le joueur reprend sa place dans son véhicule (pas s'il renaît au point d'apparition).
    seats: bool,
}

/// Rassied `avatar` à la place sauvegardée. Place prise, véhicule parti ou disparu : il
/// reste à pied, là où il était.
fn sit_back(world: &mut World, avatar: Entity, saved: &Value) {
    let Ok(seated) = serde_json::from_value::<Seated>(saved.clone()) else {
        return;
    };
    let Some(vehicle) = se_ecs::find_entity(world, seated.vehicle) else {
        return;
    };
    let place = |e| world.get::<Transform3d>(e).map(Transform3d::position);
    let near = place(avatar)
        .zip(place(vehicle))
        .is_some_and(|(a, b)| a.distance(b) <= SEAT_REACH);
    if near && let Err(e) = enter_vehicle(world, avatar, vehicle, Some(usize::from(seated.seat))) {
        eprintln!("retour d'un joueur dans son véhicule impossible, il reste à pied : {e}");
    }
}

impl AvatarState {
    /// Relevé d'après `shared`, avec les composants connus de `registry`. `seats` : un joueur
    /// qui revient reprend sa place dans son véhicule.
    #[must_use]
    pub fn new(registry: ComponentRegistry, shared: SharedPlayerSave, seats: bool) -> Self {
        let mut this = Self {
            registry,
            shared,
            save: PlayerSave::default(),
            watches: Vec::new(),
            last: Tick::new(0),
            seen: HashMap::new(),
            unread: HashMap::new(),
            seats,
        };
        this.reload();
        this
    }

    /// État à sauvegarder : ce que l'avatar porte, et ce qui n'a pas pu être relu.
    fn whole_state(&self, world: &World, avatar: Entity) -> Value {
        let mut state = match state_of(&self.registry, &self.save, world, avatar) {
            Value::Object(state) => state,
            _ => Map::new(),
        };
        let unread = self.unread.get(&avatar);
        if let Some(ids) = remember_id(world, avatar, unread.and_then(|u| u.get(IDS_KEY))) {
            state.insert(IDS_KEY.to_owned(), ids);
        }
        if self.seats
            && let Some(seated) = world.get::<Seated>(avatar)
            && let Ok(seated) = serde_json::to_value(seated)
        {
            state.insert(SEAT_KEY.to_owned(), seated);
        }
        for (name, value) in unread.into_iter().flatten() {
            state.entry(name).or_insert_with(|| value.clone());
        }
        if state.is_empty() {
            Value::Null
        } else {
            Value::Object(state)
        }
    }

    /// Reprend la liste si l'outil MCP l'a changée.
    fn reload(&mut self) {
        let save = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        if self.save == *save && !self.watches.is_empty() {
            return;
        }
        self.save.clone_from(&save);
        let watch = |name: &String, periodic| self.registry.watch(name).map(|w| (w, periodic));
        self.watches = save
            .keep
            .iter()
            .filter_map(|n| watch(n, false))
            .chain(save.periodic.iter().filter_map(|n| watch(n, true)))
            .collect();
        if self.seats
            && let Some(seated) = self.registry.watch("Seated")
        {
            self.watches.push((seated, false));
        }
        // Liste différente : tous les joueurs sont relevés de nouveau.
        self.seen.clear();
    }
}

/// Vérifie les noms d'une liste.
///
/// # Errors
/// Composant inconnu (les noms existants sont donnés) ou présent deux fois.
pub fn check(save: &PlayerSave, registry: &ComponentRegistry) -> Result<(), String> {
    let names: Vec<&String> = save.keep.iter().chain(&save.periodic).collect();
    if names.len() > MAX_COMPONENTS {
        return Err(format!(
            "{} composants : {MAX_COMPONENTS} au plus",
            names.len()
        ));
    }
    for (i, name) in names.iter().enumerate() {
        if !registry.contains(name) {
            return Err(format!(
                "composant « {name} » inconnu ; composants existants : {}",
                registry.names().join(", ")
            ));
        }
        if names[..i].contains(name) {
            return Err(format!("composant « {name} » présent deux fois"));
        }
    }
    Ok(())
}

/// État d'un avatar : les composants de la liste qu'il porte.
#[must_use]
pub fn state_of(
    registry: &ComponentRegistry,
    save: &PlayerSave,
    world: &World,
    avatar: Entity,
) -> Value {
    let mut state = Map::new();
    for name in save.keep.iter().chain(&save.periodic) {
        if let Ok(Some(value)) = registry.get(world, avatar, name) {
            state.insert(name.clone(), value);
        }
    }
    if state.is_empty() {
        Value::Null
    } else {
        Value::Object(state)
    }
}

impl PlayerStateKeeper for AvatarState {
    fn changed(&mut self, world: &mut World, avatar: Entity) -> Option<Value> {
        if world.get::<se_command::EntityId>(avatar).is_none() {
            se_command::assign_ids(world, &self.registry);
        }
        let now = world.change_tick();
        let entity = world.get_entity(avatar).ok()?;
        let (mut present, mut kept, mut periodic) = (0_u64, false, false);
        for (i, (watch, is_periodic)) in self.watches.iter().enumerate() {
            present |= u64::from(watch.has(&entity)) << i;
            if watch.changed(&entity, self.last, now) {
                kept |= !is_periodic;
                periodic |= *is_periodic;
            }
        }
        let due = match self.seen.get_mut(&avatar) {
            None => true,
            Some(seen) => {
                seen.late |= periodic;
                kept || seen.present != present || (seen.late && seen.at.elapsed() >= PERIOD)
            }
        };
        if !due {
            return None;
        }
        self.seen.insert(
            avatar,
            Seen {
                present,
                late: false,
                at: Instant::now(),
            },
        );
        Some(self.whole_state(world, avatar))
    }

    fn scanned(&mut self, world: &mut World) {
        // Tout ce qui sera écrit ensuite porte un tick plus récent.
        self.last = world.increment_change_tick();
        self.reload();
    }

    fn capture(&mut self, world: &World, avatar: Entity) -> Value {
        self.seen.remove(&avatar);
        let state = self.whole_state(world, avatar);
        self.unread.remove(&avatar);
        state
    }

    fn restore(&mut self, world: &mut World, avatar: Entity, state: &Value) {
        let Some(components) = state.as_object() else {
            return;
        };
        if let Some(ids) = components.get(IDS_KEY) {
            give_back_id(world, avatar, ids);
            let kept = self.unread.entry(avatar).or_default();
            kept.insert(IDS_KEY.to_owned(), ids.clone());
        }
        let Ok(mut entity) = world.get_entity_mut(avatar) else {
            return;
        };
        for (name, value) in components.iter().filter(|(name, _)| !name.starts_with('@')) {
            if let Err(e) = self.registry.insert(&mut entity, name, value.clone()) {
                eprintln!("sauvegarde du joueur : {name} illisible, gardé tel quel en base : {e}");
                self.unread
                    .entry(avatar)
                    .or_default()
                    .insert(name.clone(), value.clone());
            }
        }
        if self.seats
            && let Some(seated) = components.get(SEAT_KEY)
        {
            sit_back(world, avatar, seated);
        }
    }
}

/// Outils de ce module.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let names = json!({ "type": "array", "items": { "type": "string" } });
    vec![ToolDef {
        name: "player_save",
        description: "Ce que les joueurs gardent quand ils partent, quand le serveur redémarre ou plante, et quand la base est coupée. Sans argument : la liste en vigueur et l'état de la sauvegarde. `keep` : composants de l'avatar mis à l'abri dès qu'ils changent (défaut Inventory, Wallet, Skills, QuestLog) ; `periodic` : composants qui changent sans arrêt, mis à l'abri chaque seconde (défaut Job, CriminalRecord, Data). La place occupée dans un véhicule est toujours gardée. Appliqué tout de suite ; `previous` donne la liste d'avant, à renvoyer pour annuler. `player` (nom) : ajoute `state`, ce qui est gardé de ce joueur connecté. Pour garder la liste après un redémarrage : section [player_save] du .seserver.",
        schema: json!({ "type": "object", "properties": {
            "keep": names, "periodic": names, "player": { "type": "string" }
        } }),
        permission: Permission::Run,
        hints: ToolHints::SET,
    }]
}

fn list(args: &Map<String, Value>, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(value) = args.get(key) else {
        return Ok(None);
    };
    serde_json::from_value(value.clone())
        .map(Some)
        .map_err(|_| format!("argument « {key} » invalide : liste de noms de composants attendue"))
}

/// Exécute `player_save` ; `None` pour un autre outil.
pub fn call(
    game: &mut GameServer,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Result<(Vec<ToolContent>, String), String>> {
    (tool == "player_save").then(|| player_save(game, args))
}

fn player_save(
    game: &mut GameServer,
    args: &Map<String, Value>,
) -> Result<(Vec<ToolContent>, String), String> {
    let lock = || {
        game.player_save
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    };
    let previous = lock().clone();
    let mut save = previous.clone();
    if let Some(keep) = list(args, "keep")? {
        save.keep = keep;
    }
    if let Some(periodic) = list(args, "periodic")? {
        save.periodic = periodic;
    }
    check(&save, &game.engine.registry)?;
    lock().clone_from(&save);
    let mut value = json!({
        "settings": save,
        "previous": previous,
        "persistence": game.persistence.as_ref().map(crate::Persistence::metrics),
        "waiting_for_save": game.net.restoring_count(),
    });
    if let Some(player) = args.get("player").and_then(Value::as_str) {
        let viewers = game.net.viewers_info();
        let Some(viewer) = viewers.iter().find(|v| v.name == player) else {
            let names: Vec<&str> = viewers.iter().take(20).map(|v| v.name.as_str()).collect();
            return Err(format!(
                "joueur « {player} » introuvable ; joueurs présents (20 premiers) : {}",
                names.join(", ")
            ));
        };
        value["state"] = state_of(
            &game.engine.registry,
            &save,
            &game.engine.world,
            viewer.entity,
        );
    }
    let summary = format!(
        "gardés tout de suite : {} ; chaque seconde : {}",
        save.keep.join(", "),
        save.periodic.join(", ")
    );
    Ok((vec![ToolContent::Json(value)], summary))
}

#[cfg(test)]
mod tests {
    use bevy_ecs::component::Component;
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Component, Serialize, Deserialize)]
    struct Bag(u32);
    #[derive(Component, Serialize, Deserialize)]
    struct Clock(u32);

    #[test]
    fn a_change_is_reported_once_and_periodic_ones_wait() {
        let mut registry = ComponentRegistry::new();
        registry.register::<Bag>("Bag").unwrap();
        registry.register::<Clock>("Clock").unwrap();
        let save = PlayerSave {
            keep: vec!["Bag".to_owned()],
            periodic: vec!["Clock".to_owned()],
        };
        assert!(check(&save, &registry).is_ok());
        let mut state =
            AvatarState::new(registry.clone(), Arc::new(Mutex::new(save.clone())), false);
        let mut world = World::new();
        let avatar = world.spawn((Bag(1), Clock(0))).id();
        let mut scan = |world: &mut World| {
            let changed = state.changed(world, avatar);
            state.scanned(world);
            changed
        };
        assert_eq!(scan(&mut world), Some(json!({ "Bag": 1, "Clock": 0 })));
        assert_eq!(scan(&mut world), None);
        world.get_mut::<Bag>(avatar).unwrap().0 = 2;
        assert_eq!(scan(&mut world).unwrap()["Bag"], 2);
        world.get_mut::<Clock>(avatar).unwrap().0 = 5;
        assert_eq!(scan(&mut world), None, "attend la seconde");
        std::thread::sleep(PERIOD);
        assert_eq!(scan(&mut world).unwrap()["Clock"], 5);
        world.entity_mut(avatar).remove::<Bag>();
        assert_eq!(scan(&mut world), Some(json!({ "Clock": 5 })));

        // Une forme que ce jeu ne sait plus lire n'est pas perdue, tant que rien ne la remplace.
        let old = json!({ "Bag": { "slots": [7] }, "Clock": 9 });
        state.restore(&mut world, avatar, &old);
        assert_eq!(state.capture(&world, avatar), old);
        state.restore(&mut world, avatar, &old);
        world.entity_mut(avatar).insert(Bag(3));
        assert_eq!(
            state.capture(&world, avatar),
            json!({ "Bag": 3, "Clock": 9 })
        );

        let unknown = PlayerSave {
            keep: vec!["Sac".to_owned()],
            ..save
        };
        assert!(check(&unknown, &registry).unwrap_err().contains("Bag"));
    }
}
