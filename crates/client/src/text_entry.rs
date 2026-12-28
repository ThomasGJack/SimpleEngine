//! Saisie de texte dans la fenêtre (phase 143) : traduit le clavier et l'IME du système
//! (japonais, chinois, coréen…) en [`TextEdit`], pour le chat et les champs des écrans.

use se_ui::{EditKey, LineEditor, Rect, TextEdit};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, WindowEvent};
use winit::keyboard::{Key, NamedKey};
use winit::window::Window;

use crate::phone_keyboard::PhoneTyping;

/// Ce que devient un événement pendant la saisie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// Modification du texte.
    Edit(TextEdit),
    /// Touche prise par la saisie, sans effet sur le texte.
    Taken,
    /// Pas pour la saisie : Entrée, Échap, haut, bas, souris…
    Other,
}

/// Traduit un événement de la fenêtre ; `composing` : l'IME compose un mot.
#[must_use]
pub fn translate(event: &WindowEvent, composing: bool) -> Entry {
    match event {
        WindowEvent::Ime(ime) => from_ime(ime),
        WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
            if composing {
                // Entrée, espace et flèches choisissent un mot dans la liste de l'IME.
                return Entry::Taken;
            }
            let key = match &event.logical_key {
                Key::Named(NamedKey::ArrowLeft) => EditKey::Left,
                Key::Named(NamedKey::ArrowRight) => EditKey::Right,
                Key::Named(NamedKey::Home) => EditKey::Home,
                Key::Named(NamedKey::End) => EditKey::End,
                Key::Named(NamedKey::Backspace) => EditKey::Backspace,
                Key::Named(NamedKey::Delete) => EditKey::Delete,
                Key::Named(NamedKey::Space) | Key::Character(_) | Key::Dead(_) => {
                    return match event.text.as_deref() {
                        Some(text) if !text.chars().all(char::is_control) => {
                            Entry::Edit(TextEdit::Insert(text.to_owned()))
                        }
                        _ => Entry::Taken,
                    };
                }
                _ => return Entry::Other,
            };
            Entry::Edit(TextEdit::Key(key))
        }
        _ => Entry::Other,
    }
}

fn from_ime(ime: &Ime) -> Entry {
    match ime {
        Ime::Preedit(text, caret) => {
            Entry::Edit(TextEdit::Compose(text.clone(), caret.map(|(_, end)| end)))
        }
        Ime::Commit(text) => Entry::Edit(TextEdit::Insert(text.clone())),
        Ime::Enabled => Entry::Taken,
        // L'IME se ferme : le mot non validé est abandonné.
        Ime::Disabled => Entry::Edit(TextEdit::Compose(String::new(), None)),
    }
}

/// Ligne en cours de saisie, telle qu'affichée.
pub struct TypedLine {
    /// Texte et curseur.
    pub editor: LineEditor,
    /// Curseur à l'écran, en unités virtuelles.
    pub caret: Rect,
    /// Phrase libre (chat) : le clavier d'un téléphone propose des mots. Un nom ou un code, lui,
    /// ne doit pas être corrigé.
    pub sentence: bool,
}

/// Réglage de l'IME de la fenêtre : allumé pendant la saisie seulement, sinon les touches du
/// jeu passeraient par lui.
#[derive(Debug, Default)]
pub struct ImeWindow {
    shown: Option<[i32; 4]>,
    phone: PhoneTyping,
}

impl ImeWindow {
    /// À appeler à chaque image avec la ligne du champ actif : la liste de mots de l'IME s'ouvre
    /// à côté du curseur. Rend ce que le clavier d'un téléphone a changé, à appliquer au champ.
    #[must_use]
    pub fn update(&mut self, window: &Window, line: Option<&TypedLine>) -> Option<TextEdit> {
        if let Some(edit) = self.phone.update(line) {
            return edit;
        }
        let screen = window.inner_size();
        let area = line.map(|l| pixels(&l.caret, screen.height));
        if area == self.shown {
            return None;
        }
        if area.is_some() != self.shown.is_some() {
            window.set_ime_allowed(area.is_some());
        }
        if let Some([x, y, w, h]) = area {
            window.set_ime_cursor_area(
                PhysicalPosition::new(x, y),
                PhysicalSize::new(w.max(1).unsigned_abs(), h.max(1).unsigned_abs()),
            );
        }
        self.shown = area;
        None
    }

    /// Ferme la saisie : une partie en ligne prend la fenêtre.
    pub fn close(&mut self, window: &Window) {
        let _ = self.update(window, None);
    }

    /// Un doigt se lève : le clavier que le joueur avait fermé revient si un champ est actif.
    pub fn touched(&mut self) {
        self.phone.touched();
    }

    /// Part de l'écran que couvre le clavier d'un téléphone, depuis le bas.
    #[must_use]
    pub fn covered(&self) -> f32 {
        self.phone.covered()
    }
}

/// Unités virtuelles (720 de haut) → pixels.
fn pixels(r: &Rect, screen_height: u32) -> [i32; 4] {
    let scale = screen_height.max(1) as f32 / se_ui::DEFAULT_VIRTUAL_HEIGHT;
    [r.x, r.y, r.w, r.h].map(|v| (v * scale).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_input_method_events() {
        let event = |ime| translate(&WindowEvent::Ime(ime), true);
        assert_eq!(
            event(Ime::Preedit("にほん".into(), Some((0, 9)))),
            Entry::Edit(TextEdit::Compose("にほん".into(), Some(9)))
        );
        assert_eq!(
            event(Ime::Commit("日本".into())),
            Entry::Edit(TextEdit::Insert("日本".into()))
        );
        assert_eq!(translate(&WindowEvent::CloseRequested, false), Entry::Other);
        let r = Rect {
            x: 10.0,
            y: 20.0,
            w: 2.0,
            h: 18.0,
        };
        assert_eq!(pixels(&r, 1440), [20, 40, 4, 36]);
    }
}
