//! Boîte noire d'une voiture dans l'Atelier (phase 187) : ses chocs, leurs courbes, et les essais
//! normalisés comparés à de vraies voitures.

use egui::{RichText, Sense, Stroke, Ui, Vec2};
use se_command::{EntityId, entity_by_id};
use se_vehicle::damage::black_box::CURVE_STEP_MS;
use se_vehicle::damage::tools::{CrashReport, CrashWish, crash_command};
use se_vehicle::damage::trials::{Trial, TrialReport};
use se_vehicle::{BlackBox, Shock};
use serde_json::json;

use super::workshop::WorkshopPanel;
use crate::state::EditorState;
use crate::theme::{self, color};

/// Dernier essai de la voiture affichée.
pub struct CrashBench {
    id: EntityId,
    trial: Trial,
    report: CrashReport,
}

/// Nom d'un essai à l'écran.
fn shown_name(trial: Trial) -> &'static str {
    match trial {
        Trial::Wall50 => "Mur à 50 km/h",
        Trial::Wall56 => "Mur à 56 km/h",
        Trial::FrontPole => "Poteau de face",
        Trial::SidePole => "Poteau de côté",
    }
}

/// Grandeur d'un tableau d'essai, en clair.
fn row_name(name: &str) -> String {
    let known = match name {
        "peak_deceleration" => "Décélération la plus forte",
        "peak_time" => "Instant du pic",
        "pulse_duration" => "Durée du choc",
        "speed_change" => "Changement de vitesse",
        "rebound" => "Rebond",
        "moved_behind_pillar" => "Déplacement derrière le pied milieu",
        "energy_accounted" => "Énergie retrouvée",
        "crush_window_top" => "Enfoncement en haut de la vitre",
        _ => {
            if let Some(point) = name.strip_prefix("crush_c") {
                return format!("Enfoncement au point C{point}");
            }
            if let Some(up) = name.strip_prefix("crush_door_") {
                return format!("Enfoncement de la porte à {up}");
            }
            return name.to_owned();
        }
    };
    known.to_owned()
}

