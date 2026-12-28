//! Une partie jouée sans fenêtre : départ, gestes, et ce que le joueur voit et entend.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_core::{Engine, MousePoint, PressedKeys, StartPoint};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{EntityId, IdAllocator, Name, Transform, Transform3d, peek_entity};
use se_script::{AudioRequest, LogLevel, ScriptActions, ScriptAudio, ScriptHost, ScriptLog};
use se_ui::UiFlow;
use serde_json::Value;

use crate::error::TesterError;
use crate::press::{Held, Moves, Press};

/// Graine des parties du testeur : deux parties avec les mêmes gestes sont identiques.
pub const SEED: u64 = 217;

/// Prend une image du jeu, en PNG.
pub type Painter = Box<dyn FnMut(&mut Engine) -> Result<Vec<u8>, String>>;

/// Ce que le programme hôte (éditeur) fournit : le moteur monté comme pour jouer, et les écrans.
pub trait Workshop: Send + Sync {
    /// Dossier des assets du jeu testé.
    fn assets(&self) -> PathBuf;

    /// Scène de départ, telle qu'on la montre (relative aux assets).
    fn scene(&self) -> String;

    /// Moteur neuf, scène de départ chargée. Appelé dans le fil qui jouera.
    ///
    /// # Errors
    /// Raison lisible.
    fn engine(&self) -> Result<Engine, String>;

    /// Une partie commence, entités déjà en place : scènes, écrans, dossier de parties à part.
    ///
    /// # Errors
    /// Raison lisible.
    fn begin(&self, engine: &mut Engine) -> Result<(), String>;

    /// Une étape des écrans du jeu, après chaque tick.
    fn screens(&self, engine: &mut Engine);

    /// Nombre de scènes ouvertes par les scripts depuis le début de la partie, et vrai si celle
    /// qui se joue est la scène de départ.
    fn scenes(&self, world: &World) -> (u64, bool);

    /// Dit si un nom réservé (« @cube ») se dessine sans fichier.
    fn builtin(&self) -> fn(&str) -> bool;

    /// De quoi prendre des images ; `None` sans carte graphique.
    fn painter(&self) -> Option<Painter>;
}

/// Ce qui s'est passé pendant un tick.
#[derive(Debug, Default)]
pub struct Heard {
    /// Erreurs de scripts.
    pub errors: Vec<ScriptLog>,
    /// Paniques attrapées : système et message.
    pub faults: Vec<(String, String)>,
    /// Sons demandés (chemins relatifs aux assets).
    pub sounds: Vec<String>,
    /// Temps de calcul.
    pub cost: Duration,
}

/// Une partie en cours.
pub struct Game<'a> {
    /// Moteur du jeu.
    pub engine: Engine,
    workshop: &'a dyn Workshop,
    start: StartPoint,
    buttons: Arc<[Press]>,
    held: Held,
    log_seq: u64,
    fault_seq: u64,
    /// Scènes ouvertes au dernier tick.
    opened: u64,
    /// Gestes depuis le départ.
    pub moves: Moves,
}

impl<'a> Game<'a> {
    /// Monte le jeu et le pose au départ.
    ///
    /// # Errors
    /// Moteur impossible à monter.
    pub fn new(workshop: &'a dyn Workshop, buttons: Arc<[Press]>) -> Result<Self, TesterError> {
        let mut engine = workshop.engine().map_err(TesterError::Start)?;
        // Un cœur par partie : plusieurs parties tournent côte à côte.
        engine.set_parallel_systems(se_core::ParallelSystems::Never);
        let start = engine.start_point()?;
        let mut game = Self {
            engine,
            workshop,
            start,
            buttons,
            held: 0,
            log_seq: 0,
            fault_seq: 0,
            opened: 0,
            moves: Moves::default(),
        };
        game.restart()?;
        Ok(game)
    }

    /// Boutons du jeu, dans l'ordre des bits de [`Held`].
    #[must_use]
    pub fn buttons(&self) -> &[Press] {
        &self.buttons
    }

    /// Change la liste des boutons ; la partie repart du début.
    ///
    /// # Errors
    /// Voir [`Self::restart`].
    pub fn set_buttons(&mut self, buttons: Arc<[Press]>) -> Result<(), TesterError> {
        self.buttons = buttons;
        self.restart()
    }

