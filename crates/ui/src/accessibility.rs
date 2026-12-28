//! Accessibilité (phase 64) : réglages du joueur et sous-titres.
//!
//! [`AccessibilitySettings`] est un fichier TOML versionné (dans les réglages du joueur ou
//! `assets/accessibility.toml` pour les valeurs par défaut d'un projet). Il règle :
//! - la taille des textes ([`crate::Ui::set_text_scale`]) ;
//! - le thème contraste élevé ([`crate::Ui::set_high_contrast`]) ;
//! - le filtre daltonisme appliqué à toute l'image (`se_render::SpriteRenderer::color_matrix`) ;
//! - les sous-titres et les légendes des sons ([`Subtitles`]) ;
//! - le mouvement réduit (le jeu coupe secousses, clignotements, défilements automatiques).

use std::path::Path;

use se_color::{ColorFilter, ColorFilterMode, ColorMatrix};
use serde::{Deserialize, Serialize};

use crate::tree::TEXT_SCALE_RANGE;
use crate::{Color, FlowEvent, PanelStyle, TextStyle, Ui, UiError, UiFlow, UiValue, WidgetId, hex};

/// Version du format des réglages d'accessibilité.
pub const ACCESSIBILITY_VERSION: u32 = 1;
/// Nom du fichier de réglages par défaut d'un projet (dans le dossier des assets).
pub const ACCESSIBILITY_FILE: &str = "accessibility.toml";
/// Bornes de la taille des sous-titres (multiplicateur).
pub const SUBTITLE_SCALE_RANGE: (f32, f32) = (0.75, 2.0);

/// Réglages d'accessibilité du joueur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, se_ecs::resource::Resource)]
#[serde(default, deny_unknown_fields)]
pub struct AccessibilitySettings {
    /// Version du format.
    pub version: u32,
    /// Échelle des textes de l'UI (0.75 à 2).
    pub text_scale: f32,
    /// Thème contraste élevé.
    pub high_contrast: bool,
    /// Filtre de couleur (`none`, `protanopia`, `deuteranopia`, `tritanopia`, `grayscale`).
    pub color_filter: ColorFilter,
    /// `correction` (joueur) ou `simulation` (vérification par un créateur ou l'IA).
    pub color_filter_mode: ColorFilterMode,
    /// Intensité du filtre (0 à 1).
    pub color_filter_strength: f32,
    /// Affiche les sous-titres des dialogues.
    pub subtitles: bool,
    /// Affiche aussi les légendes des sons importants (« [Point marqué] »).
    pub sound_captions: bool,
    /// Taille des sous-titres (multiplicateur, 0.75 à 2).
    pub subtitle_scale: f32,
    /// Fond opaque derrière les sous-titres (sinon semi-transparent).
    pub subtitle_background: bool,
    /// Mouvement réduit : pas de secousses d'écran, clignotements ni animations décoratives.
    pub reduced_motion: bool,
    /// Image nette : ni flou, ni défauts d'objectif, ni grain, même si le jeu en demande
    /// (phase 210).
    pub clear_image: bool,
}

/// Début des identifiants de l'écran d'options livré avec le moteur.
const OPTIONS: &str = "options.accessibility.";

const FILTERS: [(&str, ColorFilter); 5] = [
    ("Aucun", ColorFilter::None),
    ("Protanopie", ColorFilter::Protanopia),
    ("Deutéranopie", ColorFilter::Deuteranopia),
    ("Tritanopie", ColorFilter::Tritanopia),
    ("Noir et blanc", ColorFilter::Grayscale),
];

impl AccessibilitySettings {
    /// Donne ces réglages aux écrans : apparence, et valeurs de l'écran `options.accessibility`.
    ///
    /// # Errors
    /// Écran impossible à reconstruire (l'ancienne version reste).
    pub fn show_in(&self, flow: &mut UiFlow) -> Result<(), UiError> {
        if flow.accessibility() == self {
            return Ok(());
        }
        let filter = FILTERS
            .iter()
            .find(|(_, f)| *f == self.color_filter)
            .map_or("Aucun", |(name, _)| name);
        for (key, value) in [
            (
                "text",
                UiValue::Number(f64::from(self.text_scale * 100.0).round()),
            ),
            ("contrast", UiValue::Bool(self.high_contrast)),
            ("motion", UiValue::Bool(self.reduced_motion)),
            ("clear_image", UiValue::Bool(self.clear_image)),
            ("subtitles", UiValue::Bool(self.subtitles)),
            ("captions", UiValue::Bool(self.sound_captions)),
            ("subtitle_bg", UiValue::Bool(self.subtitle_background)),
            ("colorblind", UiValue::Text(filter.to_owned())),
        ] {
            flow.remember(&format!("{OPTIONS}{key}"), value);
        }
        flow.set_accessibility(self)
    }

