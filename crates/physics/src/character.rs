//! Contrôleur de personnage (phase 115) : murs, pentes, marches, saut, position accroupie,
//! plateformes mobiles, en 3D et en 2D.
//!
//! [`Physics3d::move_character`] et [`crate::Physics::move_character`] calculent un pas à
//! partir de la position, de l'[`CharacterState`] et de l'entrée, sans rien garder : le
//! serveur (autorité), les bots et la prédiction du client appellent la même fonction et
//! obtiennent le même résultat sur le même décor.
//!
//! La méthode est celle des jeux de tir classiques : la capsule glisse le long de ce qu'elle
//! touche, essaie de passer au-dessus de ce qui l'arrête (une marche), puis se repose au sol.
//! Les balayages viennent de `rapier`.

use glam::Vec3;
use se_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

use crate::WindStance;
use crate::momentum::{self, CharacterMotion};

/// Écart gardé entre la capsule et le décor (m).
const SKIN: f32 = 0.01;
/// Petite poussée hors d'une surface touchée : le balayage suivant n'y reste pas collé.
const NUDGE: f32 = 5e-4;
/// Une surface dont la normale monte ou descend moins que cela est une paroi.
const WALL_Y: f32 = 0.3;
/// Glissades au plus par déplacement (un coin en demande deux ou trois).
const MAX_SLIDES: usize = 5;
/// Vitesse de chute maximale (m/s), celle d'un corps humain dans l'air.
const MAX_FALL_SPEED: f32 = 55.0;
/// Profondeur (m) où l'on cherche un sol avant de conclure qu'il n'y en a pas.
const GROUND_SEARCH: f32 = 1000.0;
/// Part de l'endurance à retrouver avant de courir à nouveau après un essoufflement.
const SECOND_WIND: f32 = 0.3;

/// Point de vue d'un jeu 2D.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacterView {
    /// Vue de dessus : on marche dans les deux directions, sans gravité.
    #[default]
    TopDown,
    /// Vue de côté (jeu de plateformes) : gravité, saut, pentes et marches.
    Side,
}

/// Réglages d'un personnage. Section `[character]` du `.seserver`, champ `config` du
/// composant `CharacterController`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterConfig {
    /// Rayon de la capsule (m).
    pub radius: f32,
    /// Taille debout (m).
    pub height: f32,
    /// Taille accroupi (m).
    pub crouch_height: f32,
    /// Hauteur de marche franchie sans sauter (m).
    pub step_height: f32,
    /// Pente la plus raide où l'on tient debout (degrés).
    pub max_slope: f32,
    /// Hauteur d'un saut (m).
    pub jump_height: f32,
    /// Gravité (m/s², positive vers le bas).
    pub gravity: f32,
    /// Part de la vitesse gardée en position accroupie (0 à 1).
    pub crouch_speed: f32,
    /// Vitesse de course (touche Maj), en multiple de la vitesse de marche ; 1 = on ne court pas.
    pub sprint_speed: f32,
    /// Accélération pour atteindre la vitesse voulue (m/s²) ; 0 = tout de suite.
    pub acceleration: f32,
    /// Freinage quand on ralentit ou s'arrête (m/s²) ; 0 = tout de suite.
    pub braking: f32,
    /// Endurance : durée de course avant l'essoufflement (s) ; 0 = sans limite.
    pub stamina: f32,
    /// Durée pour retrouver toute l'endurance sans courir (s).
    pub stamina_recovery: f32,
    /// Force de poussée sur les objets (N).
    pub push_force: f32,
    /// Masse (kg), face au vent.
    pub mass: f32,
    /// Frottement des semelles : 0.7 sur un sol sec, 0.4 mouillé, 0.1 sur la glace.
    pub grip: f32,
    /// Surface de traînée debout (m²) ; 0 = le vent ne le pousse pas.
    pub wind_area: f32,
    /// Nerveux (défaut) ou réaliste : élan, arrêt en plusieurs pas, virages et marches à
    /// l'allure d'une personne ; `acceleration` et `braking` ne servent alors pas.
    pub motion: CharacterMotion,
    /// Vue d'un jeu 2D (sans effet en 3D).
    pub view: CharacterView,
}

impl Default for CharacterConfig {
    fn default() -> Self {
        Self {
            radius: 0.3,
            height: 1.8,
            crouch_height: 1.2,
            step_height: 0.35,
            max_slope: 50.0,
            jump_height: 1.0,
            gravity: 9.81,
            crouch_speed: 0.5,
            sprint_speed: 1.0,
            acceleration: 0.0,
            braking: 0.0,
            stamina: 0.0,
            stamina_recovery: 8.0,
            push_force: 400.0,
            mass: 75.0,
            grip: 0.7,
            wind_area: 0.75,
            motion: CharacterMotion::Nervous,
            view: CharacterView::TopDown,
        }
    }
}

