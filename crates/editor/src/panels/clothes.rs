//! « Vêtements » dans l'inspecteur (phase 189) : habiller un personnage, régler étoffe, ampleur
//! et couleur, puis le voir marcher et courir. Mêmes commandes annulables que les outils MCP
//! `clothes_*`.

use egui::{ComboBox, Slider, Ui};
use se_anim::AnimAssets;
use se_character::Character;
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{Animator, Clothes, ClothesReport, FABRICS, FabricInfo, GARMENTS, Garment, Model3d};

use super::Viewer;
use crate::state::Severity;
use crate::theme::{self, color};

/// Ce que l'écran fait d'une tenue, en clair.
fn state_label(state: &str) -> &str {
    match state {
        "taille" => "Le tailleur coupe la tenue…",
        "habille" => "Le personnage s'habille…",
        "simule" => "Tissu calculé",
        "dort" => "Tissu au repos : ne coûte rien",
        "colle" => "Suit les os : corps lointain ou image trop lourde",
        "refuse" => "Tenue refusée",
        other => other,
    }
}

/// Tenue en cours d'édition ; validée au relâchement de la souris.
#[derive(Default)]
pub struct ClothesSection {
    pending: Option<(EntityId, Clothes)>,
}

/// Réglages d'une pièce ; `true` s'il faut l'ôter.
fn piece_ui(ui: &mut Ui, piece: &mut Garment) -> bool {
    let Ok(info) = piece.info() else {
        ui.label(format!("« {} » inconnu", piece.garment));
        return ui.button("Ôter").clicked();
    };
    let mut gone = false;
    let title = egui::CollapsingHeader::new(info.label).id_salt(("piece", info.name));
    title.show(ui, |ui| {
        ui.horizontal(|ui| {
            let current = piece.fabric.as_deref().unwrap_or(info.fabric);
            let label = |f: &FabricInfo| f.name == current;
            let shown = FABRICS
                .iter()
                .find(|f| label(f))
                .map_or(current, |f| f.label);
            let mut chosen = None;
            ComboBox::from_id_salt(("etoffe", info.name))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for f in &FABRICS {
                        let row = ui.selectable_label(label(f), f.label);
                        if row.on_hover_text(f.usage).clicked() {
                            chosen = Some(f.name);
                        }
                    }
                });
            if let Some(name) = chosen {
                piece.fabric = (name != info.fabric).then(|| name.to_owned());
                piece.density = None;
            }
            let mut rgb = piece.color.unwrap_or(info.color);
            if ui.color_edit_button_rgb(&mut rgb).changed() {
                piece.color = Some(rgb);
            }
            gone = ui.button("Ôter").clicked();
        });
        ui.add(Slider::new(&mut piece.ease, 0.0..=2.0).text("ampleur"));
        ui.add(Slider::new(&mut piece.length, 0.3..=1.5).text("longueur"));
        ui.collapsing("Étoffe en détail", |ui| {
            if let Ok(cloth) = piece.cloth() {
                let mut density = cloth.density;
                let slider = Slider::new(&mut density, 0.02..=3.0).logarithmic(true);
                if ui.add(slider.text("masse (kg/m²)")).changed() {
                    piece.density = Some(density);
                }
            }
            let stretch = Slider::new(&mut piece.stretch, 0.1..=10.0).logarithmic(true);
            ui.add(stretch.text("raideur à l'étirement"));
            let bend = Slider::new(&mut piece.bend, 0.0..=100.0).logarithmic(true);
            ui.add(bend.text("raideur au pliage"));
        });
    });
    gone
}

