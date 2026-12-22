//! Phase 57 : palette de commandes (Ctrl+K), raccourcis clavier et outils de transformation.
//!
//! Toute action courante de l'éditeur se lance au clavier : Ctrl+K ouvre la palette, on tape
//! quelques lettres (« enr » → Enregistrer, « hié » → Hiérarchie, le nom d'une entité ou d'un
//! fichier), ↑ / ↓ choisissent, Entrée exécute, Échap ferme. La liste des raccourcis (F1) est
//! générée depuis la même table [`SHORTCUTS`].

use std::path::PathBuf;

use se_command::EntityId;

use crate::panels::Tab;

/// Outil de transformation du viewport (gizmo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GizmoTool {
    /// Sélectionner (et déplacer en glissant le sprite).
    #[default]
    Select,
    /// Déplacer : flèches = 0,1 m (Maj : 1 m), poignées X / Y.
    Move,
    /// Tourner : flèches = 15° (Maj : 1°).
    Rotate,
    /// Mettre à l'échelle : flèches = ±10 % (Maj : ±1 %).
    Scale,
}

impl GizmoTool {
    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Sélection",
            Self::Move => "Déplacer",
            Self::Rotate => "Tourner",
            Self::Scale => "Échelle",
        }
    }

    /// Touche associée.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Select => "Q (AZERTY : A)",
            Self::Move => "W (AZERTY : Z)",
            Self::Rotate => "E",
            Self::Scale => "R",
        }
    }

    /// Tous les outils, dans l'ordre de la barre.
    pub const ALL: [Self; 4] = [Self::Select, Self::Move, Self::Rotate, Self::Scale];
}

/// Ce que fait une entrée de la palette.
#[derive(Debug, Clone, PartialEq)]
pub enum PaletteAction {
    /// Écran d'accueil : nouveau projet, projets récents, exemples.
    Welcome,
    /// Serveur local et fenêtres de jeu.
    PlayMultiplayer,
    /// Nouvelle scène vide.
    NewScene,
    /// Enregistrer la scène.
    Save,
    /// Annuler.
    Undo,
    /// Rétablir.
    Redo,
    /// Supprimer l'entité sélectionnée.
    Delete,
    /// Dupliquer l'entité sélectionnée.
    Duplicate,
    /// Nouvelle entité au centre de la vue.
    NewEntity,
    /// Cadrer la scène.
    Frame,
    /// Cadrer la sélection.
    FrameSelection,
    /// Disposition par défaut.
    ResetLayout,
    /// Afficher un panneau.
    Focus(Tab),
    /// Détacher un panneau dans sa propre fenêtre du système (déplaçable sur un autre écran).
    Detach(Tab),
    /// Ramener un panneau détaché dans la fenêtre principale.
    Attach(Tab),
    /// Détacher le panneau actif (Ctrl+Maj+D), ou le ramener depuis sa fenêtre.
    DetachActive,
    /// Envoyer la fenêtre active sur l'écran suivant (+1) ou précédent (-1).
    MoveScreen(i32),
    /// Lecture.
    Play,
    /// Pause.
    Pause,
    /// Un tick.
    Step,
    /// Arrêt (restaure la scène).
    Stop,
    /// Build de distribution.
    Build,
    /// Paramètres.
    Settings,
    /// Liste des raccourcis.
    Shortcuts,
    /// Outil de transformation.
    Tool(GizmoTool),
    /// Sélectionner une entité.
    Select(EntityId),
    /// Ouvrir un fichier (scène, sprite).
    Open(PathBuf),
}

/// Une entrée de la palette.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteEntry {
    /// Libellé.
    pub label: String,
    /// Groupe (« Fichier », « Entité », « Asset »…).
    pub group: &'static str,
    /// Raccourci affiché.
    pub shortcut: &'static str,
    /// Action.
    pub action: PaletteAction,
}

