//! « Ciel et météo » dans l'inspecteur (phase 159), pour l'entité de l'`Environment` : nuages,
//! averses et orages. Mêmes outils que l'IA (`set_sky`, `add_weather`, `remove_weather`), donc
//! mêmes commandes annulables. « Saisons » (phase 162) règle la date, le climat et la vitesse de
//! l'année par les outils `season_*`. « Ciel réel » (phase 211) est dans `heavens`.

use egui::{RichText, Ui};
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{CloudCover, Environment, LivingSky, Season, WeatherSystemKind, YearClock};
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

/// Nuages en cours de réglage, envoyés au relâchement de la souris, et dernier message.
#[derive(Default)]
pub struct SkySection {
    pending: Option<(EntityId, CloudCover)>,
    pub(super) message: String,
}

fn kind_name(kind: WeatherSystemKind) -> &'static str {
    match kind {
        WeatherSystemKind::Shower => "Averse",
        WeatherSystemKind::Storm => "Orage",
        WeatherSystemKind::Front => "Front orageux",
    }
}

/// Durées proposées pour une année (minutes réelles).
const YEARS: [(&str, f32); 4] = [
    ("figée", 0.0),
    ("30 min", 30.0),
    ("4 h", 240.0),
    ("6 jours", 8760.0),
];

const CLIMATES: [(&str, &str); 7] = [
    ("temperate", "tempéré"),
    ("oceanic", "océanique"),
    ("continental", "continental"),
    ("mediterranean", "méditerranéen"),
    ("mountain", "montagne"),
    ("boreal", "boréal"),
    ("tropical", "tropical"),
];

fn season_name(season: Season) -> &'static str {
    match season {
        Season::Spring => "Printemps",
        Season::Summer => "Été",
        Season::Autumn => "Automne",
        Season::Winter => "Hiver",
    }
}

/// Curseurs des nuages ; `true` si une valeur a changé.
fn cover_sliders(ui: &mut Ui, cover: &mut CloudCover) -> bool {
    let mut changed = false;
    for (value, max, label) in [
        (&mut cover.cumulus, 1.0, "cumulus (beau temps)"),
        (&mut cover.stratus, 1.0, "couche grise"),
        (&mut cover.cirrus, 1.0, "voile d'altitude"),
        (&mut cover.rain, 50.0, "pluie de la couche (mm/h)"),
    ] {
        changed |= ui
            .add(egui::Slider::new(value, 0.0..=max).text(label))
            .changed();
    }
    changed
}

