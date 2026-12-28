//! Clavier d'un téléphone (phase 147) : ce que le joueur tape reste visible au-dessus de lui.
//!
//! Téléphone couché, Android ouvre sinon sa propre page de saisie, qui cache tout le jeu. Le
//! paquet `se_android` tient un champ de texte du système, invisible, qui demande un clavier
//! réduit ; ce module garde ce champ et celui du jeu identiques, dans les deux sens. Si le clavier
//! couvre le champ du jeu, [`TypingStrip`] montre la ligne juste au-dessus.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use anyhow::Result;
use se_render::{Camera2d, Sprite};
use se_ui::taffy::{
    self,
    style_helpers::{auto, length},
};
use se_ui::{PanelStyle, TextEdit, TextureLoader, Ui, UiRenderer, hex};

use crate::text_entry::TypedLine;

/// Ce que dit le clavier du téléphone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    /// Ligne et curseur (octets), lus après le dernier [`PhoneKeyboard::write`] ; `None` : pas
    /// encore.
    pub typed: Option<(String, usize)>,
    /// Part de l'écran couverte, depuis le bas (0 à 1).
    pub covered: f32,
    /// Le joueur a fermé le clavier.
    pub dismissed: bool,
}

/// Clavier du système. Aucun appel n'attend le téléphone.
pub trait PhoneKeyboard: Send {
    /// Ouvre le clavier ; `sentence` : phrase libre, avec propositions de mots.
    fn open(&mut self, sentence: bool);
    /// Remplace la ligne du système.
    fn write(&mut self, text: &str, caret: usize);
    /// Dernier état connu. À appeler à chaque image pendant la saisie.
    fn read(&mut self) -> Reading;
    /// Ferme le clavier.
    fn close(&mut self);
}

static KEYBOARD: Mutex<Option<Box<dyn PhoneKeyboard>>> = Mutex::new(None);

/// À appeler avant d'ouvrir le jeu ; sans cela, la fenêtre règle elle-même son clavier.
pub fn install(keyboard: Box<dyn PhoneKeyboard>) {
    *KEYBOARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(keyboard);
}

/// Saisie en cours avec le clavier d'un téléphone.
#[derive(Debug, Default)]
pub(crate) struct PhoneTyping {
    /// Dernière ligne identique dans le jeu et dans le système ; `None` : clavier fermé.
    agreed: Option<(String, usize)>,
    sentence: bool,
    covered: f32,
    touched: bool,
}

impl PhoneTyping {
    /// `None` : ce n'est pas un téléphone. Sinon, ce que le joueur a changé.
    pub(crate) fn update(&mut self, line: Option<&TypedLine>) -> Option<Option<TextEdit>> {
        let mut keyboard = KEYBOARD.lock().unwrap_or_else(PoisonError::into_inner);
        let keyboard = keyboard.as_deref_mut()?;
        Some(self.follow(keyboard, line))
    }

    fn follow(
        &mut self,
        keyboard: &mut dyn PhoneKeyboard,
        line: Option<&TypedLine>,
    ) -> Option<TextEdit> {
        let touched = std::mem::take(&mut self.touched);
        let Some(line) = line else {
            if self.agreed.take().is_some() {
                keyboard.close();
            }
            self.covered = 0.0;
            return None;
        };
        let shown = (line.editor.text().to_owned(), line.editor.caret());
        if self.agreed.is_none() || self.sentence != line.sentence {
            self.sentence = line.sentence;
            keyboard.open(line.sentence);
        }
        // Le jeu a changé la ligne : autre champ, touche d'un vrai clavier, texte trop long.
        if self.agreed.as_ref() != Some(&shown) {
            keyboard.write(&shown.0, shown.1);
            self.agreed = Some(shown.clone());
        }
        let reading = keyboard.read();
        self.covered = reading.covered.clamp(0.0, 1.0);
        if reading.dismissed && touched {
            keyboard.open(line.sentence);
        }
        let typed = reading.typed.filter(|typed| *typed != shown)?;
        self.agreed = Some(typed.clone());
        Some(TextEdit::Replace(typed.0, typed.1))
    }

    pub(crate) fn touched(&mut self) {
        self.touched = true;
    }

    pub(crate) fn covered(&self) -> f32 {
        self.covered
    }
}

/// Hauteur du texte de la bande, en unités virtuelles.
const TEXT: f32 = 30.0;
/// Espace gardé entre le champ et le clavier.
const MARGIN: f32 = 12.0;

/// Ligne en cours de saisie, montrée au-dessus du clavier quand il couvre le champ.
pub struct TypingStrip {
    asset_root: PathBuf,
    ui: Option<Ui>,
    renderer: UiRenderer,
}