/// Raccourcis de l'éditeur : (touches, action, groupe). Source de la fenêtre F1 et de la palette.
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("Ctrl+K", "Palette de commandes", "Général"),
    ("Ctrl+P", "Aller à un fichier ou une entité", "Général"),
    ("F1", "Liste des raccourcis", "Général"),
    ("Ctrl+,", "Paramètres", "Général"),
    ("Ctrl+N", "Nouvelle scène…", "Fichier"),
    ("Ctrl+S", "Enregistrer", "Fichier"),
    ("Ctrl+B", "Build", "Fichier"),
    ("Ctrl+Z", "Annuler", "Édition"),
    ("Ctrl+Y", "Rétablir", "Édition"),
    ("Ctrl+D", "Dupliquer l'entité", "Édition"),
    ("Suppr", "Supprimer l'entité", "Édition"),
    ("Inser", "Nouvelle entité", "Édition"),
    ("Échap", "Désélectionner", "Édition"),
    (
        "Page suiv. / Page préc.",
        "Entité suivante / précédente",
        "Édition",
    ),
    ("Q (AZERTY : A)", "Outil Sélection", "Viewport"),
    ("W (AZERTY : Z)", "Outil Déplacer", "Viewport"),
    ("E", "Outil Tourner", "Viewport"),
    ("R", "Outil Échelle", "Viewport"),
    (
        "Flèches",
        "Déplacer / tourner / redimensionner (Maj : fin)",
        "Viewport",
    ),
    ("F", "Cadrer la scène", "Viewport"),
    ("Maj+F", "Cadrer la sélection", "Viewport"),
    ("F5", "Play", "Lecture"),
    ("F6", "Pause", "Lecture"),
    ("F7", "Step (un tick)", "Lecture"),
    ("Maj+F5", "Stop", "Lecture"),
    ("Ctrl+1 … Ctrl+8", "Afficher un panneau", "Fenêtre"),
    (
        "Ctrl+Maj+D",
        "Détacher le panneau actif dans sa fenêtre (ou le ramener)",
        "Fenêtre",
    ),
    (
        "Ctrl+Maj+→ / ←",
        "Envoyer la fenêtre sur l'écran suivant / précédent",
        "Fenêtre",
    ),
];

/// Panneaux dans l'ordre de Ctrl+1 … Ctrl+8.
pub const TABS: [Tab; 8] = [
    Tab::Viewport,
    Tab::Hierarchy,
    Tab::Inspector,
    Tab::Console,
    Tab::Journal,
    Tab::Assets,
    Tab::PixelArt,
    Tab::UiEditor,
];

/// Autres panneaux, sans raccourci (ouvrables depuis la palette).
pub const EXTRA_TABS: [Tab; 9] = [
    Tab::Cinematic,
    Tab::Reflection,
    Tab::Particles,
    Tab::Layers,
    Tab::Brains,
    Tab::Semis,
    Tab::Pantin,
    Tab::Mods,
    Tab::Workshop,
];

fn shortcut_of(label: &str) -> &'static str {
    SHORTCUTS
        .iter()
        .find(|(_, l, _)| *l == label)
        .map_or("", |(k, _, _)| k)
}

fn entry(label: &str, group: &'static str, action: PaletteAction) -> PaletteEntry {
    PaletteEntry {
        label: label.to_owned(),
        group,
        shortcut: shortcut_of(label),
        action,
    }
}