/// Une courbe du choc, avec sa valeur sous la souris.
fn plot(ui: &mut Ui, name: &str, unit: &str, values: &[f32]) {
    ui.label(RichText::new(format!("{name} ({unit})")).strong());
    let (low, high) = values
        .iter()
        .fold((0.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
    let end = values.len().saturating_sub(1).max(1) as f32;
    let width = ui.available_width().min(420.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 90.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, color::app_bg());
    let inner = rect.shrink(6.0);
    let place = |i: f32, v: f32| {
        egui::pos2(
            inner.left() + i / end * inner.width(),
            inner.bottom() - (v - low) / (high - low).max(1e-6) * inner.height(),
        )
    };
    painter.line_segment(
        [place(0.0, 0.0), place(end, 0.0)],
        Stroke::new(1.0, color::muted().gamma_multiply(0.4)),
    );
    let line = (values.iter().enumerate())
        .map(|(i, v)| place(i as f32, *v))
        .collect();
    painter.add(egui::Shape::line(line, Stroke::new(1.5, color::accent())));
    if let Some(at) = response.hover_pos() {
        let i = ((at.x - inner.left()) / inner.width() * end).round();
        let i = i.clamp(0.0, end) as usize;
        if let Some(v) = values.get(i) {
            let time = i as f32 * CURVE_STEP_MS;
            response.on_hover_text(format!("{time:.0} ms : {v:.1} {unit}"));
        }
    }
    ui.label(
        RichText::new(format!(
            "de {low:.1} à {high:.1} {unit} en {:.0} ms",
            end * CURVE_STEP_MS
        ))
        .small()
        .color(color::muted()),
    );
}

/// Un choc mesuré : chiffres et courbes.
fn shock_ui(ui: &mut Ui, shock: &Shock) {
    ui.label(format!(
        "{:.0} km/h : {:.1} g à {:.0} ms, {:.0} kN, tôle enfoncée de {:.0} cm puis {:.0} cm.",
        shock.speed_kmh,
        shock.peak_g,
        shock.peak_ms,
        shock.force_kn,
        shock.depth_cm[0],
        shock.depth_cm[1]
    ));
    plot(ui, "Décélération", "g", &shock.decel_g);
    plot(ui, "Enfoncement", "cm", &shock.crush_cm);
}

fn table_ui(ui: &mut Ui, table: &TrialReport) {
    if table.rows.is_empty() {
        return;
    }
    let held = table.rows.iter().filter(|r| r.ok).count();
    ui.label(format!(
        "{held} mesures sur {} comme de vraies voitures.",
        table.rows.len()
    ));
    for r in &table.rows {
        let c = if r.ok { color::ok() } else { color::warn() };
        let text = format!(
            "{} : {:.2} {} (attendu {:.2})",
            row_name(&r.name),
            r.value,
            r.unit,
            r.expected
        );
        ui.label(RichText::new(text).color(c));
    }
}

/// Essais, puis chocs notés pendant le jeu. Rien pour un véhicule qui ne se casse pas.
pub(super) fn crash_ui(
    ui: &mut Ui,
    panel: &mut WorkshopPanel,
    state: &mut EditorState,
    id: EntityId,
) {
    let world = &mut state.engine.world;
    let Ok(entity) = entity_by_id(world, id) else {
        return;
    };
    let breaks = world
        .get::<se_vehicle::Vehicle>(entity)
        .is_some_and(|v| v.params.real_car().is_some());
    if !breaks {
        return;
    }
    let noted = world.get::<BlackBox>(entity).cloned().unwrap_or_default();
    theme::section(ui, "Choc");
    ui.label("Lancer cette voiture, sans abîmer celle de la scène :");
    let mut ask = None;
    ui.horizontal_wrapped(|ui| {
        for trial in Trial::ALL {
            let picked = panel
                .crash
                .as_ref()
                .is_some_and(|b| b.id == id && b.trial == trial);
            if ui.selectable_label(picked, shown_name(trial)).clicked() {
                ask = Some(trial);
            }
        }
    });
    if let Some(trial) = ask {
        let wish = CrashWish {
            trial: Some(trial.name().to_owned()),
            ..CrashWish::default()
        };
        // La commande n'est pas exécutée : seul son compte rendu sert.
        match crash_command(&mut state.engine.world, id, &wish) {
            Ok((_, report)) => {
                panel.message.clear();
                panel.crash = Some(CrashBench { id, trial, report });
            }
            Err(e) => panel.message = e,
        }
    }
    let mut keep = None;
    if let Some(b) = panel.crash.as_ref().filter(|b| b.id == id) {
        if let Some(table) = &b.report.trial {
            ui.label(RichText::new(table.about).small().color(color::muted()));
            table_ui(ui, table);
        }
        if let Some(shock) = &b.report.black_box {
            shock_ui(ui, shock);
        }
        if ui
            .button("Cabosser la voiture")
            .on_hover_text("Applique ce choc à la voiture de la scène. Annulable.")
            .clicked()
        {
            keep = Some(b.trial);
        }
    }
    if let Some(trial) = keep {
        let args = json!({ "id": id.0, "trial": trial.name(), "picture": false });
        panel.tool(state, "vehicle_crash", args);
    }
    if !noted.shocks.is_empty() {
        egui::CollapsingHeader::new(format!("Boîte noire ({})", noted.shocks.len()))
            .id_salt("atelier-boite-noire")
            .default_open(true)
            .show(ui, |ui| {
                for shock in noted.shocks.iter().rev() {
                    shock_ui(ui, shock);
                }
            });
        if ui.button("Réparer").clicked() {
            panel.tool(state, "vehicle_repair", json!({ "id": id.0 }));
        }
    }
}
