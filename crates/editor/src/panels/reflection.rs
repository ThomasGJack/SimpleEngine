//! Phase 44 : panneau « Réflexion IA » — le déroulé d'un script dessiné en schéma, avec
//! l'explication en français de chaque étape, le lien vers le journal IA, et l'étape en
//! cours allumée pendant le jeu.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_script::{ScriptFlow, ScriptHost, StepKind, auto_flow, flow_path_for};

use super::Viewer;
use crate::theme::{self, color};

/// État du panneau.
#[derive(Default)]
pub struct ReflectionPanel {
    /// Script affiché (relatif au dossier des scripts).
    pub script: Option<String>,
    scripts: Vec<String>,
    listed: Option<Instant>,
    cached: Option<Cached>,
    /// Allumer l'étape en cours pendant le jeu.
    pub follow: bool,
}

/// Nombre de ticks pendant lesquels une étape exécutée reste allumée en s'estompant
/// (1,5 s à 20 Hz : un tick seul dure 50 ms, trop court pour être vu à l'œil).
const GLOW_TICKS: u64 = 30;

struct Cached {
    script: String,
    stamps: (Option<SystemTime>, Option<SystemTime>),
    flow: Result<ScriptFlow, String>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn list_scripts(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.extension().is_some_and(|e| e == "luau")
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// Déroulé de `script` : son `.seflow`, ou deviné depuis le code.
pub fn load_flow(root: &Path, script: &str) -> Result<ScriptFlow, String> {
    let source = std::fs::read_to_string(root.join(script))
        .map_err(|e| format!("script « {script} » illisible : {e}"))?;
    let flow_file = flow_path_for(script);
    match std::fs::read_to_string(root.join(&flow_file)) {
        Ok(text) => ScriptFlow::from_json(&text, &flow_file),
        Err(_) => Ok(auto_flow(script, &source)),
    }
}

/// Espace vertical entre deux cartes.
const GAP: f32 = 14.0;

impl Viewer<'_> {
    fn scripts_root(&self) -> PathBuf {
        self.state.assets_root.join("scripts")
    }

    pub(super) fn reflection_ui(&mut self, ui: &mut Ui) {
        let root = self.scripts_root();
        let panel = &mut self.ui_state.reflection;
        if panel.listed.is_none_or(|t| t.elapsed().as_secs_f32() > 1.0) {
            panel.scripts = list_scripts(&root);
            panel.listed = Some(Instant::now());
        }
        if panel.script.is_none() {
            panel.script = panel.scripts.first().cloned();
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("reflection-script")
                .selected_text(
                    panel
                        .script
                        .clone()
                        .unwrap_or_else(|| "aucun script".into()),
                )
                .width(220.0)
                .show_ui(ui, |ui| {
                    for s in &panel.scripts {
                        ui.selectable_value(&mut panel.script, Some(s.clone()), s);
                    }
                });
            ui.toggle_value(&mut panel.follow, "Suivre l'exécution");
        });
        let Some(script) = panel.script.clone() else {
            ui.label(RichText::new("Aucun script dans le projet.").color(color::muted()));
            return;
        };
        // Relecture quand le script ou son explication changent.
        let stamps = (
            modified(&root.join(&script)),
            modified(&root.join(flow_path_for(&script))),
        );
        let stale = panel
            .cached
            .as_ref()
            .is_none_or(|c| c.script != script || c.stamps != stamps);
        if stale {
            panel.cached = Some(Cached {
                script: script.clone(),
                stamps,
                flow: load_flow(&root, &script),
            });
        }
        let follow = panel.follow;
        let lines: Vec<(u32, u64)> = match self.state.engine.world.get_non_send_mut::<ScriptHost>()
        {
            Some(mut host) => {
                if host.tracing() != follow {
                    host.set_tracing(follow);
                }
                host.recent_lines(&script, GLOW_TICKS)
            }
            None => Vec::new(),
        };
        let Some(cached) = self.ui_state.reflection.cached.as_ref() else {
            return;
        };
        let flow = match &cached.flow {
            Ok(f) => f.clone(),
            Err(e) => {
                ui.label(RichText::new(e).color(color::error()));
                return;
            }
        };
        // Intensité de 1 (exécutée au dernier tick) à 0 (plus vue depuis GLOW_TICKS).
        let mut active: Vec<(String, f32)> = Vec::new();
        for (line, age) in &lines {
            let glow = 1.0 - *age as f32 / GLOW_TICKS as f32;
            for id in flow.active_steps(&[*line]) {
                match active.iter_mut().find(|(a, _)| a == id) {
                    Some((_, g)) => *g = g.max(glow),
                    None => active.push((id.to_owned(), glow)),
                }
            }
        }
        if !active.is_empty() {
            ui.ctx().request_repaint();
        }
        self.flow_header(ui, &flow);
        ui.add_space(8.0);
        egui::ScrollArea::both()
            .auto_shrink(false)
            .show(ui, |ui| draw_flow(ui, &flow, &active));
    }

