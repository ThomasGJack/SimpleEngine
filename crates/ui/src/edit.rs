//! Saisie d'une ligne de texte (phase 143) : curseur, lettres composées de plusieurs caractères,
//! et composition des écritures asiatiques (IME : le texte provisoire est souligné jusqu'à ce que
//! le joueur le valide).

use unicode_segmentation::UnicodeSegmentation;

use crate::rich::Span;
use crate::{Font, RichText};

/// Longueur maximale par défaut, en lettres.
pub const DEFAULT_MAX_CHARS: usize = 200;

/// Touche d'édition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    /// Curseur vers la gauche.
    Left,
    /// Curseur vers la droite.
    Right,
    /// Début de la ligne.
    Home,
    /// Fin de la ligne.
    End,
    /// Efface la lettre avant le curseur.
    Backspace,
    /// Efface la lettre après le curseur.
    Delete,
}

/// Modification d'un champ de texte, venue du clavier, de l'IME ou de l'IA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEdit {
    /// Texte tapé ou validé par l'IME (remplace la composition en cours).
    Insert(String),
    /// Texte provisoire de l'IME, avec la position de son curseur (octets) ; vide : abandonné.
    Compose(String, Option<usize>),
    /// Touche d'édition.
    Key(EditKey),
    /// Toute la ligne et son curseur (octets) : le clavier d'un téléphone, qui corrige des mots
    /// déjà tapés, la rend entière.
    Replace(String, usize),
}

/// Ligne en cours de saisie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEditor {
    text: String,
    /// Curseur, en octets.
    caret: usize,
    composing: String,
    composing_caret: usize,
    max_chars: usize,
}

impl Default for LineEditor {
    fn default() -> Self {
        Self::new("", DEFAULT_MAX_CHARS)
    }
}

impl LineEditor {
    /// Ligne contenant `text`, curseur à la fin, d'au plus `max_chars` lettres.
    #[must_use]
    pub fn new(text: &str, max_chars: usize) -> Self {
        let mut editor = Self {
            text: String::new(),
            caret: 0,
            composing: String::new(),
            composing_caret: 0,
            max_chars: max_chars.max(1),
        };
        editor.insert(text);
        editor
    }

    /// Texte validé (sans la composition en cours).
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Place du curseur dans [`text`](Self::text), en octets.
    #[must_use]
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Remplace tout le texte, curseur à la fin.
    pub fn set_text(&mut self, text: &str) {
        *self = Self::new(text, self.max_chars);
    }

    /// Vrai pendant la composition d'un mot par l'IME.
    #[must_use]
    pub fn composing(&self) -> bool {
        !self.composing.is_empty()
    }

    /// Applique une modification ; vrai si le texte validé a changé.
    pub fn apply(&mut self, edit: &TextEdit) -> bool {
        match edit {
            TextEdit::Insert(text) => {
                self.composing.clear();
                self.insert(text)
            }
            TextEdit::Compose(text, caret) => {
                self.composing = clean(text);
                self.composing_caret = caret
                    .filter(|c| self.composing.is_char_boundary(*c))
                    .unwrap_or(self.composing.len());
                false
            }
            // Pendant la composition, les touches appartiennent à l'IME.
            TextEdit::Key(_) if self.composing() => false,
            TextEdit::Key(key) => self.key(*key),
            TextEdit::Replace(text, caret) => {
                let mut line = Self::new(text, self.max_chars);
                if line.text.is_char_boundary(*caret) {
                    line.caret = *caret;
                }
                let changed = line.text != self.text;
                *self = line;
                changed
            }
        }
    }

    fn insert(&mut self, text: &str) -> bool {
        let room = self
            .max_chars
            .saturating_sub(self.text.graphemes(true).count());
        let text: String = clean(text).graphemes(true).take(room).collect();
        self.text.insert_str(self.caret, &text);
        self.caret += text.len();
        !text.is_empty()
    }

    fn key(&mut self, key: EditKey) -> bool {
        let (before, after) = self.text.split_at(self.caret);
        let previous = before.graphemes(true).next_back();
        let next = after.graphemes(true).next();
        // Dans un mot arabe ou hébreu, la lettre suivante est à gauche.
        let rtl = previous.or(next).is_some_and(right_to_left);
        match key {
            EditKey::Home => self.caret = 0,
            EditKey::End => self.caret = self.text.len(),
            EditKey::Left | EditKey::Right => {
                if (key == EditKey::Right) == rtl {
                    self.caret -= previous.map_or(0, str::len);
                } else {
                    self.caret += next.map_or(0, str::len);
                }
            }
            EditKey::Backspace => {
                let start = self.caret - previous.map_or(0, str::len);
                if start == self.caret {
                    return false;
                }
                self.text.replace_range(start..self.caret, "");
                self.caret = start;
                return true;
            }
            EditKey::Delete => {
                let end = self.caret + next.map_or(0, str::len);
                if end == self.caret {
                    return false;
                }
                self.text.replace_range(self.caret..end, "");
                return true;
            }
        }
        false
    }