impl CharacterConfig {
    /// Réglages d'un personnage de jeu 2D : 1 m de haut, saut de 2 m.
    #[must_use]
    pub fn flat(view: CharacterView) -> Self {
        Self {
            height: 1.0,
            crouch_height: 0.7,
            step_height: 0.25,
            jump_height: 2.0,
            view,
            ..Self::default()
        }
    }

    /// Vérifie les tailles et les limites.
    ///
    /// # Errors
    /// Le réglage fautif, sa valeur et ce qui est attendu.
    pub fn validate(&self) -> Result<(), String> {
        let check = |ok: bool, name: &str, value: f32, expected: &str| {
            if ok && value.is_finite() {
                Ok(())
            } else {
                Err(format!("personnage : {name} = {value} ({expected})"))
            }
        };
        check(
            self.radius > SKIN,
            "radius",
            self.radius,
            "doit dépasser 0.01 m",
        )?;
        check(
            self.crouch_height >= 2.0 * self.radius,
            "crouch_height",
            self.crouch_height,
            "au moins deux fois radius",
        )?;
        check(
            self.height >= self.crouch_height,
            "height",
            self.height,
            "au moins crouch_height",
        )?;
        check(
            (0.0..self.height).contains(&self.step_height),
            "step_height",
            self.step_height,
            "entre 0 et height",
        )?;
        check(
            (0.0..90.0).contains(&self.max_slope),
            "max_slope",
            self.max_slope,
            "entre 0 et 90 degrés",
        )?;
        check(
            self.jump_height >= 0.0,
            "jump_height",
            self.jump_height,
            "doit être ≥ 0",
        )?;
        check(
            self.gravity > 0.0,
            "gravity",
            self.gravity,
            "doit être > 0 (vers le bas)",
        )?;
        check(
            (0.0..=1.0).contains(&self.crouch_speed),
            "crouch_speed",
            self.crouch_speed,
            "entre 0 et 1",
        )?;
        check(
            (1.0..=10.0).contains(&self.sprint_speed),
            "sprint_speed",
            self.sprint_speed,
            "entre 1, on ne court pas, et 10 fois la marche",
        )?;
        check(
            self.acceleration >= 0.0,
            "acceleration",
            self.acceleration,
            "doit être ≥ 0 ; 0 = vitesse voulue tout de suite",
        )?;
        check(
            self.braking >= 0.0,
            "braking",
            self.braking,
            "doit être ≥ 0 ; 0 = arrêt immédiat",
        )?;
        check(
            self.stamina >= 0.0,
            "stamina",
            self.stamina,
            "doit être ≥ 0 ; 0 = sans limite",
        )?;
        check(
            self.stamina_recovery > 0.0,
            "stamina_recovery",
            self.stamina_recovery,
            "doit être > 0",
        )?;
        check(
            self.push_force >= 0.0,
            "push_force",
            self.push_force,
            "doit être ≥ 0",
        )?;
        check(self.mass > 0.0, "mass", self.mass, "doit être > 0")?;
        check(self.grip >= 0.0, "grip", self.grip, "doit être ≥ 0")?;
        check(
            self.wind_area >= 0.0,
            "wind_area",
            self.wind_area,
            "doit être ≥ 0",
        )
    }

    /// Taille actuelle (m).
    #[must_use]
    pub fn height_of(&self, crouched: bool) -> f32 {
        if crouched {
            self.crouch_height
        } else {
            self.height
        }
    }

    /// Prise au vent : accroupi, on en offre moins.
    #[must_use]
    pub fn stance(&self, crouched: bool) -> WindStance {
        WindStance {
            mass: self.mass,
            grip: self.grip,
            area: self.wind_area * self.height_of(crouched) / self.height,
            gravity: self.gravity,
        }
    }

    /// Point (hauteur au-dessus des pieds, m) où l'air pousse.
    #[must_use]
    pub fn wind_height(&self, crouched: bool) -> f32 {
        self.height_of(crouched) * 0.55
    }

    /// Capsule de collision (demi-hauteur du cylindre, rayon, hauteur du centre) : elle
    /// commence à `SKIN` du sol pour que les pieds soient exactement dessus.
    pub(crate) fn capsule(&self, crouched: bool) -> (f32, f32, f32) {
        let height = self.height_of(crouched) - SKIN;
        let half = (height * 0.5 - self.radius).max(0.0);
        (half, self.radius, SKIN + half + self.radius)
    }

