//! Fenêtre « Déploiement » (phase 40) : choix de la cible `.sedeploy`, bouton Déployer,
//! étapes en direct, journal, statut « en ligne ». Même logique que l'outil MCP
//! `deploy_server` (l'IA et l'éditeur voient le même déploiement).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Ui};
use se_deploy::{DeployPhase, StepState};

use crate::state::EditorState;
use crate::theme::{self, color};

/// État de la fenêtre.
#[derive(Default)]
pub struct DeployWindow {
    /// Fenêtre ouverte.
    pub open: bool,
    /// Cible choisie (`None` = défaut : seul `.sedeploy` ou Docker local).
    target: Option<String>,
    targets: Vec<PathBuf>,
    refreshed: Option<Instant>,
}

fn phase_badge(phase: DeployPhase) -> (&'static str, Color32) {
    match phase {
        DeployPhase::Idle => ("aucun déploiement", color::muted()),
        DeployPhase::Running => ("en cours", color::warn()),
        DeployPhase::Online => ("en ligne", color::ok()),
        DeployPhase::Planned => ("simulation", color::muted()),
        DeployPhase::Failed => ("échec", color::error()),
    }
}

fn step_icon(state: StepState) -> (&'static str, Color32) {
    match state {
        StepState::Pending => ("○", color::muted()),
        StepState::Running => ("✱", color::warn()),
        StepState::Done => ("✓", color::ok()),
        StepState::Failed => ("✗", color::error()),
        StepState::Skipped => ("–", color::muted()),
    }
}

impl DeployWindow {
    /// Ouvre la fenêtre.
    pub fn open(&mut self) {
        self.open = true;
        self.refreshed = None;
    }

    /// Dessine la fenêtre si elle est ouverte.
    pub fn show(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        if !self.open {
            return;
        }
        let project = state
            .assets_root
            .parent()
            .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf);
        if self
            .refreshed
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.targets = se_deploy::list_targets(&project);
            self.refreshed = Some(Instant::now());
        }
        let mut open = true;
        egui::Window::new("Déploiement du serveur")
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .default_height(460.0)
            .show(ctx, |ui| self.ui(ui, state));
        self.open = open;
        if state
            .deploy_status()
            .is_some_and(|s| s.phase == DeployPhase::Running)
        {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut EditorState) {
        let status = state.deploy_status();
        let running = status
            .as_ref()
            .is_some_and(|s| s.phase == DeployPhase::Running);
        theme::section(ui, "Cible");
        ui.horizontal(|ui| {
            let label = self
                .target
                .clone()
                .unwrap_or_else(|| match self.targets.as_slice() {
                    [] => "Docker local (port 5000)".to_owned(),
                    [only] => only
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                    _ => "choisir une cible…".to_owned(),
                });
            egui::ComboBox::from_id_salt("deploy_target")
                .selected_text(label)
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.target, None, "par défaut");
                    for path in &self.targets {
                        let name = path
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        ui.selectable_value(&mut self.target, Some(name.clone()), name);
                    }
                });
            ui.add_space(8.0);
            let deploy = ui.add_enabled_ui(!running, |ui| theme::accent_button(ui, "Déployer"));
            if deploy.inner.clicked() {
                state.deploy(self.target.as_deref(), false);
            }
            if ui
                .add_enabled(!running, egui::Button::new("Simuler"))
                .on_hover_text("Liste les commandes sans rien exécuter")
                .clicked()
            {
                state.deploy(self.target.as_deref(), true);
            }
        });
        ui.label(
            RichText::new(
                "Docker : image du serveur, conteneur relancé seul, port UDP publié, \
                 vérifié par un vrai handshake réseau. Sauvegardes S3 : variables SE_S3_*.",
            )
            .color(color::muted())
            .small(),
        );
        ui.add_space(8.0);
        let Some(status) = status else {
            ui.label(RichText::new("Aucun déploiement lancé.").color(color::muted()));
            return;
        };
        theme::section(ui, "État");
        ui.horizontal(|ui| {
            let (text, dot) = phase_badge(status.phase);
            theme::pill(ui, text, dot);
            ui.label(RichText::new(&status.target).strong());
            if let Some(addr) = &status.address {
                ui.label(
                    RichText::new(format!("UDP {addr}"))
                        .monospace()
                        .color(color::ok()),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.1} s", status.seconds))
                        .monospace()
                        .color(color::muted()),
                );
            });
        });
        if let Some(e) = &status.error {
            ui.label(RichText::new(e).color(color::error()));
        }
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(color::panel_header())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(CornerRadius::same(theme::CONTROL_RADIUS))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                egui::Grid::new("deploy_steps")
                    .num_columns(3)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for step in &status.steps {
                            let (icon, c) = step_icon(step.state);
                            ui.label(RichText::new(icon).color(c).strong());
                            ui.label(&step.name).on_hover_text(&step.command);
                            let secs = if step.state == StepState::Pending {
                                String::new()
                            } else {
                                format!("{:.1} s", step.seconds)
                            };
                            ui.label(RichText::new(secs).monospace().color(color::muted()));
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(6.0);
        theme::section(ui, "Journal");
        egui::ScrollArea::vertical()
            .max_height(170.0)
            .stick_to_bottom(true)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let start = status.log.len().saturating_sub(200);
                for line in &status.log[start..] {
                    ui.label(RichText::new(line).monospace().size(11.0));
                }
            });
    }
}