    /// Applique les choix faits par le joueur dans l'écran `options.accessibility`. `true` si un
    /// réglage a changé.
    pub fn choose(&mut self, events: &[FlowEvent]) -> bool {
        let before = self.clone();
        for event in events {
            match event {
                FlowEvent::Changed { key, value } => {
                    if let Some(name) = key.strip_prefix(OPTIONS) {
                        self.change(name, value);
                    }
                }
                FlowEvent::Action { action, screen, .. }
                    if action == "defaults" && format!("{screen}.") == OPTIONS =>
                {
                    *self = Self::default();
                }
                _ => {}
            }
        }
        *self != before
    }

    fn change(&mut self, key: &str, value: &UiValue) {
        match (key, value) {
            ("text", UiValue::Number(v)) => {
                self.text_scale = (*v as f32 / 100.0).clamp(0.75, 2.0);
            }
            ("contrast", UiValue::Bool(v)) => self.high_contrast = *v,
            ("motion", UiValue::Bool(v)) => self.reduced_motion = *v,
            ("clear_image", UiValue::Bool(v)) => self.clear_image = *v,
            ("subtitles", UiValue::Bool(v)) => self.subtitles = *v,
            ("captions", UiValue::Bool(v)) => self.sound_captions = *v,
            ("subtitle_bg", UiValue::Bool(v)) => self.subtitle_background = *v,
            ("colorblind", UiValue::Text(name)) => {
                if let Some((_, filter)) = FILTERS.iter().find(|(n, _)| n == name) {
                    self.color_filter = *filter;
                }
            }
            _ => {}
        }
    }
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            version: ACCESSIBILITY_VERSION,
            text_scale: 1.0,
            high_contrast: false,
            color_filter: ColorFilter::None,
            color_filter_mode: ColorFilterMode::Correction,
            color_filter_strength: 1.0,
            subtitles: true,
            sound_captions: false,
            subtitle_scale: 1.0,
            subtitle_background: true,
            reduced_motion: false,
            clear_image: false,
        }
    }
}

impl AccessibilitySettings {
    /// Vérifie les valeurs (message avec la valeur fautive et les bornes).
    ///
    /// # Errors
    /// [`UiError::Accessibility`].
    pub fn validate(&self) -> Result<(), UiError> {
        if self.version != ACCESSIBILITY_VERSION {
            return Err(UiError::Accessibility(format!(
                "version {} inconnue (version gérée : {ACCESSIBILITY_VERSION})",
                self.version
            )));
        }
        let check = |name: &str, v: f32, (lo, hi): (f32, f32)| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(UiError::Accessibility(format!(
                    "« {name} » = {v} hors bornes (de {lo} à {hi})"
                )))
            }
        };
        check("text_scale", self.text_scale, TEXT_SCALE_RANGE)?;
        check("subtitle_scale", self.subtitle_scale, SUBTITLE_SCALE_RANGE)?;
        check(
            "color_filter_strength",
            self.color_filter_strength,
            (0.0, 1.0),
        )
    }

    /// Lit des réglages TOML (champs absents = valeurs par défaut).
    ///
    /// # Errors
    /// TOML invalide, champ inconnu (le message le nomme) ou valeur hors bornes.
    pub fn from_toml(text: &str) -> Result<Self, UiError> {
        let s: Self = toml::from_str(text).map_err(|e| UiError::Accessibility(e.to_string()))?;
        s.validate()?;
        Ok(s)
    }

    /// Texte TOML.
    ///
    /// # Errors
    /// Ne devrait pas arriver.
    pub fn to_toml(&self) -> Result<String, UiError> {
        toml::to_string_pretty(self).map_err(|e| UiError::Accessibility(e.to_string()))
    }

    /// Lit un fichier ; absent → valeurs par défaut.
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn load_or_default(path: &Path) -> Result<Self, UiError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text)
                .map_err(|e| UiError::Accessibility(format!("« {} » : {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(UiError::Accessibility(format!(
                "« {} » illisible : {e}",
                path.display()
            ))),
        }
    }

    /// Écrit le fichier TOML (dossiers créés au besoin).
    ///
    /// # Errors
    /// Valeurs invalides ou écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), UiError> {
        self.validate()?;
        let io = |e: std::io::Error| {
            UiError::Accessibility(format!("écriture de « {} » : {e}", path.display()))
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(path, self.to_toml()?).map_err(io)
    }

    /// Matrice de couleur à donner au rendu (`se_render::SpriteRenderer::color_matrix`).
    #[must_use]
    pub fn color_matrix(&self) -> ColorMatrix {
        self.color_filter
            .matrix(self.color_filter_mode, self.color_filter_strength)
    }

    /// Applique l'échelle du texte et le contraste à une UI.
    pub fn apply_to_ui(&self, ui: &mut Ui) {
        ui.set_text_scale(self.text_scale);
        ui.set_high_contrast(self.high_contrast);
    }

    /// Échelle suivante d'un menu gauche/droite (pas de 0.25, bornée).
    #[must_use]
    pub fn step_text_scale(&self, step: i32) -> f32 {
        let v =
            (self.text_scale + step as f32 * 0.25).clamp(TEXT_SCALE_RANGE.0, TEXT_SCALE_RANGE.1);
        (v * 4.0).round() / 4.0
    }
}

