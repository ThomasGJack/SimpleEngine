//! Une partie jouée sans fenêtre : départ, gestes, et ce que le joueur voit et entend.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_core::{Engine, MousePoint, PressedKeys, StartPoint};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{EntityId, Name, Transform, Transform3d};
use se_script::{AudioRequest, LogLevel, ScriptActions, ScriptAudio, ScriptHost, ScriptLog};
use se_ui::UiFlow;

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
    /// Gestes depuis le départ.
    pub moves: Moves,
}

impl<'a> Game<'a> {
    /// Monte le jeu et le pose au départ.
    ///
    /// # Errors
    /// Moteur impossible à monter.
    pub fn new(
        workshop: &'a dyn Workshop,
        buttons: Arc<[Press]>,
    ) -> Result<Self, TesterError> {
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
        let started = Instant::now();
        self.engine.tick();
        let cost = started.elapsed();
        self.workshop.screens(&mut self.engine);
        let mut heard = self.listen();
        heard.cost = cost;
        heard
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
