//! Panneau « Photo en objet » (phase 216) : déposer une photo sur l'éditeur suffit. Le panneau
//! passe par les outils `photo_object`, `photo_object_status` et `photo_models` de l'IA.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{RichText, TextEdit, Ui};
use se_mcp::{PhotoJobs, PhotoModels, PhotoState};
use se_photo::fetch::Model;
use se_photo::maker::ENOUGH;
use serde_json::json;

use super::{EditorUi, Tab, Viewer};
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Attente après la dernière photo déposée : un lot arrive en plusieurs fois.
const SETTLE: Duration = Duration::from_millis(400);

/// État du panneau.
#[derive(Default)]
pub struct PhotoObjectPanel {
    photos: Vec<PathBuf>,
    typed: String,
    name: String,
    size: String,
    material: String,
    /// Dernière photo déposée, tant que le calcul n'est pas parti.
    dropped: Option<Instant>,
    /// Lancer dès que les modèles sont là.
    waiting: bool,
    /// Où poser l'objet : ce que la vue regarde.
    at: [f32; 3],
    /// Dernier travail annoncé.
    told: u64,
    /// Notes de l'objet posé.
    notes: Vec<String>,
    summary: String,
    error: String,
}

fn is_photo(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    ["jpg", "jpeg", "png"].contains(&ext.to_ascii_lowercase().as_str())
}

/// Nom d'objet tiré d'un nom de fichier : lettres, chiffres, `_` et `-`.
fn plain_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let clean: String = stem
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        })
        .take(40)
        .collect();
    let clean = clean.trim_matches('_').to_owned();
    if clean.is_empty() {
        "objet".to_owned()
    } else {
        clean
    }
}

/// Modèles qui manquent pour ces photos ; la matière n'est jamais obligatoire.
fn missing(state: &mut EditorState, photos: usize) -> Vec<Model> {
    let store = state
        .engine
        .world
        .get_resource_or_init::<PhotoModels>()
        .0
        .clone();
    let mut need = vec![Model::Cutout, Model::Looker];
    if photos < ENOUGH {
        need.push(Model::Shape);
    }
    need.retain(|m| !store.has(*m));
    need
}

impl PhotoObjectPanel {
    /// Prend des photos ou un dossier ; ouvre un nouvel objet si le précédent est fini.
    fn add(&mut self, paths: Vec<PathBuf>) {
        if self.dropped.is_none() {
            self.photos.clear();
            self.name.clear();
            self.summary.clear();
            self.error.clear();
            self.notes.clear();
        }
        for path in paths {
            if self.name.is_empty() {
                self.name = plain_name(&path);
            }
            if !self.photos.contains(&path) {
                self.photos.push(path);
            }
        }
        self.dropped = Some(Instant::now());
    }

    fn start(&mut self, state: &mut EditorState, again: bool) {
        self.dropped = None;
        self.error.clear();
        let mut args =
            json!({ "photos": self.photos, "name": self.name, "confirm": again, "at": self.at });
        if !again {
            // Un autre objet porte déjà ce nom : le suivant s'appelle vase_2.
            let base = self.name.clone();
            let taken = |n: &str| {
                state
                    .assets_root
                    .join(format!("prefabs/{n}.seprefab"))
                    .exists()
            };
            let free = std::iter::once(base.clone())
                .chain((2..).map(|i| format!("{base}_{i}")))
                .find(|n| !taken(n));
            self.name = free.unwrap_or(base);
            args["name"] = json!(self.name);
        }
        for (key, value) in [("size", &self.size), ("material", &self.material)] {
            if !value.trim().is_empty() {
                args[key] = json!(value.trim());
            }
        }
        if let Err(e) = state.run_tool("photo_object", args) {
            self.error = e;
        }
    }
}

impl EditorUi {
    /// Photos lâchées sur la fenêtre, et suite du travail : à chaque image, panneau ouvert ou non.
    pub(super) fn photo_object_frame(
        &mut self,
        ctx: &egui::Context,
        state: &mut EditorState,
        target: glam::Vec3,
    ) {
        self.photo_object.at = target.to_array();
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        let photos: Vec<PathBuf> = dropped
            .into_iter()
            .filter(|p| is_photo(p) || p.is_dir())
            .collect();
        if !photos.is_empty() {
            self.photo_object.add(photos);
            self.focus_tab(Tab::PhotoObject);
        }
        let panel = &mut self.photo_object;
        if let Some(at) = panel.dropped {
            if at.elapsed() < SETTLE {
                ctx.request_repaint_after(SETTLE);
            } else {
                panel.dropped = None;
                let count = panel.count();
                if missing(state, count).iter().any(|m| *m != Model::Looker) {
                    // Rien ne se télécharge tout seul : le panneau montre le bouton.
                    panel.waiting = true;
                } else {
                    panel.start(state, false);
                }
            }
        }
        let Some(jobs) = state.engine.world.get_resource::<PhotoJobs>().cloned() else {
            return;
        };
        match jobs.state() {
            PhotoState::Idle => {}
            PhotoState::Running { part, .. } => {
                ctx.request_repaint_after(Duration::from_millis(200));
                // Posé une fois la partie arrêtée : Stop remettrait la scène d'avant.
                if part >= 1.0 && state.mode() == crate::state::PlayMode::Edit {
                    state.finish_photo_object();
                }
            }
            PhotoState::Done {
                seq,
                summary,
                notes,
                id,
            } if seq != panel.told => {
                panel.told = seq;
                state.say(Severity::Info, summary.clone());
                (panel.summary, panel.notes) = (summary, notes);
                if id.is_none() && panel.waiting {
                    panel.waiting = false;
                    panel.start(state, false);
                }
            }
            PhotoState::Failed { seq, error } if seq != panel.told => {
                panel.told = seq;
                state.say(Severity::Error, error.clone());
                panel.error = error;
            }
            _ => {}
        }
    }
}