/// Nature d'une ligne de sous-titre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleKind {
    /// Réplique d'un personnage.
    Dialogue,
    /// Légende d'un son (affichée seulement si `sound_captions`).
    Sound,
}

/// Une ligne de sous-titre affichée.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleLine {
    /// Personnage qui parle (affiché en couleur avant le texte).
    pub speaker: Option<String>,
    /// Texte déjà traduit.
    pub text: String,
    /// Nature.
    pub kind: SubtitleKind,
    /// Temps restant (secondes).
    pub remaining: f32,
}

/// File de sous-titres : les plus récents en bas, 3 lignes au plus.
#[derive(Debug, Clone, Default, PartialEq, se_ecs::resource::Resource)]
pub struct Subtitles {
    lines: Vec<SubtitleLine>,
}

/// Lignes visibles en même temps.
pub const MAX_SUBTITLE_LINES: usize = 3;

impl Subtitles {
    /// Ajoute une réplique.
    pub fn say(&mut self, speaker: Option<&str>, text: impl Into<String>, seconds: f32) {
        self.push(SubtitleLine {
            speaker: speaker.map(str::to_owned),
            text: text.into(),
            kind: SubtitleKind::Dialogue,
            remaining: seconds.max(0.5),
        });
    }

    /// Ajoute une légende de son (`[Point marqué]`).
    pub fn caption(&mut self, text: impl Into<String>, seconds: f32) {
        self.push(SubtitleLine {
            speaker: None,
            text: text.into(),
            kind: SubtitleKind::Sound,
            remaining: seconds.max(0.5),
        });
    }

    fn push(&mut self, line: SubtitleLine) {
        // Même légende répétée : on prolonge au lieu d'empiler.
        if let Some(last) = self.lines.last_mut()
            && last.text == line.text
            && last.kind == line.kind
        {
            last.remaining = last.remaining.max(line.remaining);
            return;
        }
        self.lines.push(line);
        if self.lines.len() > MAX_SUBTITLE_LINES {
            self.lines.remove(0);
        }
    }

    /// Fait passer le temps ; renvoie `true` si une ligne a disparu (UI à reconstruire).
    pub fn update(&mut self, dt: f32) -> bool {
        let before = self.lines.len();
        for l in &mut self.lines {
            l.remaining -= dt;
        }
        self.lines.retain(|l| l.remaining > 0.0);
        self.lines.len() != before
    }