    /// Vitesse choisie par le personnage pendant ce pas (m/s) : course, élan, essoufflement.
    /// `pace` : part de l'allure que la pente laisse.
    fn gait(&self, s: &mut CharacterState, input: &CharacterInput, pace: f32, dt: f32) -> Vec3 {
        let mut target = input.wish * pace;
        if s.crouched {
            target *= self.crouch_speed;
        }
        let runs = input.sprint
            && self.sprint_speed > 1.0
            && !s.crouched
            && !s.winded
            && input.wish != Vec3::ZERO;
        if runs {
            target *= self.sprint_speed;
        }
        if self.sprint_speed > 1.0 && self.stamina > 0.0 {
            if runs {
                s.effort = (s.effort + dt).min(self.stamina);
                s.winded = s.effort >= self.stamina;
            } else {
                s.effort = (s.effort - self.stamina * dt / self.stamina_recovery).max(0.0);
                s.winded &= s.effort > self.stamina * (1.0 - SECOND_WIND);
            }
        } else {
            (s.effort, s.winded) = (0.0, false);
        }
        if self.motion == CharacterMotion::Realistic {
            let speed = s.moving.length();
            let heading = input.facing.unwrap_or_else(|| {
                let up = if self.view == CharacterView::TopDown
                    && target.z == 0.0
                    && s.moving.z == 0.0
                {
                    Vec3::Z
                } else {
                    Vec3::Y
                };
                // Presque arrêté, sans direction connue : il part où on lui dit.
                let from = if speed > 0.3 { s.moving } else { target };
                momentum::turn_toward(from, target, up, speed, dt)
            });
            let (now, end) = momentum::step(s.moving, target, heading, dt);
            s.moving = end;
            return now;
        }
        if self.acceleration <= 0.0 && self.braking <= 0.0 {
            s.moving = Vec3::ZERO;
            return target;
        }
        // Freiner ou accélérer : selon que la vitesse voulue est plus petite ou plus grande.
        let slows = target.length_squared() < s.moving.length_squared();
        let rate = if slows {
            self.braking
        } else {
            self.acceleration
        };
        s.moving = if rate > 0.0 {
            s.moving + (target - s.moving).clamp_length_max(rate * dt)
        } else {
            target
        };
        s.moving
    }

    fn walkable_y(&self) -> f32 {
        self.max_slope.to_radians().cos()
    }
}

/// Ce que le personnage garde d'un pas à l'autre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterState {
    /// Vitesse verticale (m/s), nulle au sol.
    pub vertical_speed: f32,
    /// Debout sur un sol praticable.
    pub grounded: bool,
    /// Accroupi (le reste tant que le plafond empêche de se relever).
    pub crouched: bool,
    /// Le bouton de saut était tenu : un appui = un saut.
    pub jump_held: bool,
    /// Le premier pas a eu lieu (voir `floor`).
    pub settled: bool,
    /// Sol de secours : hauteur de départ dans un monde sans sol physique sous le joueur
    /// (scène dont le sol n'est qu'un modèle). Sans objet dès qu'un vrai sol existe dessous.
    pub floor: Option<f32>,
    /// Vitesse du sol porteur (plateforme, véhicule), en m/s.
    pub ground_velocity: Vec3,
    /// Vitesse horizontale donnée par le vent (m/s).
    pub blown: Vec3,
    /// Vitesse prise par ses jambes (m/s), quand `acceleration` ou `braking` est réglé.
    pub moving: Vec3,
    /// Endurance dépensée (s de course) ; 0 = frais.
    pub effort: f32,
    /// Essoufflé : il ne court plus tant qu'il n'a pas récupéré.
    pub winded: bool,
    /// Entité sous les pieds. Propre à chaque machine.
    #[serde(skip)]
    pub ground: Option<Entity>,
}

impl CharacterState {
    /// Un mur arrête l'élan des jambes : seule la vitesse réellement faite reste.
    fn lose_momentum(&mut self, travelled: Vec3) {
        let speed = self.moving.length();
        if speed > 0.0 {
            let heading = self.moving / speed;
            let gone = travelled.dot(heading);
            if gone < speed * 0.9 {
                self.moving = heading * gone.max(0.0);
            }
        }
    }
}

/// Ce que veut le personnage pendant un pas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterInput {
    /// Vitesse voulue dans le plan du sol (m/s) ; en vue de dessus 2D : (x, y, 0).
    pub wish: Vec3,
    /// Bouton de saut tenu.
    pub jump: bool,
    /// Bouton « accroupi » tenu.
    pub crouch: bool,
    /// Bouton de course tenu (sans effet si `sprint_speed` vaut 1).
    pub sprint: bool,
    /// Direction du corps pendant ce pas (réaliste) ; absente, celle de sa vitesse.
    #[serde(skip)]
    pub facing: Option<Vec3>,
    /// Vitesse de l'air autour de lui (m/s), écrite par le moteur à chaque pas.
    #[serde(skip)]
    pub air: Vec3,
}

