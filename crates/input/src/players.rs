use std::collections::{BTreeMap, HashMap, HashSet};

use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};

use gilrs::{Axis, Button};

use crate::{InputMap, InputState, MAX_LOCAL_PLAYERS};

/// Numéro d'une manette, donné par le système à son branchement.
pub type PadId = usize;

/// Changement de place d'une manette, à montrer au joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadChange {
    /// La manette commande maintenant ce joueur (à partir de 1).
    Joined(PadId, u8),
    /// La manette de ce joueur est débranchée.
    Left(PadId, u8),
}

/// Joueurs d'un même écran : chacun a ses entrées, sa manette et son contexte.
///
/// Un seul joueur : le clavier, la souris et toutes les manettes le commandent. À plusieurs :
/// une manette par joueur ; s'il en manque, le premier joueur garde le clavier et la souris.
/// Une place ne change plus de main ensuite : brancher une manette en remplit une vide.
#[derive(Debug, Clone)]
pub struct LocalPlayers {
    states: Vec<InputState>,
    /// Manette de chaque joueur (à plusieurs).
    seats: Vec<Option<PadId>>,
    /// Manettes branchées, dans l'ordre.
    pads: Vec<PadId>,
    /// Ce que chaque manette tient, tel qu'elle l'a annoncé.
    held: BTreeMap<PadId, PadState>,
}

/// Boutons enfoncés et sticks d'une manette.
#[derive(Debug, Clone, Default)]
struct PadState {
    buttons: HashSet<Button>,
    axes: HashMap<Axis, f32>,
}

impl LocalPlayers {
    /// Joueurs prévus par la carte (`[settings] players`).
    #[must_use]
    pub fn new(map: InputMap) -> Self {
        let count = map.settings().players;
        let mut players = Self {
            states: vec![InputState::new(map)],
            seats: vec![None],
            pads: Vec::new(),
            held: BTreeMap::new(),
        };
        players.set_count(count);
        players
    }

    /// Nombre de joueurs.
    #[must_use]
    pub fn count(&self) -> u8 {
        self.states.len() as u8
    }

    /// Change le nombre de joueurs (1 à [`MAX_LOCAL_PLAYERS`]) et redistribue les manettes.
    pub fn set_count(&mut self, count: u8) {
        let count = usize::from(count.clamp(1, MAX_LOCAL_PLAYERS));
        if count == self.states.len() {
            return;
        }
        let map = self.states[0].map().clone();
        for state in &mut self.states {
            state.release_all();
        }
        self.states
            .resize_with(count, || InputState::new(map.clone()));
        self.seats = vec![None; count];
        // Assez de manettes : une chacun. Sinon, le premier joueur prend le clavier.
        let first = usize::from(self.pads.len() < count);
        for (seat, pad) in self.seats.iter_mut().skip(first).zip(&self.pads) {
            *seat = Some(*pad);
        }
    }

    /// Entrées d'un joueur (à partir de 1).
    #[must_use]
    pub fn player(&self, player: u8) -> Option<&InputState> {
        self.states.get(usize::from(player).checked_sub(1)?)
    }

    /// Entrées d'un joueur (à partir de 1), modifiables.
    pub fn player_mut(&mut self, player: u8) -> Option<&mut InputState> {
        self.states.get_mut(usize::from(player).checked_sub(1)?)
    }

    /// Premier joueur (il existe toujours).
    pub fn first_mut(&mut self) -> &mut InputState {
        &mut self.states[0]
    }

