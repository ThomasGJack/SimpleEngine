//! Marche solide des joueurs (phase 115) : ce qui voyage et ce que branche le gameplay.
//!
//! Le réseau ne connaît pas la physique. Le serveur branche un [`ServerWalker`], le client un
//! [`ClientWalker`] ; les deux appellent la même règle (crate `se_walk`). L'état du
//! personnage ([`WalkState`] : vitesse de chute, accroupi, plateforme) voyage exactement dans
//! l'instantané de son joueur, pour que la prédiction reparte du même point que le serveur.

use glam::Vec3;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;

use crate::interpolation::NetPose;
use crate::movement::MoveInput;

/// À pied : saut (même bit que le frein à main).
pub const BUTTON_WALK_JUMP: u8 = 2;
/// À pied : accroupi (même bit que « au pas » : touche Ctrl).
pub const BUTTON_WALK_CROUCH: u8 = 8;
/// À pied : courir (même bit que le sprint d'un véhicule : touche Maj).
pub const BUTTON_WALK_SPRINT: u8 = 4;

/// État d'un personnage entre deux ticks. Composant de l'avatar côté serveur.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct WalkState {
    /// Vitesse verticale (m/s).
    pub vertical_speed: f32,
    /// Au sol.
    pub grounded: bool,
    /// Accroupi.
    pub crouched: bool,
    /// Bouton de saut tenu au tick précédent.
    pub jump_held: bool,
    /// Le personnage a fait son premier pas.
    pub settled: bool,
    /// Hauteur du sol de secours (monde sans sol physique).
    pub floor: Option<f32>,
    /// Sol porteur en mouvement : entité réseau et vitesse (m/s).
    pub ride: Option<(u32, Vec3)>,
    /// Vitesse horizontale donnée par le vent (m/s).
    pub blown: Vec3,
    /// Vitesse prise par ses jambes (m/s), quand le jeu règle une accélération.
    pub moving: Vec3,
    /// Endurance dépensée (s de course).
    pub effort: f32,
    /// Essoufflé : il ne court plus tant qu'il n'a pas récupéré.
    pub winded: bool,
    /// Masse portée (kg) et son volume (litres), écrits par le serveur.
    pub load: [f32; 2],
    /// Les mains prises par ce qu'il porte.
    pub laden: bool,
    /// Depuis combien de temps ses jambes poussent pour sauter (s).
    pub push: f32,
    /// Paroi à laquelle il est accroché.
    pub climb: Option<WalkClimb>,
}

/// Corps accroché à une paroi (`se_physics::Climb`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WalkClimb {
    /// Rang de ce qu'il tient : mur, échelle, tronc, rebord.
    pub kind: u8,
    /// Direction horizontale (X, Z) qui sort de la paroi.
    pub normal: [f32; 2],
    /// Hauteurs des pieds, la plus haute puis la plus basse, que les prises connues permettent.
    pub span: [f32; 2],
    /// Chemin de côté depuis le dernier relevé (m).
    pub drift: f32,
    /// Rebord : ce qui reste à monter, puis à avancer (m).
    pub left: [f32; 2],
}

impl WalkClimb {
    fn numbers(&self) -> [f32; 7] {
        let ([a, b], [c, d], [e, f]) = (self.normal, self.span, self.left);
        [a, b, c, d, self.drift, e, f]
    }
}

const GROUNDED: u8 = 1;
const CROUCHED: u8 = 2;
const JUMP_HELD: u8 = 4;
const SETTLED: u8 = 8;
const FALLING: u8 = 16;
const FLOOR: u8 = 32;
const RIDE: u8 = 64;
const BLOWN: u8 = 128;
/// Second octet, présent seulement si l'un d'eux sert (jeux où l'on court).
const MOVING: u8 = 1;
const EFFORT: u8 = 2;
const WINDED: u8 = 4;
const LOAD: u8 = 8;
const PUSH: u8 = 16;
const CLIMB: u8 = 32;
const LADEN: u8 = 64;

impl WalkState {
    /// Debout sur un sol immobile : l'état ordinaire, qui ne voyage pas.
    pub const STANDING: Self = Self {
        vertical_speed: 0.0,
        grounded: true,
        crouched: false,
        jump_held: false,
        settled: true,
        floor: None,
        ride: None,
        blown: Vec3::ZERO,
        moving: Vec3::ZERO,
        effort: 0.0,
        winded: false,
        load: [0.0; 2],
        laden: false,
        push: 0.0,
        climb: None,
    };

