//! Phase 57 : palette de commandes (Ctrl+K), raccourcis clavier et outils de transformation.
//!
//! Toute action courante de l'éditeur se lance au clavier : Ctrl+K ouvre la palette, on tape
//! quelques lettres (« enr » → Enregistrer, « hié » → Hiérarchie, le nom d'une entité ou d'un
//! fichier), ↑ / ↓ choisissent, Entrée exécute, Échap ferme. La liste des raccourcis (F1) est
//! générée depuis la même table [`SHORTCUTS`].

use std::borrow::Cow;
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
    /// Prépare la partie en ligne d'un jeu solo.
    MakeMultiplayer,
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
    /// Sélectionner tous les objets.
    SelectAll,
    /// Réunir la sélection sous un même parent.
    Group,
    /// Défaire le groupe sélectionné.
    Ungroup,
    /// Faire descendre la sélection sur ce qui est dessous.
    DropDown,
    /// Nouvelle entité au centre de la vue.
    NewEntity,
    /// Cadrer la scène.
    Frame,
    /// Cadrer la sélection.
    FrameSelection,
    /// Disposition par défaut.
    ResetLayout,
    /// L'IA joue au jeu et liste ses défauts (phase 217).
    TestGame,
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
    /// Rapports de plantage et statistiques d'usage : choix et aperçu.
    Reports,
    /// Formes de collision par-dessus les modèles.
    Collisions,
    /// Zones de la simulation à détail variable dans la vue.
    DetailZones,
    /// Précalcule la lumière du décor fixe, ou arrête le calcul.
    LightBake,
    /// Luxmètre : un clic dans la vue 3D mesure la lumière.
    LightMeter,
    /// Montre ce que le moteur dessine, vu d'ailleurs.
    SortView,
    /// Qualité de l'image de la scène et de l'essai.
    Quality,
    /// Capture d'écran, avec les réglages choisis.
    Shot,
    /// Réglages des captures d'écran.
    ShotSettings,
    /// Charge portée par chaque roue des voitures.
    WheelLoads,
    /// Panneau « Apprendre ».
    Learn,
    /// Article d'aide.
    Help(&'static str),
    /// Parcours guidé.
    Guide(&'static str),
    /// Assistant « Brancher une IA ».
    AiAssistant,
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
    pub shortcut: Cow<'static, str>,
    /// Action.
    pub action: PaletteAction,
}

/// Nom de la capture d'écran, dont le raccourci se choisit : la liste donne celui d'origine.
pub const SHOT: &str = "Capture d'écran";

/// Raccourcis de l'éditeur : (touches, action, groupe). Source de la fenêtre F1 et de la palette.
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("Ctrl+K", "Palette de commandes", "Général"),
    ("Ctrl+P", "Aller à un fichier ou un objet", "Général"),
    ("F1", "Liste des raccourcis", "Général"),
    ("Ctrl+,", "Paramètres", "Général"),
    ("Ctrl+N", "Nouvelle scène…", "Fichier"),
    ("Ctrl+S", "Enregistrer", "Fichier"),
    ("Ctrl+B", "Exporter le jeu", "Fichier"),
    ("Ctrl+Z", "Annuler", "Édition"),
    ("Ctrl+Y", "Rétablir", "Édition"),
    ("Ctrl+D", "Dupliquer l'objet", "Édition"),
    ("Suppr", "Supprimer l'objet", "Édition"),
    ("Inser", "Nouvel objet", "Édition"),
    ("Ctrl+A", "Tout sélectionner", "Édition"),
    (
        "Ctrl ou Maj + clic",
        "Ajouter à la sélection, ou en retirer",
        "Édition",
    ),
    ("Ctrl+G", "Grouper la sélection", "Édition"),
    ("Ctrl+Maj+G", "Dégrouper", "Édition"),
    ("Fin", "Poser sur ce qui est dessous", "Édition"),
    ("Échap", "Désélectionner", "Édition"),
    (
        "Page suiv. / Page préc.",
        "Objet suivant / précédent",
        "Édition",
    ),
    ("Q (AZERTY : A)", "Outil Sélection", "Scène"),
    ("F9", "Montrer les collisions", "Scène"),
    ("F4", "Montrer la charge des roues", "Scène"),
    ("F12", SHOT, "Scène"),
    ("W (AZERTY : Z)", "Outil Déplacer", "Scène"),
    ("E", "Outil Tourner", "Scène"),
    ("R", "Outil Échelle", "Scène"),
    (
        "Flèches",
        "Déplacer / tourner / redimensionner (Maj : fin)",
        "Scène",
    ),
    ("Alt + glisser", "Poser une copie", "Scène"),
    (
        "Ctrl + glisser",
        "Déplacer sans l'aimant (ou avec)",
        "Scène",
    ),
    (
        "R (asset tenu)",
        "Tourner l'asset d'un quart de tour",
        "Scène",
    ),
    ("Clic droit + ZQSD", "Se promener dans la vue 3D", "Scène"),
    (
        "Espace + glisser",
        "Faire glisser la vue (ou clic milieu)",
        "Scène",
    ),
    (
        "Flèches (rien de choisi)",
        "Avancer, reculer, aller de côté",
        "Scène",
    ),
    ("F (ou double-clic)", "Aller à l'objet choisi", "Scène"),
    ("Maj+F", "Cadrer la scène", "Scène"),
    ("F5", "Jouer", "Lecture"),
    ("F6", "Pause", "Lecture"),
    ("F7", "Avancer d'un pas", "Lecture"),
    ("Maj+F5", "Arrêter", "Lecture"),
    ("F11", "Plein écran (fenêtre du jeu)", "Lecture"),
    (
        "Maj+² (à gauche du 1)",
        "Reprendre la souris au jeu, ou la lui rendre",
        "Lecture",
    ),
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
pub const EXTRA_TABS: [Tab; 15] = [
    Tab::Cinematic,
    Tab::Reflection,
    Tab::Particles,
    Tab::Layers,
    Tab::Brains,
    Tab::Semis,
    Tab::Patine,
    Tab::Trees,
    Tab::Pantin,
    Tab::Mods,
    Tab::Workshop,
    Tab::Creatures,
    Tab::Loading,
    Tab::PhotoObject,
    Tab::Tester,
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
        shortcut: shortcut_of(label).into(),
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
        entry("Rendre jouable à plusieurs", "Fichier", A::MakeMultiplayer),
        entry("Nouvelle scène…", "Fichier", A::NewScene),
        entry("Enregistrer", "Fichier", A::Save),
        entry("Tester mon jeu", "Fichier", A::TestGame),
        entry("Exporter le jeu", "Fichier", A::Build),
        entry("Annuler", "Édition", A::Undo),
        entry("Rétablir", "Édition", A::Redo),
        entry("Dupliquer l'objet", "Édition", A::Duplicate),
        entry("Tout sélectionner", "Édition", A::SelectAll),
        entry("Grouper la sélection", "Édition", A::Group),
        entry("Dégrouper", "Édition", A::Ungroup),
        entry("Poser sur ce qui est dessous", "Édition", A::DropDown),
        entry("Supprimer l'objet", "Édition", A::Delete),
        entry("Nouvel objet", "Édition", A::NewEntity),
        entry("Cadrer la scène", "Scène", A::Frame),
        entry("Aller à l'objet choisi", "Scène", A::FrameSelection),
        entry("Montrer les collisions", "Scène", A::Collisions),
        entry("Montrer le détail des simulations", "Scène", A::DetailZones),
        entry("Luxmètre", "Scène", A::LightMeter),
        entry("Précalculer la lumière du décor", "Scène", A::LightBake),
        entry("Montrer ce que le moteur dessine", "Scène", A::SortView),
        entry("Montrer la charge des roues", "Scène", A::WheelLoads),
        entry("Qualité de l'image", "Scène", A::Quality),
        entry(SHOT, "Scène", A::Shot),
        entry("Réglages des captures d'écran", "Scène", A::ShotSettings),
        entry("Rapports et statistiques", "Paramètres", A::Reports),
        entry("Jouer", "Lecture", A::Play),
        entry("Pause", "Lecture", A::Pause),
        entry("Avancer d'un pas", "Lecture", A::Step),
        entry("Arrêter", "Lecture", A::Stop),
        entry("Paramètres", "Général", A::Settings),
        entry("Brancher une IA", "Aide", A::AiAssistant),
        entry("Apprendre et chercher de l'aide", "Aide", A::Learn),
        entry("Liste des raccourcis", "Général", A::Shortcuts),
        entry("Réinitialiser la disposition", "Fenêtre", A::ResetLayout),
        entry("Détacher le panneau actif", "Fenêtre", A::DetachActive),
        entry("Écran suivant", "Fenêtre", A::MoveScreen(1)),
        entry("Écran précédent", "Fenêtre", A::MoveScreen(-1)),
    ];
    for e in &mut v {
        match e.action {
            A::DetachActive => e.shortcut = "Ctrl+Maj+D".into(),
            A::MoveScreen(1) => e.shortcut = "Ctrl+Maj+→".into(),
            A::MoveScreen(-1) => e.shortcut = "Ctrl+Maj+←".into(),
            _ => {}
        }
    }
    for guide in crate::guides::paths::GUIDES {
        let label = format!("Parcours guidé : {}", guide.title);
        v.push(entry(&label, "Aide", A::Guide(guide.id)));
    }
    for article in crate::guides::help::ARTICLES {
        v.push(entry(article.title, "Aide", A::Help(article.id)));
    }
    for tool in GizmoTool::ALL {
        let mut e = entry(&format!("Outil {}", tool.label()), "Scène", A::Tool(tool));
        e.shortcut = tool.key().into();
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
        ][i]
            .into();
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
    score(&query_letters(query), label.chars())
}

