//! Mécanique d'une voiture dans l'Atelier (phase 183) : vues, choix du moteur, pièces à démonter,
//! pannes, et ce que fait chaque arbre en ce moment. Tout passe par l'outil `vehicle_mechanics`.

use egui::{RichText, Ui};
use se_command::{EntityId, entity_by_id};
use se_vehicle::mechanics::tools::mechanics_report;
use se_vehicle::mechanism::works::Group;
use se_vehicle::{Vehicle, VehicleEquipment, VehicleMechanics};
use serde_json::{Value, json};

use crate::state::EditorState;
use crate::theme::{self, color};

const VIEWS: [(&str, &str, &str); 5] = [
    (
        "closed",
        "Fermée",
        "La voiture telle qu'on la voit sur la route.",
    ),
    (
        "hood",
        "Capot ouvert",
        "Le moteur dans sa baie, sans rien démonter.",
    ),
    (
        "transparent",
        "Transparente",
        "Carrosserie et carters transparents.",
    ),
    (
        "section",
        "En coupe",
        "Les carters s'ouvrent du côté de la caméra.",
    ),
    (
        "exploded",
        "Éclatée",
        "Toutes les pièces écartées et nommées.",
    ),
];

const LAYOUTS: [(&str, &str); 5] = [
    ("own", "de la voiture"),
    ("en_ligne", "en ligne"),
    ("v", "en V"),
    ("a_plat", "à plat"),
    ("electrique", "électrique"),
];

/// Nom d'un groupe à l'écran.
fn shown_name(group: Group) -> &'static str {
    match group {
        Group::Engine => "Moteur",
        Group::Gearbox => "Boîte",
        Group::Differential => "Différentiel",
        Group::Exhaust => "Échappement",
        Group::Bearings => "Roulements",
    }
}

/// Ce que l'Atelier retient d'une image à l'autre.
#[derive(Default)]
pub struct MechanicsPanel {
    /// Groupe dont les pièces sont listées.
    group: Option<Group>,
}

/// Nombre lisible dans l'état de la mécanique.
fn read(report: &Value, group: &str, name: &str) -> f64 {
    report[group][name].as_f64().unwrap_or_default()
}