    /// Le départ de chaque partie.
    #[must_use]
    pub fn start(&self) -> &StartPoint {
        &self.start
    }

    /// Recommence la partie : toujours exactement le même départ.
    ///
    /// # Errors
    /// Composant ou écran refusé.
    pub fn restart(&mut self) -> Result<(), TesterError> {
        self.engine.return_to(&self.start, SEED)?;
        self.workshop
            .begin(&mut self.engine)
            .map_err(TesterError::Start)?;
        self.held = 0;
        self.moves = Moves::default();
        self.engine.world.remove_resource::<Renumbered>();
        self.opened = self.workshop.scenes(&self.engine.world).0;
        self.fault_seq = self.engine.faults().total();
        self.log_seq = self
            .logs()
            .and_then(|h| h.logs.since(0).last().map(|l| l.seq))
            .unwrap_or(0);
        Ok(())
    }

    /// Note la partie qui commence, pour la rejouer à l'identique. À appeler après
    /// [`Self::restart`], avant le premier geste.
    ///
    /// # Errors
    /// Enregistrement déjà en cours.
    pub fn record(&mut self, ticks: u32) -> Result<(), TesterError> {
        Ok(self.engine.start_recording(ticks as usize + 1, SEED)?)
    }

    fn logs(&self) -> Option<&ScriptHost> {
        self.engine.world.get_non_send::<ScriptHost>()
    }

    /// Boutons tenus au dernier tick.
    #[must_use]
    pub fn held(&self) -> Held {
        self.held
    }

    /// Un tick, avec ces gestes.
    pub fn play(&mut self, held: Held, click: Option<Arc<str>>) -> Heard {
        self.press(held);
        if let Some(key) = &click
            && let Some(mut flow) = self.engine.world.get_non_send_mut::<UiFlow>()
        {
            // Un bouton disparu depuis ne fait rien, comme un clic à côté.
            let _ = flow.click(key);
        }
        self.moves.push(held, click);
        let next = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .map_or(0, IdAllocator::peek);
        let started = Instant::now();
        self.engine.tick();
        let cost = started.elapsed();
        self.follow_scene(next);
        self.workshop.screens(&mut self.engine);
        let mut heard = self.listen();
        heard.cost = cost;
        heard
    }

