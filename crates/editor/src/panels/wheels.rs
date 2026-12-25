//! Roues d'une voiture dans l'Atelier (phase 182) : ce que fait chacune en ce moment, les essais
//! de la vidéo de référence refaits avec cette voiture, et leurs courbes roue par roue.

use egui::{Color32, RichText, Sense, Stroke, Ui, Vec2};
use se_command::{EntityId, entity_by_id};
use se_vehicle::real::WheelReading;
use se_vehicle::real::reference::{Comparison, Moment, Trial, drive};
use se_vehicle::{WHEEL_LABELS, WheelReport, WheelView, Wheels, compare_to_reference};

use crate::state::EditorState;
use crate::theme::{self, color};

/// Une grandeur à tracer : nom, unité, lecture.
type Plot = (&'static str, &'static str, fn(&WheelReading) -> f32);

const PLOTS: [Plot; 4] = [
    ("Charge", "N", |w| w.load),
    ("Débattement", "mm", |w| w.travel * 1000.0),
    ("Dérive", "°", |w| w.slip_angle.to_degrees()),
    ("Glissement", "%", |w| w.slip_ratio * 100.0),
];

/// Nom d'un essai à l'écran.
fn shown_name(trial: Trial) -> &'static str {
    match trial {
        Trial::Accelerate => "Accélération",
        Trial::Brake => "Freinage",
        Trial::Steer => "Braquage",
        Trial::Corner => "Virages",
        Trial::Bump => "Dos-d'âne",
        Trial::OneWheel => "Une roue",
    }
}

/// Résultat des essais de la voiture affichée.
pub struct ReferenceBench {
    id: EntityId,
    table: Comparison,
    trial: Trial,
    moments: Vec<Moment>,
}

impl ReferenceBench {
    fn run(state: &mut EditorState, id: EntityId, trial: Trial) -> Result<Self, String> {
        let world = &mut state.engine.world;
        let vehicle = entity_by_id(world, id)
            .ok()
            .and_then(|e| world.get::<se_vehicle::Vehicle>(e))
            .ok_or_else(|| format!("véhicule {id} introuvable"))?;
        let table = compare_to_reference(&vehicle.params)?;
        let moments = vehicle
            .params
            .real_car()
            .map(|car| drive(car, trial, false))
            .unwrap_or_default();
        Ok(Self {
            id,
            table,
            trial,
            moments,
        })
    }
}

/// Couleur de chaque roue : l'avant en clair, l'arrière en sombre, gauche et droite distinctes.
fn wheel_color(i: usize) -> Color32 {
    [
        Color32::from_rgb(0xF2, 0x8C, 0x28),
        Color32::from_rgb(0x4C, 0x9B, 0xF5),
        Color32::from_rgb(0xB0, 0x4A, 0x12),
        Color32::from_rgb(0x2A, 0x5F, 0xB8),
    ][i]
}

/// Les quatre roues sur une même courbe.
fn plot(ui: &mut Ui, moments: &[Moment], (name, unit, read): Plot) {
    let (mut low, mut high) = (0.0f32, 0.0f32);
    for v in moments.iter().flat_map(|m| m.wheels.iter().map(read)) {
        (low, high) = (low.min(v), high.max(v));
    }
    let end = moments.last().map_or(1.0, |m| m.time).max(1e-3);
    ui.label(RichText::new(format!("{name} ({unit})")).strong());
    let width = ui.available_width().min(420.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 90.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, color::app_bg());
    let inner = rect.shrink(6.0);
    let place = |time: f32, v: f32| {
        egui::pos2(
            inner.left() + time / end * inner.width(),
            inner.bottom() - (v - low) / (high - low).max(1e-6) * inner.height(),
        )
    };
    painter.line_segment(
        [place(0.0, 0.0), place(end, 0.0)],
        Stroke::new(1.0, color::muted().gamma_multiply(0.4)),
    );
    for i in 0..WHEEL_LABELS.len() {
        let line = moments
            .iter()
            .map(|m| place(m.time, read(&m.wheels[i])))
            .collect();
        painter.add(egui::Shape::line(line, Stroke::new(1.5, wheel_color(i))));
    }
    let nearest = response.hover_pos().and_then(|at| {
        moments.iter().min_by(|a, b| {
            let far = |m: &Moment| (place(m.time, 0.0).x - at.x).abs();
            far(a).total_cmp(&far(b))
        })
    });
    if let Some(m) = nearest {
        let mut text = format!("{:.2} s, {:.0} km/h", m.time, m.kmh);
        for (label, w) in WHEEL_LABELS.iter().zip(&m.wheels) {
            text += &format!("\n{label} : {:.1} {unit}", read(w));
        }
        response.on_hover_text(text);
    }
    ui.label(
        RichText::new(format!("de {low:.1} à {high:.1} {unit} en {end:.1} s"))
            .small()
            .color(color::muted()),
    );
}