    /// Partie de la ligne qui tient dans `width`, curseur compris, et position horizontale du
    /// curseur. Le texte en composition est souligné.
    #[must_use]
    pub fn visible(&self, font: &Font, size: f32, width: f32) -> (RichText, f32) {
        let mut line = self.text.clone();
        line.insert_str(self.caret, &self.composing);
        let composing = self.caret..self.caret + self.composing.len();
        let caret = self.caret
            + if self.composing() {
                self.composing_caret
            } else {
                0
            };
        let (mut start, mut end) = (0, line.len());
        let fits = |from: usize, to: usize| {
            line.get(from..to)
                .is_none_or(|t| font.measure(t, size).0 <= width)
        };
        if !fits(start, end) {
            // Ligne trop longue : on garde ce qui précède le curseur, puis ce qui le suit.
            for (i, _) in line.grapheme_indices(true) {
                start = i;
                if i >= caret || fits(i, caret) {
                    break;
                }
            }
            start = start.min(caret);
            end = caret;
            for (i, g) in line[caret..].grapheme_indices(true) {
                let to = caret + i + g.len();
                if !fits(start, to) {
                    break;
                }
                end = to;
            }
        }
        let spans = [
            (start..composing.start.clamp(start, end), false),
            (
                composing.start.clamp(start, end)..composing.end.clamp(start, end),
                true,
            ),
            (composing.end.clamp(start, end)..end, false),
        ]
        .into_iter()
        .filter(|(r, _)| !r.is_empty())
        .map(|(r, underline)| Span {
            text: line[r].to_owned(),
            underline,
            ..Span::default()
        })
        .collect();
        let x = font.caret_x(&line[start..end], size, caret - start);
        (RichText { spans }, x)
    }
}

/// Une seule ligne : ni retour à la ligne ni caractère de contrôle.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn right_to_left(grapheme: &str) -> bool {
    grapheme.chars().next().is_some_and(
        |c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(e: &mut LineEditor, text: &str) -> bool {
        e.apply(&TextEdit::Insert(text.into()))
    }

    #[test]
    fn japanese_composition_replaces_the_draft() {
        let mut e = LineEditor::default();
        insert(&mut e, "Ana: ");
        assert!(!e.apply(&TextEdit::Compose("にほん".into(), None)));
        assert_eq!(e.text(), "Ana: ", "le brouillon n'est pas envoyé");
        assert!(e.composing());
        // Les touches choisissent dans l'IME, elles n'effacent pas le texte validé.
        assert!(!e.apply(&TextEdit::Key(EditKey::Backspace)));
        assert!(insert(&mut e, "日本"));
        assert_eq!(e.text(), "Ana: 日本");
        assert!(!e.composing());
        e.apply(&TextEdit::Compose("ご".into(), Some(3)));
        e.apply(&TextEdit::Compose(String::new(), None));
        assert_eq!(e.text(), "Ana: 日本");
    }

    #[test]
    fn keys_move_by_whole_letters() {
        let mut e = LineEditor::default();
        insert(&mut e, "नमस्ते\r");
        e.apply(&TextEdit::Key(EditKey::Backspace));
        assert_eq!(e.text(), "नम", "la syllabe entière est effacée");
        e.apply(&TextEdit::Key(EditKey::Left));
        insert(&mut e, "é");
        assert_eq!(e.text(), "नéम");
        e.apply(&TextEdit::Key(EditKey::Delete));
        assert_eq!(e.text(), "नé");
        // En arabe, la flèche gauche avance dans le mot.
        e.set_text("سلام");
        e.apply(&TextEdit::Key(EditKey::Home));
        e.apply(&TextEdit::Key(EditKey::Left));
        insert(&mut e, "x");
        assert_eq!(e.text(), "سxلام");
    }

    #[test]
    fn a_phone_keyboard_gives_the_whole_line() {
        let mut e = LineEditor::new("bonjuor", 9);
        assert!(e.apply(&TextEdit::Replace("bonjour é".into(), 7)));
        assert_eq!((e.text(), e.caret()), ("bonjour é", 7));
        // Le curseur seul bouge ; une place au milieu d'une lettre va à la fin.
        assert!(!e.apply(&TextEdit::Replace("bonjour é".into(), 9)));
        assert_eq!(e.caret(), 10);
        assert!(e.apply(&TextEdit::Replace("bonjour à tous\n".into(), 14)));
        assert_eq!(e.text(), "bonjour à", "longueur du champ gardée");
    }

    #[test]
    fn length_is_bounded() {
        let mut e = LineEditor::new("abcdef", 4);
        assert_eq!(e.text(), "abcd");
        assert!(!insert(&mut e, "z"));
    }
}
