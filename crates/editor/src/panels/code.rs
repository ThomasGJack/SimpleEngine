//! Phase 58 : panneaux « Code » (éditeur Luau intégré) et « Git ».
//!
//! Code : liste des scripts, coloration syntaxique Luau (thème Forge Doux), numéros de ligne
//! dans une gouttière, auto-complétion (Ctrl+Espace, ou automatique après « . »), vérification
//! de syntaxe en direct (ligne en erreur soulignée), Ctrl+S = enregistrer par
//! `Command::WriteFile` (annulable), tests Luau. Chaque action a son outil MCP
//! (`check_script`, `complete_script`, `run_script_tests`, `write_script`, `git_*`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::{Color32, FontId, Key, RichText, Stroke, TextFormat, Ui};
use se_command::Command;
use se_script::{Completion, SyntaxError, TestReport, check_source, complete, run_tests};
use se_vcs::{Repo, RepoStatus};

use super::{Tab, Viewer};
use crate::state::{EditorState, Severity};
use crate::theme::{self, color};

/// Couleurs de la coloration Luau, selon le thème.
mod syntax {
    pub use super::color::{
        accent as keyword, info as api, muted as comment, ok as string, text, warn as number,
    };
}

/// État du panneau Code.
#[derive(Default)]
pub struct CodePanel {
    files: Vec<String>,
    scanned: Option<std::time::Instant>,
    /// Script ouvert (relatif au dossier des scripts).
    pub open: Option<String>,
    /// Texte en cours d'édition.
    pub buffer: String,
    saved: String,
    checked: Option<String>,
    error: Option<SyntaxError>,
    completions: Vec<Completion>,
    completion_index: usize,
    /// Lignes marquées dans la gouttière (points d'arrêt, branchés au débogueur).
    pub marked_lines: BTreeSet<u32>,
    /// Arrêt du débogueur en cours (tous scripts), relu à chaque image.
    pub paused: Option<se_script::DebugPause>,
    tests: Option<TestReport>,
    new_name: String,
    cursor: usize,
    /// Dernier déplacement du script ouvert.
    trail: crate::folders::Trail,
}

/// État du panneau Git.
#[derive(Default)]
pub struct GitPanel {
    status: Option<Result<RepoStatus, String>>,
    selected: Option<String>,
    diff: String,
    message: String,
    log: Vec<se_vcs::CommitInfo>,
}

const KEYWORDS: &[&str] = se_script::KEYWORDS;

fn scripts_root(state: &EditorState) -> PathBuf {
    state
        .engine
        .world
        .get_non_send::<se_script::ScriptHost>()
        .map_or_else(
            || state.assets_root.join("scripts"),
            |h| h.root().to_path_buf(),
        )
}

/// Fichier d'un script : relatif au dossier des scripts, ou à celui des assets après `../`
/// (scripts des ressources).
fn script_path(state: &EditorState, rel: &str) -> PathBuf {
    match rel.strip_prefix("../") {
        Some(rel) => state.assets_root.join(rel),
        None => scripts_root(state).join(rel),
    }
}

fn scan(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            scan(&p, root, out);
        } else if p.extension().is_some_and(|x| x == "luau")
            && let Ok(rel) = p.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Coloration Luau d'un texte, ligne `error_line` soulignée en rouge.