impl PhotoObjectPanel {
    /// Photos données, dossiers ouverts.
    fn count(&self) -> usize {
        self.photos
            .iter()
            .map(|p| match std::fs::read_dir(p) {
                Ok(list) => list
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| is_photo(p) && !p.to_string_lossy().ends_with(".masque.png"))
                    .count(),
                Err(_) => 1,
            })
            .sum()
    }
}

impl Viewer<'_> {
    pub(super) fn photo_object_ui(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| self.photo_object_form(ui));
    }

    fn photo_object_form(&mut self, ui: &mut Ui) {
        let muted = |t: &str| RichText::new(t).color(color::muted());
        let state = &mut *self.state;
        let panel = &mut self.ui_state.photo_object;
        theme::section(ui, "Photo en objet");
        ui.label("Déposez ici la photo d'un objet : il apparaît dans la scène, prêt à jouer.");
        ui.label(muted(
            "Pour une forme exacte : vingt photos tout autour (deux tours, plus quatre d'en haut), \
             l'objet immobile sur un support à motifs, une feuille A4 posée à côté. Les photos ne \
             quittent pas cette machine.",
        ));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let field =
                TextEdit::singleline(&mut panel.typed).hint_text("Fichier ou dossier de photos");
            ui.add(field.desired_width(240.0));
            let path = PathBuf::from(panel.typed.trim());
            let ready = path.is_dir() || (is_photo(&path) && path.is_file());
            if ui
                .add_enabled(ready, egui::Button::new("Ajouter"))
                .clicked()
            {
                panel.typed.clear();
                panel.add(vec![path]);
                // Ajouté à la main : on règle la taille avant de lancer.
                panel.dropped = None;
            }
        });
        let running = state
            .engine
            .world
            .get_resource::<PhotoJobs>()
            .map(PhotoJobs::state)
            .filter(|s| matches!(s, PhotoState::Running { .. }));
        let count = panel.count();
        if count > 0 {
            let how = if count >= ENOUGH {
                "forme mesurée"
            } else {
                "forme devinée"
            };
            ui.label(format!("{count} photo(s) : {how}"));
        }
        egui::Grid::new("photo_object_form")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                for (label, value, hint) in [
                    ("Nom", &mut panel.name, "vase"),
                    (
                        "Taille",
                        &mut panel.size,
                        "80 cm de haut (vide : feuille A4, ou taille courante)",
                    ),
                    ("Matière", &mut panel.material, "reconnue toute seule"),
                ] {
                    let title = ui.label(label);
                    let field = TextEdit::singleline(value)
                        .hint_text(hint)
                        .desired_width(300.0);
                    ui.add(field).labelled_by(title.id);
                    ui.end_row();
                }
            });
        ui.add_space(4.0);
        if let Some(PhotoState::Running { step, part }) = running {
            ui.add(egui::ProgressBar::new(part).text(step));
            if ui.button("Arrêter").clicked()
                && let Some(jobs) = state.engine.world.get_resource::<PhotoJobs>()
            {
                jobs.cancel();
                panel.waiting = false;
            }
        } else {
            let need = missing(state, count.max(1));
            if !need.is_empty() {
                let megabytes: u64 = need.iter().map(|m| m.bytes()).sum::<u64>() / 1_000_000;
                ui.label("À télécharger une seule fois (facultatif, gratuit) :");
                for model in &need {
                    ui.label(muted(&format!(
                        "• {} Mo : {}",
                        model.bytes() / 1_000_000,
                        model.about()
                    )));
                }
                if theme::accent_button(ui, &format!("Télécharger ({megabytes} Mo)")).clicked() {
                    panel.waiting = count > 0;
                    let names: Vec<&str> = need.iter().map(|m| m.id()).collect();
                    if let Err(e) = state.run_tool("photo_models", json!({ "download": names })) {
                        panel.error = e;
                    }
                }
            }
            let able =
                need.iter().all(|m| *m == Model::Looker) && count > 0 && !panel.name.is_empty();
            let done = !panel.summary.is_empty();
            let label = if done {
                "Refaire avec ces réglages"
            } else {
                "Faire l'objet"
            };
            if ui.add_enabled(able, egui::Button::new(label)).clicked() {
                panel.start(state, done);
            }
        }
        if !panel.error.is_empty() {
            ui.label(RichText::new(&panel.error).color(color::error()));
        }
        if !panel.summary.is_empty() {
            ui.separator();
            ui.label(RichText::new(&panel.summary).strong());
            for note in &panel.notes {
                ui.label(muted(&format!("• {note}")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_files() {
        assert_eq!(
            plain_name(Path::new("/a/Théière bleue (1).JPG")),
            "theiere_bleue__1"
        );
        assert_eq!(plain_name(Path::new("???.png")), "objet");
    }
}