/// Lettres cherchées, sans accents, majuscules ni espaces.
fn query_letters(query: &str) -> Vec<char> {
    query
        .chars()
        .flat_map(fold)
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Sans allocation : la palette note jusqu'à 100 000 entités à chaque lettre tapée.
fn score(query: &[char], label: impl Iterator<Item = char>) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let mut score = 0;
    let mut found = 0;
    let mut length = 0;
    // Lettres trouvées d'affilée jusqu'ici, et caractère précédent.
    let mut run = 0;
    let mut previous = ' ';
    for c in label.flat_map(fold) {
        if query.get(found) == Some(&c) {
            score += 1;
            if !previous.is_alphanumeric() {
                score += 8;
            }
            // Un mot entier vaut mieux que ses lettres éparpillées au début d'autres mots.
            if run > 0 {
                score += 5 + run;
            }
            run += 1;
            found += 1;
        } else {
            run = 0;
        }
        previous = c;
        length += 1;
    }
    (found == query.len()).then(|| score - length / 8)
}

fn fold(c: char) -> impl Iterator<Item = char> {
    let plain = match c {
        'à' | 'â' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' => 'i',
        'ô' | 'ö' => 'o',
        'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        other => other,
    };
    plain.to_lowercase()
}

/// Entrées triées par pertinence pour une recherche.
#[must_use]
pub fn filter<'a>(entries: &'a [PaletteEntry], query: &str) -> Vec<&'a PaletteEntry> {
    best(entries, query, usize::MAX)
        .into_iter()
        .filter_map(|i| entries.get(i))
        .collect()
}

