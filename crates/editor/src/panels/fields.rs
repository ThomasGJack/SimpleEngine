//! Réglages d'un composant sous forme de champs, déduits de sa valeur : nombres à glisser, cases à
//! cocher, couleurs, textes. Aucun composant n'a besoin de code ici, un nouveau a ses champs tout
//! de suite.

use std::collections::BTreeSet;

use egui::{RichText, Ui, vec2};
use se_command::EntityId;
use serde_json::{Map, Value, json};

use super::{Viewer, changed_fields, commit_component};
use crate::names;
use crate::state::Severity;
use crate::theme::color;

/// Au-delà, les réglages suivants sont repliés en affichage simple.
const FIRST_FIELDS: usize = 7;
/// Profondeur des réglages dans les réglages ; plus bas, le texte JSON.
const DEEPEST: usize = 3;

/// Réglage en cours, montré en direct et pas encore enregistré dans l'historique.
pub(super) struct Pending {
    id: EntityId,
    component: String,
    original: Value,
    /// Champs touchés : pendant un essai, le jeu change aussi les autres.
    touched: BTreeSet<String>,
}

impl Pending {
    /// Réglage de l'objet `id`.
    pub(super) fn is_on(&self, id: EntityId) -> bool {
        self.id == id
    }
}

/// Ce qui s'est passé dans les champs pendant l'image.
#[derive(Default, Clone, Copy)]
struct Touch {
    changed: bool,
    /// Champ tenu à la souris ou au clavier.
    busy: bool,
    /// Une partie de la valeur n'a pas de champ.
    partial: bool,
}

impl Touch {
    fn of(response: &egui::Response) -> Self {
        Self {
            changed: response.changed(),
            busy: response.dragged() || response.has_focus(),
            partial: false,
        }
    }

    fn join(&mut self, other: Self) {
        self.changed |= other.changed;
        self.busy |= other.busy;
        self.partial |= other.partial;
    }
}

impl Viewer<'_> {
    /// Termine un réglage laissé en suspens (autre objet choisi, panneau quitté).
    pub(super) fn settle_fields(&mut self, now: Option<(EntityId, &str)>) {
        let other = self
            .ui_state
            .field_edit
            .as_ref()
            .is_some_and(|p| now != Some((p.id, p.component.as_str())));
        if other && let Some(p) = self.ui_state.field_edit.take() {
            commit_component(self.state, p.id, &p.component, &p.original, &p.touched);
        }
    }

    /// Champs du composant `name`. Rend `true` si une partie de la valeur n'a pas de champ.
    pub(super) fn auto_fields(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        name: &str,
        value: &Value,
        skip: &[&str],
    ) -> bool {
        let simple = self.ui_state.prefs.simple;
        let salt = egui::Id::unique(("champs", id.0, name));
        let mut edited = value.clone();
        let touch = ui
            .push_id(salt, |ui| match &mut edited {
                Value::Object(map) if map.is_empty() => {
                    ui.label(RichText::new("Aucun réglage").color(color::muted()));
                    Touch::default()
                }
                Value::Object(map) => object(ui, salt, map, skip, 0, simple),
                other => row(ui, salt, "valeur", other, 0),
            })
            .inner;
        if touch.changed && edited != *value {
            self.settle_fields(Some((id, name)));
            if let Some(entity) = self.state.entity(id) {
                let mut touched = BTreeSet::new();
                changed_fields(value, &edited, "", &mut touched);
                let engine = &mut self.state.engine;
                let mut target = engine.world.entity_mut(entity);
                // Aperçu en direct ; la commande annulable est créée au relâchement.
                match engine.registry.insert(&mut target, name, edited) {
                    Ok(()) => {
                        se_ecs::refresh_children(&mut engine.world, entity);
                        let pending = self.ui_state.field_edit.get_or_insert_with(|| Pending {
                            id,
                            component: name.to_owned(),
                            original: value.clone(),
                            touched: BTreeSet::new(),
                        });
                        pending.touched.append(&mut touched);
                    }
                    Err(e) => self.state.say(Severity::Warn, e.to_string()),
                }
            }
        }
        // Les couleurs se règlent dans une fenêtre à part : on attend le relâchement.
        let held = touch.busy || ui.input(|i| i.pointer.any_down());
        let mine = |p: &Pending| p.id == id && p.component == name;
        if !held && self.ui_state.field_edit.as_ref().is_some_and(mine) {
            self.settle_fields(None);
        }
        touch.partial
    }
}