/// Objet poussé pendant un pas (à appliquer là où la physique fait autorité).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterPush {
    /// Entité poussée.
    pub entity: Entity,
    /// Point de contact.
    pub point: Vec3,
    /// Vitesse voulue dans le sens de la poussée (m/s).
    pub velocity: Vec3,
    /// Impulsion la plus forte permise ce pas (N·s).
    pub max_impulse: f32,
}

/// Eau autour d'un personnage (voir [`crate::Physics3d::set_waters`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterWater {
    /// Hauteur de la surface (m).
    pub surface: f32,
    /// Courant (m/s).
    pub velocity: Vec3,
    /// Densité du liquide (kg/m³).
    pub density: f32,
}

/// Résultat d'un pas.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterStep {
    /// Nouvelle position (celle des pieds en 3D, du centre en 2D).
    pub position: Vec3,
    /// Nouvel état.
    pub state: CharacterState,
    /// Objets dynamiques poussés.
    pub pushes: Vec<CharacterPush>,
    /// Part du trajet que le personnage n'a pas marchée : porté par le sol, bousculé par un
    /// véhicule, en chute. Le reste ne dépasse jamais la vitesse demandée.
    pub carried: Vec3,
}

/// Contact trouvé par un balayage.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Touch {
    /// Part du déplacement parcourue (1 au plus ; un peu négative si l'on était trop près).
    pub fraction: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub entity: Entity,
    /// Vitesse de l'objet touché au point de contact.
    pub velocity: Vec3,
    /// Corps dynamique (se pousse).
    pub dynamic: bool,
}

/// Capsule à tester : demi-hauteur, rayon, hauteur du centre au-dessus de la position.
pub(crate) type Capsule = (f32, f32, f32);

/// Requêtes dont le contrôleur a besoin, en 3D ou en 2D.
pub(crate) trait Space {
    /// Balaye la capsule de `from` à `from + delta`, en gardant `skin` d'écart.
    fn sweep(&self, capsule: Capsule, from: Vec3, delta: Vec3, skin: f32) -> Option<Touch>;
    /// Hauteur et normale du sol sous `from`, sur `depth` mètres.
    fn ray_down(&self, from: Vec3, depth: f32) -> Option<(f32, Vec3)>;
    /// Correction qui sort la capsule de l'obstacle où elle est le plus enfoncée.
    fn penetration(&self, capsule: Capsule, at: Vec3) -> Option<Vec3>;
    /// Eau aux pieds du personnage.
    fn water(&self, _feet: Vec3) -> Option<CharacterWater> {
        None
    }
    /// Part de l'allure que le sol laisse aux pieds (sable, neige, boue).
    fn pace(&self, _feet: Vec3) -> f32 {
        1.0
    }
}

struct Mover<'a, S: Space> {
    space: &'a S,
    config: &'a CharacterConfig,
    capsule: Capsule,
    dt: f32,
    pushes: Vec<CharacterPush>,
}

struct Slide {
    position: Vec3,
    /// Une paroi trop raide a arrêté le déplacement.
    wall: bool,
    /// Un plafond l'a arrêté.
    ceiling: bool,
}

/// Corps humain dans l'eau.
mod body {
    /// Masse d'un adulte (kg) de 1,8 m.
    pub const MASS: f32 = 75.0;
    /// Densité (kg/m³), poumons pleins à moitié : un corps immobile affleure.
    pub const DENSITY: f32 = 985.0;
    /// Traînée d'une personne debout face au courant, et sa largeur (m).
    pub const DRAG: f32 = 1.1;
    pub const WIDTH: f32 = 0.45;
    /// Adhérence des pieds sur un sol mouillé.
    pub const GRIP: f32 = 0.6;
    /// Vitesse d'un nageur ordinaire (m/s).
    pub const SWIM: f32 = 1.3;
    /// Part du corps sous l'eau quand on nage la tête dehors.
    pub const AFLOAT: f32 = 0.85;
    /// Freinage vertical d'un corps plongé (1/s).
    pub const DAMPING: f32 = 4.0;
    /// Plus haut rebord où un nageur se hisse, au-dessus de l'eau (m).
    pub const LEDGE: f32 = 0.7;
}

/// Personnage dans l'eau pendant un pas.
#[derive(Clone, Copy)]
struct Wading {
    water: CharacterWater,
    /// Part du corps sous la surface, de 0 à 1.
    part: f32,
    /// Assez profond pour que les pieds ne touchent plus.
    afloat: bool,
}

impl Wading {
    fn of(water: CharacterWater, feet: f32, height: f32) -> Option<Self> {
        let part = ((water.surface - feet) / height).clamp(0.0, 1.0);
        (part > 0.0).then_some(Self {
            water,
            part,
            afloat: part * water.density / 1000.0 > body::AFLOAT + 0.02,
        })
    }