impl Viewer<'_> {
    fn sky_tool(&mut self, tool: &str, args: Value) {
        self.ui_state.sky.message = self.state.run_tool(tool, args).err().unwrap_or_default();
    }

    pub(super) fn sky_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        let Some(env) = world.get::<Environment>(entity).copied() else {
            return;
        };
        let sky = world.get::<LivingSky>(entity).cloned();
        egui::CollapsingHeader::new("Ciel et météo")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let hint = "Tout s'enchaîne en jeu : le vent, la pluie, les flaques, puis la \
                                route qui sèche";
                    if ui.button("Faire pleuvoir").on_hover_text(hint).clicked() {
                        self.sky_tool("make_it_rain", json!({ "thunder": false, "mm_h": 10 }));
                    }
                    let hint = "Un orage entier passe sur la scène, du premier coup de tonnerre \
                                jusqu'au soleil revenu";
                    if ui
                        .button("Faire venir un orage")
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.sky_tool("make_it_rain", json!({}));
                    }
                });
                let Some(sky) = sky else {
                    ui.label("Ciel simple : la même météo partout.");
                    if ui.button("Passer au ciel vivant").clicked() {
                        self.sky_tool("set_sky", json!({}));
                    }
                    return;
                };
                self.living_sky_ui(ui, id, (&env, &sky));
            });
        self.heavens_ui(ui, &env);
        self.seasons_ui(ui, &env);
        if !self.ui_state.sky.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.sky.message).color(color::warn()));
        }
        ui.add_space(6.0);
    }

    /// Section « Saisons ».
    fn seasons_ui(&mut self, ui: &mut Ui, env: &Environment) {
        egui::CollapsingHeader::new("Saisons")
            .default_open(true)
            .show(ui, |ui| {
                let Some(clock) = env.year else {
                    ui.label("Saison figée : les plantes et la neige ne changent pas.");
                    if ui.button("Faire vivre les saisons").clicked() {
                        self.sky_tool("season_set", json!({}));
                    }
                    return;
                };
                ui.label(format!(
                    "{}, jour {} sur 365",
                    season_name(clock.season()),
                    clock.day_of_year() as u32 + 1
                ));
                ui.horizontal_wrapped(|ui| {
                    ui.label("Aller à");
                    for season in [
                        Season::Spring,
                        Season::Summer,
                        Season::Autumn,
                        Season::Winter,
                    ] {
                        let here = clock.season() == season;
                        if ui.selectable_label(here, season_name(season)).clicked() && !here {
                            let mut goal = clock;
                            goal.go_to(season);
                            self.sky_tool("season_skip", json!({ "days": goal.day - clock.day }));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Une année dure");
                    for (label, minutes) in YEARS {
                        let now = clock.seconds_per_day * YearClock::DAYS as f32 / 60.0;
                        if ui
                            .selectable_label((now - minutes).abs() < 0.5, label)
                            .clicked()
                        {
                            self.sky_tool("season_set", json!({ "year_minutes": minutes }));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Climat");
                    for (name, label) in CLIMATES {
                        if ui.button(label).clicked() {
                            self.sky_tool("season_set", json!({ "climate": name }));
                        }
                    }
                });
                if ui.button("Figer la saison").clicked() {
                    self.sky_tool("season_stop", json!({}));
                }
            });
    }

    fn living_sky_ui(&mut self, ui: &mut Ui, id: EntityId, (env, sky): (&Environment, &LivingSky)) {
        let live = sky.goal(env);
        let waiting = self
            .ui_state
            .sky
            .pending
            .filter(|(p, _)| *p == id)
            .map(|(_, c)| c);
        let mut cover = waiting.unwrap_or(live);
        let changed = cover_sliders(ui, &mut cover);
        if changed || waiting.is_some() {
            if ui.input(|i| i.pointer.any_down()) {
                self.ui_state.sky.pending = Some((id, cover));
            } else {
                self.ui_state.sky.pending = None;
                if cover != live {
                    self.sky_tool(
                        "set_sky",
                        json!({
                            "cumulus": cover.cumulus, "stratus": cover.stratus,
                            "cirrus": cover.cirrus, "rain": cover.rain
                        }),
                    );
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Vitesse du ciel");
            for speed in [1.0, 10.0, 60.0] {
                if ui
                    .selectable_label(sky.speed == speed, format!("×{speed}"))
                    .clicked()
                {
                    self.sky_tool("set_sky", json!({ "speed": speed }));
                }
            }
            if sky.cover.is_some() && ui.button("Suivre la météo générale").clicked() {
                self.sky_tool("set_sky", json!({ "follow_weather": true }));
            }
            if ui.button("Ciel simple").clicked() {
                self.sky_tool("set_sky", json!({ "living": false }));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for kind in WeatherSystemKind::ALL {
                let hint = "Arrive de l'ouest, à 6 km, et traverse la scène";
                if ui.button(kind_name(kind)).on_hover_text(hint).clicked() {
                    self.sky_tool(
                        "add_weather",
                        json!({
                            "kind": kind.name(), "x": -6000, "z": 0,
                            "to_x": 6000, "to_z": 0, "grown": true
                        }),
                    );
                }
            }
        });
        for system in &sky.systems {
            let age = (sky.clock - system.born) as f32;
            if system.life > 0.0 && age > system.life {
                continue;
            }
            let [x, z] = sky.position_of(system);
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{} n° {} à {:.1} km, {:.0} mm/h",
                    kind_name(system.kind),
                    system.id,
                    x.hypot(z) / 1000.0,
                    system.rain
                ));
                if ui.small_button("Retirer").clicked() {
                    self.sky_tool("remove_weather", json!({ "id": system.id }));
                }
            });
        }
    }
}
