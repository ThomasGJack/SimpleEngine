//! Panneau « Mods » (phase 86, Greffe 1) : la case « moddable » de chaque composant, prefab,
//! table de données, asset et hook du jeu. Tout passe par les outils MCP
//! `mod_moddable_list` et `mod_set_moddable` : l'IA et l'éditeur font la même chose.

use egui::{RichText, Ui};
use se_mcp::ToolContent;
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

const KINDS: [(&str, &str, &str); 5] = [
    ("component", "components", "Composants"),
    ("prefab", "prefabs", "Prefabs"),
    ("data", "data", "Données et scènes"),
    ("asset", "replaceable", "Assets remplaçables"),
    ("hook", "hooks", "Hooks"),
];

/// État du panneau.
#[derive(Default)]
pub struct ModsPanel {
    settings: Option<Value>,
    new_kind: usize,
    new_item: String,
    message: String,
}

impl Viewer<'_> {
    fn mods_call(&mut self, tool: &str, args: Value) {
        let p = &mut self.ui_state.mods;
        match self.state.run_tool(tool, args) {
            Ok(contents) => {
                for c in contents {
                    if let ToolContent::Text(t) = c
                        && let Ok(v) = serde_json::from_str::<Value>(&t)
                    {
                        p.settings = Some(v);
                    }
                }
                p.message.clear();
            }
            Err(e) => p.message = e,
        }
    }

    pub(super) fn mods_ui(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("Greffe : ce que les mods ont le droit de toucher dans ce jeu. Rien n'est ouvert par défaut.")
                .color(color::muted()),
        );
        if self.ui_state.mods.settings.is_none() && self.ui_state.mods.message.is_empty() {
            self.mods_call("mod_moddable_list", json!({}));
        }
        let mut call: Option<Value> = None;
        let p = &mut self.ui_state.mods;
        if let Some(settings) = &p.settings {
            let mut enabled = settings["enabled"].as_bool().unwrap_or(false);
            if ui.checkbox(&mut enabled, "Mods activés").changed() {
                call = Some(json!({ "enabled": enabled }));
            }
            let mut total = settings["total_conversion"].as_bool().unwrap_or(false);
            if ui
                .checkbox(&mut total, "Conversions totales autorisées")
                .changed()
            {
                call = Some(json!({ "total_conversion": total }));
            }
            for (kind, key, title) in KINDS {
                ui.separator();
                ui.label(RichText::new(title).strong());
                let items: Vec<String> = settings[key]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                if items.is_empty() {
                    ui.label(RichText::new("(rien)").color(color::muted()));
                }
                for item in items {
                    let mut on = true;
                    if ui.checkbox(&mut on, format!("moddable : {item}")).changed() {
                        call = Some(json!({ "kind": kind, "item": item, "moddable": false }));
                    }
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("mods-kind")
                    .selected_text(KINDS[p.new_kind].2)
                    .show_ui(ui, |ui| {
                        for (i, (_, _, title)) in KINDS.iter().enumerate() {
                            ui.selectable_value(&mut p.new_kind, i, *title);
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut p.new_item)
                        .hint_text("Sprite, scenes/*.sescene, voitures/*.png…")
                        .desired_width(220.0),
                );
                if ui.button("Rendre moddable").clicked() && !p.new_item.trim().is_empty() {
                    call = Some(json!({ "kind": KINDS[p.new_kind].0, "item": p.new_item.trim(), "moddable": true }));
                    p.new_item.clear();
                }
            });
        }
        if !p.message.is_empty() {
            ui.label(RichText::new(&p.message).color(color::error()));
        }
        if ui.button("Relire le projet").clicked() {
            self.mods_call("mod_moddable_list", json!({}));
        }
        if let Some(args) = call {
            self.mods_call("mod_set_moddable", args);
        }
    }
}
