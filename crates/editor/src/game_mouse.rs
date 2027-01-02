//! À qui est la souris pendant l'essai d'un jeu : au jeu quand il tourne sa caméra avec elle,
//! sinon à l'éditeur. Les règles sont ici, sans fenêtre ; `main` cache et garde la vraie souris.

/// Raccourci qui rend la souris ou la redonne au jeu : la touche à gauche du 1, où qu'elle soit
/// écrite « ² » ou autrement.
pub const FREE_KEY: &str = "Maj + ²";

/// Ce que la personne a demandé en dernier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Grip {
    /// Rien : un essai lancé par l'IA ne prend pas la souris de la personne.
    #[default]
    Unasked,
    /// Jouer : essai lancé ou jeu cliqué.
    Game,
    /// Revenir à l'éditeur ([`FREE_KEY`]).
    Editor,
}

/// Souris de l'éditeur pendant l'essai d'un jeu.
#[derive(Debug, Clone, Default)]
pub struct GameMouse {
    grip: Grip,
    captured: bool,
    /// Le jeu vise à la souris, aucun menu n'est ouvert.
    wanted: bool,
    /// La vue du jeu est à l'écran.
    shown: bool,
    /// La fenêtre de la vue doit passer devant (essai lancé d'une autre fenêtre).
    call_window: bool,
    clicks: Vec<&'static str>,
}

impl GameMouse {
    /// La personne lance l'essai : le jeu prendra la souris dès qu'il en a besoin.
    pub fn play(&mut self) {
        self.grip = Grip::Game;
        self.call_window = true;
    }

    /// La personne elle-même a lancé l'essai, ou joue.
    #[must_use]
    pub fn asked(&self) -> bool {
        self.grip == Grip::Game
    }

    /// Rend la souris et le clavier à l'éditeur, jusqu'au prochain clic dans le jeu.
    pub fn free(&mut self) {
        self.grip = Grip::Editor;
        self.captured = false;
    }

    /// Raccourci [`FREE_KEY`] : rend la souris, ou la redonne au jeu.
    pub fn toggle(&mut self) {
        if self.grip == Grip::Editor {
            self.grip = Grip::Game;
        } else {
            self.free();
        }
    }

    /// La fenêtre du jeu passe derrière une autre : il faudra recliquer dans le jeu.
    pub fn window_left(&mut self) {
        if self.grip == Grip::Game {
            self.grip = Grip::Unasked;
        }
        self.captured = false;
    }

    /// Clic dans la vue pendant l'essai. `true` : il a seulement servi à revenir au jeu.
    pub fn click(&mut self) -> bool {
        let back = self.waiting();
        self.grip = Grip::Game;
        back
    }

    /// Début d'une image de l'interface.
    pub(crate) fn begin(&mut self) {
        self.shown = false;
    }

    /// La vue du jeu est dessinée.
    pub(crate) fn show(&mut self) {
        self.shown = true;
    }

    /// Après l'interface. `running` : l'essai est lancé, même en pause ; `wanted` : le jeu tourne
    /// et vise à la souris ; `focused` : la fenêtre de la vue est au premier plan.
    pub fn update(&mut self, running: bool, wanted: bool, focused: bool) {
        if !running {
            *self = Self::default();
            return;
        }
        self.wanted = wanted;
        self.captured = wanted && focused && self.shown && self.grip == Grip::Game;
        if !self.captured {
            self.clicks.clear();
        }
    }

    /// Le jeu tient la souris : cachée, et ses mouvements tournent la caméra.
    #[must_use]
    pub fn captured(&self) -> bool {
        self.captured
    }

    /// Le jeu attend un clic pour reprendre la main.
    #[must_use]
    pub fn waiting(&self) -> bool {
        !self.captured && (self.grip == Grip::Editor || (self.wanted && self.grip != Grip::Game))
    }

    /// Le clavier et les boutons vont au jeu ; `hovered` : la souris est sur la vue.
    #[must_use]
    pub fn game_has_input(&self, hovered: bool) -> bool {
        self.captured || (hovered && !self.waiting())
    }

    /// Vrai une seule fois après [`Self::play`].
    pub fn take_window_call(&mut self) -> bool {
        std::mem::take(&mut self.call_window)
    }

    /// Bouton pressé pendant que le jeu tient la souris.
    pub fn press(&mut self, button: &'static str) {
        if self.captured {
            self.clicks.push(button);
        }
    }

    /// Boutons pressés depuis la dernière image : ils visent le centre de la vue.
    pub(crate) fn take_clicks(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.clicks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(mouse: &mut GameMouse, wanted: bool, focused: bool) -> bool {
        mouse.begin();
        mouse.show();
        mouse.update(true, wanted, focused);
        mouse.captured()
    }

    #[test]
    fn a_game_that_aims_holds_the_mouse_until_the_shortcut() {
        let mut mouse = GameMouse::default();
        mouse.play();
        assert!(frame(&mut mouse, true, true));
        assert!(mouse.game_has_input(false), "le clavier suit la souris");
        mouse.toggle();
        assert!(!mouse.captured(), "tout de suite");
        assert!(!frame(&mut mouse, true, true));
        assert!(!mouse.game_has_input(true), "l'éditeur a repris la main");
        assert!(mouse.click(), "ce clic ne tire pas");
        assert!(frame(&mut mouse, true, true));
        mouse.toggle();
        mouse.toggle();
        assert!(frame(&mut mouse, true, true), "le raccourci la redonne");
    }

    #[test]
    fn a_menu_a_pause_and_the_end_give_the_mouse_back() {
        let mut mouse = GameMouse::default();
        mouse.play();
        assert!(frame(&mut mouse, true, true));
        assert!(!frame(&mut mouse, false, true), "menu ouvert ou pause");
        assert!(!mouse.waiting() && mouse.game_has_input(true));
        assert!(frame(&mut mouse, true, true), "menu fermé");
        mouse.begin();
        mouse.update(true, true, true);
        assert!(!mouse.captured(), "vue cachée par un autre onglet");
        mouse.update(false, false, true);
        assert!(!frame(&mut mouse, true, true), "nouvel essai, pas demandé");
    }

    #[test]
    fn another_window_takes_the_mouse_back() {
        let mut mouse = GameMouse::default();
        mouse.play();
        assert!(frame(&mut mouse, true, true));
        mouse.window_left();
        assert!(!mouse.captured());
        assert!(!frame(&mut mouse, true, true), "revenir ne suffit pas");
        assert!(mouse.click());
        assert!(frame(&mut mouse, true, true));
    }

    #[test]
    fn a_cursor_game_keeps_its_cursor() {
        let mut mouse = GameMouse::default();
        mouse.play();
        assert!(!frame(&mut mouse, false, true));
        assert!(mouse.game_has_input(true) && !mouse.game_has_input(false));
        assert!(!mouse.click(), "le clic va au jeu");
        mouse.toggle();
        frame(&mut mouse, false, true);
        assert!(!mouse.game_has_input(true));
        assert!(mouse.click());
        assert!(mouse.game_has_input(true));
    }

    #[test]
    fn a_game_started_by_the_ai_leaves_the_mouse_alone() {
        let mut mouse = GameMouse::default();
        assert!(!frame(&mut mouse, true, true));
        assert!(mouse.waiting());
        assert!(mouse.click());
        assert!(frame(&mut mouse, true, true));
    }
}