    /// Le jeu a rouvert sa scène de départ (`scene.restart()`) : les mêmes objets portent
    /// d'autres numéros, à partir de `next`. On les retrouve par leur nom et leur place.
    fn follow_scene(&mut self, next: u64) {
        let (opened, home) = self.workshop.scenes(&self.engine.world);
        if opened == self.opened {
            return;
        }
        self.opened = opened;
        self.engine.world.remove_resource::<Renumbered>();
        if !home {
            return;
        }
        let mut fresh: HashMap<String, Vec<(u64, Vec3)>> = HashMap::new();
        let world = &mut self.engine.world;
        let mut query = world.query::<(Entity, &EntityId, Option<&Name>)>();
        for (entity, id, name) in query.iter(world).filter(|(_, id, _)| id.0 >= next) {
            let name = name.map(|n| n.0.clone()).unwrap_or_default();
            let at = place(world, entity).unwrap_or_default();
            fresh.entry(name).or_default().push((id.0, at));
        }
        // L'ordre du monde n'est pas toujours le même : celui des numéros, si.
        for group in fresh.values_mut() {
            group.sort_unstable_by_key(|(id, _)| *id);
        }
        let mut renumbered = Renumbered::default();
        for entity in self.start.entities() {
            let part = |name: &str| entity.components.get(name);
            let name = part("Name").and_then(Value::as_str).unwrap_or_default();
            let Some(group) = fresh.get_mut(name) else {
                continue;
            };
            let at = part("Transform3d")
                .or(part("Transform"))
                .and_then(|t| crate::scenery::vector(t.get("translation")))
                .unwrap_or_default();
            let nearest = group
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    (a.1 - at)
                        .length_squared()
                        .total_cmp(&(b.1 - at).length_squared())
                })
                .map(|(i, _)| i);
            if let Some(i) = nearest {
                let (id, _) = group.remove(i);
                renumbered.now.insert(entity.id, id);
                renumbered.first.insert(id, entity.id);
            }
        }
        world.insert_resource(renumbered);
    }

    /// Refait des gestes depuis l'instant présent.
    pub fn repeat(&mut self, moves: &Moves, mut each: impl FnMut(&mut Self, Heard)) {
        for (held, click) in moves.iter() {
            let heard = self.play(held, click);
            each(self, heard);
        }
    }

    fn press(&mut self, held: Held) {
        let buttons = self.buttons.clone();
        let before = std::mem::replace(&mut self.held, held);
        let world = &mut self.engine.world;
        let mut keys = PressedKeys::default();
        let mut point = None;
        for (i, button) in buttons.iter().enumerate() {
            let on = held & (1 << i) != 0;
            match button {
                Press::Action(name) => {
                    if (on || before & (1 << i) != 0)
                        && let Some(mut actions) = world.get_resource_mut::<ScriptActions>()
                    {
                        actions.record(name, on, f32::from(u8::from(on)));
                    }
                }
                Press::Look(name, amount) => {
                    if on
                        && let Some(mut actions) = world.get_resource_mut::<ScriptActions>()
                        && let Ok(player) = actions.player_mut(1)
                    {
                        player.record_motion(name, *amount);
                    }
                }
                Press::Key(key) if on => {
                    keys.0.insert(key.clone());
                }
                Press::Point(p) if on => point = Some(*p),
                Press::Key(_) | Press::Point(_) => {}
            }
        }
        if buttons.iter().any(|b| matches!(b, Press::Key(_))) {
            world.insert_resource(keys);
        }
        if let Some(point) = point {
            world.insert_resource(MousePoint(Some(point)));
        }
    }

    fn listen(&mut self) -> Heard {
        let mut heard = Heard::default();
        let faults = self.engine.faults();
        for fault in faults.since(self.fault_seq) {
            heard
                .faults
                .push((fault.system.clone(), fault.message.clone()));
        }
        self.fault_seq = faults.total();
        let mut last = self.log_seq;
        if let Some(host) = self.logs() {
            for log in host.logs.since(self.log_seq) {
                last = log.seq;
                if log.level == LogLevel::Error {
                    heard.errors.push(log.clone());
                }
            }
        }
        self.log_seq = last;
        if let Some(mut audio) = self.engine.world.get_resource_mut::<ScriptAudio>()
            && !audio.pending().is_empty()
        {
            for request in audio.drain() {
                if let AudioRequest::Play { path, .. } | AudioRequest::Music { path } = request {
                    heard.sounds.push(path);
                }
            }
        }
        if let Some(mut actions) = self.engine.world.get_resource_mut::<ScriptActions>() {
            // Personne ne tient la manette : vibrations et réglages demandés sont oubliés.
            actions.drain_rumbles();
            actions.drain_requests();
        }
        heard
    }

    /// Boutons du menu ouvert, sauf ceux qui quittent le jeu. `None` : aucun menu, on joue.
    #[must_use]
    pub fn menu(&self) -> Option<Vec<Arc<str>>> {
        let flow = self.engine.world.get_non_send::<UiFlow>()?;
        if !flow.takes_input() {
            return None;
        }
        let ui = flow.top()?;
        Some(
            ui.widgets_info()
                .into_iter()
                .filter(|w| w.kind == "Button" && w.action.as_deref() != Some("quit"))
                .filter_map(|w| w.key.map(Arc::from))
                .collect(),
        )
    }
}

/// Numéros des objets du départ depuis que le jeu a rouvert sa scène.
#[derive(Resource, Debug, Default)]
struct Renumbered {
    /// Numéro du départ : numéro d'aujourd'hui.
    now: HashMap<u64, u64>,
    /// Numéro d'aujourd'hui : numéro du départ.
    first: HashMap<u64, u64>,
}

/// Objet qui portait ce numéro au départ de la partie, même si le jeu a recommencé sa scène.
#[must_use]
pub fn entity(world: &World, id: u64) -> Option<Entity> {
    let now = world
        .get_resource::<Renumbered>()
        .and_then(|r| r.now.get(&id).copied())
        .unwrap_or(id);
    peek_entity(world, EntityId(now))
}

