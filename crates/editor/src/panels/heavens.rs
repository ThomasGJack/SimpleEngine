//! « Ciel réel » dans l'inspecteur (phase 211), pour l'entité de l'`Environment` : ville, date,
//! heure, lumière des villes, astres visibles, mondes inventés. Mêmes outils que l'IA
//! (`place_sky`, `visible_sky`, `set_heavens`), donc mêmes commandes annulables.

use egui::Ui;
use se_astro::cities::{CITIES, City};
use se_ecs::Environment;
use serde_json::{Value, json};

use super::Viewer;

/// Réglages en cours, envoyés au relâchement de la souris ou à la sortie du champ, et réponse du
/// dernier outil.
#[derive(Default)]
pub struct HeavensSection {
    date: Option<String>,
    hour: Option<f32>,
    light: Option<f32>,
    seen: Vec<String>,
}

/// Ville choisie, si le lieu en est une.
fn city_of(env: &Environment) -> Option<&'static City> {
    let (place, _) = env.moment()?;
    CITIES.iter().find(|c| {
        let at = c.place();
        (at.latitude - place.latitude).abs() < 1e-3 && (at.longitude - place.longitude).abs() < 1e-3
    })
}

/// Une ligne par astre visible, à partir de la réponse de `visible_sky`.
fn seen_lines(sky: &Value) -> Vec<String> {
    let place = |body: &Value| {
        format!(
            "{} à {:.0}°",
            body["toward"].as_str().unwrap_or_default(),
            body["height"].as_f64().unwrap_or_default()
        )
    };
    let list = |key: &str| sky[key].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    for (key, name) in [("sun", "Soleil"), ("moon", "Lune")] {
        let body = &sky[key];
        if body.is_null() {
            continue;
        }
        let hour = |k: &str| body[k].as_str().unwrap_or("aucun").to_owned();
        let now = if body["visible"] == true {
            place(body)
        } else {
            "couché".to_owned()
        };
        let phase = body["phase"].as_str().map(|p| format!(", {p}"));
        lines.push(format!(
            "{name} : {now}{} (lever {}, coucher {})",
            phase.unwrap_or_default(),
            hour("rise"),
            hour("set")
        ));
    }
    for (key, most) in [("moons", 2), ("planets", 5), ("stars", 5)] {
        for body in list(key).iter().take(most) {
            let name = body["name"].as_str().unwrap_or_default();
            lines.push(format!("{name} : {}", place(body)));
        }
    }
    let figures: Vec<String> = (list("constellations").iter())
        .filter_map(|f| f["name"].as_str().map(str::to_owned))
        .collect();
    if !figures.is_empty() {
        lines.push(format!("Constellations : {}", figures.join(", ")));
    }
    lines
}