/// Commandes fixes de l'éditeur.
#[must_use]
pub fn base_entries() -> Vec<PaletteEntry> {
    use PaletteAction as A;
    let mut v = vec![
        entry("Nouveau projet ou ouvrir…", "Fichier", A::Welcome),
        entry("Jouer à plusieurs", "Lecture", A::PlayMultiplayer),
        entry("Nouvelle scène…", "Fichier", A::NewScene),
        entry("Enregistrer", "Fichier", A::Save),
        entry("Build", "Fichier", A::Build),
        entry("Annuler", "Édition", A::Undo),
        entry("Rétablir", "Édition", A::Redo),
        entry("Dupliquer l'entité", "Édition", A::Duplicate),
        entry("Supprimer l'entité", "Édition", A::Delete),
        entry("Nouvelle entité", "Édition", A::NewEntity),
        entry("Cadrer la scène", "Viewport", A::Frame),
        entry("Cadrer la sélection", "Viewport", A::FrameSelection),
        entry("Play", "Lecture", A::Play),
        entry("Pause", "Lecture", A::Pause),
        entry("Step (un tick)", "Lecture", A::Step),
        entry("Stop", "Lecture", A::Stop),
        entry("Paramètres", "Général", A::Settings),
        entry("Liste des raccourcis", "Général", A::Shortcuts),
        entry("Réinitialiser la disposition", "Fenêtre", A::ResetLayout),
        entry("Détacher le panneau actif", "Fenêtre", A::DetachActive),
        entry("Écran suivant", "Fenêtre", A::MoveScreen(1)),
        entry("Écran précédent", "Fenêtre", A::MoveScreen(-1)),
    ];
    for e in &mut v {
        match e.action {
            A::DetachActive => e.shortcut = "Ctrl+Maj+D",
            A::MoveScreen(1) => e.shortcut = "Ctrl+Maj+→",
            A::MoveScreen(-1) => e.shortcut = "Ctrl+Maj+←",
            _ => {}
        }
    }
    for tool in GizmoTool::ALL {
        let mut e = entry(
            &format!("Outil {}", tool.label()),
            "Viewport",
            A::Tool(tool),
        );
        e.shortcut = tool.key();
        v.push(e);
    }
    for (i, tab) in TABS.iter().enumerate() {
        let mut e = entry(
            &format!("Afficher : {}", tab.title()),
            "Fenêtre",
            A::Focus(*tab),
        );
        e.shortcut = [
            "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8",
        ][i];
        v.push(e);
        v.push(entry(
            &format!("Détacher : {}", tab.title()),
            "Fenêtre",
            A::Detach(*tab),
        ));
    }
    for tab in EXTRA_TABS {
        v.push(entry(
            &format!("Afficher : {}", tab.title()),
            "Fenêtre",
            A::Focus(tab),
        ));
        v.push(entry(
            &format!("Détacher : {}", tab.title()),
            "Fenêtre",
            A::Detach(tab),
        ));
    }
    v
}

/// Score d'une recherche floue : toutes les lettres de `query` dans l'ordre (sans accents ni
/// casse), bonus pour les débuts de mot et les lettres consécutives. `None` si absent.
#[must_use]
pub fn fuzzy_score(query: &str, label: &str) -> Option<i32> {
    let q: Vec<char> = fold(query).chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let l: Vec<char> = fold(label).chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut prev: Option<usize> = None;
    for (i, c) in l.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            score += 1;
            if i == 0 || !l[i - 1].is_alphanumeric() {
                score += 8;
            }
            if prev.is_some_and(|p| p + 1 == i) {
                score += 5;
            }
            prev = Some(i);
            qi += 1;
        }
    }
    (qi == q.len()).then(|| score - (l.len() as i32) / 8)
}

fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Entrées triées par pertinence pour une recherche.
#[must_use]
pub fn filter<'a>(entries: &'a [PaletteEntry], query: &str) -> Vec<&'a PaletteEntry> {
    let mut scored: Vec<(i32, usize, &PaletteEntry)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let haystack = format!("{} {}", e.label, e.group);
            fuzzy_score(query, &e.label)
                .or_else(|| fuzzy_score(query, &haystack).map(|s| s - 20))
                .map(|s| (s, i, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, e)| e).collect()
}