    fn flow_header(&self, ui: &mut Ui, flow: &ScriptFlow) {
        egui::Frame::new()
            .fill(color::panel_header())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                theme::section(ui, "Ce que fait ce script");
                ui.add_space(2.0);
                ui.label(
                    RichText::new(if flow.summary.is_empty() {
                        "(pas de résumé)"
                    } else {
                        &flow.summary
                    })
                    .size(15.0)
                    .color(color::text()),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if flow.auto {
                        theme::pill(
                            ui,
                            "Deviné depuis le code : l'IA ne l'a pas encore expliqué",
                            color::warn(),
                        );
                    } else {
                        theme::pill(
                            ui,
                            &format!("Expliqué par l'IA « {} »", flow.author.client),
                            color::ok(),
                        );
                        if let Some(seq) = flow.author.script_entry {
                            theme::pill(
                                ui,
                                &format!("Écrit à l'appel n° {seq} du journal IA"),
                                color::muted(),
                            );
                        }
                        if let Some(seq) = flow.author.flow_entry {
                            theme::pill(
                                ui,
                                &format!("Expliqué à l'appel n° {seq}"),
                                color::muted(),
                            );
                        }
                    }
                });
            });
    }
}

/// Couleur et nom de la pastille d'un type d'étape.
fn kind_chip(kind: StepKind) -> (&'static str, Color32) {
    match kind {
        StepKind::Start => ("DÉBUT", color::accent()),
        StepKind::Decision => ("CHOIX", color::warn()),
        StepKind::Action => ("ACTION", color::muted()),
        StepKind::End => ("FIN", color::ok()),
    }
}