    /// Tous les joueurs, du premier au dernier.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut InputState> {
        self.states.iter_mut()
    }

    /// Carte d'actions, commune à tous.
    #[must_use]
    pub fn map(&self) -> &InputMap {
        self.states[0].map()
    }

    /// Remplace la carte de tous les joueurs. Leur nombre ne change que si le jeu modifie son
    /// réglage `players`.
    pub fn set_map(&mut self, map: &InputMap) {
        let count = map.settings().players;
        let changed = self.map().settings().players != count;
        for state in &mut self.states {
            state.set_map(map.clone());
        }
        if changed {
            self.set_count(count);
        }
    }

    /// Manettes de ce joueur : toutes s'il est seul.
    #[must_use]
    pub fn pads_of(&self, player: u8) -> Vec<PadId> {
        if self.states.len() == 1 {
            return if player == 1 {
                self.pads.clone()
            } else {
                Vec::new()
            };
        }
        usize::from(player)
            .checked_sub(1)
            .and_then(|i| self.seats.get(i).copied().flatten())
            .into_iter()
            .collect()
    }

    /// Ce joueur a de quoi jouer : clavier (premier joueur) ou manette.
    #[must_use]
    pub fn has_device(&self, player: u8) -> bool {
        player == 1 || !self.pads_of(player).is_empty()
    }

    fn owner(&self, pad: PadId) -> Option<usize> {
        if self.states.len() == 1 {
            Some(0)
        } else {
            self.seats.iter().position(|s| *s == Some(pad))
        }
    }

    /// Une manette est branchée (ou découverte au lancement). Renvoie la place prise.
    pub fn pad_connected(&mut self, pad: PadId) -> Option<PadChange> {
        if self.pads.contains(&pad) {
            return None;
        }
        self.pads.push(pad);
        if self.states.len() == 1 {
            return Some(PadChange::Joined(pad, 1));
        }
        // Une place sans rien d'abord ; le premier joueur a déjà le clavier.
        let seat = (1..self.seats.len())
            .chain(std::iter::once(0))
            .find(|&i| self.seats[i].is_none())?;
        self.seats[seat] = Some(pad);
        Some(PadChange::Joined(pad, seat as u8 + 1))
    }

    /// Une manette est débranchée : ses entrées sont relâchées, sa place l'attend.
    pub fn pad_disconnected(&mut self, pad: PadId) -> Option<PadChange> {
        let owner = self.owner(pad);
        self.pads.retain(|p| *p != pad);
        let held = self.held.remove(&pad).unwrap_or_default();
        let owner = owner?;
        // Seulement ce qu'elle tenait : une autre manette du même joueur continue.
        for button in held.buttons {
            self.release_button(owner, button);
        }
        for axis in held.axes.into_keys() {
            self.follow_axis(owner, axis);
        }
        self.seats[owner] = None;
        // Une manette en trop (sans place) prend la relève.
        if self.states.len() > 1
            && let Some(spare) = self
                .pads
                .iter()
                .copied()
                .find(|p| !self.seats.contains(&Some(*p)))
        {
            self.seats[owner] = Some(spare);
        }
        Some(PadChange::Left(pad, owner as u8 + 1))
    }

    /// Bouton d'une manette, transmis à son joueur.
    pub fn pad_button(&mut self, pad: PadId, button: Button, pressed: bool) {
        let held = self.held.entry(pad).or_default();
        if pressed {
            held.buttons.insert(button);
        } else {
            held.buttons.remove(&button);
        }
        let Some(owner) = self.owner(pad) else {
            return;
        };
        if pressed {
            self.states[owner].handle_pad_button(button, true);
        } else {
            self.release_button(owner, button);
        }
    }

    /// Relâche un bouton, sauf si une autre manette du même joueur le tient.
    fn release_button(&mut self, owner: usize, button: Button) {
        let still = self
            .held
            .iter()
            .any(|(pad, h)| h.buttons.contains(&button) && self.owner(*pad) == Some(owner));
        if !still {
            self.states[owner].handle_pad_button(button, false);
        }
    }

    /// Donne au joueur la position la plus poussée de cet axe, parmi ses manettes : le stick au
    /// repos d'une manette posée sur la table n'arrête pas celui qu'il tient.
    fn follow_axis(&mut self, owner: usize, axis: Axis) {
        let value = self
            .held
            .iter()
            .filter(|(pad, _)| self.owner(**pad) == Some(owner))
            .filter_map(|(_, h)| h.axes.get(&axis).copied())
            .fold(0.0f32, |a, v| if v.abs() > a.abs() { v } else { a });
        self.states[owner].set_axis(axis, value);
    }

    /// Axe d'une manette, transmis à son joueur.
    pub fn pad_axis(&mut self, pad: PadId, axis: Axis, value: f32) {
        let value = if value.is_finite() { value } else { 0.0 };
        self.held.entry(pad).or_default().axes.insert(axis, value);
        if let Some(owner) = self.owner(pad) {
            self.follow_axis(owner, axis);
        }
    }

    /// Clavier : premier joueur.
    pub fn handle_key_event(&mut self, event: &KeyEvent) {
        self.first_mut().handle_key_event(event);
    }

    /// Bouton de souris : premier joueur.
    pub fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        self.first_mut().handle_mouse_button(button, state);
    }

    /// Molette : premier joueur.
    pub fn handle_scroll(&mut self, delta: MouseScrollDelta) {
        self.first_mut().handle_scroll(delta);
    }

    /// Mouvement de la souris : premier joueur.
    pub fn move_mouse(&mut self, right: f32, down: f32) {
        self.first_mut().move_mouse(right, down);
    }

    /// Relâche tout, pour tous.
    pub fn release_all(&mut self) {
        for state in &mut self.states {
            state.release_all();
        }
    }

    /// Entrées qu'un menu ouvert prend pour lui (voir [`InputState::reserve`]).
    pub fn reserve(&mut self, taken: &[crate::Binding]) {
        for state in &mut self.states {
            state.reserve(taken);
        }
    }

    /// Recalcule les actions de tous les joueurs, `dt` secondes après l'appel précédent.
    pub fn advance(&mut self, dt: f32) {
        for state in &mut self.states {
            state.advance(dt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Binding, PhysicalInput};

    fn players(count: u8, pads: usize) -> LocalPlayers {
        let map = InputMap::new().with(
            "jump",
            [
                Binding::Key("Space".into()),
                Binding::PadButton(Button::South),
            ],
        );
        let mut p = LocalPlayers::new(map);
        for pad in 0..pads {
            p.pad_connected(pad);
        }
        p.set_count(count);
        p
    }

    /// Joueurs qui sautent quand on appuie sur cette manette.
    fn who_jumps(p: &mut LocalPlayers, pad: PadId) -> Vec<u8> {
        p.pad_button(pad, Button::South, true);
        p.advance(0.016);
        let jumping = (1..=p.count())
            .filter(|n| p.player(*n).unwrap().just_pressed("jump"))
            .collect();
        p.pad_button(pad, Button::South, false);
        p.advance(0.016);
        jumping
    }

    #[test]
    fn alone_every_pad_plays() {
        let mut p = players(1, 2);
        assert_eq!(who_jumps(&mut p, 0), [1]);
        assert_eq!(who_jumps(&mut p, 1), [1]);
        assert_eq!(p.pads_of(1), [0, 1]);
    }

    #[test]
    fn four_pads_four_players() {
        let mut p = players(4, 4);
        for pad in 0..4 {
            assert_eq!(who_jumps(&mut p, pad), [pad as u8 + 1]);
        }
        p.first_mut().press(PhysicalInput::Key("Space".into()));
        p.advance(0.016);
        assert!(p.player(1).unwrap().pressed("jump"));
        assert!(!p.player(2).unwrap().pressed("jump"));
    }

    #[test]
    fn missing_pad_gives_the_keyboard_to_player_one() {
        let mut p = players(4, 3);
        for pad in 0..3 {
            assert_eq!(who_jumps(&mut p, pad), [pad as u8 + 2]);
        }
        assert!(p.has_device(1) && p.pads_of(1).is_empty());
        // Une quatrième manette arrive : elle va au premier joueur, personne ne bouge.
        assert_eq!(p.pad_connected(9), Some(PadChange::Joined(9, 1)));
        assert_eq!(who_jumps(&mut p, 9), [1]);
        assert_eq!(who_jumps(&mut p, 0), [2]);
        // Une cinquième n'a pas de place.
        assert_eq!(p.pad_connected(10), None);
        assert!(who_jumps(&mut p, 10).is_empty());
    }

    #[test]
    fn unplugged_pad_releases_and_finds_its_seat_again() {
        let mut p = players(3, 3);
        p.pad_button(1, Button::South, true);
        p.advance(0.016);
        assert!(p.player(2).unwrap().pressed("jump"));
        assert_eq!(p.pad_disconnected(1), Some(PadChange::Left(1, 2)));
        p.advance(0.016);
        assert!(p.player(2).unwrap().just_released("jump"));
        assert!(!p.has_device(2));
        assert_eq!(who_jumps(&mut p, 2), [3], "les autres gardent leur place");
        assert_eq!(p.pad_connected(1), Some(PadChange::Joined(1, 2)));
    }

    /// Un joueur seul, deux manettes branchées : celle qu'on débranche, ou qui dort sur la
    /// table, n'arrête pas l'autre.
    #[test]
    fn a_second_pad_never_stops_the_one_in_use() {
        let map = InputMap::new()
            .with("jump", [Binding::PadButton(Button::South)])
            .with(
                "throttle",
                [Binding::PadAxis {
                    axis: Axis::LeftStickY,
                    positive: true,
                }],
            );
        let mut p = LocalPlayers::new(map);
        p.pad_connected(0);
        p.pad_connected(1);
        p.pad_axis(0, Axis::LeftStickY, 1.0);
        p.pad_button(0, Button::South, true);
        p.pad_button(1, Button::South, true);
        let check = |p: &mut LocalPlayers, what: &str| {
            p.advance(0.016);
            let state = p.player(1).unwrap();
            assert!(
                state.value("throttle") > 0.99,
                "{what} : le stick est lâché"
            );
            assert!(state.pressed("jump"), "{what} : le bouton est lâché");
        };
        p.pad_axis(1, Axis::LeftStickY, 0.03);
        check(&mut p, "stick au repos");
        p.pad_button(1, Button::South, false);
        check(&mut p, "bouton relâché ailleurs");
        p.pad_disconnected(1);
        check(&mut p, "autre manette débranchée");
        p.pad_disconnected(0);
        p.advance(0.016);
        let state = p.player(1).unwrap();
        assert!(state.value("throttle").abs() < 1e-6 && !state.pressed("jump"));
    }
}