    /// Vitesse réelle de qui veut aller à `wish` : les jambes (adhérence au sol) ou la nage ne
    /// donnent qu'une certaine vitesse par rapport à l'eau. Au-delà, le courant emporte.
    fn velocity(&self, wish: Vec3, height: f32, gravity: f32, grounded: bool) -> Vec3 {
        let size = height / 1.8;
        let weight = body::MASS * size * size * size * gravity;
        let lift = self.part * self.water.density / body::DENSITY;
        let grip = if grounded {
            body::GRIP * weight * (1.0 - lift).max(0.0)
        } else {
            0.0
        };
        let area = body::WIDTH * size * self.part * height;
        let legs = (2.0 * grip / (self.water.density * body::DRAG * area)).sqrt();
        let swim = if self.part > 0.5 { body::SWIM } else { 0.0 };
        let current = flat(self.water.velocity);
        if grounded || self.afloat || self.part > 0.5 {
            current + (wish - current).clamp_length_max(legs.max(swim))
        } else {
            wish
        }
    }
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Retire de `v` ce qui entre dans la surface de normale `n`.
fn clip(v: Vec3, n: Vec3) -> Vec3 {
    v - n * v.dot(n).min(0.0)
}

impl<S: Space> Mover<'_, S> {
    fn walkable(&self, touch: &Touch) -> bool {
        let limit = self.config.walkable_y();
        if touch.normal.y >= limit {
            return true;
        }
        // Le bas arrondi de la capsule touche l'arête d'une marche de biais : c'est le dessus
        // de la marche, un peu plus loin, qui dit si l'on y tient.
        let outward = flat(touch.normal);
        if touch.normal.y <= 0.0 || outward == Vec3::ZERO {
            return false;
        }
        let from = touch.point - outward.normalize() * 0.02 + Vec3::Y * 0.05;
        self.space
            .ray_down(from, 0.1)
            .is_some_and(|(_, n)| n.y >= limit)
    }

    fn push(&mut self, touch: &Touch, wish: Vec3) {
        if !touch.dynamic {
            return;
        }
        let into = flat(-touch.normal).normalize_or_zero();
        let speed = wish.dot(into);
        if speed > 0.0 && !self.pushes.iter().any(|p| p.entity == touch.entity) {
            self.pushes.push(CharacterPush {
                entity: touch.entity,
                point: touch.point,
                velocity: into * speed,
                max_impulse: self.config.push_force * self.dt,
            });
        }
    }

    /// Déplace la capsule de `delta` en glissant le long des obstacles. `on_ground` : garde
    /// la vitesse horizontale sur une pente praticable et ne grimpe jamais une paroi.
    fn slide(&mut self, from: Vec3, delta: Vec3, on_ground: bool) -> Slide {
        let mut out = Slide {
            position: from,
            wall: false,
            ceiling: false,
        };
        let mut rest = delta;
        let mut walls: [Vec3; MAX_SLIDES] = [Vec3::ZERO; MAX_SLIDES];
        for i in 0..MAX_SLIDES {
            if rest.length_squared() < 1e-10 {
                break;
            }
            let Some(touch) = self.space.sweep(self.capsule, out.position, rest, SKIN) else {
                out.position += rest;
                break;
            };
            out.position += rest * touch.fraction + touch.normal * NUDGE;
            rest *= 1.0 - touch.fraction.max(0.0);
            let n = touch.normal;
            let steep = n.y < self.config.walkable_y();
            if !steep {
                if on_ground {
                    // Pente praticable : même vitesse au sol, la hauteur suit.
                    let h = flat(rest);
                    rest = Vec3::new(h.x, -h.dot(n) / n.y, h.z);
                } else {
                    rest = clip(rest, n);
                }
                continue;
            }
            self.push(&touch, delta / self.dt);
            out.ceiling |= n.y < -0.1;
            // Une paroi raide arrête la marche comme un mur vertical ; seule la chute la suit.
            let wall = flat(n).normalize_or_zero();
            if wall == Vec3::ZERO {
                rest = clip(rest, n);
                continue;
            }
            out.wall = true;
            walls[i] = wall;
            let mut h = clip(flat(rest), wall);
            for other in &walls[..i] {
                if *other != Vec3::ZERO && h.dot(*other) < -1e-6 {
                    // Coin rentrant : il ne reste que l'arête commune aux deux murs.
                    let edge = wall.cross(*other).normalize_or_zero();
                    h = flat(edge * h.dot(edge));
                }
            }
            let v = clip(Vec3::Y * rest.y, n);
            rest = if on_ground { h } else { h + v };
        }
        out
    }