/// Mesures en direct, puis comparaison avec la référence. Rien pour un véhicule sans roues
/// réalistes.
pub(super) fn wheels_ui(
    ui: &mut Ui,
    bench: &mut Option<ReferenceBench>,
    message: &mut String,
    state: &mut EditorState,
    id: EntityId,
) {
    let world = &mut state.engine.world;
    let Some(read) = entity_by_id(world, id)
        .ok()
        .and_then(|e| Wheels::read(world, e))
    else {
        return;
    };
    theme::section(ui, "Roues");
    egui::Grid::new("atelier-roues")
        .num_columns(5)
        .striped(true)
        .show(ui, |ui| {
            for title in ["", "charge", "débatt.", "dérive", "gliss."] {
                ui.label(RichText::new(title).small().color(color::muted()));
            }
            ui.end_row();
            for (i, w) in WheelReport::all(&read.params, &read.wheels)
                .iter()
                .enumerate()
            {
                ui.label(RichText::new(w.wheel).color(wheel_color(i)));
                ui.label(format!("{:.0} N", w.load_n));
                ui.label(format!("{:+.0} mm", w.travel_mm));
                ui.label(format!("{:+.1}°", w.slip_angle_deg));
                ui.label(format!("{:+.0} %", w.slip_percent));
                ui.end_row();
            }
        });
    let mut shown = WheelView::is_on(world);
    if ui
        .checkbox(&mut shown, "Montrer la charge des roues (F4)")
        .changed()
    {
        world.insert_resource(WheelView(shown));
    }
    let mut ask = None;
    if ui
        .button("Comparer à la référence")
        .on_hover_text("Refait les essais de la vidéo de référence avec cette voiture, sans toucher à la scène.")
        .clicked()
    {
        ask = Some(Trial::Accelerate);
    }
    if let Some(b) = bench.as_ref().filter(|b| b.id == id) {
        let held = b.table.lines.iter().filter(|l| l.ok).count();
        ui.label(format!(
            "{held} mesures sur {} dans la tolérance.",
            b.table.lines.len()
        ));
        egui::CollapsingHeader::new("Tableau")
            .id_salt("atelier-reference")
            .show(ui, |ui| {
                for l in &b.table.lines {
                    let c = if l.ok { color::ok() } else { color::warn() };
                    let text = format!(
                        "{} : {:.2} {} (attendu {:.2})",
                        l.what, l.measured, l.unit, l.expected
                    );
                    ui.label(RichText::new(text).color(c));
                }
            });
        ui.horizontal_wrapped(|ui| {
            for trial in Trial::ALL {
                let picked = ui.selectable_label(b.trial == trial, shown_name(trial));
                if picked.clicked() {
                    ask = Some(trial);
                }
            }
        });
        for p in PLOTS {
            plot(ui, &b.moments, p);
        }
    }
    if let Some(trial) = ask {
        match ReferenceBench::run(state, id, trial) {
            Ok(b) => {
                message.clear();
                *bench = Some(b);
            }
            Err(e) => *message = e,
        }
    }
}