impl Viewer<'_> {
    /// Propose d'habiller un corps humain qui ne porte rien ; habillé, sa carte « Vêtements »
    /// prend la suite.
    pub(super) fn clothes_offer(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        if self.state.engine.world.get::<Clothes>(entity).is_none() {
            self.clothes_ui(ui, id, entity);
        }
    }

    /// Réglages de la tenue, et essayage.
    pub(super) fn clothes_ui(&mut self, ui: &mut Ui, id: EntityId, entity: Entity) {
        let world = &self.state.engine.world;
        let assets = world.get_resource::<AnimAssets>();
        let model = match world.get::<Character>(entity) {
            // Le corps du catalogue porte les clips du personnage.
            Some(character) => {
                (character.parts.get("corps")).map(|body| format!("characters/corps/{body}.glb"))
            }
            None => world.get::<Model3d>(entity).map(|m| m.model.clone()),
        };
        let skeleton = model
            .as_ref()
            .and_then(|m| assets.and_then(|a| a.skeleton(m).ok()));
        let worn = world.get::<Clothes>(entity).cloned();
        let human = world.get::<Character>(entity).is_some()
            || skeleton.as_ref().is_some_and(|s| s.body.is_some());
        if !human && worn.is_none() {
            return;
        }
        let clips: Vec<String> = skeleton
            .iter()
            .flat_map(|s| s.clips.iter().map(|c| c.name.clone()))
            .collect();
        let seen = (world.get_resource::<ClothesReport>())
            .and_then(|r| r.0.get(&entity))
            .cloned();

        if worn.is_none() {
            theme::section(ui, "Vêtements");
        }
        let current = worn.clone().unwrap_or_default();
        let waiting = self.ui_state.clothes.pending.take();
        let mut next = waiting
            .filter(|p| p.0 == id)
            .map_or_else(|| current.clone(), |p| p.1);
        let mut gone = None;
        for (k, piece) in next.pieces.iter_mut().enumerate() {
            if piece_ui(ui, piece) {
                gone = Some(k);
            }
        }
        if let Some(k) = gone {
            next.pieces.remove(k);
        }
        let mut put = None;
        ui.menu_button("Mettre un vêtement", |ui| {
            for g in &GARMENTS {
                if ui.button(g.label).clicked() {
                    put = Some(g.name);
                }
            }
        });
        if let Some(name) = put {
            let request = se_wind::DressRequest {
                id,
                pieces: vec![se_wind::PieceRequest::Name(name.to_owned())],
                replace: false,
            };
            let plan = se_wind::dress_command(&mut self.state.engine.world, request);
            self.run_clothes(plan);
        } else if next != current {
            if ui.input(|i| i.pointer.any_down()) {
                self.ui_state.clothes.pending = Some((id, next));
            } else {
                self.set_clothes(id, &next);
            }
        }
        if let Some(seen) = seen {
            let mut text = state_label(seen.state).to_owned();
            if let Some(cell) = seen.cell_cm {
                text += &format!(", mailles de {cell:.1} cm");
            }
            ui.label(egui::RichText::new(text).color(color::muted()));
            if let Some(error) = seen.error {
                ui.label(error);
            }
        }
        if worn.is_some_and(|w| !w.pieces.is_empty()) && !clips.is_empty() {
            self.try_on_ui(ui, id, &clips);
        }
    }

    /// Essayage : la partie démarre et le personnage marche ou court. Arrêter la partie rend la
    /// scène comme avant.
    fn try_on_ui(&mut self, ui: &mut Ui, id: EntityId, clips: &[String]) {
        let known = |name: &str| clips.iter().any(|c| c == name);
        // Sans clip de course, la marche en accéléré.
        let run = if known("course") {
            ("course", 1.0)
        } else {
            ("marche", 1.9)
        };
        ui.horizontal(|ui| {
            ui.label("Essayer");
            for (label, (clip, speed)) in [
                ("Immobile", ("repos", 1.0)),
                ("Marcher", ("marche", 1.0)),
                ("Courir", run),
            ] {
                if known(clip) && ui.button(label).clicked() {
                    self.state.play();
                    let animator = Animator {
                        speed,
                        ..Animator::new(clip)
                    };
                    self.set_component_of(id, "Animator", &animator);
                }
            }
        });
    }

    fn set_clothes(&mut self, id: EntityId, clothes: &Clothes) {
        if clothes.pieces.is_empty() {
            let request = se_wind::UndressRequest { id, garments: None };
            let plan = se_wind::undress_command(&mut self.state.engine.world, request);
            self.run_clothes(plan);
        } else {
            self.set_component_of(id, "Clothes", clothes);
        }
    }

    fn run_clothes(&mut self, plan: Result<se_wind::Plan, String>) {
        match plan {
            Ok(plan) => {
                self.state.execute(plan.command);
            }
            Err(e) => self.state.say(Severity::Error, e),
        }
    }
}