    /// Descend de `depth` au plus. `Some` avec le contact si un sol arrête la capsule.
    fn drop(&self, from: Vec3, depth: f32) -> Option<(Vec3, Touch)> {
        let touch = self
            .space
            .sweep(self.capsule, from, Vec3::NEG_Y * depth, SKIN)?;
        Some((from - Vec3::Y * depth * touch.fraction, touch))
    }

    /// Sol à `depth` au plus sous le personnage, même s'il est collé à une paroi. Le balayage
    /// vers le bas rencontre alors parfois la paroi avant le sol : une capsule un peu plus fine,
    /// qui ne la touche plus, dit ce qu'il y a dessous.
    fn stand(&self, from: Vec3, depth: f32) -> Option<(Vec3, Touch)> {
        let found = self.drop(from, depth)?;
        if found.1.normal.y.abs() > WALL_Y || self.walkable(&found.1) {
            return Some(found);
        }
        let (half, radius, _) = self.capsule;
        let radius = (radius - 2.0 * SKIN).max(0.5 * radius);
        let below = self
            .space
            .sweep(
                (half, radius, SKIN + half + radius),
                from,
                Vec3::NEG_Y * depth,
                SKIN,
            )
            .filter(|touch| self.walkable(touch))
            .map(|touch| (from - Vec3::Y * depth * touch.fraction, touch));
        Some(below.unwrap_or(found))
    }

    /// Hauteur à gravir pour monter sur le rebord devant un nageur, s'il est à sa portée.
    fn ledge(&self, from: Vec3, toward: Vec3, surface: f32) -> Option<f32> {
        let dir = toward.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        self.space
            .sweep(self.capsule, from, dir * self.config.radius, SKIN)?;
        let over = from + dir * (3.0 * self.config.radius);
        let above = Vec3::new(over.x, surface + body::LEDGE, over.z);
        let (ground, normal) = self.space.ray_down(above, body::LEDGE + 0.3)?;
        let rise = ground - from.y + 0.1;
        (normal.y >= self.config.walkable_y() && rise > 0.0).then_some(rise)
    }

    fn walk(&mut self, from: Vec3, delta: Vec3) -> Vec3 {
        let straight = self.slide(from, delta, true);
        if !straight.wall {
            return straight.position;
        }
        let step = self.config.step_height;
        let raise = self
            .space
            .sweep(self.capsule, from, Vec3::Y * step, SKIN)
            .map_or(step, |t| step * t.fraction);
        if raise < SKIN {
            return straight.position;
        }
        let pushes = self.pushes.len();
        let above = self.slide(from + Vec3::Y * raise, delta, true);
        self.pushes.truncate(pushes);
        let dir = delta.normalize_or_zero();
        let gained = (above.position - straight.position).dot(dir);
        if gained <= 1e-3 {
            return straight.position;
        }
        let depth = above.position.y - from.y + SKIN;
        match self.drop(above.position, depth) {
            Some((position, touch))
                if touch.point.y - from.y <= step + SKIN && self.walkable(&touch) =>
            {
                position
            }
            _ => straight.position,
        }
    }
}

/// Place libre pour `capsule` la plus proche de `wanted` : sortie des murs, ou point voisin
/// (spirale de 25 m dans le plan `side`) si l'endroit est plein. `settle` pose au sol.
pub(crate) fn free_place<S: Space>(
    space: &S,
    capsule: Capsule,
    wanted: Vec3,
    side: Vec3,
    settle: impl Fn(Vec3) -> Vec3,
) -> Vec3 {
    let free = |from: Vec3| {
        let mut p = from;
        for _ in 0..16 {
            match space.penetration(capsule, p) {
                Some(out) => p += out * 1.02,
                None => {
                    let p = settle(p);
                    return space.penetration(capsule, p).is_none().then_some(p);
                }
            }
        }
        None
    };
    (0..400)
        .find_map(|i| {
            // Spirale de Fermat : points répartis également, du plus proche au plus loin.
            let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
            free(wanted + (Vec3::X * cos + side * sin) * 1.25 * (i as f32).sqrt())
        })
        .unwrap_or_else(|| settle(wanted))
}

