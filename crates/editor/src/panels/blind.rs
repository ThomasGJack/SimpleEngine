//! Phase 195 : « Lequel est le vrai ? », dans le panneau « Fidélité ». Deux sons au même
//! niveau, l'enregistrement et le calcul ; on choisit, et le résultat ne se montre qu'à la fin.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{RichText, Ui};
use se_audio::real::{BlindTrial, Clip, REFERENCE_FOLDER, Side, find_pairs};
use se_audio::{AudioEngine, Bus};

use crate::theme::{self, color};

/// Paires d'un essai.
const PAIRS: usize = 10;

type Drawn = Result<(BlindTrial, Vec<String>), String>;

/// État de l'essai.
#[derive(Default)]
pub struct BlindPanel {
    trial: Option<BlindTrial>,
    problems: Vec<String>,
    preparing: Option<Receiver<Drawn>>,
    audio: Option<AudioEngine>,
    /// Sons A et B écoutés au moins une fois.
    heard: [bool; 2],
    error: Option<String>,
}

impl BlindPanel {
    /// Installe un essai déjà tiré.
    pub fn begin(&mut self, trial: BlindTrial, problems: Vec<String>) {
        *self = Self {
            trial: Some(trial),
            problems,
            audio: self.audio.take(),
            ..Self::default()
        };
    }

    /// L'essai en cours.
    #[must_use]
    pub fn trial(&self) -> Option<&BlindTrial> {
        self.trial.as_ref()
    }

    fn prepare(&mut self, folder: &Path) {
        let (send, receive) = channel();
        let folder = folder.to_path_buf();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos());
        // Calculer dix sons prend un moment : l'éditeur reste fluide.
        std::thread::spawn(move || {
            let drawn =
                BlindTrial::draw(&find_pairs(&folder), PAIRS, seed).map_err(|e| e.to_string());
            let _ = send.send(drawn);
        });
        self.error = None;
        self.preparing = Some(receive);
    }

    fn receive(&mut self) {
        let Some(receiver) = &self.preparing else {
            return;
        };
        match receiver.try_recv() {
            Ok(Ok((trial, problems))) => self.begin(trial, problems),
            Ok(Err(e)) => {
                self.preparing = None;
                self.error = Some(e);
            }
            Err(TryRecvError::Disconnected) => {
                self.preparing = None;
                self.error = Some("l'essai n'a pas pu être préparé".to_owned());
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn play(&mut self, clip: &Clip) {
        if self.audio.is_none() {
            self.audio = AudioEngine::new_or_silent().ok();
        }
        let Some(audio) = &mut self.audio else {
            self.error = Some("aucune sortie son".to_owned());
            return;
        };
        if let Err(e) = audio.play_pcm(Bus::Effects, &clip.samples, clip.rate) {
            self.error = Some(e.to_string());
        }
    }

    /// Dessine l'essai. `folder` : enregistrements du projet.
    pub fn show(&mut self, ui: &mut Ui, folder: &Path) {
        self.receive();
        egui::CollapsingHeader::new("Lequel est le vrai ?")
            .id_salt("blind_trial")
            .show(ui, |ui| self.contents(ui, folder));
    }

    fn contents(&mut self, ui: &mut Ui, folder: &Path) {
        if self.preparing.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Préparation des sons…");
            });
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(color::error()));
        }
        let pair = self.trial.as_ref().and_then(BlindTrial::current).cloned();
        let (Some(trial), Some(pair)) = (&self.trial, pair) else {
            self.result(ui);
            if theme::accent_button(ui, "Commencer l'essai").clicked() {
                self.prepare(folder);
            }
            return;
        };
        ui.label(format!(
            "Paire {} sur {} : un son est enregistré, l'autre est calculé.",
            trial.answers.len() + 1,
            trial.pairs.len()
        ));
        ui.horizontal(|ui| {
            for (i, name) in ["Écouter A", "Écouter B"].into_iter().enumerate() {
                if ui.button(name).clicked() {
                    self.heard[i] = true;
                    self.play(&pair.sounds[i]);
                }
            }
        });
        ui.add_enabled_ui(self.heard == [true, true], |ui| {
            ui.horizontal(|ui| {
                for (side, name) in [(Side::A, "A est le vrai"), (Side::B, "B est le vrai")] {
                    if ui
                        .button(name)
                        .on_disabled_hover_text("Écoutez d'abord les deux sons")
                        .clicked()
                    {
                        self.heard = [false; 2];
                        if let Some(trial) = &mut self.trial {
                            trial.answer(side);
                        }
                    }
                }
            });
        });
    }

    fn result(&self, ui: &mut Ui) {
        let Some((trial, passed)) = self.trial.as_ref().and_then(|t| Some((t, t.passed()?))) else {
            ui.label(
                RichText::new(format!(
                    "Compare vos enregistrements au calcul, à l'oreille. Posez chaque son et sa \
                     fiche dans {REFERENCE_FOLDER}."
                ))
                .color(color::muted()),
            );
            return;
        };
        let (text, tint) = if passed {
            ("le calcul passe pour vrai", color::ok())
        } else {
            ("le calcul se reconnaît encore", color::warn())
        };
        ui.label(
            RichText::new(format!(
                "Vrai reconnu {} fois sur {} : {text}.",
                trial.recognized(),
                trial.pairs.len()
            ))
            .color(tint),
        );
        for (pair, answer) in trial.pairs.iter().zip(&trial.answers) {
            let found = if *answer == pair.real {
                "reconnu"
            } else {
                "confondu"
            };
            ui.label(
                RichText::new(format!("{} : {found}", pair.name))
                    .small()
                    .color(color::muted()),
            );
        }
        for problem in &self.problems {
            ui.label(RichText::new(problem).small().color(color::error()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_audio::real::Pair;

    /// Textes montrés par une image du panneau.
    fn texts(panel: &mut BlindPanel) -> String {
        let ctx = egui::Context::default();
        let mut all = String::new();
        // La première image d'egui ne fait que mesurer.
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel.contents(ui, Path::new("absent"));
            });
            output.textures_delta.clear();
            all = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        all
    }

    #[test]
    fn the_answer_stays_hidden_until_the_end() {
        let clip = Clip {
            rate: 48_000,
            samples: vec![0.1; 100],
        };
        let pair = Pair {
            name: "verre de cuisine".to_owned(),
            sounds: [clip.clone(), clip],
            real: Side::B,
        };
        let mut panel = BlindPanel::default();
        assert!(texts(&mut panel).contains(REFERENCE_FOLDER));
        let trial = BlindTrial {
            pairs: vec![pair.clone(), pair],
            answers: Vec::new(),
        };
        panel.begin(trial, Vec::new());
        let shown = texts(&mut panel);
        assert!(shown.contains("Paire 1 sur 2") && !shown.contains("verre"));
        for side in [Side::A, Side::B] {
            if let Some(trial) = &mut panel.trial {
                trial.answer(side);
            }
        }
        let shown = texts(&mut panel);
        assert!(shown.contains("reconnu 1 fois sur 2"), "{shown}");
        assert!(shown.contains("verre de cuisine : confondu"), "{shown}");
    }
}