/// Rang des `count` meilleures entrées pour `query`.
fn best(entries: &[PaletteEntry], query: &str, count: usize) -> Vec<usize> {
    let letters = query_letters(query);
    let mut scored: Vec<(std::cmp::Reverse<i32>, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let label = e.label.chars();
            score(&letters, label.clone())
                .or_else(|| {
                    let whole = label.chain([' ']).chain(e.group.chars());
                    score(&letters, whole).map(|s| s - 20)
                })
                .map(|s| (std::cmp::Reverse(s), i))
        })
        .collect();
    if count < scored.len() {
        scored.select_nth_unstable(count);
        scored.truncate(count);
    }
    scored.sort_unstable();
    scored.into_iter().map(|(_, i)| i).collect()
}

/// Résultats affichés au plus.
const SHOWN: usize = 60;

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
    just_opened: bool,
    entries: Vec<PaletteEntry>,
    /// Dernière recherche et rang de ses résultats.
    matches: Option<(String, Vec<usize>)>,
}

impl CommandPalette {
    /// Ouvre la palette (avec un texte de départ).
    pub fn open_with(&mut self, query: &str) {
        self.open = true;
        self.query = query.to_owned();
        self.selected = 0;
        self.focus_pending = true;
        self.just_opened = true;
    }

    /// Remplace les entrées cherchées.
    pub fn set_entries(&mut self, entries: Vec<PaletteEntry>) {
        self.entries = entries;
        self.matches = None;
    }

    /// Dessine la palette ; renvoie l'action choisie.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<PaletteAction> {
        use crate::theme::color;
        if !self.open {
            return None;
        }
        if self.matches.as_ref().is_none_or(|(q, _)| *q != self.query) {
            let found = best(&self.entries, &self.query, SHOWN);
            self.matches = Some((self.query.clone(), found));
        }
        let matches: Vec<&PaletteEntry> = self
            .matches
            .iter()
            .flat_map(|(_, found)| found)
            .filter_map(|i| self.entries.get(*i))
            .collect();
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
        let id = egui::Id::unique("command_palette");
        if std::mem::take(&mut self.just_opened) {
            crate::fx::forget(ctx, id);
        }
        // Le reste s'assombrit et la palette descend à sa place.
        let t = crate::fx::appear(ctx, id, 0.0, 0.16);
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, id.with("voile")))
            .rect_filled(
                screen,
                0.0,
                egui::Color32::from_black_alpha((90.0 * t) as u8),
            );
        let width = (screen.width() - 40.0).min(640.0);
        let top = screen.top() + 90.0 - 14.0 * (1.0 - t);
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - width / 2.0, top))
            .show(ctx, |ui| {
                ui.multiply_opacity(t);
                egui::Frame::new()
                    .fill(color::panel())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .corner_radius(egui::CornerRadius::same(crate::theme::PANEL_RADIUS))
                    .inner_margin(egui::Margin::same(10))
                    .shadow(crate::theme::shadow(32, 130))
                    .show(ui, |ui| {
                        ui.set_width(width - 20.0);
                        let edit = crate::fx::search_field(
                            ui,
                            &mut self.query,
                            "Commande, objet, panneau ou fichier…",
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
                                for (i, e) in matches.iter().enumerate() {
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
                                            .color(color::muted())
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
                                        egui::RichText::new("Aucun résultat").color(color::muted()),
                                    );
                                }
                            });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("↑ ↓ choisir · Entrée exécuter · Échap fermer")
                                .color(color::muted())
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
        assert_eq!(first("objets").as_deref(), Some("Afficher : Objets"));
        assert_eq!(first("avancer").as_deref(), Some("Avancer d'un pas"));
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