    /// Octets de l'état (1 à 91), nombres en pleine précision.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut flags = 0;
        for (on, bit) in [
            (self.grounded, GROUNDED),
            (self.crouched, CROUCHED),
            (self.jump_held, JUMP_HELD),
            (self.settled, SETTLED),
            (self.vertical_speed != 0.0, FALLING),
            (self.floor.is_some(), FLOOR),
            (self.ride.is_some(), RIDE),
            (self.blown != Vec3::ZERO, BLOWN),
        ] {
            if on {
                flags |= bit;
            }
        }
        let mut out = vec![flags];
        if self.vertical_speed != 0.0 {
            out.extend(self.vertical_speed.to_le_bytes());
        }
        if let Some(floor) = self.floor {
            out.extend(floor.to_le_bytes());
        }
        if let Some((id, v)) = self.ride {
            out.extend(id.to_le_bytes());
            for x in v.to_array() {
                out.extend(x.to_le_bytes());
            }
        }
        if self.blown != Vec3::ZERO {
            out.extend(self.blown.x.to_le_bytes());
            out.extend(self.blown.z.to_le_bytes());
        }
        let mut run = 0;
        for (on, bit) in [
            (self.moving != Vec3::ZERO, MOVING),
            (self.effort != 0.0, EFFORT),
            (self.winded, WINDED),
            (self.load != [0.0; 2], LOAD),
            (self.push != 0.0, PUSH),
            (self.climb.is_some(), CLIMB),
            (self.laden, LADEN),
        ] {
            if on {
                run |= bit;
            }
        }
        if run != 0 {
            out.push(run);
            if run & MOVING != 0 {
                for x in self.moving.to_array() {
                    out.extend(x.to_le_bytes());
                }
            }
            if run & EFFORT != 0 {
                out.extend(self.effort.to_le_bytes());
            }
            if run & LOAD != 0 {
                out.extend(self.load.iter().flat_map(|x| x.to_le_bytes()));
            }
            if run & PUSH != 0 {
                out.extend(self.push.to_le_bytes());
            }
            if let Some(climb) = &self.climb {
                out.push(climb.kind);
                out.extend(climb.numbers().iter().flat_map(|x| x.to_le_bytes()));
            }
        }
        out
    }

    /// Relit [`WalkState::encode`] ; `None` si les octets ne correspondent pas.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&flags, mut rest) = bytes.split_first()?;
        let mut word = || {
            let (head, tail) = rest.split_first_chunk::<4>()?;
            rest = tail;
            Some(*head)
        };
        let mut number = || word().map(f32::from_le_bytes).filter(|x| x.is_finite());
        let has = |bit| flags & bit != 0;
        let mut state = Self {
            grounded: has(GROUNDED),
            crouched: has(CROUCHED),
            jump_held: has(JUMP_HELD),
            settled: has(SETTLED),
            ..Self::default()
        };
        if has(FALLING) {
            state.vertical_speed = number()?;
        }
        if has(FLOOR) {
            state.floor = Some(number()?);
        }
        if has(RIDE) {
            let id = u32::from_le_bytes(word()?);
            let mut number = || word().map(f32::from_le_bytes).filter(|x| x.is_finite());
            state.ride = Some((id, Vec3::new(number()?, number()?, number()?)));
        }
        if has(BLOWN) {
            let mut number = || word().map(f32::from_le_bytes).filter(|x| x.is_finite());
            state.blown = Vec3::new(number()?, 0.0, number()?);
        }
        if let Some((&run, tail)) = rest.split_first() {
            rest = tail;
            if run == 0 || run & !(MOVING | EFFORT | WINDED | LOAD | PUSH | CLIMB | LADEN) != 0 {
                return None;
            }
            fn number(rest: &mut &[u8]) -> Option<f32> {
                let (head, tail) = rest.split_first_chunk::<4>()?;
                *rest = tail;
                Some(f32::from_le_bytes(*head)).filter(|x| x.is_finite())
            }
            let rest = &mut rest;
            if run & MOVING != 0 {
                state.moving = Vec3::new(number(rest)?, number(rest)?, number(rest)?);
            }
            if run & EFFORT != 0 {
                state.effort = number(rest)?;
            }
            if run & LOAD != 0 {
                state.load = [number(rest)?, number(rest)?];
            }
            if run & PUSH != 0 {
                state.push = number(rest)?;
            }
            if run & CLIMB != 0 {
                let (&kind, tail) = rest.split_first()?;
                *rest = tail;
                let mut pair = || Some([number(rest)?, number(rest)?]);
                let (normal, span) = (pair()?, pair()?);
                state.climb = Some(WalkClimb {
                    kind,
                    normal,
                    span,
                    drift: number(rest)?,
                    left: [number(rest)?, number(rest)?],
                });
            }
            state.winded = run & WINDED != 0;
            state.laden = run & LADEN != 0;
        }
        rest.is_empty().then_some(state)
    }
}