/// Numéro que portait cet objet au départ de la partie, ou son propre numéro s'il est né depuis.
#[must_use]
pub fn first_id(world: &World, id: EntityId) -> u64 {
    world
        .get_resource::<Renumbered>()
        .and_then(|r| r.first.get(&id.0).copied())
        .unwrap_or(id.0)
}

/// Position d'un objet, 2D ou 3D.
#[must_use]
pub fn place(world: &World, entity: Entity) -> Option<Vec3> {
    world
        .get::<Transform3d>(entity)
        .map(|t| t.translation)
        .or_else(|| {
            world
                .get::<Transform>(entity)
                .map(|t| t.translation.extend(0.0))
        })
}

/// Nom d'un objet, ou son numéro.
#[must_use]
pub fn name_of(world: &World, entity: Entity) -> String {
    world.get::<Name>(entity).map_or_else(
        || {
            world
                .get::<EntityId>(entity)
                .map_or_else(|| "objet".to_owned(), |id| format!("objet {}", id.0))
        },
        |n| n.0.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un jeu dont le bouton « recommencer » rouvre sa scène, comme `scene.restart()`.
    struct Reopening;

    #[derive(Resource, Default)]
    struct Opened(u64);

    const SCENE: [(&str, f32); 3] = [("piece", 4.0), ("piece", 8.0), ("heros", 0.0)];

    fn fill(world: &mut World, first: u64, reversed: bool) {
        let mut order: Vec<usize> = (0..SCENE.len()).collect();
        if reversed {
            order.reverse();
        }
        for (n, i) in order.into_iter().enumerate() {
            let (name, x) = SCENE[i];
            world.spawn((
                EntityId(first + n as u64),
                Name(name.to_owned()),
                Transform {
                    translation: glam::Vec2::new(x, 0.0),
                    ..Transform::default()
                },
            ));
        }
    }

    impl Workshop for Reopening {
        fn assets(&self) -> PathBuf {
            PathBuf::new()
        }
        fn scene(&self) -> String {
            String::new()
        }
        fn engine(&self) -> Result<Engine, String> {
            let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
            fill(&mut engine.world, 1, false);
            let mut ids = IdAllocator::default();
            ids.reserve(EntityId(SCENE.len() as u64));
            engine.world.insert_resource(ids);
            engine.world.insert_resource(Opened::default());
            Ok(engine)
        }
        fn begin(&self, _: &mut Engine) -> Result<(), String> {
            Ok(())
        }
        fn screens(&self, _: &mut Engine) {}
        fn scenes(&self, world: &World) -> (u64, bool) {
            (world.get_resource::<Opened>().map_or(0, |o| o.0), true)
        }
        fn builtin(&self) -> fn(&str) -> bool {
            |_| true
        }
        fn painter(&self) -> Option<Painter> {
            None
        }
    }

    #[test]
    fn objects_keep_their_number_when_the_game_reopens_its_scene() {
        let mut game = Game::new(&Reopening, Arc::from([])).unwrap();
        let x = |game: &Game<'_>, id: u64| {
            let world = &game.engine.world;
            entity(world, id).and_then(|e| place(world, e)).map(|p| p.x)
        };
        assert_eq!([1, 2, 3].map(|id| x(&game, id)), [4.0, 8.0, 0.0].map(Some));

        let world = &mut game.engine.world;
        let old: Vec<Entity> = world
            .query::<(Entity, &EntityId)>()
            .iter(world)
            .map(|(e, _)| e)
            .collect();
        for entity in old {
            world.despawn(entity);
        }
        fill(world, 4, true);
        world.insert_resource(Opened(1));
        assert_eq!(x(&game, 3), None);
        game.follow_scene(4);

        assert_eq!([1, 2, 3].map(|id| x(&game, id)), [4.0, 8.0, 0.0].map(Some));
        assert_eq!(first_id(&game.engine.world, EntityId(4)), 3);
        assert_eq!(first_id(&game.engine.world, EntityId(9)), 9);
    }
}