fn object(
    ui: &mut Ui,
    salt: egui::Id,
    map: &mut Map<String, Value>,
    skip: &[&str],
    depth: usize,
    simple: bool,
) -> Touch {
    let mut touch = Touch::default();
    let shown = map
        .iter()
        .filter(|(k, _)| !skip.contains(&k.as_str()))
        .count();
    let limit = if simple && depth == 0 && shown > FIRST_FIELDS + 1 {
        FIRST_FIELDS
    } else {
        usize::MAX
    };
    let mut fields = map.iter_mut().filter(|(k, _)| !skip.contains(&k.as_str()));
    for (key, value) in fields.by_ref().take(limit) {
        touch.join(row(ui, salt.with(key), key, value, depth));
    }
    if limit != usize::MAX {
        egui::CollapsingHeader::new(RichText::new("Plus de réglages").color(color::muted()))
            .id_salt("plus")
            .show(ui, |ui| {
                for (key, value) in fields {
                    touch.join(row(ui, salt.with(key), key, value, depth));
                }
            });
    }
    touch
}

/// Une ligne : le nom à gauche, le champ à droite.
fn row(ui: &mut Ui, salt: egui::Id, key: &str, value: &mut Value, depth: usize) -> Touch {
    let label = names::field(key);
    if let Value::Object(map) = value
        && !map.is_empty()
        && depth < DEEPEST
    {
        ui.add_space(2.0);
        ui.label(RichText::new(label).color(color::muted()))
            .on_hover_text(key);
        return ui
            .indent(salt, |ui| object(ui, salt, map, &[], depth + 1, false))
            .inner;
    }
    ui.horizontal(|ui| {
        let width = (ui.available_width() * 0.42).clamp(70.0, 180.0);
        let height = ui.spacing().interact_size.y;
        let name = ui
            .allocate_ui_with_layout(
                vec2(width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(width);
                    ui.add(egui::Label::new(label).truncate())
                },
            )
            .inner;
        let id = name.id;
        name.on_hover_text(key);
        field(ui, salt, key, value, id)
    })
    .inner
}

fn field(ui: &mut Ui, salt: egui::Id, key: &str, value: &mut Value, label: egui::Id) -> Touch {
    match value {
        Value::Bool(on) => Touch::of(&ui.checkbox(on, if *on { "oui" } else { "non" })),
        Value::Number(_) => {
            let r = number(ui, value, "");
            Touch::of(&r.labelled_by(label))
        }
        Value::String(text) => {
            let mut buffer = ui
                .data(|d| d.get_temp::<String>(salt))
                .unwrap_or_else(|| text.clone());
            let r = ui
                .add(egui::TextEdit::singleline(&mut buffer).desired_width(f32::INFINITY))
                .labelled_by(label);
            let mut touch = Touch::default();
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(salt, buffer));
            } else {
                if r.lost_focus() && buffer != *text {
                    *text = buffer;
                    touch.changed = true;
                }
                ui.data_mut(|d| d.remove::<String>(salt));
            }
            touch
        }
        Value::Array(items)
            if (2..=4).contains(&items.len()) && items.iter().all(Value::is_number) =>
        {
            if let Some(touch) = tint(ui, key, items) {
                return touch;
            }
            let mut touch = Touch::default();
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding.x = 5.0;
            for (axis, item) in ["x ", "y ", "z ", "w "].into_iter().zip(items) {
                touch.join(Touch::of(&number(ui, item, axis).labelled_by(label)));
            }
            touch
        }
        other => {
            let text = match other {
                Value::Null => "aucun".to_owned(),
                Value::Array(a) => se_command::count(a.len(), "élément"),
                _ => "plusieurs réglages".to_owned(),
            };
            ui.label(RichText::new(text).color(color::muted()));
            Touch {
                partial: true,
                ..Touch::default()
            }
        }
    }
}

/// Nombre à glisser ou à taper. Un entier reste entier.
fn number(ui: &mut Ui, value: &mut Value, prefix: &str) -> egui::Response {
    if let Some(mut n) = value.as_i64() {
        let r = ui.add(egui::DragValue::new(&mut n).speed(0.1).prefix(prefix));
        if r.changed() {
            *value = json!(n);
        }
        return r;
    }
    let mut n = value.as_f64().unwrap_or_default();
    let speed = (n.abs() * 0.01).clamp(0.01, 1000.0);
    let r = ui.add(
        egui::DragValue::new(&mut n)
            .speed(speed)
            .max_decimals(3)
            .prefix(prefix),
    );
    if r.changed() && n.is_finite() {
        *value = json!(n);
    }
    r
}

/// Bouton de couleur, si le réglage en est une (entre 0 et 1, linéaire).
fn tint(ui: &mut Ui, key: &str, items: &mut [Value]) -> Option<Touch> {
    let named = ["color", "tint", "emissive", "albedo"]
        .iter()
        .any(|n| key.contains(n));
    let mut rgba = [1.0f32; 4];
    for (c, item) in rgba.iter_mut().zip(items.iter()) {
        *c = item.as_f64()? as f32;
    }
    if !named || items.len() < 3 || rgba.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return None;
    }
    let r = ui.color_edit_button_rgba_unmultiplied(&mut rgba);
    if r.changed() {
        for (c, item) in rgba.iter().zip(items.iter_mut()) {
            *item = json!(c);
        }
    }
    Some(Touch::of(&r))
}
