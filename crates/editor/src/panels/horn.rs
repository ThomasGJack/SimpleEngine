//! Avertisseur du véhicule affiché dans l'Atelier : une phrase le fabrique, on l'écoute, on le
//! pose. Tout passe par l'outil `horn_sound`.

use egui::Ui;
use se_audio::{AudioEngine, Bus, HORN_PRESETS, Horn, HornSynth, demo_horn, describe_horn};
use se_command::{EntityId, entity_by_id};
use se_vehicle::{Vehicle, horn_name, horn_of};
use serde_json::{Value, json};

use crate::state::EditorState;
use crate::theme::{self, color};

/// Ce que l'Atelier retient de l'avertisseur d'une image à l'autre.
pub struct HornPanel {
    /// Phrase écrite.
    text: String,
    audio: Option<AudioEngine>,
    error: String,
    /// Volume tenu : il change quand on lâche le curseur.
    volume: Option<f32>,
}

impl Default for HornPanel {
    fn default() -> Self {
        Self {
            text: "klaxon de camion très grave".to_owned(),
            audio: None,
            error: String::new(),
            volume: None,
        }
    }
}

impl HornPanel {
    fn play(&mut self, horn: &Horn) {
        if self.audio.is_none() {
            self.audio = AudioEngine::new_or_silent().ok();
        }
        let played = match &mut self.audio {
            Some(audio) => audio
                .play_pcm(Bus::Effects, &demo_horn(horn), HornSynth::RATE)
                .map_err(|e| e.to_string()),
            None => Err("aucune sortie son".to_owned()),
        };
        self.error = played.err().unwrap_or_default();
    }
}

/// Panneau « Avertisseur » du véhicule `id` ; rend la demande à donner à `horn_sound`.
pub(super) fn horn_ui(
    ui: &mut Ui,
    panel: &mut HornPanel,
    state: &mut EditorState,
    id: EntityId,
) -> Option<Value> {
    let world = &mut state.engine.world;
    let entity = entity_by_id(world, id).ok()?;
    let vehicle = world.get::<Vehicle>(entity)?;
    let own = world.get::<Horn>(entity).cloned();
    let mounted = own.clone().or_else(|| horn_of(vehicle));
    let name = horn_name(vehicle);
    let mut ask = None;
    theme::section(ui, "Avertisseur");
    ui.label(match (&own, name) {
        (Some(horn), _) => format!("Sur mesure : {}.", notes(horn)),
        (None, Some(name)) => {
            let what = HORN_PRESETS.iter().find(|p| p.0 == name);
            format!("D'usine : {}.", what.map_or(name, |p| p.1))
        }
        (None, None) => "Aucun.".to_owned(),
    });
    ui.add(
        egui::TextEdit::singleline(&mut panel.text)
            .hint_text("décrire le klaxon voulu")
            .desired_width(f32::INFINITY),
    );
    ui.horizontal_wrapped(|ui| {
        let button = ui.button("Poser l'avertisseur");
        if button
            .on_hover_text("En jeu, la touche H le fait sonner, et les autres joueurs l'entendent.")
            .clicked()
        {
            ask = Some(json!({ "describe": panel.text }));
        }
        if ui
            .button("Écouter la phrase")
            .on_hover_text("Fabrique le son décrit sans rien poser.")
            .clicked()
        {
            match describe_horn(&panel.text) {
                Ok(described) => panel.play(&described.horn),
                Err(e) => panel.error = e,
            }
        }
        if let Some(horn) = &mounted
            && ui.button("Écouter celui du véhicule").clicked()
        {
            panel.play(horn);
        }
        egui::ComboBox::from_id_salt("avertisseur-pret")
            .selected_text("Avertisseurs prêts")
            .show_ui(ui, |ui| {
                for (preset, what) in HORN_PRESETS {
                    if ui.selectable_label(false, what).clicked() {
                        ask = Some(json!({ "preset": preset }));
                    }
                }
            });
        if own.is_some() && ui.button("Remettre celui d'usine").clicked() {
            ask = Some(json!({ "auto": true }));
        }
    });
    if let Some(horn) = &own {
        let mut volume = panel.volume.unwrap_or(horn.volume);
        let slider = ui.add(egui::Slider::new(&mut volume, 0.0..=2.0).text("volume"));
        if slider.dragged() {
            panel.volume = Some(volume);
        } else if slider.drag_stopped() || slider.changed() {
            panel.volume = None;
            ask = Some(json!({ "settings": { "volume": volume } }));
        }
    }
    if !panel.error.is_empty() {
        ui.label(egui::RichText::new(&panel.error).color(color::error()));
    }
    ask
}

fn notes(horn: &Horn) -> String {
    let list: Vec<String> = horn
        .notes
        .iter()
        .map(|n| format!("{:.0} Hz", n.hz))
        .collect();
    list.join(", ")
}
