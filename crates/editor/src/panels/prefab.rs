//! « Objet prêt à poser » dans l'Inspecteur : réglages d'un objet posé depuis un prefab, ce qu'il a
//! de différent, et le bouton qui fait un prefab de la sélection.

use egui::{CornerRadius, Margin, RichText, Ui};
use se_command::EntityId;
use se_core::PrefabSetting;
use serde_json::{Value, json};

use super::Viewer;
use crate::fx;
use crate::icons::Icon;
use crate::names;
use crate::prefabs::PlacedPrefab;
use crate::state::Severity;
use crate::theme::{self, color};

/// Dernière lecture d'un objet posé : elle relit des fichiers, donc pas à chaque image.
pub(super) struct Seen {
    id: EntityId,
    revision: u64,
    at: std::time::Instant,
    found: Result<Option<PlacedPrefab>, String>,
}

/// Un prefab changé hors de l'éditeur se voit au bout de ce temps.
const REFRESH: std::time::Duration = std::time::Duration::from_secs(2);

enum Ask {
    Set(String, Value),
    Apply,
    Revert,
    Detach,
}

impl Viewer<'_> {
    /// Section de l'Inspecteur, sous le nom de l'objet.
    pub(super) fn prefab_ui(&mut self, ui: &mut Ui, id: EntityId) {
        let revision = self.state.history.revision();
        let fresh = self
            .ui_state
            .prefab_seen
            .as_ref()
            .is_some_and(|s| s.id == id && s.revision == revision && s.at.elapsed() < REFRESH);
        if !fresh {
            let found = self.state.placed_prefab(id);
            self.ui_state.prefab_seen = Some(Seen {
                id,
                revision,
                at: std::time::Instant::now(),
                found,
            });
        }
        let found = self.ui_state.prefab_seen.as_ref().map(|s| s.found.clone());
        match found {
            Some(Ok(Some(placed))) => self.placed_ui(ui, &placed),
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Prefab illisible : {e}")).color(color::warn()));
                if ui.button("Détacher du prefab").clicked() {
                    self.prefab_ask(id, Ask::Detach);
                }
            }
            _ => {
                ui.add_space(4.0);
                let button = fx::icon_text_button(ui, Icon::Cube, "En faire un objet prêt à poser")
                    .on_hover_text(
                        "Range cet objet, ses scripts, ses sons et tout ce qui y est attaché dans un \
                         seul prefab, à reposer autant de fois que tu veux",
                    );
                if button.clicked() {
                    let ids = self.state.selection();
                    match self.state.make_prefab(&ids) {
                        Ok(path) => self.state.say(
                            Severity::Info,
                            format!("« {path} » est prêt : glisse-le depuis l'onglet Fichiers"),
                        ),
                        Err(e) => self.state.say(Severity::Error, e),
                    }
                }
            }
        }
    }

    fn placed_ui(&mut self, ui: &mut Ui, placed: &PlacedPrefab) {
        let mut ask = None;
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(color::panel_header())
            .stroke(egui::Stroke::new(1.0, color::accent()))
            .corner_radius(CornerRadius::same(theme::PANEL_RADIUS - 2))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("Objet prêt à poser").strong());
                let others = match placed.others {
                    0 => String::new(),
                    1 => ", posé une autre fois ici".to_owned(),
                    n => format!(", posé {n} autres fois ici"),
                };
                ui.label(
                    RichText::new(format!("{}{others}", placed.path))
                        .color(color::muted())
                        .small(),
                );
                if !placed.description.is_empty() {
                    ui.label(&placed.description);
                }
                if !placed.settings.is_empty() {
                    ui.add_space(4.0);
                    egui::Grid::new(("reglages", placed.root.0))
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            for (name, setting, value) in &placed.settings {
                                ui.label(setting.label.as_deref().unwrap_or(name));
                                if let Some(new) = setting_ui(ui, placed.root, name, setting, value)
                                {
                                    ask = Some(Ask::Set(name.clone(), new));
                                }
                                ui.end_row();
                            }
                        });
                }
                ui.add_space(4.0);
                if !placed.changes.is_empty() {
                    let count = placed.changes.len();
                    let title = if count == 1 {
                        "1 changement sur cet objet".to_owned()
                    } else {
                        format!("{count} changements sur cet objet")
                    };
                    egui::CollapsingHeader::new(RichText::new(title).color(color::accent()))
                        .id_salt(("changements", placed.root.0))
                        .show(ui, |ui| {
                            for d in placed.changes.iter().take(30) {
                                ui.label(change_text(d)).on_hover_text(&d.field);
                            }
                        });
                }
                ui.horizontal_wrapped(|ui| {
                    if !placed.changes.is_empty() {
                        let update = ui.button("Mettre à jour le prefab").on_hover_text(
                            "Reporte ces changements dans le prefab : tous les objets posés suivent",
                        );
                        if update.clicked() {
                            ask = Some(Ask::Apply);
                        }
                        let back = ui
                            .button("Revenir au prefab")
                            .on_hover_text("Oublie ces changements ; la place et les réglages restent");
                        if back.clicked() {
                            ask = Some(Ask::Revert);
                        }
                    }
                    let detach = ui
                        .button("Détacher du prefab")
                        .on_hover_text("L'objet reste tel quel et ne suit plus le prefab");
                    if detach.clicked() {
                        ask = Some(Ask::Detach);
                    }
                });
            });
        if let Some(ask) = ask {
            self.prefab_ask(placed.root, ask);
        }
    }

    fn prefab_ask(&mut self, root: EntityId, ask: Ask) {
        let done = match ask {
            Ask::Set(name, value) => self.state.set_prefab_setting(root, &name, &value),
            Ask::Apply => self.state.apply_to_prefab(root).map(|count| {
                let text = format!("Prefab mis à jour : {count} objet(s) posé(s) à jour");
                self.state.say(Severity::Info, text);
            }),
            Ask::Revert => self.state.revert_to_prefab(root),
            Ask::Detach => self.state.detach_from_prefab(root),
        };
        if let Err(e) = done {
            self.state.say(Severity::Error, e);
        }
        // Les champs JSON ouverts montrent l'ancienne valeur.
        self.ui_state.json_buffers.clear();
    }
}