impl TypingStrip {
    /// Bande dessinée avec la police du projet.
    #[must_use]
    pub fn new(asset_root: PathBuf) -> Self {
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin.
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Sprites de la bande ; vide si le champ se voit. `covered` : part de l'écran sous le clavier.
    ///
    /// # Errors
    /// Police illisible, mise en page ou texture impossible.
    pub fn sprites(
        &mut self,
        line: Option<&TypedLine>,
        covered: f32,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        let hidden = covered * height;
        let Some(line) =
            line.filter(|l| covered > 0.0 && l.caret.y + l.caret.h + MARGIN > height - hidden)
        else {
            return Ok(Vec::new());
        };
        let width = height * screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let ui = match &mut self.ui {
            Some(ui) => ui,
            None => self
                .ui
                .insert(Ui::new(crate::hud::project_font(&self.asset_root)?)),
        };
        ui.clear();
        let mut style = PanelStyle::column(0.0).with_background(hex(0x14_14_18, 1.0), MARGIN);
        style.layout.position = taffy::Position::Absolute;
        style.layout.inset = taffy::Rect {
            left: length(0.0),
            top: auto(),
            right: length(0.0),
            bottom: length(hidden),
        };
        let panel = ui.panel(ui.root(), style);
        let input = ui.input(panel, line.editor.clone(), "", TEXT);
        let mut layout = ui.layout_of(input);
        layout.size.width = length((width - 2.0 * MARGIN).max(0.0));
        ui.set_layout(input, layout);
        ui.set_focus(Some(input));
        ui.layout(width, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use se_ui::{LineEditor, Rect};

    /// Clavier simulé : le téléphone répond à l'image suivante.
    #[derive(Default)]
    struct Fake {
        open: bool,
        opened: u32,
        text: String,
        fresh: bool,
        dismissed: bool,
    }

    impl Fake {
        fn types(&mut self, text: &str) {
            self.text = text.to_owned();
        }
    }

    impl PhoneKeyboard for Fake {
        fn open(&mut self, _: bool) {
            self.open = true;
            self.opened += 1;
            self.dismissed = false;
        }
        fn write(&mut self, text: &str, _: usize) {
            self.text = text.to_owned();
            self.fresh = true;
        }
        fn read(&mut self) -> Reading {
            let typed = (!self.fresh).then(|| (self.text.clone(), self.text.len()));
            self.fresh = false;
            Reading {
                typed,
                covered: 0.55,
                dismissed: self.dismissed,
            }
        }
        fn close(&mut self) {
            self.open = false;
        }
    }

    fn line(text: &str, max: usize, y: f32) -> TypedLine {
        TypedLine {
            editor: LineEditor::new(text, max),
            caret: Rect {
                x: 400.0,
                y,
                w: 2.0,
                h: 30.0,
            },
            sentence: false,
        }
    }

    #[test]
    fn both_lines_stay_the_same() {
        let (mut phone, mut keys) = (PhoneTyping::default(), Fake::default());
        let mut field = line("Ana", 6, 0.0);
        assert_eq!(phone.follow(&mut keys, Some(&field)), None);
        assert!(keys.open && keys.text == "Ana");
        // Le joueur tape plus que le champ n'accepte : le système reçoit la ligne coupée.
        keys.types("Anabelle");
        let edit = phone.follow(&mut keys, Some(&field)).unwrap();
        assert_eq!(edit, TextEdit::Replace("Anabelle".into(), 8));
        field.editor.apply(&edit);
        assert_eq!(phone.follow(&mut keys, Some(&field)), None);
        assert_eq!(keys.text, "Anabel");
        assert_eq!(phone.follow(&mut keys, Some(&field)), None);
        // Le jeu vide la ligne, puis quitte le champ.
        field.editor.set_text("");
        assert_eq!(phone.follow(&mut keys, Some(&field)), None);
        assert_eq!(keys.text, "");
        assert_eq!(keys.opened, 1);
        phone.follow(&mut keys, None);
        assert!(!keys.open && phone.covered() == 0.0);
    }

    #[test]
    fn a_dismissed_keyboard_comes_back_at_the_next_touch() {
        let (mut phone, mut keys) = (PhoneTyping::default(), Fake::default());
        let field = line("", 6, 0.0);
        phone.follow(&mut keys, Some(&field));
        keys.dismissed = true;
        phone.follow(&mut keys, Some(&field));
        assert_eq!(keys.opened, 1, "le joueur l'a fermé exprès");
        phone.touched();
        phone.follow(&mut keys, Some(&field));
        assert_eq!(keys.opened, 2);
    }

    #[test]
    fn the_strip_shows_only_what_the_keyboard_covers() {
        let size = (960, 432);
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let Ok(mut renderer) = se_render::OffscreenRenderer::new(size.0, size.1) else {
            eprintln!("aucun GPU : essai sauté");
            return;
        };
        let camera = Camera2d::new(glam::Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
        let mut strip = TypingStrip::new(assets);
        let mut sprites = |y: f32, covered: f32| {
            strip
                .sprites(
                    Some(&line("Code K7PX", 20, y)),
                    covered,
                    &mut renderer,
                    &camera,
                    size,
                )
                .unwrap()
        };
        assert!(sprites(400.0, 0.0).is_empty(), "clavier fermé");
        assert!(sprites(200.0, 0.5).is_empty(), "le champ se voit");
        let shown = sprites(400.0, 0.5);
        assert!(!shown.is_empty());
        renderer.sprites_mut().clear_color = [0.6, 0.6, 0.6, 1.0];
        let image = renderer.render(&camera, &shown).unwrap();
        if let Ok(dir) = std::env::var("SE_CAPTURES") {
            let file = std::path::Path::new(&dir).join("saisie-telephone.png");
            std::fs::write(file, image.to_png().unwrap()).unwrap();
        }
        // Juste au-dessus du clavier, qui commence au milieu de l'écran.
        assert!(image.pixel(900, 210).unwrap()[0] < 100);
        assert!(image.pixel(900, 230).unwrap()[0] > 140);
        assert!(image.pixel(900, 120).unwrap()[0] > 140);
        // La ligne commence au bord gauche, entière.
        let letters = |from: u32, to: u32| {
            (from..to).any(|x| (175..200).any(|y| image.pixel(x, y).unwrap()[0] > 150))
        };
        assert!(letters(10, 60) && !letters(300, 940));
    }
}