    /// Lignes affichables selon les réglages.
    #[must_use]
    pub fn visible<'a>(&'a self, settings: &AccessibilitySettings) -> Vec<&'a SubtitleLine> {
        self.lines
            .iter()
            .filter(|l| match l.kind {
                SubtitleKind::Dialogue => settings.subtitles,
                SubtitleKind::Sound => settings.sound_captions,
            })
            .collect()
    }

    /// Mêmes lignes, sans regarder le temps restant.
    #[must_use]
    pub fn same_text(&self, other: &Self) -> bool {
        self.lines.len() == other.lines.len()
            && self
                .lines
                .iter()
                .zip(&other.lines)
                .all(|(a, b)| a.text == b.text && a.speaker == b.speaker && a.kind == b.kind)
    }

    /// Vide la file.
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Ajoute le bloc de sous-titres sous `parent` (rien si aucune ligne visible).
    /// `base_size` : taille du texte avant `subtitle_scale` et l'échelle de l'UI.
    pub fn build(
        &self,
        ui: &mut Ui,
        parent: WidgetId,
        settings: &AccessibilitySettings,
        base_size: f32,
    ) -> Option<WidgetId> {
        let lines = self.visible(settings);
        if lines.is_empty() {
            return None;
        }
        let background: Color = if settings.subtitle_background {
            hex(0x000000, 0.92)
        } else {
            hex(0x000000, 0.55)
        };
        let panel = ui.panel(
            parent,
            PanelStyle::column(6.0).with_background(background, 14.0),
        );
        let size = base_size * settings.subtitle_scale;
        for line in lines {
            let text = match (&line.speaker, line.kind) {
                (Some(who), _) => format!("{who} : {}", line.text),
                (None, SubtitleKind::Sound) => format!("[{}]", line.text),
                (None, SubtitleKind::Dialogue) => line.text.clone(),
            };
            let color = match line.kind {
                SubtitleKind::Dialogue => hex(0xffffff, 1.0),
                SubtitleKind::Sound => hex(0xffe08a, 1.0),
            };
            ui.text(panel, text, TextStyle::new(size).color(color));
        }
        Some(panel)
    }
}

/// Temps de lecture d'une ligne (s) : environ 15 signes par seconde, deux secondes au moins.
#[must_use]
pub fn reading_time(text: &str) -> f32 {
    (1.0 + text.chars().count() as f32 / 15.0).clamp(2.0, 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_validation() {
        let s = AccessibilitySettings {
            text_scale: 1.5,
            high_contrast: true,
            color_filter: ColorFilter::Deuteranopia,
            sound_captions: true,
            reduced_motion: true,
            ..AccessibilitySettings::default()
        };
        let text = s.to_toml().unwrap();
        assert!(text.contains("color_filter = \"deuteranopia\""), "{text}");
        assert_eq!(AccessibilitySettings::from_toml(&text).unwrap(), s);
        // Champs absents : valeurs par défaut.
        let partial = AccessibilitySettings::from_toml("version = 1\ntext_scale = 2.0\n").unwrap();
        assert!(partial.subtitles && (partial.text_scale - 2.0).abs() < 1e-6);
        let err = AccessibilitySettings::from_toml("version = 1\ntext_scale = 5.0\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("text_scale") && err.contains("0.75"), "{err}");
        let err = AccessibilitySettings::from_toml("version = 1\ntaille = 2\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("taille"), "{err}");
        assert!(AccessibilitySettings::from_toml("color_filter = \"rouge\"").is_err());
    }

    #[test]
    fn subtitles_queue() {
        let settings = AccessibilitySettings::default();
        let mut subs = Subtitles::default();
        subs.say(Some("Ana"), "Bonjour", 2.0);
        subs.caption("Point marqué", 1.0);
        subs.caption("Point marqué", 1.5);
        assert_eq!(subs.visible(&settings).len(), 1, "légendes désactivées");
        let with_captions = AccessibilitySettings {
            sound_captions: true,
            ..settings.clone()
        };
        assert_eq!(subs.visible(&with_captions).len(), 2);
        assert!(subs.update(1.6), "la légende expire");
        assert!(!subs.update(0.1));
        assert!(subs.update(1.0));
        for i in 0..5 {
            subs.say(None, format!("ligne {i}"), 1.0);
        }
        assert_eq!(subs.visible(&settings).len(), MAX_SUBTITLE_LINES);
        assert_eq!(subs.visible(&settings)[0].text, "ligne 2");
    }

    #[test]
    fn text_scale_steps() {
        let s = AccessibilitySettings::default();
        assert!((s.step_text_scale(1) - 1.25).abs() < 1e-6);
        let big = AccessibilitySettings {
            text_scale: 2.0,
            ..s
        };
        assert!((big.step_text_scale(1) - 2.0).abs() < 1e-6);
    }
}