/// Panneau « Mécanique » de la voiture `id` ; rend le réglage demandé, à donner à l'outil
/// `vehicle_mechanics`. Rien pour un véhicule qui n'est pas une voiture.
#[allow(clippy::too_many_lines)]
pub(super) fn mechanics_ui(
    ui: &mut Ui,
    panel: &mut MechanicsPanel,
    state: &mut EditorState,
    id: EntityId,
) -> Option<Value> {
    let world = &mut state.engine.world;
    let entity = entity_by_id(world, id).ok()?;
    let real = world.get::<Vehicle>(entity)?.params.real_car().is_some();
    let own = world
        .get::<VehicleMechanics>(entity)
        .cloned()
        .unwrap_or_default();
    let equipment = world
        .get::<VehicleEquipment>(entity)
        .cloned()
        .unwrap_or_default();
    let detail = panel.group.map(|g| json!(g));
    let detail = detail.as_ref().and_then(Value::as_str);
    let report = mechanics_report(world, id, detail).ok()?;
    let mut ask = None;
    theme::section(ui, "Mécanique");
    ui.horizontal_wrapped(|ui| {
        for (view, name, help) in VIEWS {
            let on = match view {
                "hood" => equipment.hood > 0.5 && !own.opens() && !equipment.cutaway,
                "transparent" => equipment.cutaway,
                "section" => own.section,
                "exploded" => own.exploded > 0.0,
                _ => !own.opens() && !equipment.cutaway && equipment.hood < 0.5,
            };
            if ui.selectable_label(on, name).on_hover_text(help).clicked() {
                ask = Some(json!({ "view": view }));
            }
        }
    });
    let inside = own.opens() || equipment.cutaway;
    if inside {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(own.focus.is_none(), "Tout").clicked() {
                ask = Some(json!({ "focus": "all" }));
            }
            for group in Group::ALL {
                let on = own.focus == Some(group);
                if ui.selectable_label(on, shown_name(group)).clicked() {
                    ask = Some(json!({ "focus": group }));
                }
            }
        });
        let mut apart = own.exploded;
        let slider = egui::Slider::new(&mut apart, 0.0..=1.0).text("écart des pièces");
        if ui.add(slider).changed() {
            ask = Some(json!({ "exploded": apart }));
        }
    }
    let mut pace = equipment.slow_motion;
    let slider = egui::Slider::new(&mut pace, 0.001..=1.0)
        .logarithmic(true)
        .text("vitesse à l'écran");
    if ui
        .add(slider)
        .on_hover_text("1 : vraie vitesse. 0,01 : cent fois plus lent, sans changer la conduite.")
        .changed()
    {
        ask = Some(json!({ "slow_motion": pace }));
    }
    ui.horizontal_wrapped(|ui| {
        for (key, name, mut on, help) in [
            ("labels", "Noms", own.labels, "Nom de chaque pièce, relié à elle."),
            (
                "flow",
                "Trajet du couple",
                own.flow,
                "Les pièces qui entraînent les roues en orange, le temps de chaque cylindre en couleur.",
            ),
            (
                "bench",
                "Au banc",
                own.bench,
                "Le moteur tourne sans conducteur, et les roues motrices dans le vide.",
            ),
        ] {
            if ui.checkbox(&mut on, name).on_hover_text(help).changed() {
                ask = Some(json!({ key: on }));
            }
        }
    });
    let engine = &report["engine"];
    let mut line = engine["type"].as_str().unwrap_or_default().to_owned();
    if let Some(litres) = engine["displacement_l"].as_f64() {
        line += &format!(
            ", {litres:.2} L, alésage {:.1} mm, course {:.1} mm",
            engine["bore_mm"].as_f64().unwrap_or_default(),
            engine["stroke_mm"].as_f64().unwrap_or_default(),
        );
        let order = engine["firing_order"].as_array().into_iter().flatten();
        let order: Vec<String> = order.map(ToString::to_string).collect();
        line += &format!(". Allumage {}.", order.join("-"));
    }
    ui.label(line);
    ui.horizontal(|ui| {
        let mut cylinders = own.cylinders;
        let choice = egui::DragValue::new(&mut cylinders)
            .range(0..=12)
            .custom_formatter(|n, _| match n {
                n if n < 1.0 => "d'origine".to_owned(),
                n => format!("{n:.0} cylindres"),
            });
        if ui.add(choice).changed() {
            ask = Some(json!({ "cylinders": cylinders }));
        }
        let word = own.layout.map_or(json!("own"), |l| json!(l));
        let shown = LAYOUTS.iter().find(|(n, _)| word == *n).map_or("", |l| l.1);
        egui::ComboBox::from_id_salt("mecanique-disposition")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (layout, name) in LAYOUTS {
                    if ui.selectable_label(word == layout, name).clicked() {
                        ask = Some(json!({ "layout": layout }));
                    }
                }
            });
    });
    let gears = report["gearbox"]["gears"].as_array().map_or(0, Vec::len);
    if real {
        ui.horizontal_wrapped(|ui| {
            ui.label("Rapport");
            let now = report["gearbox"]["gear"].as_i64().unwrap_or_default();
            for gear in -1..=i64::try_from(gears).unwrap_or(8) {
                let name = match gear {
                    -1 => "R".to_owned(),
                    0 => "N".to_owned(),
                    n => n.to_string(),
                };
                let ratio = match gear {
                    -1 => report["gearbox"]["reverse_ratio"].as_f64(),
                    0 => None,
                    n => report["gearbox"]["gears"][n as usize - 1]["ratio"].as_f64(),
                };
                let button = ui.selectable_label(now == gear, name);
                let button = match ratio {
                    Some(r) => {
                        button.on_hover_text(format!("{r:.2} tours de moteur par tour de sortie"))
                    }
                    None => button,
                };
                if button.clicked() {
                    ask = Some(json!({ "gear": gear }));
                }
            }
        });
    }
    egui::Grid::new("mecanique-arbres")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            for (key, name) in [
                ("crankshaft", "Vilebrequin"),
                ("camshaft", "Arbre à cames"),
                ("input", "Entrée de boîte"),
                ("output", "Sortie de boîte"),
            ] {
                if gears == 0 || (key == "camshaft" && engine["cylinders"].is_null()) {
                    continue;
                }
                ui.label(name);
                ui.label(format!("{:.0} tr/min", read(&report, "rpm", key)));
                ui.end_row();
            }
        });
    ui.label(RichText::new("Pannes").strong());
    ui.horizontal_wrapped(|ui| {
        let f = &own.faults;
        let mut dead = !f.dead_cylinders.is_empty();
        if engine["cylinders"].is_number() && ui.checkbox(&mut dead, "Cylindre mort").changed() {
            let list = if dead { vec![1] } else { Vec::new() };
            ask = Some(json!({ "faults": { "dead_cylinders": list } }));
        }
        for (key, name, mut on) in [
            ("belt", "Courroie cassée", f.belt),
            ("timing", "Distribution cassée", f.timing),
            ("mount", "Support mort", f.mount),
        ] {
            if ui.checkbox(&mut on, name).changed() {
                ask = Some(json!({ "faults": { key: on } }));
            }
        }
        let mut chipped = f.gear != 0;
        if real && ui.checkbox(&mut chipped, "Pignon ébréché").changed() {
            let now = report["gearbox"]["gear"].as_i64().filter(|g| *g != 0);
            let gear = if chipped { now.unwrap_or(2) } else { 0 };
            ask = Some(json!({ "faults": { "gear": gear } }));
        }
    });
    let torque = read(&report, "health", "torque_percent");
    if torque < 100.0 || report["health"]["running"] == false && own.bench {
        ui.label(RichText::new(format!("Couple restant : {torque:.0} %")).color(color::warn()));
    }
    if own.touches() || !own.replaced.is_empty() {
        let fix = ui.button("Tout remonter et réparer");
        if fix.clicked() {
            ask = Some(json!({ "repair": true }));
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Pièces");
        for group in Group::ALL {
            let on = panel.group == Some(group);
            if ui.selectable_label(on, shown_name(group)).clicked() {
                panel.group = (!on).then_some(group);
            }
        }
    });
    let parts = report["parts"].as_array().into_iter().flatten();
    egui::Grid::new("mecanique-pieces")
        .num_columns(3)
        .striped(true)
        .show(ui, |ui| {
            for part in parts {
                let name = part["name"].as_str().unwrap_or_default();
                let short = name.split_once('.').map_or(name, |n| n.1);
                let state = part["state"].as_str().unwrap_or_default();
                let tint = match state {
                    "ok" => color::ok(),
                    "removed" => color::muted(),
                    "replaced" => color::accent(),
                    _ => color::error(),
                };
                ui.label(RichText::new(short).color(tint));
                match part["rpm"].as_f64() {
                    Some(rpm) => ui.label(format!("{rpm:.0} tr/min")),
                    None => ui.label(""),
                };
                let (word, key) = if state == "removed" || state == "replaced" {
                    ("Remonter", "refit")
                } else {
                    ("Démonter", "remove")
                };
                if ui.small_button(word).clicked() {
                    ask = Some(json!({ key: name }));
                }
                ui.end_row();
            }
        });
    ask
}