impl Viewer<'_> {
    /// Lance un outil du ciel et garde les astres qu'il annonce.
    fn heavens_tool(&mut self, tool: &str, args: Value) {
        let reply = self.state.run_tool(tool, args);
        self.ui_state.sky.message.clear();
        match reply {
            Ok(content) => {
                self.ui_state.heavens.seen = (content.iter())
                    .find_map(|c| match c {
                        se_mcp::ToolContent::Text(t) => serde_json::from_str(t).ok(),
                        _ => None,
                    })
                    .map(|sky: Value| seen_lines(&sky))
                    .unwrap_or_default();
            }
            Err(e) => self.ui_state.sky.message = e,
        }
    }

    pub(super) fn heavens_ui(&mut self, ui: &mut Ui, env: &Environment) {
        egui::CollapsingHeader::new("Ciel réel")
            .default_open(true)
            .show(ui, |ui| {
                let real = env.moment().is_some();
                if !real {
                    ui.label("Choisis une ville : soleil, lune et étoiles seront à leur vraie place.");
                }
                self.city_ui(ui, env);
                if real {
                    self.moment_ui(ui, env);
                }
                ui.horizontal_wrapped(|ui| {
                    if real && ui.button("Astres visibles").clicked() {
                        self.heavens_tool("visible_sky", json!({}));
                    }
                    let hint = "Un monde inventé : une grande lune dorée et une petite bleue";
                    if ui.button("Deux lunes").on_hover_text(hint).clicked() {
                        self.heavens_tool(
                            "set_heavens",
                            json!({ "moons": [
                                { "size": 3, "color": [1, 0.8, 0.6], "period": 40, "phase": 0.4 },
                                { "size": 1, "color": [0.6, 0.8, 1], "period": 12, "phase": 0.55, "tilt": 15 }
                            ] }),
                        );
                    }
                    if env.heavens.is_some() && ui.button("Ciel de la Terre").clicked() {
                        self.heavens_tool("set_heavens", json!({ "earth": true }));
                    }
                });
                for line in &self.ui_state.heavens.seen {
                    ui.label(line);
                }
            });
    }

    fn city_ui(&mut self, ui: &mut Ui, env: &Environment) {
        let city = city_of(env);
        let shown = match (city, env.moment()) {
            (Some(city), _) => city.name.to_owned(),
            (None, Some((p, _))) => format!("{:.2}°, {:.2}°", p.latitude, p.longitude),
            (None, None) => "aucune".to_owned(),
        };
        let mut wanted = None;
        ui.horizontal(|ui| {
            ui.label("Ville");
            egui::ComboBox::from_id_salt("sky_city")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for c in &CITIES {
                        let here = city.is_some_and(|v| v.name == c.name);
                        if ui.selectable_label(here, c.name).clicked() && !here {
                            wanted = Some(c.name);
                        }
                    }
                });
        });
        if let Some(name) = wanted {
            self.heavens_tool("place_sky", json!({ "city": name }));
        }
    }

    /// Date, heure et lumière des villes.
    fn moment_ui(&mut self, ui: &mut Ui, env: &Environment) {
        let date = (env.year.and_then(|y| y.date()))
            .map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day))
            .unwrap_or_default();
        let held = ui.input(|i| i.pointer.any_down());
        let state = &mut self.ui_state.heavens;
        let mut ask = None;
        ui.horizontal(|ui| {
            ui.label("Date");
            let mut text = state.date.clone().unwrap_or_else(|| date.clone());
            let field = ui
                .add(egui::TextEdit::singleline(&mut text).desired_width(90.0))
                .on_hover_text("AAAA-MM-JJ");
            state.date = field.has_focus().then(|| text.clone());
            if field.lost_focus() && text != date {
                ask = Some(json!({ "date": text }));
            }
        });
        for (value, live, key, label) in [
            (&mut state.hour, env.time_of_day, "hour", "heure"),
            (
                &mut state.light,
                env.heavens.unwrap_or_default().town,
                "city_light",
                "lumière des villes",
            ),
        ] {
            let most = if key == "hour" { 23.99 } else { 1.0 };
            let mut now = value.unwrap_or(live);
            let moved = ui
                .add(egui::Slider::new(&mut now, 0.0..=most).text(label))
                .changed();
            if !moved && value.is_none() {
                continue;
            }
            if held {
                *value = Some(now);
            } else {
                *value = None;
                if now != live {
                    ask = Some(json!({ key: now }));
                }
            }
        }
        if let Some(args) = ask {
            self.heavens_tool("place_sky", args);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_the_tool_reads_well() {
        let sky = json!({
            "sun": { "visible": false, "rise": "08 h 20", "set": "17 h 01" },
            "moon": { "visible": true, "toward": "est", "height": 42.76, "phase": "pleine lune", "rise": "17 h 20", "set": null },
            "planets": [{ "name": "Jupiter", "toward": "est", "height": 7.2 }],
            "constellations": [{ "name": "Orion" }, { "name": "Taureau" }]
        });
        assert_eq!(
            seen_lines(&sky),
            [
                "Soleil : couché (lever 08 h 20, coucher 17 h 01)",
                "Lune : est à 43°, pleine lune (lever 17 h 20, coucher aucun)",
                "Jupiter : est à 7°",
                "Constellations : Orion, Taureau",
            ]
        );
    }
}