/// Dessine le déroulé : un rail vertical numéroté à gauche, une carte par étape, et sous
/// chaque choix ses branches écrites en clair (« oui → 2. … ») plutôt que des flèches
/// qui se croisent.
fn draw_flow(ui: &mut Ui, flow: &ScriptFlow, active: &[(String, f32)]) {
    const RAIL: f32 = 20.0;
    const CARD_X: f32 = 52.0;
    const PAD: f32 = 14.0;
    const CHIP_H: f32 = 20.0;
    const BRANCH_H: f32 = 24.0;
    let font_title = FontId::proportional(15.0);
    let font_detail = FontId::proportional(13.0);
    let font_chip = theme::bold(11.0);
    let card_w = (ui.available_width() - CARD_X - 12.0).clamp(320.0, 720.0);
    let inner_w = card_w - 2.0 * PAD;

    struct Laid {
        title: std::sync::Arc<egui::Galley>,
        detail: std::sync::Arc<egui::Galley>,
        branches: Vec<(String, String)>,
        height: f32,
    }
    let laid: Vec<Laid> = flow
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let title =
                ui.painter()
                    .layout(s.title.clone(), font_title.clone(), color::text(), inner_w);
            let detail = ui.painter().layout(
                s.detail.clone(),
                font_detail.clone(),
                color::muted(),
                inner_w,
            );
            // Branches à afficher : toutes celles d'un choix, ou un saut qui ne va pas à
            // l'étape suivante.
            let succ = if flow.auto {
                Vec::new()
            } else {
                flow.successors(i)
            };
            let show = s.kind == StepKind::Decision
                || succ.iter().any(|j| *j != i + 1)
                || !s.labels.is_empty();
            let branches: Vec<(String, String)> = if show {
                succ.iter()
                    .enumerate()
                    .map(|(k, j)| {
                        let label = s.labels.get(k).cloned().unwrap_or_default();
                        let target = format!("{}. {}", j + 1, flow.steps[*j].title);
                        (label, target)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let mut height = PAD + CHIP_H + 8.0 + title.size().y;
            if !s.detail.is_empty() {
                height += 4.0 + detail.size().y;
            }
            if !branches.is_empty() {
                height += 10.0 + branches.len() as f32 * BRANCH_H;
            }
            height += PAD;
            Laid {
                title,
                detail,
                branches,
                height,
            }
        })
        .collect();
    let total: f32 = laid.iter().map(|l| l.height + GAP).sum::<f32>() + 8.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(CARD_X + card_w + 8.0, total), Sense::hover());
    let painter = ui.painter_at(rect.expand(2.0));
    let rail_x = rect.left() + RAIL;
    let glow_of = |id: &str| {
        active
            .iter()
            .find(|(a, _)| a == id)
            .map_or(0.0, |(_, g)| *g)
    };

    // Rail : une ligne continue derrière les numéros.
    let mut tops = Vec::new();
    let mut y = rect.top() + 4.0;
    for l in &laid {
        tops.push(y);
        y += l.height + GAP;
    }
    if let (Some(first), Some(last)) = (tops.first(), tops.last()) {
        painter.line_segment(
            [
                Pos2::new(rail_x, first + 24.0),
                Pos2::new(rail_x, last + 24.0),
            ],
            Stroke::new(2.0, color::border()),
        );
    }

    for (i, (step, l)) in flow.steps.iter().zip(&laid).enumerate() {
        let top = tops[i];
        let glow = glow_of(&step.id);
        let is_active = glow > 0.0;
        let (chip_text, kind_color) = kind_chip(step.kind);

        // Numéro sur le rail.
        let center = Pos2::new(rail_x, top + 24.0);
        if is_active {
            painter.circle_filled(
                center,
                14.0,
                color::accent().gamma_multiply(0.35 + 0.65 * glow),
            );
        } else {
            painter.circle(
                center,
                14.0,
                color::panel(),
                Stroke::new(1.5, kind_color.gamma_multiply(0.8)),
            );
        }
        painter.text(
            center,
            Align2::CENTER_CENTER,
            format!("{}", i + 1),
            FontId::proportional(13.0),
            if is_active {
                color::on_accent()
            } else {
                color::text()
            },
        );

        // Carte : toutes les étapes ont la même forme.
        let card = Rect::from_min_size(
            Pos2::new(rect.left() + CARD_X, top),
            Vec2::new(card_w, l.height),
        );
        let border = if is_active {
            color::accent().gamma_multiply(0.35 + 0.65 * glow)
        } else {
            color::border()
        };
        painter.rect(
            card,
            CornerRadius::same(theme::PANEL_RADIUS),
            color::panel_header(),
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        if is_active {
            let bar = Rect::from_min_size(card.min, Vec2::new(4.0, card.height()));
            painter.rect_filled(
                bar,
                CornerRadius {
                    nw: theme::PANEL_RADIUS,
                    sw: theme::PANEL_RADIUS,
                    ne: 0,
                    se: 0,
                },
                color::accent().gamma_multiply(0.35 + 0.65 * glow),
            );
        }

        // Ligne du haut : type d'étape, « EN COURS », lignes du script.
        let mut x = card.left() + PAD;
        let chip_y = card.top() + PAD;
        x += chip(
            &painter,
            Pos2::new(x, chip_y),
            chip_text,
            &font_chip,
            kind_color,
            kind_color.gamma_multiply(0.14),
        ) + 6.0;
        if is_active {
            chip(
                &painter,
                Pos2::new(x, chip_y),
                "EN COURS",
                &font_chip,
                color::on_accent(),
                color::accent().gamma_multiply(0.35 + 0.65 * glow),
            );
        }
        if let Some([a, z]) = step.lines {
            let text = if a == z {
                format!("ligne {a}")
            } else {
                format!("lignes {a}–{z}")
            };
            let g = painter.layout_no_wrap(text, FontId::monospace(11.0), color::muted());
            let w = g.size().x + 14.0;
            let r = Rect::from_min_size(
                Pos2::new(card.right() - PAD - w, chip_y),
                Vec2::new(w, CHIP_H),
            );
            painter.rect_filled(
                r,
                CornerRadius::same(theme::CONTROL_RADIUS),
                color::viewport(),
            );
            painter.galley(
                Pos2::new(r.left() + 7.0, r.center().y - g.size().y / 2.0),
                g,
                color::muted(),
            );
        }

        // Titre et explication.
        let mut ty = chip_y + CHIP_H + 8.0;
        painter.galley(
            Pos2::new(card.left() + PAD, ty),
            l.title.clone(),
            color::text(),
        );
        ty += l.title.size().y;
        if !step.detail.is_empty() {
            ty += 4.0;
            painter.galley(
                Pos2::new(card.left() + PAD, ty),
                l.detail.clone(),
                color::muted(),
            );
            ty += l.detail.size().y;
        }

        // Branches en clair.
        if !l.branches.is_empty() {
            ty += 10.0;
            for (label, target) in &l.branches {
                let r = Rect::from_min_size(
                    Pos2::new(card.left() + PAD, ty),
                    Vec2::new(inner_w, BRANCH_H - 4.0),
                );
                painter.rect(
                    r,
                    CornerRadius::same(theme::CONTROL_RADIUS),
                    color::panel(),
                    Stroke::new(1.0, color::border()),
                    egui::StrokeKind::Inside,
                );
                let mut bx = r.left() + 8.0;
                let name = if label.is_empty() {
                    "ensuite".to_owned()
                } else {
                    label.clone()
                };
                let lg = painter.layout_no_wrap(name, FontId::proportional(12.0), kind_color);
                let lw = lg.size().x;
                painter.galley(
                    Pos2::new(bx, r.center().y - lg.size().y / 2.0),
                    lg,
                    kind_color,
                );
                bx += lw + 8.0;
                arrow_head(
                    &painter,
                    Pos2::new(bx + 6.0, r.center().y),
                    Vec2::new(1.0, 0.0),
                    color::muted(),
                );
                bx += 14.0;
                let tg = painter.layout(
                    target.clone(),
                    FontId::proportional(12.0),
                    color::text(),
                    (r.right() - bx - 8.0).max(40.0),
                );
                painter.galley(
                    Pos2::new(bx, r.center().y - tg.size().y.min(16.0) / 2.0),
                    tg,
                    color::text(),
                );
                ty += BRANCH_H;
            }
        }
    }
}

/// Pastille arrondie en majuscules ; renvoie sa largeur.
fn chip(
    painter: &egui::Painter,
    at: Pos2,
    text: &str,
    font: &FontId,
    fg: Color32,
    bg: Color32,
) -> f32 {
    let g = painter.layout_no_wrap(text.to_owned(), font.clone(), fg);
    let w = g.size().x + 14.0;
    let r = Rect::from_min_size(at, Vec2::new(w, 20.0));
    painter.rect_filled(r, CornerRadius::same(theme::CONTROL_RADIUS), bg);
    painter.galley(
        Pos2::new(r.left() + 7.0, r.center().y - g.size().y / 2.0),
        g,
        fg,
    );
    w
}

fn arrow_head(painter: &egui::Painter, tip: Pos2, dir: Vec2, color: Color32) {
    let back = tip - dir * 8.0;
    let n = Vec2::new(-dir.y, dir.x) * 5.0;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, back + n, back - n],
        color,
        Stroke::NONE,
    ));
}