/// « battant : Couleur » dans les mots de l'Inspecteur.
fn change_text(d: &se_command::prefab::Difference) -> String {
    let (component, rest) = d.field.split_once('.').unwrap_or((&d.field, ""));
    if component.is_empty() {
        let what = if d.mine.is_none() {
            "partie effacée"
        } else {
            "partie ajoutée"
        };
        return format!("{} : {what}", d.part);
    }
    if component == "Parent" {
        return format!("{} : déplacée", d.part);
    }
    let field = rest.split('.').next().unwrap_or_default();
    let title = names::title(component);
    if field.is_empty() {
        format!("{} : {title}", d.part)
    } else {
        format!("{} : {title}, {}", d.part, names::field(field))
    }
}

/// Champ d'un réglage ; renvoie la valeur choisie, une fois le geste fini.
fn setting_ui(
    ui: &mut Ui,
    root: EntityId,
    name: &str,
    setting: &PrefabSetting,
    value: &Option<Value>,
) -> Option<Value> {
    let key = egui::Id::unique(("reglage", root.0, name));
    match value {
        Some(Value::Bool(on)) => {
            let mut on = *on;
            ui.checkbox(&mut on, "").changed().then(|| json!(on))
        }
        Some(Value::Number(n)) => {
            let start = n.as_f64().unwrap_or_default();
            let mut now = ui.data(|d| d.get_temp(key)).unwrap_or(start);
            let low = setting.min.unwrap_or(f64::MIN);
            let high = setting.max.unwrap_or(f64::MAX);
            let whole = n.is_i64() || n.is_u64();
            let mut field = egui::DragValue::new(&mut now)
                .range(low..=high)
                .speed(((start.abs()) * 0.01).max(if whole { 0.1 } else { 0.01 }));
            if whole {
                field = field.fixed_decimals(0);
            }
            let r = ui.add(field);
            if r.dragged() || r.has_focus() {
                ui.data_mut(|d| d.insert_temp(key, now));
                return None;
            }
            ui.data_mut(|d| d.remove_temp::<f64>(key));
            #[allow(clippy::float_cmp)]
            let changed = now != start;
            #[allow(clippy::cast_possible_truncation)]
            changed.then(|| {
                if whole {
                    json!(now.round() as i64)
                } else {
                    json!(now)
                }
            })
        }
        Some(Value::String(text)) => {
            let mut now = ui.data(|d| d.get_temp(key)).unwrap_or_else(|| text.clone());
            let r = ui.add(egui::TextEdit::singleline(&mut now).desired_width(140.0));
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(key, now));
                return None;
            }
            ui.data_mut(|d| d.remove_temp::<String>(key));
            (now != *text).then(|| json!(now))
        }
        Some(Value::Array(list)) if is_color(setting, list) => color_ui(ui, key, list),
        Some(other) => {
            ui.label(RichText::new(other.to_string()).monospace().small());
            None
        }
        None => {
            ui.label(RichText::new("partie effacée").color(color::muted()));
            None
        }
    }
}

/// Le réglage est une couleur : trois ou quatre nombres d'un champ de couleur.
fn is_color(setting: &PrefabSetting, list: &[Value]) -> bool {
    let field = setting.field.rsplit('.').next().unwrap_or_default();
    (field.contains("color") || field == "tint")
        && (3..=4).contains(&list.len())
        && list.iter().all(Value::is_number)
}

fn color_ui(ui: &mut Ui, key: egui::Id, list: &[Value]) -> Option<Value> {
    #[allow(clippy::cast_possible_truncation)]
    let part = |i: usize| {
        list.get(i)
            .and_then(Value::as_f64)
            .map_or(1.0, |v| v as f32)
    };
    let start = [part(0), part(1), part(2), part(3)];
    let mut now: [f32; 4] = ui.data(|d| d.get_temp(key)).unwrap_or(start);
    ui.color_edit_button_rgba_unmultiplied(&mut now);
    #[allow(clippy::float_cmp)]
    let changed = now != start;
    // La couleur se choisit dans une fenêtre à part : on attend le relâchement.
    if changed && ui.input(|i| i.pointer.any_down()) {
        ui.data_mut(|d| d.insert_temp(key, now));
        return None;
    }
    ui.data_mut(|d| d.remove_temp::<[f32; 4]>(key));
    changed.then(|| json!(now[..list.len()]))
}