/// Marche d'un avatar pendant un tick du serveur.
#[derive(Debug, Clone, Copy)]
pub struct WalkMove {
    /// Entité de l'avatar.
    pub avatar: Entity,
    /// Pose, remplacée par la nouvelle.
    pub pose: NetPose,
    /// État, remplacé par le nouveau.
    pub state: WalkState,
    /// Entrées du tick (deux quand le joueur rattrape un retard).
    pub inputs: [MoveInput; 2],
    /// Nombre d'entrées à appliquer.
    pub count: usize,
    /// Part du trajet que l'avatar n'a pas marchée (portée, poussée, chute), écrite par la
    /// règle de marche.
    pub carried: Vec3,
}

/// Règle de marche du serveur (autorité), branchée avec [`crate::NetServer::set_walker`].
pub trait ServerWalker: Send {
    /// Fait marcher tous les avatars d'un tick (`dt` secondes par entrée, `speed` en m/s).
    fn walk(&mut self, world: &mut World, moves: &mut [WalkMove], dt: f32, speed: f32);

    /// Place libre la plus proche de `pose`, sur le sol (arrivée d'un joueur), et l'état de
    /// marche qui va avec : le client prédit son premier pas à partir de lui. `three_d` :
    /// monde 3D.
    fn place(&mut self, world: &mut World, pose: NetPose, three_d: bool) -> (NetPose, WalkState);

    /// Jusqu'où va une ligne droite de `from` à `to` sans traverser de mur.
    fn reach(&self, world: &World, from: NetPose, to: NetPose) -> NetPose;

    /// Réglages envoyés aux clients à l'arrivée.
    fn config(&self) -> serde_json::Value;

    /// Vitesse de course, en multiple de la vitesse de marche.
    fn sprint(&self) -> f32 {
        1.0
    }
}

/// Plateforme sous les pieds du joueur local, avancée au même rythme que la prédiction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ride {
    /// Entité réseau.
    pub net_id: u32,
    /// Pose au tick prédit.
    pub pose: NetPose,
    /// Vitesse (m/s).
    pub velocity: Vec3,
}

impl Ride {
    /// Avance de `dt` secondes (repère réseau : plan (X, −Z) et hauteur).
    pub fn advance(&mut self, dt: f32) {
        let v = self.velocity;
        self.pose.shift(Vec3::new(v.x, -v.z, v.y) * dt);
    }
}

/// Durée du passage d'une plateforme de son affichage retardé à son affichage prédit (s).
const RIDE_BLEND_SECONDS: f32 = 0.3;

/// Affichage de la plateforme qui porte (ou vient de porter) le joueur local : là où il est
/// prédit, pas avec le retard des autres entités ; passage de l'un à l'autre en douceur.
#[derive(Debug, Clone, Copy, Default)]
pub struct RideView {
    net_id: Option<u32>,
    /// Écart entre la pose prédite et la pose affichée d'ordinaire.
    offset: Vec3,
    /// Part de l'écart appliquée (0 à 1).
    weight: f32,
    /// Écart joueur/plateforme encore à résorber ([`Self::rebase`]).
    slack: Vec3,
}

/// Vitesse de résorption de [`RideView::rebase`] (fraction par seconde, exponentielle).
const SLACK_RATE: f32 = 6.0;