#[must_use]
pub fn highlight(text: &str, font: &FontId, error_line: Option<u32>) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut line: u32 = 1;
    let push = |job: &mut LayoutJob, s: &str, c: Color32, line: u32| {
        let mut fmt = TextFormat::simple(font.clone(), c);
        if error_line == Some(line) {
            fmt.underline = Stroke::new(1.5, color::error());
        }
        job.append(s, 0.0, fmt);
    };
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let c = rest.chars().next().unwrap_or(' ');
        let (len, col) = if rest.starts_with("--") {
            let end = if rest.starts_with("--[[") {
                rest.find("]]").map_or(rest.len(), |e| e + 2)
            } else {
                rest.find('\n').unwrap_or(rest.len())
            };
            (end, syntax::comment())
        } else if c == '"' || c == '\'' || c == '`' {
            let mut end = 1;
            let mut esc = false;
            for ch in rest[1..].chars() {
                end += ch.len_utf8();
                if esc {
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == c || ch == '\n' {
                    break;
                }
            }
            (end, syntax::string())
        } else if rest.starts_with("[[") {
            (
                rest.find("]]").map_or(rest.len(), |e| e + 2),
                syntax::string(),
            )
        } else if c.is_ascii_digit() {
            let end = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_'))
                .unwrap_or(rest.len());
            (end, syntax::number())
        } else if c.is_alphabetic() || c == '_' {
            let end = rest
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let prev_dot = i > 0 && bytes[i - 1] == b'.';
            let col = if KEYWORDS.contains(&word) {
                syntax::keyword()
            } else if !prev_dot && se_script::API_MODULES.iter().any(|(m, _)| *m == word) {
                syntax::api()
            } else {
                syntax::text()
            };
            (end, col)
        } else {
            (c.len_utf8(), syntax::text())
        };
        // Découpe par ligne pour le soulignement de la ligne en erreur.
        let piece = &text[i..i + len];
        for part in piece.split_inclusive('\n') {
            push(&mut job, part, col, line);
            if part.ends_with('\n') {
                line += 1;
            }
        }
        i += len;
    }
    job
}

