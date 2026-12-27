//! Moteur du véhicule affiché dans l'Atelier : une phrase le pose, puis on le change pièce par
//! pièce. Tout passe par l'outil `vehicle_engine`.

use egui::Ui;
use se_audio::{EngineLayout, EngineSound};
use se_command::{EntityId, entity_by_id};
use se_vehicle::block::{BLOCKS, title};
use se_vehicle::{EngineHeat, Vehicle, VehicleKind};
use serde_json::{Value, json};

use crate::state::EditorState;
use crate::theme;

/// Ce que l'Atelier retient du moteur d'une image à l'autre.
pub struct EnginePanel {
    /// Phrase écrite.
    text: String,
    /// Curseur tenu : le moteur change quand on le lâche.
    held: Option<(&'static str, f32)>,
}

impl Default for EnginePanel {
    fn default() -> Self {
        Self {
            text: "un V8 6,2 L avec double sortie sport".to_owned(),
            held: None,
        }
    }
}

/// Un réglage : nom, texte, aide, valeur du moteur, plage, pièce de l'échappement ou non.
type Setting = (
    &'static str,
    &'static str,
    &'static str,
    f32,
    std::ops::RangeInclusive<f32>,
    bool,
);

/// Panneau « Moteur » du véhicule `id` ; rend la demande à donner à `vehicle_engine`. Rien pour un
/// véhicule qui ne peut pas en recevoir.
pub(super) fn engine_ui(
    ui: &mut Ui,
    panel: &mut EnginePanel,
    state: &mut EditorState,
    id: EntityId,
) -> Option<Value> {
    let world = &mut state.engine.world;
    let entity = entity_by_id(world, id).ok()?;
    let kind = world.get::<Vehicle>(entity)?.kind();
    if !matches!(kind, VehicleKind::Car | VehicleKind::Moto) {
        return None;
    }
    let engine = se_vehicle::mechanics::base_sound(world, entity)
        .filter(|e| e.layout != EngineLayout::Electrique);
    let celsius = world.get::<EngineHeat>(entity).map(|h| h.celsius);
    let mut ask = None;
    theme::section(ui, "Moteur");
    ui.label(match &engine {
        Some(e) => title(e),
        None => "Pas de moteur à pistons.".to_owned(),
    });
    ui.add(
        egui::TextEdit::singleline(&mut panel.text)
            .hint_text("décrire le moteur voulu")
            .desired_width(f32::INFINITY),
    );
    ui.horizontal_wrapped(|ui| {
        let button = ui.button("Poser le moteur");
        if button
            .on_hover_text("Pièce 3D, puissance, poids et bruit suivent la phrase.")
            .clicked()
        {
            ask = Some(json!({ "describe": panel.text }));
        }
        egui::ComboBox::from_id_salt("moteur-bloc")
            .selected_text("Moteurs prêts")
            .show_ui(ui, |ui| {
                for (name, family, phrase) in BLOCKS {
                    let shown = format!("{phrase} ({})", family.label());
                    if ui.selectable_label(false, shown).clicked() {
                        phrase.clone_into(&mut panel.text);
                        ask = Some(json!({ "block": name }));
                    }
                }
            });
    });
    if let Some(engine) = &engine {
        if let Some(change) = parts_ui(ui, panel, engine) {
            ask = Some(json!({ "change": change }));
        }
        let cold = celsius.is_some_and(|c| c < 40);
        let mut wanted = cold;
        let hint = "Ralenti plus haut et bruit plus rude ; il chauffe en tournant.";
        if ui
            .checkbox(&mut wanted, "Froid")
            .on_hover_text(hint)
            .changed()
        {
            ask = Some(json!({ "celsius": if wanted { 10 } else { 90 } }));
        }
    }
    ask
}

fn parts_ui(ui: &mut Ui, panel: &mut EnginePanel, engine: &EngineSound) -> Option<Value> {
    let line = engine.exhaust_parts();
    let mut change = None;
    let mut settings: Vec<Setting> = vec![
        (
            "displacement",
            "cylindrée (L)",
            "Plus gros : plus de couple, plus grave.",
            engine.displacement,
            0.1..=16.0,
            false,
        ),
        (
            "supercharger",
            "compresseur",
            "0 : sans. Il siffle et ajoute de la puissance.",
            engine.supercharger,
            0.0..=1.0,
            false,
        ),
        (
            "turbo",
            "turbo",
            "0 : sans.",
            engine.turbo,
            0.0..=1.0,
            false,
        ),
        (
            "wear",
            "usure",
            "Cliquetis, ralenti irrégulier, puissance en moins.",
            engine.wear,
            0.0..=1.0,
            false,
        ),
        (
            "muffler_l",
            "silencieux (L)",
            "0 : sans silencieux.",
            line.muffler_l,
            0.0..=40.0,
            true,
        ),
        (
            "catalyst_l",
            "catalyseur (L)",
            "0 : sans.",
            line.catalyst_l,
            0.0..=10.0,
            true,
        ),
        (
            "pipe_length",
            "longueur du tuyau (m)",
            "Plus long : résonance plus grave.",
            line.pipe_length,
            0.3..=8.0,
            true,
        ),
        (
            "pipe_mm",
            "diamètre du tuyau (mm)",
            "Trop fin, il étouffe le moteur.",
            line.pipe_mm,
            20.0..=150.0,
            true,
        ),
    ];
    if engine.layout == EngineLayout::V {
        let angle = (
            "bank_angle",
            "angle du V (°)",
            "Il change le rythme des explosions et la pièce 3D.",
            engine.vee(),
            10.0..=170.0,
            false,
        );
        settings.insert(1, angle);
    }
    for (name, text, help, now, range, exhaust) in settings {
        let held = panel.held.filter(|h| h.0 == name).map(|h| h.1);
        let mut value = held.unwrap_or(now);
        let slider = ui
            .add(egui::Slider::new(&mut value, range).text(text))
            .on_hover_text(help);
        if slider.changed() {
            panel.held = Some((name, value));
        }
        if panel.held.is_some_and(|h| h.0 == name) && !slider.dragged() && !slider.has_focus() {
            panel.held = None;
            change = Some(if exhaust {
                json!({ "exhaust": { name: value } })
            } else {
                json!({ name: value })
            });
        }
    }
    let mut twin = line.outlets == 2;
    if ui.checkbox(&mut twin, "Double sortie").changed() {
        change = Some(json!({ "exhaust": { "outlets": if twin { 2 } else { 1 } } }));
    }
    change
}
