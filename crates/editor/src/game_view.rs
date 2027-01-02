//! Écrans du jeu dans l'éditeur pendant la lecture (menu, compteur, résultats), à la souris et
//! au clavier dans la vue ; jeu de voiture (phase 171) : sa route refaite quand un point du
//! circuit bouge.

use std::time::{Duration, Instant};

use client::game_ui::GameUi;
use glam::Vec2;
use se_command::{Command, CommandSource};
use se_race::scene::{Rebuild, is_stale, read_track, rebuild_commands};
use se_ui::{FlowEvent, UiFlow};

use crate::state::{EditorState, PlayMode, Severity};

/// Temps sans nouveau mouvement avant de refaire la route.
const SETTLE: Duration = Duration::from_millis(350);

/// Écrans du jeu et entrées de la vue.
#[derive(Default)]
pub struct GameView {
    /// Écrans chargés, pendant la lecture.
    pub ui: Option<GameUi>,
    /// Taille de la vue (pixels).
    pub size: (u32, u32),
    /// Souris dans la vue (pixels), si elle a bougé ou cliqué.
    pub pointer: Option<Vec2>,
    /// Clic gauche dans la vue.
    pub click: bool,
    /// Dernier tracé vu, depuis quand, et s'il a déjà été refusé.
    track: Option<(u64, Instant, bool)>,
}

impl EditorState {
    /// Charge les écrans du jeu (`assets/ui`) avant le premier tick : un script peut ouvrir son
    /// menu dès `on_start`.
    pub(crate) fn open_game_screens(&mut self) {
        if self.game.ui.is_some() || !self.assets_root.join(client::game_ui::UI_DIR).is_dir() {
            return;
        }
        let (ui, messages) = GameUi::load(&mut self.engine.world, &self.assets_root, None);
        self.game.ui = ui;
        self.game_io.messages.extend(messages);
    }

    /// Écrans du jeu : boutons, compteur, étape de la partie.
    pub(crate) fn game_screens(&mut self) {
        let world = &mut self.engine.world;
        let messages = client::race_view::ensure_ui(&mut self.game.ui, world, &self.assets_root);
        self.game_io.messages.extend(messages);
        let Some(ui) = &mut self.game.ui else {
            return;
        };
        let size = match self.game.size {
            (0, _) | (_, 0) => (1280, 720),
            size => size,
        };
        let click = std::mem::take(&mut self.game.click);
        let pointer = self.game.pointer.take();
        let events = ui.frame(world, &self.engine.registry, size, pointer, click);
        self.game_io.messages.append(&mut ui.messages);
        for error in client::race_view::after_ui(world, &events) {
            self.say(Severity::Error, format!("écrans du jeu : {error}"));
        }
        for event in &events {
            if let FlowEvent::Action { action, .. } = event {
                match action.as_str() {
                    "quit" => {
                        self.stop();
                        return;
                    }
                    "online" => self.say(
                        Severity::Info,
                        "partie en ligne : bouton « Jouer à plusieurs » de l'éditeur",
                    ),
                    _ => {}
                }
            }
        }
    }

    /// Le jeu tourne et vise à la souris, sans menu ouvert.
    #[must_use]
    pub fn game_wants_mouse(&self) -> bool {
        let world = &self.engine.world;
        self.mode() == PlayMode::Playing
            && !GameUi::takes_input(world)
            && self.game_io.wants_mouse_capture(world)
    }

    /// Ferme les écrans du jeu à la fin de la lecture.
    pub(crate) fn close_game_screens(&mut self) {
        if self.game.ui.take().is_some() {
            self.engine.world.remove_non_send::<UiFlow>();
        }
    }

    /// Refait la route quand un point du circuit ou un réglage a été changé à la main. La
    /// route refaite s'annule avec la modification qui l'a demandée.
    pub(crate) fn refresh_road(&mut self) {
        if !self.run.paused || self.snapshot_taken() {
            return;
        }
        // Route refaite dès l'ouverture, d'un fichier qu'un ancien générateur a écrit : personne n'a
        // rien changé, le projet n'est pas « modifié ».
        let untouched = !self.has_unsaved_changes() && self.history.undo_len() == 0;
        let world = &mut self.engine.world;
        let Some(track) = read_track(world) else {
            self.game.track = None;
            return;
        };
        let now = Instant::now();
        match self.game.track {
            Some((digest, since, false)) if digest == track.digest => {
                if now - since < SETTLE {
                    return;
                }
            }
            Some((digest, _, true)) if digest == track.digest => return,
            _ => {
                self.game.track = Some((track.digest, now, false));
                return;
            }
        }
        self.game.track = Some((track.digest, now, true));
        if !is_stale(world) {
            return;
        }
        let root = self.assets_root.clone();
        let commands = rebuild_commands(world, &track.game, &track.nodes, Rebuild::All, &|rel| {
            root.join(rel)
        });
        let result = commands.map_err(|e| e.to_string()).and_then(|commands| {
            self.history
                .extend_last(
                    &mut self.engine.world,
                    &self.engine.registry,
                    CommandSource::Editor,
                    Command::Batch {
                        label: "route refaite".to_owned(),
                        commands,
                    },
                )
                .map_err(|e| e.to_string())
        });
        match result {
            Ok(_) => {
                if untouched {
                    self.mark_file_current();
                }
                self.say(
                    Severity::Info,
                    "route refaite d'après les points du circuit",
                );
            }
            Err(e) => self.say(Severity::Warn, format!("route inchangée : {e}")),
        }
    }
}