fn line_col(text: &str, char_index: usize) -> (u32, u32) {
    let mut line = 1;
    let mut col = 1;
    for ch in text.chars().take(char_index) {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

impl CodePanel {
    /// Le script ouvert a des modifications non enregistrées.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.open.is_some() && self.buffer != self.saved
    }

    /// Fichier du script ouvert, s'il a des changements pas encore enregistrés.
    #[must_use]
    pub fn unsaved_file(&self, state: &EditorState) -> Option<std::path::PathBuf> {
        let rel = self.open.as_deref().filter(|_| self.is_dirty())?;
        Some(script_path(state, rel))
    }

    /// Le script ouvert vient d'être rangé ailleurs : l'onglet le suit.
    fn follow_move(&mut self, state: &EditorState) {
        let Some(open) = self.open.as_deref().map(|rel| script_path(state, rel)) else {
            return;
        };
        let Some(now) = self.trail.follow(&state.assets_root, &open) else {
            return;
        };
        let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
        self.open = match now.strip_prefix(scripts_root(state)) {
            Ok(rel) => Some(text(rel)),
            Err(_) => now
                .strip_prefix(&state.assets_root)
                .ok()
                .map(|rel| format!("../{}", text(rel))),
        };
    }

    /// Enregistre le script ouvert (annulable, comme tout changement).
    pub(super) fn save(&mut self, state: &mut EditorState) {
        self.follow_move(state);
        let Some(rel) = self.open.clone() else {
            return;
        };
        let command = Command::WriteFile {
            path: script_path(state, &rel).display().to_string(),
            contents: Some(self.buffer.clone().into_bytes()),
        };
        if state.execute(command).is_some() {
            self.saved.clone_from(&self.buffer);
            state.say(Severity::Info, format!("code : « {rel} » enregistré"));
        }
    }

    /// Enregistre le script ouvert s'il a changé, avant de jouer ou d'exporter : le jeu lit
    /// les scripts sur le disque. Un fichier modifié entre-temps ailleurs (par une IA, un
    /// autre éditeur) n'est pas écrasé : un message le dit et rien n'est écrit.
    pub fn save_if_dirty(&mut self, state: &mut EditorState) {
        if !self.is_dirty() {
            return;
        }
        self.follow_move(state);
        let rel = self.open.clone().unwrap_or_default();
        match std::fs::read_to_string(script_path(state, &rel)) {
            Ok(disk) if disk != self.saved => state.say(
                Severity::Warn,
                format!(
                    "code : « {rel} » a aussi changé en dehors de l'onglet Code ; tes \
                     modifications ne sont pas utilisées. « Enregistrer le script » garde les \
                     tiennes"
                ),
            ),
            _ => self.save(state),
        }
    }

    /// Relit le script ouvert s'il a changé sur le disque (écrit par une IA, annulé par
    /// Ctrl+Z…) et que l'onglet n'a rien à enregistrer.
    fn follow_disk(&mut self, state: &EditorState) {
        self.follow_move(state);
        let Some(rel) = self.open.as_deref().filter(|_| !self.is_dirty()) else {
            return;
        };
        if let Ok(text) = std::fs::read_to_string(script_path(state, rel))
            && text != self.saved
        {
            self.buffer.clone_from(&text);
            self.saved = text;
            self.checked = None;
            self.completions.clear();
        }
    }
}

impl Viewer<'_> {
    fn code_files(&mut self) -> Vec<String> {
        let p = &mut self.ui_state.code;
        if p.scanned.is_none_or(|t| t.elapsed().as_secs() >= 2) {
            let root = scripts_root(self.state);
            let mut files = Vec::new();
            scan(&root, &root, &mut files);
            files.sort();
            // Scripts des ressources (règles d'un jeu en ligne), après ceux du projet.
            let assets = self.state.assets_root.clone();
            let mut resources = Vec::new();
            scan(&assets.join("resources"), &assets, &mut resources);
            resources.sort();
            files.extend(resources.into_iter().map(|f| format!("../{f}")));
            self.ui_state.code.files = files;
            self.ui_state.code.follow_disk(self.state);
            self.ui_state.code.scanned = Some(std::time::Instant::now());
        }
        self.ui_state.code.files.clone()
    }

    /// Montre un script dans l'onglet Code, sauf si le script ouvert n'est pas enregistré.
    pub(super) fn code_show(&mut self, rel: &str) {
        self.ui_state.code.scanned = None;
        if self.ui_state.code.is_dirty() && self.ui_state.code.open.as_deref() != Some(rel) {
            self.state.say(
                Severity::Warn,
                format!("« {rel} » non ouvert : enregistre d'abord le script de l'onglet Code"),
            );
        } else if !self.ui_state.code.is_dirty() {
            self.code_open(rel);
        }
        self.ui_state.pending_focus = Some(Tab::Code);
    }

    /// Ouvre un script dans le panneau Code.
    pub(super) fn code_open(&mut self, rel: &str) {
        let path = script_path(self.state, rel);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let p = &mut self.ui_state.code;
                p.open = Some(rel.to_owned());
                p.buffer.clone_from(&text);
                p.saved = text;
                p.checked = None;
                p.completions.clear();
                p.marked_lines.clear();
            }
            Err(e) => self
                .state
                .say(Severity::Error, format!("code : « {rel} » illisible : {e}")),
        }
    }

    pub(super) fn code_save(&mut self) {
        self.ui_state.code.save(self.state);
    }

    /// Clic dans la gouttière : pose ou retire un point d'arrêt du débogueur Luau
    /// (mêmes appels que les outils MCP `debug_set_breakpoint` / `debug_clear_breakpoint`).
    pub(super) fn gutter_click(&mut self, line: u32) {
        let Some(rel) = self.ui_state.code.open.clone() else {
            return;
        };
        let Some(mut host) = self
            .state
            .engine
            .world
            .get_non_send_mut::<se_script::ScriptHost>()
        else {
            return;
        };
        let result = if self.ui_state.code.marked_lines.contains(&line) {
            host.clear_breakpoint(&rel, line);
            Ok(format!("débogueur : point d'arrêt retiré ({rel}:{line})"))
        } else {
            host.set_breakpoint(&rel, line)
                .map(|l| format!("débogueur : point d'arrêt posé ({rel}:{l})"))
                .map_err(|e| e.to_string())
        };
        match result {
            Ok(msg) => self.state.say(Severity::Info, msg),
            Err(e) => self.state.say(Severity::Warn, format!("débogueur : {e}")),
        }
        self.debug_refresh();
    }

    /// Relit les points d'arrêt et l'arrêt en cours du fichier ouvert depuis l'hôte Luau
    /// (seule source de vérité : l'IA peut les changer par MCP).
    fn debug_refresh(&mut self) {
        let open = self.ui_state.code.open.clone();
        let host = self
            .state
            .engine
            .world
            .get_non_send::<se_script::ScriptHost>();
        let p = &mut self.ui_state.code;
        p.marked_lines.clear();
        p.paused = None;
        if let Some(host) = host {
            if let Some(open) = &open {
                p.marked_lines.extend(
                    host.breakpoints()
                        .into_iter()
                        .filter(|(f, _)| f == open)
                        .map(|(_, l)| l),
                );
            }
            p.paused = host.paused().cloned();
        }
    }

    /// Barre du débogueur : où le script est arrêté, Continuer / Pas à pas.
    fn debug_bar(&mut self, ui: &mut Ui) {
        let Some(pause) = self.ui_state.code.paused.clone() else {
            return;
        };
        let mut action = None;
        egui::Frame::NONE
            .fill(color::selection())
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let why = if pause.reason == "step" {
                        "pas à pas"
                    } else {
                        "point d'arrêt"
                    };
                    ui.label(
                        RichText::new(format!("⏸ {}:{} ({why})", pause.file, pause.line))
                            .color(color::warn()),
                    );
                    if let Some(id) = pause.entity {
                        ui.label(RichText::new(format!("entité #{id}")).color(color::muted()));
                    }
                    if ui.button("Continuer").clicked() {
                        action = Some(false);
                    }
                    if ui.button("Pas à pas").clicked() {
                        action = Some(true);
                    }
                    if pause.file != self.ui_state.code.open.clone().unwrap_or_default()
                        && ui.button("Ouvrir le script arrêté").clicked()
                    {
                        action = None;
                        self.code_open(&pause.file);
                    }
                });
                let stack: Vec<String> = pause
                    .stack
                    .iter()
                    .map(|f| {
                        let name = if f.function.is_empty() {
                            "?"
                        } else {
                            f.function.as_str()
                        };
                        format!("{name} ({}:{})", f.source, f.line)
                    })
                    .collect();
                ui.label(
                    RichText::new(format!("pile : {}", stack.join(" ← ")))
                        .color(color::muted())
                        .small(),
                );
            });
        if let Some(step) = action
            && let Some(mut host) = self
                .state
                .engine
                .world
                .get_non_send_mut::<se_script::ScriptHost>()
        {
            if step {
                host.debug_step();
            } else {
                host.debug_continue();
            }
        }
    }

    fn code_run_tests(&mut self) {
        let root = scripts_root(self.state);
        match run_tests(&root, &self.state.engine.registry, None, None) {
            Ok(report) => {
                self.state
                    .say(Severity::Info, format!("tests Luau : {}", report.summary()));
                self.ui_state.code.tests = Some(report);
            }
            Err(e) => self.state.say(Severity::Error, format!("tests Luau : {e}")),
        }
    }

    fn code_new(&mut self) {
        let mut name = self.ui_state.code.new_name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        if !name.ends_with(".luau") {
            name.push_str(".luau");
        }
        let path = scripts_root(self.state).join(&name);
        if path.exists() {
            self.state
                .say(Severity::Warn, format!("code : « {name} » existe déjà"));
            self.code_open(&name);
            return;
        }
        let text = "--!strict\n\nfunction on_tick(self: number, dt: number)\n\nend\n";
        let command = Command::WriteFile {
            path: path.display().to_string(),
            contents: Some(text.as_bytes().to_vec()),
        };
        if self.state.execute(command).is_some() {
            self.ui_state.code.new_name.clear();
            self.ui_state.code.scanned = None;
            self.code_open(&name);
        }
    }

    fn insert_completion(&mut self, item: &Completion, id: egui::Id, ui: &Ui) {
        let p = &mut self.ui_state.code;
        let chars: Vec<char> = p.buffer.chars().collect();
        let cursor = p.cursor.min(chars.len());
        let mut start = cursor;
        while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
            start -= 1;
        }
        let mut out: String = chars[..start].iter().collect();
        out.push_str(&item.insert);
        out.extend(chars[cursor..].iter());
        p.buffer = out;
        let new_cursor = start + item.insert.chars().count();
        p.cursor = new_cursor;
        p.completions.clear();
        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
            st.cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(new_cursor))));
            st.store(ui.ctx(), id);
        }
    }

    pub(super) fn code_ui(&mut self, ui: &mut Ui) {
        self.debug_refresh();
        let files = self.code_files();
        ui.horizontal(|ui| {
            let label = self
                .ui_state
                .code
                .open
                .clone()
                .unwrap_or_else(|| "Ouvrir un script…".to_owned());
            let mut pick = None;
            egui::ComboBox::from_id_salt("code_file")
                .selected_text(label)
                .width(220.0)
                .show_ui(ui, |ui| {
                    for f in &files {
                        if ui.selectable_label(false, f).clicked() {
                            pick = Some(f.clone());
                        }
                    }
                });
            if let Some(f) = pick {
                self.code_open(&f);
            }
            let dirty = self.ui_state.code.buffer != self.ui_state.code.saved;
            if ui
                .add_enabled(dirty, egui::Button::new("Enregistrer le script"))
                .on_hover_text("Ctrl+S — annulable (Ctrl+Z)")
                .clicked()
            {
                self.code_save();
            }
            if ui.button("Lancer les tests").clicked() {
                self.code_run_tests();
            }
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.ui_state.code.new_name)
                    .hint_text("nouveau.luau")
                    .desired_width(110.0),
            );
            if ui.button("Nouveau script").clicked() {
                self.code_new();
            }
        });

        if self.ui_state.code.open.is_none() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Aucun script ouvert. Choisissez un .luau ci-dessus.\nL'IA écrit et vérifie le code par MCP (write_script, check_script, complete_script, run_script_tests).").color(color::muted()));
            });
            return;
        }

        // Vérification de syntaxe en direct.
        if self.ui_state.code.checked.as_deref() != Some(self.ui_state.code.buffer.as_str()) {
            let name = self.ui_state.code.open.clone().unwrap_or_default();
            let buffer = self.ui_state.code.buffer.clone();
            self.ui_state.code.error = check_source(&name, &buffer).ok().flatten();
            self.ui_state.code.checked = Some(buffer);
        }

        let editor_id = egui::Id::unique("code_editor");
        // Touches de la liste d'auto-complétion, avant le champ de texte.
        let mut accept = None;
        if !self.ui_state.code.completions.is_empty() {
            let n = self.ui_state.code.completions.len();
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                    self.ui_state.code.completion_index =
                        (self.ui_state.code.completion_index + 1) % n;
                }
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                    self.ui_state.code.completion_index =
                        (self.ui_state.code.completion_index + n - 1) % n;
                }
                if i.consume_key(egui::Modifiers::NONE, Key::Enter)
                    || i.consume_key(egui::Modifiers::NONE, Key::Tab)
                {
                    accept = Some(self.ui_state.code.completion_index.min(n - 1));
                }
                if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                    self.ui_state.code.completions.clear();
                }
            });
        }
        if let Some(i) = accept {
            let item = self.ui_state.code.completions[i].clone();
            self.insert_completion(&item, editor_id, ui);
        }
        let (save, ask_completion) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::COMMAND, Key::S),
                i.consume_key(egui::Modifiers::CTRL, Key::Space),
            )
        });
        if save {
            self.code_save();
        }

        let font = FontId::monospace(13.0);
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let error_line = self.ui_state.code.error.as_ref().and_then(|e| e.line);
        let line_count = self.ui_state.code.buffer.lines().count().max(1) + 1;
        self.debug_bar(ui);
        let bottom = if self.ui_state.code.tests.is_some() || self.ui_state.code.error.is_some() {
            110.0
        } else {
            24.0
        };
        let mut clicked_line = None;
        let mut output = None;
        // Une ligne longue défile au lieu de passer à la suivante : les numéros restent en face.
        let width = (ui.available_width() - 50.0).max(100.0);
        egui::ScrollArea::both()
            .id_salt("code_scroll")
            .auto_shrink([false, true])
            .max_height((ui.available_height() - bottom).max(80.0))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    // Gouttière : numéros de ligne, clic = marque.
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(2.0);
                        for line in 1..=line_count as u32 {
                            let marked = self.ui_state.code.marked_lines.contains(&line);
                            let here = self.ui_state.code.paused.as_ref().is_some_and(|p| {
                                p.line == line
                                    && self.ui_state.code.open.as_deref() == Some(p.file.as_str())
                            });
                            let text = if here {
                                RichText::new(format!("▶ {line:>3}")).color(color::warn())
                            } else if marked {
                                RichText::new(format!("● {line:>3}")).color(color::accent())
                            } else if error_line == Some(line) {
                                RichText::new(format!("  {line:>3}")).color(color::error())
                            } else {
                                RichText::new(format!("  {line:>3}")).color(color::muted())
                            };
                            let r = ui.add(
                                egui::Label::new(text.font(font.clone()))
                                    .sense(egui::Sense::click()),
                            );
                            if r.clicked() {
                                clicked_line = Some(line);
                            }
                            let _ = row_h;
                        }
                    });
                    let font2 = font.clone();
                    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                        let mut job = highlight(text.as_str(), &font2, error_line);
                        job.wrap.max_width = f32::INFINITY;
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let out = egui::TextEdit::multiline(&mut self.ui_state.code.buffer)
                        .id(editor_id)
                        .code_editor()
                        .font(font.clone())
                        .desired_width(width)
                        .desired_rows(line_count)
                        .lock_focus(true)
                        .frame(egui::Frame::NONE)
                        .layouter(&mut layouter)
                        .show(ui);
                    output = Some(out);
                });
            });
        if let Some(line) = clicked_line {
            self.gutter_click(line);
        }
        if let Some(out) = output {
            if let Some(range) = out.cursor_range {
                self.ui_state.code.cursor = range.primary.index.into();
            }
            let typed_dot = out.response.changed()
                && self
                    .ui_state
                    .code
                    .buffer
                    .chars()
                    .nth(self.ui_state.code.cursor.saturating_sub(1))
                    == Some('.');
            if out.response.changed() && !typed_dot {
                self.ui_state.code.completions.clear();
            }
            if ask_completion || typed_dot {
                let (line, col) = line_col(&self.ui_state.code.buffer, self.ui_state.code.cursor);
                let comps: Vec<String> = self
                    .state
                    .engine
                    .registry
                    .names()
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                let mut items = complete(
                    &self.ui_state.code.buffer,
                    line,
                    col,
                    &comps,
                    &se_script::api_functions(&self.state.engine.world),
                );
                items.truncate(12);
                self.ui_state.code.completions = items;
                self.ui_state.code.completion_index = 0;
            }
            if !self.ui_state.code.completions.is_empty() {
                let pos = out
                    .cursor_range
                    .map(|r| out.galley.pos_from_cursor(r.primary))
                    .map_or(out.response.rect.left_top(), |r| {
                        out.galley_pos + r.left_bottom().to_vec2()
                    });
                let mut pick = None;
                egui::Area::new(egui::Id::unique("code_completion"))
                    .fixed_pos(pos)
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        theme::panel_frame().show(ui, |ui| {
                            ui.set_max_width(420.0);
                            for (i, item) in self.ui_state.code.completions.iter().enumerate() {
                                let sel = i == self.ui_state.code.completion_index;
                                let short = item.detail.split(" — ").next().unwrap_or("");
                                let r = ui
                                    .selectable_label(
                                        sel,
                                        RichText::new(format!("{:<14} {short}", item.label))
                                            .font(FontId::monospace(12.0)),
                                    )
                                    .on_hover_text(&item.detail);
                                if r.clicked() {
                                    pick = Some(i);
                                }
                            }
                        });
                    });
                if let Some(i) = pick {
                    let item = self.ui_state.code.completions[i].clone();
                    self.insert_completion(&item, editor_id, ui);
                }
            }
        }

        // Bas : erreur de syntaxe et résultats des tests.
        if let Some(err) = &self.ui_state.code.error {
            ui.colored_label(
                color::error(),
                format!(
                    "Ligne {} : {}",
                    err.line.map_or("?".to_owned(), |l| l.to_string()),
                    err.message
                ),
            );
        } else {
            ui.colored_label(color::ok(), "Syntaxe correcte");
        }
        if let Some(report) = &self.ui_state.code.tests {
            ui.label(
                RichText::new(report.summary()).color(if report.failed == 0 {
                    color::ok()
                } else {
                    color::warn()
                }),
            );
            egui::ScrollArea::vertical()
                .id_salt("code_tests")
                .max_height(70.0)
                .show(ui, |ui| {
                    for case in &report.cases {
                        let (mark, c) = if case.passed {
                            ("[ok]", color::ok())
                        } else {
                            ("[échec]", color::error())
                        };
                        let detail = case.message.as_deref().map_or(String::new(), |m| {
                            format!(
                                " — ligne {} : {m}",
                                case.line.map_or("?".to_owned(), |l| l.to_string())
                            )
                        });
                        ui.colored_label(
                            c,
                            format!("{mark} {} › {}{detail}", case.file, case.name),
                        );
                    }
                });
        }
    }

    fn git_refresh(&mut self) {
        let repo = Repo::open(&self.state.assets_root).map_err(|e| e.to_string());
        let p = &mut self.ui_state.git;
        match repo {
            Ok(repo) => {
                p.status = Some(repo.status().map_err(|e| e.to_string()));
                p.log = repo.log(8).unwrap_or_default();
                p.diff = repo.diff(p.selected.as_deref()).unwrap_or_default();
            }
            Err(e) => {
                p.status = Some(Err(e));
                p.log.clear();
                p.diff.clear();
            }
        }
    }

    fn git_commit(&mut self) {
        let message = self.ui_state.git.message.clone();
        let result = Repo::open(&self.state.assets_root)
            .and_then(|r| r.commit(&message, &[]))
            .map_err(|e| e.to_string());
        match result {
            Ok(c) => {
                self.state.say(
                    Severity::Info,
                    format!("git : commit {} — {}", c.hash, c.subject),
                );
                self.ui_state.git.message.clear();
                self.ui_state.git.selected = None;
            }
            Err(e) => self.state.say(Severity::Error, format!("git : {e}")),
        }
        self.git_refresh();
    }

    pub(super) fn git_ui(&mut self, ui: &mut Ui) {
        if self.ui_state.git.status.is_none() {
            self.git_refresh();
        }
        ui.horizontal(|ui| {
            if ui.button("Actualiser Git").clicked() {
                self.git_refresh();
            }
            if let Some(Ok(st)) = &self.ui_state.git.status {
                theme::pill(ui, &format!("branche {}", st.branch), color::accent());
            }
        });
        let mut select = None;
        match &self.ui_state.git.status {
            Some(Err(e)) => {
                ui.colored_label(color::warn(), e);
                return;
            }
            Some(Ok(st)) => {
                theme::section(ui, &format!("Changements ({})", st.files.len()));
                egui::ScrollArea::vertical()
                    .id_salt("git_files")
                    .max_height(120.0)
                    .show(ui, |ui| {
                        if st.files.is_empty() {
                            ui.label(RichText::new("Rien à valider").color(color::muted()));
                        }
                        for f in &st.files {
                            let sel =
                                self.ui_state.git.selected.as_deref() == Some(f.path.as_str());
                            let c = match f.state {
                                se_vcs::FileState::Untracked | se_vcs::FileState::Added => {
                                    color::ok()
                                }
                                se_vcs::FileState::Deleted | se_vcs::FileState::Conflict => {
                                    color::error()
                                }
                                _ => color::warn(),
                            };
                            let text = RichText::new(format!("{:<10} {}", f.state.label(), f.path))
                                .font(FontId::monospace(12.0))
                                .color(c);
                            if ui.selectable_label(sel, text).clicked() {
                                select = Some(if sel { None } else { Some(f.path.clone()) });
                            }
                        }
                    });
            }
            None => {}
        }
        if let Some(s) = select {
            self.ui_state.git.selected = s;
            self.git_refresh();
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.ui_state.git.message)
                    .hint_text("Message du commit")
                    .desired_width(ui.available_width() - 80.0),
            );
            let can = !self.ui_state.git.message.trim().is_empty();
            if ui
                .add_enabled(can, egui::Button::new("Valider le commit"))
                .clicked()
            {
                self.git_commit();
            }
        });
        theme::section(ui, "Diff");
        egui::ScrollArea::vertical()
            .id_salt("git_diff")
            .max_height((ui.available_height() - 90.0).max(60.0))
            .show(ui, |ui| {
                for line in self.ui_state.git.diff.lines().take(2_000) {
                    let c = if line.starts_with('+') && !line.starts_with("+++") {
                        color::ok()
                    } else if line.starts_with('-') && !line.starts_with("---") {
                        color::error()
                    } else if line.starts_with("@@") || line.starts_with("diff") {
                        color::accent()
                    } else {
                        color::muted()
                    };
                    ui.label(RichText::new(line).font(FontId::monospace(12.0)).color(c));
                }
            });
        theme::section(ui, "Historique");
        for c in &self.ui_state.git.log {
            ui.label(
                RichText::new(format!("{}  {}", c.hash, c.subject))
                    .font(FontId::monospace(12.0))
                    .color(color::text()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::super::EditorUi;
    use super::*;
    use crate::state::ObjectKind;

    /// Un script tapé mais pas enregistré est celui que « Jouer », « Enregistrer » et
    /// « Exporter » utilisent ; un fichier changé ailleurs entre-temps n'est jamais écrasé.
    #[test]
    fn playing_uses_the_script_on_screen() {
        let dir = std::env::temp_dir().join(format!("se_code_jouer_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets/scripts")).unwrap();
        let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        let file = script_path(&state, "panier.luau");
        std::fs::write(&file, "-- vieux").unwrap();
        let mut ui = EditorUi::default();
        let edit = |ui: &mut EditorUi, saved: &str, text: &str| {
            ui.code.open = Some("panier.luau".to_owned());
            saved.clone_into(&mut ui.code.saved);
            text.clone_into(&mut ui.code.buffer);
        };
        let disk = || std::fs::read_to_string(&file).unwrap();

        edit(&mut ui, "-- vieux", "-- joué");
        ui.play(&mut state);
        assert_eq!(disk(), "-- joué");
        assert!(!ui.code.is_dirty());
        state.stop();

        // L'export prend aussi la scène telle qu'elle est à l'écran.
        edit(&mut ui, "-- joué", "-- exporté");
        state.create_object(ObjectKind::Square, glam::DVec3::ZERO);
        assert!(state.has_unsaved_changes());
        ui.export(&mut state, |state| {
            assert!(!state.has_unsaved_changes());
            assert!(state.scene_path.as_ref().unwrap().is_file());
        });
        assert_eq!(disk(), "-- exporté");

        // Changé par une IA pendant que l'onglet a des modifications : rien n'est perdu.
        std::fs::write(&file, "-- IA").unwrap();
        edit(&mut ui, "-- exporté", "-- moi");
        ui.play(&mut state);
        assert_eq!(disk(), "-- IA");
        assert_eq!(ui.code.buffer, "-- moi");
        // Sans modification en attente, l'onglet montre le nouveau contenu.
        edit(&mut ui, "-- exporté", "-- exporté");
        ui.code.follow_disk(&state);
        assert_eq!(ui.code.buffer, "-- IA");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