/// État de la palette.
#[derive(Debug, Default)]
pub struct CommandPalette {
    /// Ouverte.
    pub open: bool,
    /// Texte tapé.
    pub query: String,
    /// Ligne choisie.
    pub selected: usize,
    focus_pending: bool,
}

impl CommandPalette {
    /// Ouvre la palette (avec un texte de départ).
    pub fn open_with(&mut self, query: &str) {
        self.open = true;
        self.query = query.to_owned();
        self.selected = 0;
        self.focus_pending = true;
    }

    /// Dessine la palette ; renvoie l'action choisie.
    pub fn show(&mut self, ctx: &egui::Context, entries: &[PaletteEntry]) -> Option<PaletteAction> {
        use crate::theme::color;
        if !self.open {
            return None;
        }
        let matches = filter(entries, &self.query);
        let (up, down, enter, escape) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            self.open = false;
            return None;
        }
        if down {
            self.selected = (self.selected + 1).min(matches.len().saturating_sub(1));
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        self.selected = self.selected.min(matches.len().saturating_sub(1));
        let mut chosen = None;
        if enter && let Some(e) = matches.get(self.selected) {
            chosen = Some(e.action.clone());
        }
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("command_palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - 300.0, screen.top() + 90.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(color::PANEL)
                    .stroke(egui::Stroke::new(1.0, color::BORDER))
                    .corner_radius(egui::CornerRadius::same(crate::theme::PANEL_RADIUS))
                    .inner_margin(egui::Margin::same(10))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(120),
                    })
                    .show(ui, |ui| {
                        ui.set_width(600.0);
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut self.query)
                                .hint_text("Commande, panneau, entité ou fichier…")
                                .desired_width(f32::INFINITY)
                                .font(egui::TextStyle::Heading),
                        );
                        if std::mem::take(&mut self.focus_pending) {
                            edit.request_focus();
                        }
                        if edit.changed() {
                            self.selected = 0;
                        }
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .max_height(360.0)
                            .show(ui, |ui| {
                                for (i, e) in matches.iter().enumerate().take(60) {
                                    let selected = i == self.selected;
                                    let r = ui.add(
                                        egui::Button::selectable(
                                            selected,
                                            egui::RichText::new(&e.label),
                                        )
                                        .right_text(
                                            egui::RichText::new(if e.shortcut.is_empty() {
                                                e.group.to_owned()
                                            } else {
                                                format!("{}  ·  {}", e.group, e.shortcut)
                                            })
                                            .color(color::MUTED)
                                            .small(),
                                        )
                                        .min_size(egui::vec2(ui.available_width(), 26.0)),
                                    );
                                    if selected {
                                        r.scroll_to_me(None);
                                    }
                                    if r.clicked() {
                                        chosen = Some(e.action.clone());
                                    }
                                }
                                if matches.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Aucun résultat").color(color::MUTED),
                                    );
                                }
                            });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("↑ ↓ choisir · Entrée exécuter · Échap fermer")
                                .color(color::MUTED)
                                .small(),
                        );
                    });
            });
        if chosen.is_some() {
            self.open = false;
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_finds_commands_without_accents() {
        let entries = base_entries();
        let first = |q: &str| filter(&entries, q).first().map(|e| e.label.clone());
        assert_eq!(first("enr").as_deref(), Some("Enregistrer"));
        assert_eq!(first("hierar").as_deref(), Some("Afficher : Hiérarchie"));
        assert_eq!(first("step").as_deref(), Some("Step (un tick)"));
        assert_eq!(first("deplacer").as_deref(), Some("Outil Déplacer"));
        assert!(fuzzy_score("xyz", "Enregistrer").is_none());
    }

    #[test]
    fn every_base_command_has_a_shortcut_or_is_reachable() {
        let entries = base_entries();
        for (keys, label, _) in SHORTCUTS {
            assert!(!keys.is_empty(), "{label}");
        }
        assert!(entries.iter().filter(|e| !e.shortcut.is_empty()).count() >= 20);
    }
}