impl RideView {
    /// Plateforme à montrer à la prochaine image.
    #[must_use]
    pub fn net_id(&self, ride: Option<&Ride>) -> Option<u32> {
        ride.map(|r| r.net_id).or(self.net_id)
    }

    /// Un instantané a replacé le joueur et sa plateforme. Le serveur arrondit les deux
    /// positions séparément (8 mm) : sans cela, la plateforme frémirait sous ses pieds.
    /// `before`, `after` : joueur et plateforme prédits avant et après.
    pub fn rebase(&mut self, before: Option<(NetPose, Ride)>, after: Option<(NetPose, Ride)>) {
        let (Some((old, old_ride)), Some((new, new_ride))) = (before, after) else {
            return;
        };
        if old_ride.net_id != new_ride.net_id || self.net_id != Some(new_ride.net_id) {
            return;
        }
        let local = |player: &NetPose, ride: &Ride| player.since(&ride.pose);
        self.slack += local(&new, &new_ride) - local(&old, &old_ride);
    }

    /// Une image. `late` : pose retardée de [`Self::net_id`] ; `back` : temps (s) entre
    /// l'instant affiché du joueur et le tick prédit ; `correction` : écart de prédiction en
    /// train de se résorber.
    pub fn follow(
        &mut self,
        ride: Option<&Ride>,
        late: Option<NetPose>,
        back: f32,
        correction: Vec3,
        dt: f32,
    ) {
        self.slack *= (-SLACK_RATE * dt).exp();
        if let Some(ride) = ride {
            if self.net_id != Some(ride.net_id) {
                *self = Self {
                    net_id: Some(ride.net_id),
                    ..Self::default()
                };
            }
            if let Some(late) = late {
                let mut now = *ride;
                now.advance(-back);
                self.offset = now.pose.since(&late) + correction + self.slack;
            }
        }
        let goal = if ride.is_some() { 1.0 } else { 0.0 };
        let change = dt / RIDE_BLEND_SECONDS;
        self.weight += (goal - self.weight).clamp(-change, change);
        if self.weight <= 0.0 && ride.is_none() {
            self.net_id = None;
        }
    }

    /// Déplace la pose affichée de l'entité `net_id` si c'est la plateforme.
    pub fn apply(&self, net_id: u32, pose: &mut NetPose) {
        if self.net_id == Some(net_id) {
            pose.shift(self.offset * self.weight);
        }
    }
}

/// Règle de marche du client (prédiction), branchée avec [`crate::NetClient::set_walker`].
/// Ce doit être celle du serveur, sinon chaque obstacle provoque une correction.
pub trait ClientWalker: Send {
    /// Réglages reçus du serveur ([`ServerWalker::config`]).
    fn configure(&mut self, config: &serde_json::Value);

    /// Rejoue une entrée. `ride` : plateforme porteuse à cet instant.
    fn walk(
        &mut self,
        pose: &mut NetPose,
        state: &mut WalkState,
        input: MoveInput,
        dt: f32,
        speed: f32,
        ride: Option<&Ride>,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_state_round_trip() {
        let states = [
            WalkState::default(),
            WalkState::STANDING,
            WalkState {
                vertical_speed: -3.25,
                crouched: true,
                jump_held: true,
                settled: true,
                floor: Some(1.5),
                ride: Some((77, Vec3::new(1.0, -2.0, 0.5))),
                blown: Vec3::new(0.5, 0.0, -1.25),
                ..WalkState::default()
            },
            WalkState {
                moving: Vec3::new(3.0, 0.0, -4.5),
                effort: 2.75,
                winded: true,
                ..WalkState::STANDING
            },
            WalkState {
                effort: 1.5,
                load: [12.0, 30.0],
                laden: true,
                push: 0.1,
                climb: Some(WalkClimb {
                    kind: 2,
                    normal: [0.6, -0.8],
                    span: [4.5, 1.25],
                    drift: 0.05,
                    left: [0.5, 0.25],
                }),
                ..WalkState::STANDING
            },
        ];
        for s in states {
            let bytes = s.encode();
            assert_eq!(WalkState::decode(&bytes), Some(s));
            assert_eq!(WalkState::decode(&bytes[..bytes.len() - 1]), None);
        }
        assert_eq!(WalkState::STANDING.encode().len(), 1);
    }
}
