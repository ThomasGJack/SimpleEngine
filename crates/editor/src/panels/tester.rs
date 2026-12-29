//! Phase 217 : panneau « Testeur ». Un bouton « Tester mon jeu », puis la liste des défauts, du
//! plus grave au plus léger, avec « Me montrer » et « Corriger ». Aucun réglage. L'IA lit le même
//! rapport (`tester_report`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::{Color32, RichText, TextureHandle, Ui, Vec2};
use se_tester::{Defect, HUMAN_NOTE, MAP_FILE, Options, Report, Severity, State};

use super::Viewer;
use crate::theme::{self, color};

/// Largeur d'une image dans le panneau.
const PICTURE: f32 = 420.0;

/// État du panneau : défaut montré, images envoyées à la carte graphique.
#[derive(Default)]
pub struct TesterPanel {
    report: Option<Arc<Report>>,
    textures: HashMap<String, Option<TextureHandle>>,
    /// Défaut dont l'image est ouverte.
    open: Option<usize>,
    /// Dernière réponse, à propos de ce défaut.
    answer: Option<(usize, String)>,
}

/// Ce que la personne vient de demander.
enum Wish {
    Show(usize),
    Fix(usize),
    Check(usize),
    Open(String),
}

fn severity_color(severity: Severity) -> Color32 {
    match severity {
        Severity::Blocking => color::error(),
        Severity::Serious => color::warn(),
        Severity::Minor => color::muted(),
    }
}

impl TesterPanel {
    /// Image du dossier du rapport ; `None` si elle manque.
    fn texture(&mut self, ui: &Ui, folder: &Path, name: &str) -> Option<TextureHandle> {
        self.textures
            .entry(name.to_owned())
            .or_insert_with(|| {
                let png = std::fs::read(folder.join(name)).ok()?;
                let image = se_render::ImageData::from_png_bytes(&png, name).ok()?;
                let pixels = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.rgba(),
                );
                let key = format!("testeur/{name}");
                Some(
                    ui.ctx()
                        .load_texture(key, pixels, egui::TextureOptions::LINEAR),
                )
            })
            .clone()
    }

    fn picture(&mut self, ui: &mut Ui, folder: &Path, name: &str, about: &str) {
        let Some(texture) = self.texture(ui, folder, name) else {
            return;
        };
        let size = texture.resolution_vec2();
        let width = PICTURE.min(ui.available_width()).min(size.x);
        ui.add(
            egui::Image::new((texture.id(), Vec2::new(width, width * size.y / size.x)))
                .alt_text(about),
        );
    }

    fn defect(&mut self, ui: &mut Ui, folder: &Path, defect: &Defect, free: bool) -> Option<Wish> {
        let mut wish = None;
        let number = defect.number;
        theme::panel_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{number}. {}", defect.title)).strong());
                theme::pill(ui, defect.severity.label(), severity_color(defect.severity));
                match defect.state {
                    State::Open => {}
                    State::Changed => {
                        theme::pill(ui, "à vérifier", color::accent());
                    }
                    State::Fixed => {
                        theme::pill(ui, "corrigé", color::ok());
                    }
                    State::Still => {
                        theme::pill(ui, "toujours là", color::error());
                    }
                }
            });
            ui.label(&defect.what);
            ui.label(
                RichText::new(format!("Cause probable : {}", defect.cause))
                    .small()
                    .color(color::muted()),
            );
            if let Some(fix) = &defect.fix {
                ui.label(
                    RichText::new(format!("Correction proposée : {}", fix.label)).small(),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Me montrer").clicked() {
                    wish = Some(Wish::Show(number));
                }
                if defect.fix.is_some() {
                    if ui
                        .add_enabled(free, egui::Button::new("Corriger"))
                        .on_hover_text("Applique la correction proposée, puis rejoue la partie. Ctrl+Z annule.")
                        .clicked()
                    {
                        wish = Some(Wish::Fix(number));
                    }
                } else if ui
                    .button("Copier la demande pour l'IA")
                    .on_hover_text("À coller dans votre IA : elle explique le défaut et comment le vérifier")
                    .clicked()
                {
                    ui.ctx().copy_text(defect.request.clone());
                    self.answer = Some((number, "Demande copiée : collez-la dans votre IA.".to_owned()));
                }
                if ui
                    .add_enabled(free, egui::Button::new("Vérifier"))
                    .on_hover_text("Rejoue la même partie dans le jeu d'aujourd'hui")
                    .clicked()
                {
                    wish = Some(Wish::Check(number));
                }
            });
            // « heros.luau:34 message » : le script en cause s'ouvre d'un clic.
            let script = defect.key.split(':').next().filter(|f| f.ends_with(".luau"));
            if let Some(script) = script
                && ui.button("Ouvrir le script").clicked()
            {
                wish = Some(Wish::Open(script.to_owned()));
            }
            if let Some((about, answer)) = &self.answer
                && *about == number
            {
                ui.label(RichText::new(answer).color(color::accent()));
            }
            if self.open == Some(number) {
                if let Some(name) = &defect.picture {
                    self.picture(ui, folder, name, &defect.what);
                }
                ui.label(
                    RichText::new(format!(
                        "Trouvé par {}, après {:.0} s de partie.",
                        defect.player.label(),
                        defect.at
                    ))
                    .small()
                    .color(color::muted()),
                );
            }
        });
        ui.add_space(6.0);
        wish
    }
}