/// Un pas de `dt` secondes. `position` : pieds du personnage (centre en vue de dessus).
pub(crate) fn step<S: Space>(
    space: &S,
    config: &CharacterConfig,
    position: Vec3,
    state: &CharacterState,
    input: &CharacterInput,
    dt: f32,
    top_down: bool,
) -> CharacterStep {
    let mut s = *state;
    let mut p = position;
    let mut mover = Mover {
        space,
        config,
        capsule: if top_down {
            (0.0, config.radius, 0.0)
        } else {
            config.capsule(s.crouched)
        },
        dt,
        pushes: Vec::new(),
    };
    // Le sol ne montera (ou ne descendra) qu'au pas de physique qui suit : on y sera déjà,
    // sinon le personnage flotte ou s'enfonce d'un tick de trajet.
    let lift = s.ground_velocity.y * dt;
    let carrier = (!top_down && s.grounded && lift != 0.0)
        .then(|| mover.drop(p, config.step_height + SKIN))
        .flatten()
        .map(|(_, touch)| touch.entity);
    // La vitesse portée par le sol reste celle du sol, sans faire tomber.
    if s.grounded && s.ground_velocity != Vec3::ZERO {
        p = mover.slide(p, s.ground_velocity * dt, false).position;
        mover.pushes.clear();
    }
    // Un obstacle est venu sur nous (porte, véhicule, plateforme).
    for _ in 0..4 {
        let Some(out) = space.penetration(mover.capsule, p) else {
            break;
        };
        p += out.clamp_length_max(config.radius);
    }
    let set_down = p;
    if top_down {
        s.crouched = false;
        let wish = config.gait(&mut s, input, 1.0, dt);
        let moved = mover.slide_flat(p, wish * dt);
        s.lose_momentum((moved - p) / dt);
        return CharacterStep {
            position: moved,
            state: CharacterState {
                moving: s.moving,
                effort: s.effort,
                winded: s.winded,
                ..CharacterState::default()
            },
            pushes: mover.pushes,
            carried: set_down - position,
        };
    }

    let has_ground = |p: Vec3| {
        space
            .ray_down(p + Vec3::Y * config.step_height, GROUND_SEARCH)
            .is_some()
    };
    if !s.settled {
        s.settled = true;
        s.floor = (!has_ground(p)).then_some(p.y);
    }

    // Accroupi : tout de suite ; debout : s'il y a la place.
    if input.crouch {
        s.crouched = true;
    } else if s.crouched
        && space
            .penetration(config.capsule(false), p + Vec3::Y * NUDGE)
            .is_none()
    {
        s.crouched = false;
    }
    mover.capsule = config.capsule(s.crouched);
    // Une personne ralentit dans un escalier comme dans une pente.
    let ahead = flat(input.wish).normalize_or_zero();
    let pace = if config.motion == CharacterMotion::Realistic && s.grounded && ahead != Vec3::ZERO {
        let ground = |far: f32| {
            let from = p + ahead * far + Vec3::Y * (2.0 * config.step_height);
            space
                .ray_down(from, 4.0 * config.step_height)
                .map(|(y, _)| y)
        };
        // Un mur ou un vide devant n'est pas une pente.
        let slope = |a: f32, b: f32| (b - a) / (momentum::LOOK.0 + momentum::LOOK.1);
        ground(-momentum::LOOK.1)
            .zip(ground(momentum::LOOK.0))
            .map_or(1.0, |(a, b)| momentum::on_slope(slope(a, b)))
    } else {
        1.0
    };
    let pace = if s.grounded {
        pace * space.pace(p)
    } else {
        pace
    };
    let mut wish = flat(config.gait(&mut s, input, pace, dt));

    let asked = wish.length();
    let height = config.height_of(s.crouched);
    let wading = space
        .water(p)
        .and_then(|water| Wading::of(water, p.y, height));
    if let Some(w) = &wading {
        if w.afloat {
            s.grounded = false;
        }
        wish = w.velocity(wish, height, config.gravity, s.grounded);
        if !s.grounded {
            s.ground_velocity = Vec3::ZERO;
        }
        if input.jump
            && !s.jump_held
            && !s.grounded
            && let Some(rise) = mover.ledge(p, flat(input.wish), w.water.surface)
        {
            // Se hisser hors de l'eau : juste l'élan qu'il faut pour passer le rebord.
            s.vertical_speed = (2.0 * config.gravity * rise).sqrt();
        }
    }

    let windy = config.wind_area > 0.0
        && !wading.as_ref().is_some_and(|w| w.afloat)
        && (input.air != Vec3::ZERO || s.blown != Vec3::ZERO);
    if windy {
        let stance = config.stance(s.crouched);
        if s.grounded {
            wish *= stance.walk_factor(wish, input.air);
        }
        // En l'air, on ne marche pas : seul l'élan du corps compte.
        s.blown = stance.blow(s.blown, wish, input.air, s.grounded, dt);
    } else {
        s.blown = Vec3::ZERO;
    }

    if input.jump && !s.jump_held && s.grounded && !s.crouched {
        s.vertical_speed = (2.0 * config.gravity * config.jump_height).sqrt();
        s.grounded = false;
    }
    s.jump_held = input.jump;

    let mut support: Option<Touch> = None;
    let start = p;
    if s.grounded {
        p = mover.walk(p, (wish + s.blown) * dt);
        s.grounded = false;
        if let Some((landed, touch)) = mover.stand(p, config.step_height + SKIN)
            && mover.walkable(&touch)
        {
            p = landed;
            support = Some(touch);
        }
    } else {
        // Trajectoire exacte d'un corps en chute libre.
        let fall = if let Some(w) = &wading {
            // Le nageur se tient la tête dehors ; accroupi il plonge, le saut le fait remonter.
            let afloat = if input.crouch {
                2.0
            } else if input.jump {
                0.7 * body::AFLOAT
            } else {
                body::AFLOAT
            };
            let lift = w.part * w.water.density / 1000.0 / afloat;
            let pull = config.gravity * (lift - 1.0);
            s.vertical_speed = (s.vertical_speed + pull * dt) / (1.0 + body::DAMPING * w.part * dt);
            s.vertical_speed * dt
        } else {
            let fall = s.vertical_speed * dt - 0.5 * config.gravity * dt * dt;
            s.vertical_speed = (s.vertical_speed - config.gravity * dt).max(-MAX_FALL_SPEED);
            fall
        };
        // L'élan d'une plateforme quittée reste.
        let drift = flat(s.ground_velocity + s.blown) * dt;
        let moved = mover.slide(p, wish * dt + drift + Vec3::Y * fall, false);
        p = moved.position;
        let climbed = p.y - start.y;
        if s.vertical_speed > 0.0 && moved.ceiling {
            s.vertical_speed = 0.0;
        }
        if fall < 0.0 {
            match mover.stand(p, 2.0 * SKIN) {
                Some((landed, touch)) if mover.walkable(&touch) => {
                    p = landed;
                    support = Some(touch);
                }
                // Coincé entre deux parois raides : on y tient.
                Some((_, touch)) if climbed > 0.1 * fall => support = Some(touch),
                // Glisse le long d'une paroi : la chute n'accélère pas dans le vide.
                Some(_) => s.vertical_speed = s.vertical_speed.max(climbed / dt),
                None => {}
            }
        }
    }

    // Un mur arrête ce que le vent emporte.
    let speed = s.blown.length();
    if speed > 0.0 {
        let heading = s.blown / speed;
        let gone = (p - start).dot(heading) / dt - wish.dot(heading);
        if gone < speed - 1e-3 {
            s.blown = heading * gone.max(0.0);
        }
    }

    s.lose_momentum(flat(p - start) / dt - s.blown);

    if let Some(touch) = support {
        // Contre une dalle de plusieurs centaines de mètres, le balayage peut finir deux
        // centimètres trop bas ; le rayon, lui, est exact.
        if let Some((ground, _)) =
            space.ray_down(p + Vec3::Y * config.step_height, config.step_height)
        {
            p.y = p.y.max(ground);
        }
        if carrier == Some(touch.entity) {
            p = if lift > 0.0 {
                mover.slide(p, Vec3::Y * lift, false).position
            } else {
                p + Vec3::Y * lift
            };
        }
        s.grounded = true;
        s.vertical_speed = 0.0;
        s.ground_velocity = touch.velocity;
        s.ground = Some(touch.entity);
    } else {
        s.ground = None;
        // Monde sans sol : la hauteur de départ en tient lieu.
        if let Some(floor) = s.floor
            && s.vertical_speed <= 0.0
            && p.y <= floor + config.step_height
            && (p.y <= floor || start.y <= floor)
            && !has_ground(p)
        {
            p.y = floor;
            s.grounded = true;
            s.vertical_speed = 0.0;
            s.ground_velocity = Vec3::ZERO;
        }
    }
    let walked = flat(p - set_down).clamp_length_max(asked * dt);
    CharacterStep {
        position: p,
        state: s,
        pushes: mover.pushes,
        carried: p - position - walked,
    }
}

impl<S: Space> Mover<'_, S> {
    /// Glissade d'une vue de dessus : toutes les surfaces sont des murs.
    fn slide_flat(&mut self, from: Vec3, delta: Vec3) -> Vec3 {
        let (mut p, mut rest) = (from, delta);
        let mut previous: Option<Vec3> = None;
        for _ in 0..MAX_SLIDES {
            if rest.length_squared() < 1e-10 {
                break;
            }
            let Some(touch) = self.space.sweep(self.capsule, p, rest, SKIN) else {
                return p + rest;
            };
            if touch.dynamic {
                let into = -touch.normal;
                self.pushes.push(CharacterPush {
                    entity: touch.entity,
                    point: touch.point,
                    velocity: into * (delta / self.dt).dot(into).max(0.0),
                    max_impulse: self.config.push_force * self.dt,
                });
            }
            p += rest * touch.fraction + touch.normal * NUDGE;
            rest = clip(rest * (1.0 - touch.fraction.max(0.0)), touch.normal);
            if previous.is_some_and(|n| rest.dot(n) < -1e-6) {
                break;
            }
            previous = Some(touch.normal);
        }
        p
    }
}