impl Viewer<'_> {
    pub(super) fn tester_ui(&mut self, ui: &mut Ui) {
        let assets = self.state.assets_root.clone();
        let desk = self.state.tester();
        let progress = desk.progress(&assets);
        let free = progress.running.is_none();
        ui.horizontal_wrapped(|ui| match &progress.running {
            None => {
                if theme::accent_button(ui, "Tester mon jeu").clicked()
                    && let Err(e) = self.state.test_my_game(Options::default())
                {
                    self.state.say(crate::state::Severity::Error, e);
                }
            }
            Some((status, time)) => {
                if ui.button("Arrêter le test").clicked() {
                    desk.stop();
                }
                ui.spinner();
                ui.label(format!("{}, {} s", status.stage, time.as_secs()));
                for step in &status.doing {
                    ui.label(RichText::new(step).weak());
                }
                if status.games > 0 {
                    ui.label(
                        RichText::new(format!(
                            "{:.0} minutes de jeu, {} parties, {} zones visitées",
                            status.played / 60.0,
                            status.games,
                            status.zones
                        ))
                        .color(color::muted()),
                    );
                }
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
        });
        if let Some(error) = &progress.error {
            ui.label(RichText::new(error).color(color::error()));
        }
        let Some(report) = progress.report else {
            if free {
                ui.label(
                    RichText::new(
                        "L'IA joue seule à votre jeu, avec les touches d'un joueur, et liste ce \
                         qui ne va pas. Dix minutes au plus. Votre jeu n'est pas modifié.",
                    )
                    .color(color::muted()),
                );
            }
            return;
        };
        let folder = Report::folder(&assets);
        let mut wish = None;
        {
            let panel = &mut self.ui_state.tester;
            // Un défaut noté « corrigé » change le rapport, pas ses images.
            let same = panel.report.as_ref().is_some_and(|r| {
                Arc::ptr_eq(r, &report) || (r.seconds == report.seconds && r.scene == report.scene)
            });
            if !same {
                *panel = TesterPanel::default();
            }
            panel.report = Some(report.clone());
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(RichText::new(report.headline()).strong());
                    for defect in &report.defects {
                        wish = panel.defect(ui, &folder, defect, free).or(wish.take());
                    }
                    for limit in &report.limits {
                        ui.label(RichText::new(limit).color(color::warn()));
                    }
                    ui.label(RichText::new(HUMAN_NOTE).color(color::muted()));
                    egui::CollapsingHeader::new("Carte des parties")
                        .default_open(report.defects.is_empty())
                        .show(ui, |ui| {
                            panel.picture(
                                ui,
                                &folder,
                                MAP_FILE,
                                "Carte : zones visitées, morts et défauts",
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} zones visitées, {} morts ou retours au départ.",
                                    report.zones.len(),
                                    report.deaths
                                ))
                                .small()
                                .color(color::muted()),
                            );
                        });
                });
        }
        let (number, answer) = match wish {
            None => return,
            Some(Wish::Open(script)) => {
                self.code_show(&script);
                return;
            }
            Some(Wish::Show(n)) => {
                let panel = &mut self.ui_state.tester;
                panel.open = if panel.open == Some(n) { None } else { Some(n) };
                (n, self.state.show_defect(n))
            }
            Some(Wish::Fix(n)) => (n, self.state.fix_defect(n)),
            Some(Wish::Check(n)) => (
                n,
                self.state
                    .check_defect(n)
                    .map(|()| "La même partie est rejouée.".to_owned()),
            ),
        };
        self.ui_state.tester.answer = Some((number, answer.unwrap_or_else(|e| e)));
    }
}
