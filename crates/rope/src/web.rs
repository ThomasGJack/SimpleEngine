//! Le calcul : des points reliés par des brins élastiques, avancés ensemble en une seule
//! résolution directe.
//!
//! - Le temps avance par la formule de différentiation rétrograde d'ordre 2 : un câble raide reste
//!   stable à tout pas, et ses oscillations lentes gardent leur fréquence et leur énergie.
//! - Traction, flexion, contact, frottement et corps rigides accrochés sont tous implicites, dans
//!   la même matrice : un crochet d'une tonne au bout d'un câble d'acier ne tremble pas.
//! - Un point sur une surface ronde suit exactement la loi du cabestan, quel que soit le nombre de
//!   points autour ([`grip_on_bend`]).

use glam::{DMat3, DQuat, DVec3};

use crate::reeve::Reeve;
use crate::skyline::Skyline;
use crate::solid::Solid;

/// Part du pas prise par la formule d'ordre 2.
const SECOND_ORDER: f64 = 2.0 / 3.0;
/// Passages de Newton au plus.
const PASSES: usize = 12;
/// Relevé des efforts, une fois les places trouvées.
const LAST: usize = PASSES + 1;
/// Un point qui bouge moins que cela (m) au dernier passage est à sa place.
const SETTLED: f64 = 1e-5;
/// Même chose pour une corde qui ne touche rien : la correction suivante serait mille fois moindre.
const NEAR: f64 = 2e-4;
/// Au-delà (m), le pas est refait en plus petit.
const ROUGH: f64 = 5e-5;
/// Un point pressé par une corde tendue s'enfonce d'un vingtième de rayon au plus.
const HARD: f64 = 20.0;
/// Raideur de contact d'un point qui arrive d'un coup, rapportée à son inertie.
const SUDDEN: f64 = 2000.0;

/// Coupures en deux au plus d'un pas qui n'arrive pas à l'équilibre.
const RETRIES: u32 = 2;
/// Même chose quand un brin est passé dans un solide que rien n'annonçait.
const STRAYS: u32 = 5;
/// Enfoncement (m) d'un brin, en plus de son rayon, au-delà duquel un pas est refait.
const DEEP: f64 = 0.002;
/// Travail (produits de blocs) au plus pour un sous-pas de physique. Une corde en tas ne trouve
/// jamais son équilibre : sans cette borne, elle refaisait chaque pas des dizaines de fois et figeait
/// le jeu. Le travail dépensé, compté et non chronométré, reste le même sur toutes les machines.
pub(crate) const BUDGET: f64 = 1e6;
/// Passages par pas une fois le travail dépensé.
const HURRIED: usize = 3;
/// Vitesse (m/s) qu'aucun point ne dépasse par rapport à ce qui tient la corde : un câble d'acier qui
/// casse fouette moins vite.
pub(crate) const SWIFTEST: f64 = 150.0;
/// Vitesse (m/s, rad/s) qu'une corde peut donner à un corps pendant un pas resté loin de l'équilibre.
const THROWN: f64 = 30.0;
/// Une matrice plus lourde que cela (produits de blocs) ne relie plus les brins éloignés le long de la
/// corde : chacun se voit repoussé par l'autre sans le voir bouger pendant le passage.
const HEAVY: f64 = 2e5;
/// Éloignement (en points) au-delà duquel deux brins ne sont alors plus reliés.
const BAND: usize = 24;
/// Énergie des brins, rapportée à celle de départ, au-delà de laquelle un pas sans équilibre est
/// repris par le calcul de secours.
const OVERSTRETCHED: f64 = 2.0;
/// Temps (s) pendant lequel une corde écrasée par un objet est encore posée par ce calcul.
const CRUSHED: f64 = 1.0;
/// Enfoncement d'un brin dans un autre que ce calcul peut laisser, en part de leur écart.
const THROUGH: f64 = 0.5;
/// Passages du calcul de secours, qui place les points l'un après l'autre.
const PLACINGS: usize = 12;
/// Retours en arrière au plus à chaque passage.
const HALVINGS: usize = 4;
/// Part du travail de départ au-delà de laquelle un pas est jugé trop long.
const OVERSHOOT: f64 = 0.5;
/// Contacts gardés par point : un mur, un sol et une corde voisine.
pub const TOUCHES: usize = 3;
/// Vitesse (m/s) sous laquelle un point posé perd son élan.
const CALM: f64 = 0.05;
/// Passages pendant lesquels les surfaces sont relevées à nouveau.
const FOLLOWED: usize = 4;

/// Vitesse (m/s) à laquelle remonte une corde posée dans un solide.
const RISING: f64 = 0.5;

/// Vitesse moyenne (m/s) sous laquelle l'élan d'une corde n'est pas vérifié.
const BRISK: f64 = 3.0;
/// Écart toléré sur son énergie.
const SPARE_ENERGY: f64 = 1.05;

/// Effort qui fait flamber une tige articulée aux deux bouts, en part de sa raideur sur sa longueur
/// au carré (Euler).
const BUCKLED: f64 = std::f64::consts::PI * std::f64::consts::PI;
/// Raccourcissement à partir duquel un brin plié pousse de tout cet effort.
const FOLDED: f64 = 0.05;

/// Loi d'un brin, par mètre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Law {
    /// Masse (kg/m).
    pub mass: f64,
    /// Raideur en traction (N).
    pub stretch: f64,
    /// Raideur en flexion (N·m²).
    pub bend: f64,
    /// Temps de retard de la traction (s) : elle amortit.
    pub lag: f64,
    /// Part de l'énergie d'un rebond perdue par radian dans les fils qui frottent.
    pub loss: f64,
    /// Rayon (m).
    pub radius: f64,
    /// Fermeté du contact par mètre (N/m²).
    pub firmness: f64,
    /// Frottement contre une surface de même frottement.
    pub friction: f64,
    /// Effort de rupture (N).
    pub strength: f64,
    /// Effort (N) que la corde ne dépasse pas, même quand le calcul s'égare : bien après sa rupture.
    pub most: f64,
    /// Brins qui lâchent un à un.
    pub strands: f64,
    /// Matière enlevée par l'usure (m³ par N·m de frottement).
    pub wear: f64,
    /// Section de matière (m²).
    pub section: f64,
    /// Gaine d'un élastique : allongement où elle se tend, et sa raideur (N).
    pub sheath: Option<(f64, f64)>,
    /// Résiste aussi à la compression (tablier d'un pont).
    pub rigid: bool,
}

impl Law {
    /// Retard de la traction (s) dans une corde longue de `rest` qui porte `tension` : la perte par
    /// oscillation d'un câble ne dépend pas de sa fréquence, tirée de l'allongement sous la charge.
    #[must_use]
    pub fn delay(&self, tension: f64, rest: f64) -> f64 {
        let sway = tension * rest / (self.stretch.max(1.0) * 9.81);
        self.loss * sway.sqrt().min(1.0)
    }

    /// Allongement à partir duquel la corde tirerait deux fois plus que sa rupture.
    pub(crate) fn longest_strain(&self) -> f64 {
        let most = 2.0 * self.strength;
        let plain = most / self.stretch.max(1.0);
        match self.sheath {
            Some((from, sheath)) if plain > from => {
                (most + sheath * from) / (self.stretch + sheath)
            }
            _ => plain,
        }
    }

    /// Effort et raideur par unité d'allongement, pour un allongement `strain` qui change de `rate`
    /// par seconde pendant un pas de `h` secondes.
    pub(crate) fn pull(&self, strain: f64, rate: f64, delay: f64, h: f64) -> (f64, f64) {
        // Les fils qui frottent entre eux n'ajoutent qu'une part de la tension qui les serre.
        let most = 2.0 * self.loss * strain.max(0.0);
        let rubbed = delay * rate;
        let (rubbed, slope) = if rubbed.abs() < most {
            (rubbed, delay / h)
        } else {
            (most.copysign(rubbed), 0.0)
        };
        let mut pull = self.stretch * (strain + self.lag * rate + rubbed);
        let mut stiff = self.stretch * (1.0 + self.lag / h + slope);
        if let Some((from, sheath)) = self.sheath
            && strain > from
        {
            pull += sheath * (strain - from);
            stiff += sheath;
        }
        if pull > self.most && !self.rigid {
            return (self.most, self.most / strain.max(1e-3));
        }
        (pull, stiff)
    }
}

/// Contact d'un point avec un solide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    /// Collider touché.
    pub key: u64,
    /// Vers l'extérieur du solide.
    pub normal: DVec3,
    /// Force normale (N).
    pub push: f64,
    /// Frottement reçu par la corde (N).
    pub rub: DVec3,
    /// Le point glisse.
    pub slips: bool,
    solid: u32,
    point: DVec3,
    /// Plan (point, normale) connu au début du pas.
    born: (DVec3, DVec3),
    /// Force normale à la fin du pas précédent (N).
    load: f64,
    /// Poussait-il au début du pas ?
    was: bool,
    /// Glissement pendant le pas (m).
    slid: f64,
    /// Enfoncement (m) toléré : la corde était déjà dans le solide quand il l'a rencontrée. Il
    /// s'efface peu à peu.
    sunk: f64,
}

/// Point d'une corde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    /// Position (m).
    pub at: DVec3,
    /// Vitesse (m/s).
    pub velocity: DVec3,
    /// Déplacement et changement de vitesse du pas précédent.
    moved: DVec3,
    gained: DVec3,
    /// Masse (kg).
    pub mass: f64,
    /// Masse ajoutée par ce qui n'est pas une corde (tablier).
    pub extra: f64,
    /// Force extérieure (N), hors pesanteur.
    pub load: DVec3,
    /// Le pas précédent ne dit rien du suivant : choc, contact neuf, point créé.
    pub fresh: bool,
    /// Tenu par une attache : ne peut pas être retiré.
    pub held: bool,
    /// Touche une autre corde, ou la même plus loin.
    pub crossed: bool,
    /// Raideur de ses contacts pendant le pas (N/m).
    firm: f64,
    /// Contacts.
    pub touch: [Option<Touch>; TOUCHES],
}

impl Node {
    /// Point au repos.
    #[must_use]
    pub fn new(at: DVec3) -> Self {
        Self {
            at,
            velocity: DVec3::ZERO,
            moved: DVec3::ZERO,
            gained: DVec3::ZERO,
            mass: 0.0,
            extra: 0.0,
            load: DVec3::ZERO,
            fresh: true,
            held: false,
            crossed: false,
            firm: 0.0,
            touch: [None; TOUCHES],
        }
    }

    /// Touche-t-il quelque chose ?
    #[must_use]
    pub fn touches(&self) -> bool {
        self.touch.iter().flatten().any(|t| t.push > 0.0)
    }

    /// Point entre deux autres, à la part `t`.
    #[must_use]
    pub fn between(a: &Self, b: &Self, t: f64) -> Self {
        Self {
            at: a.at.lerp(b.at, t),
            velocity: a.velocity.lerp(b.velocity, t),
            moved: a.moved.lerp(b.moved, t),
            gained: a.gained.lerp(b.gained, t),
            load: DVec3::ZERO,
            fresh: a.fresh || b.fresh,
            ..Self::new(DVec3::ZERO)
        }
    }

    /// Pose et vitesse imposées de l'extérieur.
    pub fn place(&mut self, at: DVec3, velocity: DVec3) {
        (self.at, self.velocity) = (at, velocity);
    }

    /// Part de pas, position et vitesse d'où part le pas implicite.
    fn start(&self, h: f64) -> (f64, DVec3, DVec3) {
        if self.fresh {
            (h, self.at, self.velocity)
        } else {
            (
                h * SECOND_ORDER,
                self.at + self.moved / 3.0,
                self.velocity + self.gained / 3.0,
            )
        }
    }
}

/// Brin entre deux points de la même chaîne.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Points reliés (indices dans la chaîne).
    pub ends: [u32; 2],
    /// Loi, dans [`Chain::laws`].
    pub law: u16,
    /// Longueur sans effort (m).
    pub rest: f64,
    /// Part de la section encore entière ; zéro : coupé.
    pub whole: f64,
    /// Effort (N).
    pub tension: f64,
    /// Longueur d'un arc rapportée à celle de sa corde géométrique, sur une surface ronde.
    pub arc: f64,
    /// Tendu à la fin du pas précédent.
    pub taut: bool,
}

impl Segment {
    /// Coupé ?
    #[must_use]
    pub fn cut(&self) -> bool {
        self.whole <= 0.0
    }
}

/// Raideur en flexion autour d'un point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bend {
    /// Points avant, au milieu, après.
    pub nodes: [u32; 3],
    /// Raideur (N·m²).
    pub stiffness: f64,
    /// Longueurs avant et après le point du milieu (m).
    pub lengths: [f64; 2],
    /// Courbure sans effort (1/m) : un pont est bombé, une corde droite.
    pub rest: DVec3,
}

impl Bend {
    /// Part de chaque point dans l'angle, et longueur courbée (m).
    #[inline(always)]
    fn weights(&self) -> ([f64; 3], f64) {
        let [la, lb] = self.lengths.map(|l| 1.0 / l);
        let span = 0.5 * (self.lengths[0] + self.lengths[1]);
        ([la, -la - lb, lb], span)
    }
}

/// Une corde, ou un pont : des points dans un ordre où les voisins sont proches.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chain {
    /// Points.
    pub nodes: Vec<Node>,
    /// Brins.
    pub segments: Vec<Segment>,
    /// Flexions.
    pub bends: Vec<Bend>,
    /// Lois des brins.
    pub laws: Vec<Law>,
    /// Corde simple : le brin `i` va du point `i` au suivant.
    pub line: bool,
    /// Retard de la traction pendant ce pas (s).
    delay: f64,
    /// Propriétaires des solides ignorés près de chaque bout, si ses contacts ont été relevés.
    pub(crate) watched: Option<[Option<u64>; 2]>,
}

/// Où s'applique une force.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hold {
    /// Point `node` de la chaîne `chain`.
    Node(u32, u32),
    /// Point d'un corps, dans son repère, depuis son centre de masse.
    Body(u32, DVec3),
    /// Point du monde et sa vitesse.
    World(DVec3, DVec3),
}

/// Attache rigide entre deux endroits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    /// Les deux endroits.
    pub ends: [Hold; 2],
    /// Fermeté (N/m).
    pub firmness: f64,
    /// Force reçue par le premier (N).
    pub force: DVec3,
}

/// Articulation entre deux corps de l'îlot (ou un corps et le monde).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    /// Les deux corps ; `None` : le monde.
    pub bodies: [Option<u32>; 2],
    /// Point commun, dans le repère de chaque corps (ou du monde).
    pub at: [DVec3; 2],
    /// Directions de déplacement et axes de rotation bloqués (projecteurs, repère du monde).
    pub locked: [DMat3; 2],
}

/// Corps rigide accroché à une corde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Centre de masse et rotation.
    pub at: DVec3,
    /// Rotation.
    pub turn: DQuat,
    /// Vitesse (m/s).
    pub velocity: DVec3,
    /// Rotation (rad/s).
    pub spin: DVec3,
    /// Masse (kg).
    pub mass: f64,
    /// Inertie dans le repère du corps (kg·m²).
    pub inertia: DMat3,
    /// Accélérations dues à la pesanteur et à ce que la corde ne connaît pas (sol, autres objets).
    pub pull: [DVec3; 2],
    /// Force et moment donnés par les cordes au dernier pas.
    pub felt: [DVec3; 2],
    moved: [DVec3; 2],
    gained: [DVec3; 2],
    fresh: bool,
}

impl Body {
    /// Corps qui commence à tirer sur une corde.
    #[must_use]
    pub fn new(at: DVec3, turn: DQuat, mass: f64, inertia: DMat3) -> Self {
        Self {
            at,
            turn,
            velocity: DVec3::ZERO,
            spin: DVec3::ZERO,
            mass,
            inertia,
            pull: [DVec3::ZERO; 2],
            felt: [DVec3::ZERO; 2],
            moved: [DVec3::ZERO; 2],
            gained: [DVec3::ZERO; 2],
            fresh: true,
        }
    }

    /// Point du corps dans le monde.
    #[must_use]
    pub fn point(&self, local: DVec3) -> DVec3 {
        self.at + self.turn * local
    }

    /// Ce que le corps garde d'un pas à l'autre, repris d'un pas précédent.
    pub fn recall(&mut self, old: &Self) {
        (self.moved, self.gained, self.fresh) = (old.moved, old.gained, old.fresh);
    }

    /// Un choc est passé : le pas précédent ne dit rien du suivant.
    pub fn shaken(&mut self) {
        self.fresh = true;
    }

    fn step(&self, h: f64) -> f64 {
        if self.fresh { h } else { h * SECOND_ORDER }
    }
}

/// Contact entre deux cordes, ou entre deux endroits de la même.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// Chaîne et brin de chaque côté.
    pub sides: [(u32, u32); 2],
    /// Place du contact sur chaque brin.
    pub shares: [f64; 2],
    /// Du second vers le premier.
    pub normal: DVec3,
    /// Force normale (N).
    pub push: f64,
    /// Frottement reçu par le premier (N).
    pub rub: DVec3,
    /// Force normale à la fin du pas précédent (N).
    pub load: f64,
    /// Écart voulu (m) : la somme des rayons, sauf si elles se chevauchaient déjà.
    pub gap: f64,
}

/// Ce que le pas a coûté.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Effort {
    /// Pas restés loin de l'équilibre.
    pub rough: u32,
    /// Passages de Newton.
    pub passes: u32,
    /// Points × passages.
    pub work: u32,
}

/// Cordes et corps qui se tirent les uns les autres : résolus ensemble.
#[derive(Debug, Default, Clone)]
pub struct Web {
    /// Cordes et ponts.
    pub chains: Vec<Chain>,
    /// Corps accrochés ou touchés.
    pub bodies: Vec<Body>,
    /// Attaches.
    pub pins: Vec<Pin>,
    /// Articulations entre corps.
    pub links: Vec<Link>,
    /// Croisements de cordes.
    pub crossings: Vec<Crossing>,
    /// Longueur de corde jusqu'à chaque croisement, de chaque côté (m). Relevée une fois : en tas,
    /// une corde en a des milliers, comparés entre eux.
    pub(crate) arcs: Vec<[f64; 2]>,
    /// Cordes passées dans des poulies.
    pub reeves: Vec<Reeve>,
    /// Pesanteur (m/s²).
    pub gravity: DVec3,
    matrix: Skyline,
    offsets: Vec<usize>,
    next: Vec<DVec3>,
    starts: Vec<(f64, DVec3, DVec3)>,
    turned: Vec<[DVec3; 2]>,
    /// Rotation des corps au passage en cours.
    spun: Vec<DQuat>,
    /// Ce qui ne change pas pendant le pas : part de pas, inertie et déplacement sans effort.
    carried: Vec<Carried>,
    /// Par brin : direction, raideur, et effort prévu par la dernière correction.
    pulls: Vec<(DVec3, f64, f64)>,
    /// Part du pas demandé que fait le pas en cours : moins de un quand il est refait en morceaux.
    part: f64,
    /// Travail qui reste avant de se presser (produits de blocs) ; `None` : sans limite.
    pub(crate) spare: Option<f64>,
    /// Seuls les brins proches le long de la corde sont reliés dans la matrice.
    loose: bool,
    /// Temps (s) pendant lequel la corde compte encore comme un tas écrasé par un objet.
    crushed: f64,
    /// Les croisements entre cordes sont relevés avant chaque pas.
    pub(crate) knotted: bool,
    forces: Vec<DVec3>,
    moves: Vec<DVec3>,
}

/// Mouvement propre d'un corps pendant un pas.
#[derive(Debug, Clone, Copy)]
struct Carried {
    /// Masse et inertie dans le repère du monde, divisées par le carré de la part de pas.
    mass: f64,
    inertia: DMat3,
    /// Déplacement et rotation qu'il aurait sans la corde.
    goal: [DVec3; 2],
}

/// Frottement équivalent d'un point où la corde tourne de `angle` : la tension y est multipliée
/// par `exp(µ·angle)`, comme sur une surface ronde continue.
#[must_use]
pub fn grip_on_bend(friction: f64, angle: f64) -> f64 {
    let half = 0.5 * angle;
    if half < 1e-4 || friction <= 0.0 {
        return friction;
    }
    (friction * half).tanh() / half.min(1.5).tan()
}

fn dot(a: &[DVec3], b: &[DVec3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a.dot(*b)).sum()
}

pub(crate) fn outer(a: DVec3, b: DVec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}

fn cross_matrix(r: DVec3) -> DMat3 {
    DMat3::from_cols(
        DVec3::new(0.0, r.z, -r.y),
        DVec3::new(-r.z, 0.0, r.x),
        DVec3::new(r.y, -r.x, 0.0),
    )
}

/// Inconnues d'un endroit : jusqu'à deux points pesés, ou un corps.
#[derive(Clone, Copy)]
pub(crate) enum Site {
    Nodes([(usize, f64); 2]),
    Body(usize, DVec3),
    Fixed,
}

impl Site {
    fn node(n: usize) -> Self {
        Self::Nodes([(n, 1.0), (n, 0.0)])
    }

    /// Lignes de la matrice (blocs de trois inconnues).
    fn rows(self) -> ([usize; 2], usize) {
        match self {
            Self::Nodes([(a, _), (b, _)]) => ([a, b], 2),
            Self::Body(d, _) => ([d, d + 1], 2),
            Self::Fixed => ([0; 2], 0),
        }
    }

    /// Blocs de trois inconnues et leur bras : le déplacement du lieu est `Σ B δ`.
    pub(crate) fn blocks(self) -> ([(usize, DMat3); 2], usize) {
        let none = (0, DMat3::ZERO);
        match self {
            Self::Nodes([(a, s), (b, t)]) => {
                let one = |n, w| (n, DMat3::from_diagonal(DVec3::splat(w)));
                if t == 0.0 {
                    ([one(a, s), none], 1)
                } else {
                    ([one(a, s), one(b, t)], 2)
                }
            }
            // δ + θ × r = δ − [r] θ
            Self::Body(d, r) => ([(d, DMat3::IDENTITY), (d + 1, -cross_matrix(r))], 2),
            Self::Fixed => ([none, none], 0),
        }
    }
}

/// Force `f` sur `a`, `−f` sur `b` ; `k` : raideur, c'est-à-dire `−∂f/∂(a − b)`.
pub(crate) fn couple(m: &mut Skyline, a: Site, b: Site, k: &DMat3, f: DVec3) {
    let sides = [(a.blocks(), 1.0), (b.blocks(), -1.0)];
    for ((rows, n), s) in &sides {
        for (i, bi) in &rows[..*n] {
            let turned = bi.transpose();
            let g = turned * f * *s;
            m.right[*i] += g;
            let left = turned * *k;
            for ((columns, n), t) in &sides {
                for (j, bj) in &columns[..*n] {
                    if j > i {
                        continue;
                    }
                    m.add_block(*i, *j, &(left * *bj * (s * t)));
                }
            }
        }
    }
}

impl Skyline {
    /// Ces endroits se tirent les uns les autres.
    fn reach_all(&mut self, sites: &[Site]) {
        let rows = |s: &Site| {
            let (rows, n) = s.rows();
            rows.into_iter().take(n)
        };
        if let Some(low) = sites.iter().flat_map(rows).min() {
            (sites.iter().flat_map(rows)).for_each(|row| self.reach(row, low));
        }
    }

    /// Raideur `k` d'un allongement `Σ along · place` commun à plusieurs endroits.
    pub(crate) fn tie(&mut self, sites: &[Site], along: &[DVec3], k: f64) {
        for (a, u) in sites.iter().zip(along) {
            let (rows, n) = a.blocks();
            for (i, bi) in &rows[..n] {
                let left = bi.transpose() * *u;
                for (b, v) in sites.iter().zip(along) {
                    let (columns, n) = b.blocks();
                    for (j, bj) in &columns[..n] {
                        if j > i {
                            continue;
                        }
                        self.add_block(*i, *j, &(outer(left, bj.transpose() * *v) * k));
                    }
                }
            }
        }
    }
}

impl Web {
    /// Vide l'îlot en gardant sa mémoire.
    pub fn clear(&mut self) {
        self.chains.clear();
        self.bodies.clear();
        self.pins.clear();
        self.links.clear();
        self.crossings.clear();
        self.arcs.clear();
        self.knotted = false;
        self.reeves.clear();
    }

    /// Point d'une attache, à sa place actuelle.
    #[must_use]
    pub fn place(&self, hold: Hold) -> DVec3 {
        match hold {
            Hold::Node(c, n) => self.chains[c as usize].nodes[n as usize].at,
            Hold::Body(b, local) => self.bodies[b as usize].point(local),
            Hold::World(p, _) => p,
        }
    }

    pub(crate) fn site(&self, hold: Hold) -> Site {
        match hold {
            Hold::Node(c, n) => Site::node(self.offsets[c as usize] + n as usize),
            Hold::Body(b, local) => {
                let b = b as usize;
                Site::Body(self.body_row(b), self.turn_of(b) * local)
            }
            Hold::World(..) => Site::Fixed,
        }
    }

    fn body_row(&self, b: usize) -> usize {
        self.next.len() + 2 * b
    }

    /// Part du pas demandé que fait le pas en cours.
    pub(crate) fn part(&self) -> f64 {
        self.part
    }

    /// Rotation d'un corps au passage en cours.
    pub(crate) fn turn_of(&self, b: usize) -> DQuat {
        self.spun[b]
    }

    /// Les corps ont tourné : relève leur rotation.
    fn spin(&mut self) {
        self.spun.clear();
        let bodies = self.bodies.iter().zip(&self.turned);
        self.spun
            .extend(bodies.map(|(b, t)| DQuat::from_scaled_axis(t[1]) * b.turn));
    }

    /// Place d'une attache au passage en cours, à la fin du pas de `h`.
    pub(crate) fn reached(&self, hold: Hold, h: f64) -> DVec3 {
        match hold {
            Hold::Node(c, n) => self.next[self.offsets[c as usize] + n as usize],
            Hold::Body(b, local) => {
                let b = b as usize;
                self.bodies[b].at + self.turned[b][0] + self.turn_of(b) * local
            }
            Hold::World(p, v) => p + v * h,
        }
    }

    fn crossing_sites(&self, c: &Crossing) -> [Site; 2] {
        [0, 1].map(|k| {
            let (chain, segment) = c.sides[k];
            let base = self.offsets[chain as usize];
            let ends = self.chains[chain as usize].segments[segment as usize].ends;
            let t = c.shares[k];
            Site::Nodes([
                (base + ends[0] as usize, (1.0 - t).max(1e-9)),
                (base + ends[1] as usize, t.max(1e-9)),
            ])
        })
    }

    /// Le travail permis pour ce sous-pas est-il dépensé ?
    pub(crate) fn is_late(&self) -> bool {
        self.spare.is_some_and(|s| s <= 0.0)
    }

    /// Ce croisement relie-t-il ses deux brins dans la matrice ?
    fn bound(&self, [a, b]: &[Site; 2]) -> bool {
        !self.loose || a.rows().0[0].abs_diff(b.rows().0[0]) <= BAND
    }

    fn reach_crossings(&self, m: &mut Skyline) {
        for c in &self.crossings {
            let sites = self.crossing_sites(c);
            if self.bound(&sites) {
                m.reach_all(&sites);
            } else {
                sites.iter().for_each(|s| m.reach_all(&[*s]));
            }
        }
    }

    /// Prépare les numéros et la forme de la matrice.
    fn lay_out(&mut self, solids: &[Solid]) {
        self.offsets.clear();
        let mut total = 0;
        for chain in &self.chains {
            self.offsets.push(total);
            total += chain.nodes.len();
        }
        self.next.resize(total, DVec3::ZERO);
        self.turned.clear();
        self.turned.resize(self.bodies.len(), [DVec3::ZERO; 2]);
        self.spin();
        let mut m = std::mem::take(&mut self.matrix);
        m.begin(total + 2 * self.bodies.len());
        for b in 0..self.bodies.len() {
            m.reach(total + 2 * b + 1, total + 2 * b);
        }
        let mut reach = |sites: &[Site]| m.reach_all(sites);
        for (chain, base) in self.chains.iter().zip(&self.offsets) {
            let node = |n: u32| Site::node(base + n as usize);
            for s in &chain.segments {
                reach(&s.ends.map(node));
            }
            for b in &chain.bends {
                reach(&b.nodes.map(node));
            }
            for (i, n) in chain.nodes.iter().enumerate() {
                for t in n.touch.iter().flatten() {
                    if let Some(b) = solids.get(t.solid as usize).and_then(|s| s.body) {
                        let body = Site::Body(self.body_row(b as usize), DVec3::ZERO);
                        reach(&[Site::node(base + i), body]);
                    }
                }
            }
        }
        for p in &self.pins {
            reach(&p.ends.map(|e| self.site(e)));
        }
        for sites in self.reeved_sites() {
            reach(&sites);
        }
        for l in &self.links {
            let row = |b: Option<u32>| {
                b.map_or(Site::Fixed, |b| {
                    Site::Body(self.body_row(b as usize), DVec3::ZERO)
                })
            };
            reach(&l.bodies.map(row));
        }
        self.loose = false;
        if !self.crossings.is_empty() {
            m.mark();
            self.reach_crossings(&mut m);
            if m.cost() > HEAVY {
                self.loose = true;
                m.retreat();
                self.reach_crossings(&mut m);
            }
        }
        m.shape();
        self.matrix = m;
    }

    /// Avance d'un pas de `h` secondes. `passed` : temps déjà écoulé depuis le relevé des solides.
    pub fn step(&mut self, h: f64, solids: &[Solid], passed: f64) -> Effort {
        let mut effort = Effort::default();
        self.part = 1.0;
        self.advance(h, solids, passed, 0, &mut effort);
        effort
    }

    /// Un pas ; s'il n'arrive pas à l'équilibre ou passe dans un solide, deux demi-pas de premier
    /// ordre, plus amortis. `depth` : combien de fois le pas demandé a déjà été coupé.
    fn advance(&mut self, h: f64, solids: &[Solid], passed: f64, depth: u32, effort: &mut Effort) {
        self.lay_out(solids);
        self.starts.clear();
        let segments = self.chains.iter().map(|c| c.segments.len()).sum();
        for chain in &mut self.chains {
            chain.delay = chain.laws[0].delay(chain.tension(), chain.rest());
        }
        self.pulls.clear();
        self.pulls.resize(segments, (DVec3::ZERO, 0.0, f64::NAN));
        let nodes = self.chains.iter().flat_map(|c| &c.nodes);
        for (next, node) in self.next.iter_mut().zip(nodes) {
            let start @ (s, from, speed) = node.start(h);
            // Départ de la recherche : la même accélération qu'au pas précédent.
            *next = if node.fresh {
                from + speed * s
            } else {
                node.at + (node.velocity + node.gained) * h
            };
            self.starts.push(start);
        }
        for (turned, b) in self.turned.iter_mut().zip(&self.bodies) {
            let s = b.step(h);
            let k = if b.fresh { 0.0 } else { 1.0 / 3.0 };
            for (i, speed) in [b.velocity, b.spin].into_iter().enumerate() {
                turned[i] = if b.fresh {
                    b.moved[i] * k + (speed + b.gained[i] * k + b.pull[i] * s) * s
                } else {
                    (speed + b.gained[i]) * h
                };
            }
        }
        self.spin();
        self.carried.clear();
        self.carried.extend(self.bodies.iter().map(|body| {
            let s = body.step(h);
            let k = if body.fresh { 0.0 } else { 1.0 / 3.0 };
            let axes = DMat3::from_quat(body.turn);
            let speeds = [body.velocity, body.spin];
            Carried {
                mass: body.mass / (s * s),
                inertia: axes * body.inertia * axes.transpose() * (1.0 / (s * s)),
                goal: [0, 1].map(|i| {
                    body.moved[i] * k + (speeds[i] + body.gained[i] * k + body.pull[i] * s) * s
                }),
            }
        }));
        let mut last = f64::MAX;
        for chain in &mut self.chains {
            chain.harden(h);
        }
        let mut settled = if self.crossings.is_empty() {
            NEAR
        } else {
            SETTLED
        };
        for touch in self.touches() {
            touch.born = (touch.point, touch.normal);
            settled = SETTLED;
        }
        self.lay_down();
        self.assemble(h, solids, passed + h, 0);
        let cost = self.matrix.cost();
        for pass in 1..=PASSES {
            if pass > HURRIED && self.is_late() {
                break;
            }
            if let Some(spare) = &mut self.spare {
                *spare -= cost;
            }
            effort.passes += 1;
            effort.work += self.next.len() as u32;
            self.forces.clone_from(&self.matrix.right);
            if !self.matrix.solve() {
                break;
            }
            let moved = self
                .matrix
                .right
                .iter()
                .fold(0.0_f64, |m, x| m.max(x.abs().max_element()));
            self.moves.clone_from(&self.matrix.right);
            self.shift(1.0);
            last = moved;
            if moved < settled {
                last = 0.0;
                break;
            }
            self.assemble(h, solids, passed + h, pass);
            // Travail des forces le long de la correction : s'il s'inverse nettement, le pas a
            // sauté par-dessus l'équilibre (point parti trop loin en glissant), et on revient.
            let before = dot(&self.forces, &self.moves);
            let mut share = 1.0;
            for _ in 0..HALVINGS {
                let after = dot(&self.matrix.right, &self.moves);
                if after > -OVERSHOOT * before || before <= 0.0 {
                    break;
                }
                let new = share * (before / (before - after)).clamp(0.1, 0.7);
                self.shift(new - share);
                share = new;
                self.assemble(h, solids, passed + h, pass);
            }
        }
        let rough = last > ROUGH;
        let again = rough && depth < RETRIES;
        let spare = !self.is_late();
        if spare && (again || (depth < STRAYS && self.strays(h, solids, passed + h, rough))) {
            for touch in self.touches() {
                (touch.point, touch.normal) = touch.born;
                touch.push = touch.load;
            }
            for crossing in &mut self.crossings {
                crossing.push = crossing.load;
            }
            for node in self.chains.iter_mut().flat_map(|c| &mut c.nodes) {
                node.fresh = true;
            }
            for body in &mut self.bodies {
                body.fresh = true;
            }
            let (h, part) = (0.5 * h, self.part);
            for start in [passed, passed + h] {
                self.look_again(h, solids, start);
                self.part = 0.5 * part;
                self.advance(h, solids, start, depth + 1, effort);
            }
            self.part = part;
            return;
        }
        // Un tas qu'un objet écrase le reste un moment, même entre deux contacts avec lui.
        if rough && self.is_pressed(solids) {
            self.crushed = CRUSHED;
        } else if !rough {
            self.crushed = (self.crushed - h).max(0.0);
        }
        let crushed = self.crushed > 0.0;
        if rough && (crushed || self.is_late() || self.is_overstretched(h)) {
            let (found, starts) = (self.next.clone(), self.starts.clone());
            let crossed = self.deepest_crossing();
            let kept = self.stored(|i| found[i]);
            self.fall_back(h);
            // Ailleurs que dans un tas écrasé, gardé seulement s'il détend la corde sans la passer au
            // travers d'une autre.
            let tighter = self.stored(|i| self.next[i]) > kept;
            if !crushed && (tighter || self.deepest_crossing() > crossed.max(THROUGH)) {
                (self.next, self.starts) = (found, starts);
            }
        }
        // Efforts à la place trouvée.
        self.assemble(h, solids, passed + h, LAST);
        if rough {
            self.rein_in(h);
            effort.rough += 1;
        }
        self.keep_energy(h, solids, passed + h);
        self.hold_bodies(h);
        self.finish(h);
    }

    /// Relève à nouveau contacts et croisements : la corde a bougé depuis, ou son pas est plus court.
    fn look_again(&mut self, h: f64, solids: &[Solid], passed: f64) {
        if solids.is_empty() || self.chains.iter().all(|c| c.watched.is_none()) {
            return;
        }
        let last = |chains: &[Chain], c: u32| chains[c as usize].nodes.len() as u32 - 1;
        let ends: Vec<bool> = (self.pins.iter().flat_map(|p| p.ends))
            .map(|e| matches!(e, Hold::Node(c, n) if n > 0 && n == last(&self.chains, c)))
            .collect();
        let old = if self.knotted {
            self.knots()
        } else {
            Vec::new()
        };
        for chain in &mut self.chains {
            if let Some(skip) = chain.watched {
                chain.watch(solids, &self.bodies, (h, passed), skip);
            }
        }
        if self.knotted {
            self.find_crossings(h, &old);
        }
        // Des points ont pu s'ajouter : le dernier a changé de rang.
        for (end, moved) in self.pins.iter_mut().flat_map(|p| &mut p.ends).zip(ends) {
            if let (Hold::Node(c, n), true) = (end, moved) {
                *n = last(&self.chains, *c);
            }
        }
    }

    /// Un brin a-t-il fini dans un solide, ou un point l'a-t-il traversé, loin de ce que le relevé
    /// des contacts prévoyait ? `now` : temps écoulé à la fin du pas ; `rough` : le pas est resté
    /// loin de l'équilibre.
    fn strays(&mut self, h: f64, solids: &[Solid], now: f64, rough: bool) -> bool {
        if solids.is_empty() {
            return false;
        }
        let kept = rough.then(|| (self.next.clone(), self.starts.clone()));
        if rough {
            self.rein_in(h);
        }
        let found = self.finds_stray(h, solids, now);
        if let Some(kept) = kept {
            (self.next, self.starts) = kept;
        }
        found
    }

    fn finds_stray(&self, h: f64, solids: &[Solid], now: f64) -> bool {
        // Pose de chaque solide au début et à la fin du pas, si un brin en a besoin.
        let poses = |solid: &Solid| match solid.body {
            Some(b) => {
                let (body, b) = (&self.bodies[b as usize], b as usize);
                [
                    solid.carried(body.at, body.turn),
                    solid.carried(body.at + self.turned[b][0], self.turn_of(b)),
                ]
            }
            None => [solid.pose(now - h), solid.pose(now)],
        };
        for (chain, base) in self.chains.iter().zip(&self.offsets) {
            let Some(skip) = chain.watched else { continue };
            for s in chain.segments.iter().filter(|s| !s.cut()) {
                let ends = s.ends.map(|e| &chain.nodes[e as usize]);
                let there = s.ends.map(|e| self.next[base + e as usize]);
                let radius = chain.laws[usize::from(s.law)].radius;
                let deep = radius + DEEP;
                // Le relevé des contacts a déjà regardé le mouvement prévu.
                let gone = |k: usize| there[k].distance(ends[k].at + ends[k].velocity * h);
                if gone(0).max(gone(1)) < 0.5 * deep {
                    continue;
                }
                let low = (ends[0].at.min(ends[1].at)).min(there[0].min(there[1]));
                let high = (ends[0].at.max(ends[1].at)).max(there[0].max(there[1]));
                for solid in solids {
                    if skip.contains(&Some(solid.owner)) {
                        continue;
                    }
                    let [before, after] = poses(solid);
                    let bounds = solid.shape.compute_aabb(&after);
                    if crate::solid::d(bounds.mins).cmpgt(high).any()
                        || crate::solid::d(bounds.maxs).cmplt(low).any()
                    {
                        continue;
                    }
                    if let Some((_, near)) = solid.closest_on(&after, (there[0], there[1]), -deep)
                        && near.distance < -deep
                    {
                        // Déjà enfoncé d'autant : un pas plus court n'y changerait rien.
                        let old = solid.closest_on(&before, (ends[0].at, ends[1].at), f64::MAX);
                        if old.is_none_or(|(_, old)| near.distance < old.distance - 0.5 * deep) {
                            return true;
                        }
                    }
                    // Traversé d'un coup : ni le départ ni l'arrivée ne le montrent.
                    let inverse = before.inverse();
                    let through = |t: f64| {
                        let from = crate::solid::r(ends[0].at.lerp(ends[1].at, t));
                        let from = crate::solid::d(after * (inverse * from));
                        let to = there[0].lerp(there[1], t);
                        let outside = solid
                            .nearest(&after, to, DVec3::ZERO)
                            .is_some_and(|near| near.distance > 0.0);
                        outside
                            && from.distance(to) > deep
                            && solid.crossing(&after, from, to).is_some()
                    };
                    if [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().any(through) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Un objet mobile touche la corde.
    fn is_pressed(&self, solids: &[Solid]) -> bool {
        let nodes = self.chains.iter().flat_map(|c| &c.nodes);
        let mut touches = nodes.flat_map(|n| n.touch.iter().flatten());
        touches.any(|t| (solids.get(t.solid as usize)).is_some_and(|s| s.body.is_some()))
    }

    /// Les brins gardent bien plus d'énergie que la corde et les corps n'en avaient à donner.
    fn is_overstretched(&self, h: f64) -> bool {
        if !self.reeves.is_empty() || self.chains.iter().any(|c| !c.line) {
            return false;
        }
        let nodes: Vec<&Node> = self.chains.iter().flat_map(|c| &c.nodes).collect();
        let mut had = self.stored(|i| nodes[i].at);
        for (node, next) in nodes.iter().zip(&self.next) {
            had += 0.5 * node.mass * node.velocity.length_squared();
            let way = *next - node.at;
            had += way.dot(self.gravity * node.mass + node.load).max(0.0);
        }
        for (b, way) in self.bodies.iter().zip(&self.turned) {
            let axes = DMat3::from_quat(b.turn);
            let inertia = axes * b.inertia * axes.transpose();
            had += 0.5 * (b.mass * b.velocity.length_squared() + b.spin.dot(inertia * b.spin));
            had += (b.pull[0] * b.mass).dot(way[0]).max(0.0);
        }
        for pin in &self.pins {
            if let Hold::World(_, v) = pin.ends[1] {
                had += (v * h).dot(pin.force).abs();
            }
        }
        self.stored(|i| self.next[i]) > OVERSTRETCHED * had
    }

    /// Plus grand enfoncement d'un brin dans un autre, en part de l'écart qu'ils doivent garder.
    fn deepest_crossing(&self) -> f64 {
        let place = |site: Site| match site {
            Site::Nodes(s) => {
                Some((s.iter()).fold(DVec3::ZERO, |p, (n, w)| p + self.next[*n] * *w))
            }
            _ => None,
        };
        (self.crossings.iter())
            .filter_map(|c| {
                let [a, b] = self.crossing_sites(c);
                Some(1.0 - c.normal.dot(place(a)? - place(b)?) / c.gap)
            })
            .fold(0.0, f64::max)
    }

    /// Un pas arrêté avant l'équilibre laisse des brins étirés par le calcul seul, et cet étirement
    /// relancerait la corde au pas suivant avec des centaines de fois son énergie. Le pas est alors
    /// refait pour les points seuls : chacun part sur son élan, puis brins, croisements et surfaces
    /// le ramènent à sa place, l'un après l'autre. Moins juste, mais rien ne peut s'y emballer.
    fn fall_back(&mut self, h: f64) {
        if !self.reeves.is_empty() || self.chains.iter().any(|c| !c.line) {
            return;
        }
        let mut held = vec![false; self.next.len()];
        let nodes = self.chains.iter().flat_map(|c| &c.nodes);
        for ((next, start), node) in self.next.iter_mut().zip(&mut self.starts).zip(nodes) {
            let fall = self.gravity + node.load / node.mass.max(1e-9);
            *next = node.at + (node.velocity + fall * h) * h;
            *start = (h, node.at, node.velocity);
        }
        for pin in &self.pins {
            let ends = pin.ends;
            for (k, hold) in ends.into_iter().enumerate() {
                if let Hold::Node(c, n) = hold
                    && !matches!(ends[1 - k], Hold::Node(..))
                {
                    let i = self.offsets[c as usize] + n as usize;
                    held[i] = true;
                    self.next[i] = self.reached(ends[1 - k], h);
                }
            }
        }
        // Plus le point est lourd, moins il bouge ; un bout attaché suit ce qui le tient.
        let light: Vec<f64> = (self.chains.iter().flat_map(|c| &c.nodes).zip(&held))
            .map(|(n, held)| if *held { 0.0 } else { 1.0 / n.mass.max(1e-9) })
            .collect();
        for _ in 0..PLACINGS {
            // Un brin trop long rend la moitié de ce qui le tend, sinon il garderait pour toujours, dans
            // un tas, une tension que rien n'équilibre ; un brin déjà replié ne se tasse pas plus.
            for (chain, base) in self.chains.iter().zip(&self.offsets) {
                let strain = |s: &Segment| {
                    let [a, b] = s.ends.map(|e| chain.nodes[e as usize].at);
                    a.distance(b) * s.arc / s.rest - 1.0
                };
                for s in chain.segments.iter().filter(|s| !s.cut()) {
                    let [a, b] = s.ends.map(|e| base + e as usize);
                    let (away, sum) = (self.next[b] - self.next[a], light[a] + light[b]);
                    let long = away.length();
                    let had = strain(s);
                    let most = (1.0 + 0.5 * had.max(0.0)) * s.rest / s.arc;
                    let least = (1.0 + had.min(-0.1)) * s.rest / s.arc;
                    let most = long.clamp(least, most);
                    if long != most && sum > 0.0 && long > 1e-9 {
                        let back = away * ((long - most) / (long * sum));
                        self.next[a] += back * light[a];
                        self.next[b] -= back * light[b];
                    }
                }
            }
            for c in &self.crossings {
                let [a, b] = self.crossing_sites(c);
                let (Site::Nodes(a), Site::Nodes(b)) = (a, b) else {
                    continue;
                };
                let place = |s: &[(usize, f64); 2]| {
                    (s.iter()).fold(DVec3::ZERO, |p, (n, w)| p + self.next[*n] * *w)
                };
                let depth = c.gap - c.normal.dot(place(&a) - place(&b));
                let sum: f64 = (a.iter().chain(&b)).map(|(n, w)| w * w * light[*n]).sum();
                if depth <= 0.0 || sum <= 0.0 {
                    continue;
                }
                let push = c.normal * (depth / sum);
                a.iter()
                    .for_each(|(n, w)| self.next[*n] += push * (*w * light[*n]));
                b.iter()
                    .for_each(|(n, w)| self.next[*n] -= push * (*w * light[*n]));
            }
            let mut i = 0;
            for chain in &self.chains {
                let law = &chain.laws[0];
                for node in &chain.nodes {
                    for t in node.touch.iter().flatten().filter(|_| !held[i]) {
                        let here = self.next[i];
                        let depth = law.radius - t.sunk - t.normal.dot(here - t.point);
                        if depth <= 0.0 {
                            continue;
                        }
                        let slide = here - node.at;
                        let slide = slide - t.normal * t.normal.dot(slide);
                        let rubbed = (law.friction * depth).min(slide.length());
                        self.next[i] += t.normal * depth - slide.normalize_or_zero() * rubbed;
                    }
                    i += 1;
                }
            }
        }
    }

    /// L'équilibre n'a pas été trouvé : aucun point ne sort du pas plus vite que ce qui l'entoure
    /// n'allait en y entrant, à la pesanteur près.
    fn rein_in(&mut self, h: f64) {
        let bodies = (self.bodies.iter()).map(|b| b.velocity.length() + b.spin.length());
        let around = bodies.fold(0.0, f64::max);
        // Un corps tiré par un calcul qui s'égare ne devient pas un boulet.
        let most = around.max(THROWN) + 2.0 * self.gravity.length() * h;
        for (b, body) in self.bodies.iter_mut().enumerate() {
            let (s, k) = (body.step(h), if body.fresh { 0.0 } else { 1.0 / 3.0 });
            let speeds = [0, 1].map(|i| (self.turned[b][i] - body.moved[i] * k) / s);
            if !speeds.iter().all(|v| v.length() <= most) {
                let calm = |v: DVec3| {
                    if v.is_finite() {
                        v.clamp_length_max(most) * h
                    } else {
                        DVec3::ZERO
                    }
                };
                self.turned[b] = speeds.map(calm);
                body.fresh = true;
            }
        }
        self.spin();
        let mut i = 0;
        for chain in &self.chains {
            let own = chain.nodes.iter().map(|n| n.velocity.length());
            let fall = 2.0 * self.gravity.length() * h;
            let most = own.fold(around, f64::max) + fall;
            let (mut had, mut has) = (0.0, 0.0);
            let first = i;
            for node in &chain.nodes {
                let (s, from, _) = self.starts[i];
                let speed = (self.next[i] - from) / s;
                if speed.length() > most || !speed.is_finite() {
                    let speed = if speed.is_finite() {
                        speed
                    } else {
                        DVec3::ZERO
                    };
                    self.next[i] = node.at + speed.clamp_length_max(most) * h;
                    self.starts[i] = (h, node.at, node.velocity);
                }
                let (s, from, _) = self.starts[i];
                let before = node.velocity.length().max(around) + fall;
                had += node.mass * before * before;
                has += node.mass * ((self.next[i] - from) / s).length_squared();
                i += 1;
            }
            // Ni, tous ensemble, avec plus d'élan qu'ils n'en avaient : un tas qui se débat sans
            // trouver sa place s'emballerait de pas en pas.
            if self.is_late() && has > had {
                let share = (had / has).sqrt();
                for (k, node) in chain.nodes.iter().enumerate() {
                    let (s, from, _) = self.starts[first + k];
                    let speed = (self.next[first + k] - from) / s;
                    self.next[first + k] = node.at + speed * share * h;
                    self.starts[first + k] = (h, node.at, node.velocity);
                }
            }
        }
    }

    fn touches(&mut self) -> impl Iterator<Item = &mut Touch> {
        let nodes = self.chains.iter_mut().flat_map(|c| &mut c.nodes);
        nodes.flat_map(|n| n.touch.iter_mut().flatten())
    }

    /// Déplace points et corps d'une part de la correction trouvée.
    fn shift(&mut self, share: f64) {
        for (next, d) in self.next.iter_mut().zip(&self.moves) {
            *next += *d * share;
        }
        let mut rank = 0;
        for (chain, base) in self.chains.iter().zip(&self.offsets) {
            for s in &chain.segments {
                let (unit, along, guess) = &mut self.pulls[rank];
                rank += 1;
                let [a, b] = s.ends.map(|e| self.moves[base + e as usize]);
                *guess += *along * unit.dot(b - a) * share;
            }
        }
        let bodies = self.moves[self.next.len()..].as_chunks::<2>().0;
        for (turned, d) in self.turned.iter_mut().zip(bodies) {
            turned[0] += d[0] * share;
            turned[1] += d[1] * share;
        }
        self.spin();
    }

    /// Part de la matrice commune à tous les passages : inerties et flexions.
    fn lay_down(&mut self) {
        let mut m = std::mem::take(&mut self.matrix);
        m.clear();
        let nodes = self.chains.iter().flat_map(|c| &c.nodes);
        for (i, (node, (s, ..))) in nodes.zip(&self.starts).enumerate() {
            m.add_even(i, i, node.mass / (s * s));
        }
        for (b, body) in self.carried.iter().enumerate() {
            let row = self.body_row(b);
            m.add_even(row, row, body.mass);
            m.add_block(row + 1, row + 1, &body.inertia);
        }
        for (chain, base) in self.chains.iter().zip(&self.offsets) {
            for b in chain.bends.iter().filter(|b| b.stiffness > 0.0) {
                let n = b.nodes.map(|n| base + n as usize);
                let (weights, span) = b.weights();
                let stiff = b.stiffness / span;
                for i in 0..3 {
                    for j in (0..3).filter(|j| n[*j] <= n[i]) {
                        m.add_even(n[i], n[j], stiff * weights[i] * weights[j]);
                    }
                }
            }
        }
        m.keep();
        self.matrix = m;
    }

    /// Matrice et forces au passage en cours. Relève aussi efforts et contacts.
    fn assemble(&mut self, h: f64, solids: &[Solid], now: f64, pass: usize) {
        let mut m = std::mem::take(&mut self.matrix);
        if pass == LAST {
            // Il ne reste qu'à relever efforts et contacts : la matrice ne sert plus.
            self.pull_segments(&mut m, h, false);
            self.hold(&mut m, h, false);
            self.pull_reeves(&mut m, h, true);
            self.touch(&mut m, h, solids, now, pass);
            self.cross(&mut m, pass);
            self.matrix = m;
            return;
        }
        m.restore();
        let mut i = 0;
        for chain in &self.chains {
            for node in &chain.nodes {
                let (s, from, speed) = self.starts[i];
                let inertia = node.mass / (s * s);
                let force = (from + speed * s - self.next[i]) * inertia
                    + self.gravity * node.mass
                    + node.load;
                m.right[i] += force;
                i += 1;
            }
        }
        for (b, body) in self.carried.iter().enumerate() {
            let row = self.body_row(b);
            let gap = [0, 1].map(|i| body.goal[i] - self.turned[b][i]);
            m.right[row] += gap[0] * body.mass;
            m.right[row + 1] += body.inertia * gap[1];
        }
        self.pull_segments(&mut m, h, true);
        self.bend(&mut m);
        self.hold(&mut m, h, true);
        self.pull_reeves(&mut m, h, false);
        self.touch(&mut m, h, solids, now, pass);
        self.cross(&mut m, pass);
        self.matrix = m;
    }

    fn pull_segments(&mut self, m: &mut Skyline, h: f64, full: bool) {
        let mut pulls = std::mem::take(&mut self.pulls);
        let mut rank = 0;
        for (chain, base) in self.chains.iter_mut().zip(&self.offsets) {
            let common = chain.delay;
            for s in &mut chain.segments {
                let pull = &mut pulls[rank];
                rank += 1;
                pull.1 = 0.0;
                if s.cut() {
                    s.tension = 0.0;
                    continue;
                }
                let law = &chain.laws[usize::from(s.law)];
                let [a, b] = s.ends.map(|e| base + e as usize);
                let away = self.next[b] - self.next[a];
                let length = away.length().max(1e-9);
                let unit = away / length;
                let [p, q] = s.ends.map(|e| chain.nodes[e as usize].at);
                let rate = (length - p.distance(q)) * s.arc / (s.rest * h);
                let strain = length * s.arc / s.rest - 1.0;
                let delay = if chain.line { common } else { 0.0 };
                let (tension, slope) = law.pull(strain, rate, delay, h);
                let (mut tension, slope) = (tension * s.whole, slope * s.whole);
                if tension <= 0.0 && !law.rigid {
                    s.tension = 0.0;
                    // Plus court que sa longueur, un brin est plié en arc, plus fin que les points ne
                    // le montrent : il pousse ses bouts comme une tige qui a flambé.
                    // Ailleurs que sur un appui, son poids la détend déjà.
                    let laid = s.ends.iter().any(|e| chain.nodes[*e as usize].touches());
                    let most = if chain.line && laid {
                        BUCKLED * law.bend / (s.rest * s.rest)
                    } else {
                        0.0
                    };
                    if most > 0.0 && strain < 0.0 {
                        let push = most * (strain / FOLDED).max(-1.0);
                        let along = most / FOLDED / s.rest;
                        *pull = (unit, along, push);
                        if full {
                            let k = outer(unit, unit * along);
                            m.add_block(a, a, &k);
                            m.add_block(b, b, &k);
                            m.add_block(a.max(b), a.min(b), &-k);
                            m.right[a] += unit * push;
                            m.right[b] -= unit * push;
                        }
                        continue;
                    }
                    *pull = (unit, slope * s.arc / s.rest, tension);
                    continue;
                }
                // L'amortissement ne tire pas une corde détendue.
                if strain <= 0.0 && !law.rigid {
                    tension = 0.0;
                }
                s.tension = tension;
                if !full {
                    continue;
                }
                let along = slope * s.arc / s.rest;
                // Un brin raide qui tourne paraît s'allonger énormément pendant les passages :
                // l'effort prévu, lui, est déjà le bon, et sert à la raideur en travers.
                let across = (if pull.2.is_nan() { tension } else { pull.2 } / length).max(0.0);
                *pull = (unit, along, tension);
                // Raideur `along` le long du brin, `across` en travers.
                let mut k = outer(unit, unit * (along - across));
                k.x_axis.x += across;
                k.y_axis.y += across;
                k.z_axis.z += across;
                m.add_block(a, a, &k);
                m.add_block(b, b, &k);
                m.add_block(a.max(b), a.min(b), &-k);
                m.right[a] += unit * tension;
                m.right[b] -= unit * tension;
            }
        }
        self.pulls = pulls;
    }

    fn bend(&self, m: &mut Skyline) {
        for (chain, base) in self.chains.iter().zip(&self.offsets) {
            for b in &chain.bends {
                if b.stiffness <= 0.0 {
                    continue;
                }
                let n = b.nodes.map(|n| base + n as usize);
                let (weights, span) = b.weights();
                let turn = (0..3).fold(DVec3::ZERO, |t, i| t + self.next[n[i]] * weights[i]);
                let stiff = b.stiffness / span;
                let force = (turn - b.rest * span) * stiff;
                for i in 0..3 {
                    m.right[n[i]] -= force * weights[i];
                }
            }
        }
    }

    fn hold(&mut self, m: &mut Skyline, h: f64, full: bool) {
        let mut pins = std::mem::take(&mut self.pins);
        for pin in &mut pins {
            let [a, b] = pin.ends.map(|e| self.reached(e, h));
            pin.force = (b - a) * pin.firmness;
            if !full {
                continue;
            }
            let (k, force) = (pin.firmness, pin.force);
            let [a, b] = pin.ends.map(|e| self.site(e));
            if let Site::Nodes([(a, _), _]) = a {
                match b {
                    Site::Fixed => {
                        m.add_even(a, a, k);
                        m.right[a] += force;
                        continue;
                    }
                    Site::Body(d, arm) => {
                        // Même chose que `couple`, sans les produits de matrices diagonales.
                        let turn = cross_matrix(arm * k);
                        m.add_even(a, a, k);
                        m.add_even(d, d, k);
                        m.add_even(d, a, -k);
                        m.add_block(d + 1, d, &turn);
                        m.add_block(d + 1, a, &-turn);
                        let around = DMat3::from_diagonal(DVec3::splat(k * arm.length_squared()));
                        m.add_block(d + 1, d + 1, &(around - outer(arm, arm * k)));
                        m.right[a] += force;
                        m.right[d] -= force;
                        m.right[d + 1] -= arm.cross(force);
                        continue;
                    }
                    Site::Nodes(_) => {}
                }
            }
            let k = DMat3::from_diagonal(DVec3::splat(k));
            couple(m, a, b, &k, force);
        }
        self.pins = pins;
        if !full {
            return;
        }
        for link in &self.links {
            // Bien plus ferme que ce que les masses en jeu peuvent bouger en un pas.
            let weigh = |b: Option<u32>| b.map_or(0.0, |b| self.bodies[b as usize].mass);
            let mass = link.bodies.into_iter().map(weigh).fold(0.0, f64::max);
            let stiff = 1e3 * mass / (h * h);
            let hold = |k: usize| match link.bodies[k] {
                Some(b) => Hold::Body(b, link.at[k]),
                None => Hold::World(link.at[k], DVec3::ZERO),
            };
            let [p, q] = [0, 1].map(|k| self.reached(hold(k), h));
            let [a, b] = [0, 1].map(|k| self.site(hold(k)));
            let k = link.locked[0] * stiff;
            couple(m, a, b, &k, k * (q - p));
            let turned = |b: Option<u32>| b.map_or(DVec3::ZERO, |b| self.turned[b as usize][1]);
            let twist = turned(link.bodies[1]) - turned(link.bodies[0]);
            let arm = |b: Option<u32>| {
                b.map_or(0.0, |b| {
                    let b = &self.bodies[b as usize];
                    b.inertia.x_axis.x + b.inertia.y_axis.y + b.inertia.z_axis.z
                })
            };
            let inertia = link.bodies.into_iter().map(arm).fold(0.0, f64::max);
            let k = link.locked[1] * (1e3 * inertia / (h * h));
            let rows = link
                .bodies
                .map(|b| b.map(|b| self.body_row(b as usize) + 1));
            let torque = k * twist;
            for (i, s) in [(0, 1.0), (1, -1.0)] {
                let Some(ri) = rows[i] else { continue };
                m.right[ri] += torque * s;
                for (j, t) in [(0, 1.0), (1, -1.0)] {
                    if let Some(rj) = rows[j] {
                        m.add_block(ri, rj, &(k * (s * t)));
                    }
                }
            }
        }
    }

    /// Contacts des points avec les solides.
    fn touch(&mut self, m: &mut Skyline, h: f64, solids: &[Solid], now: f64, pass: usize) {
        let mut chains = std::mem::take(&mut self.chains);
        for (chain, base) in chains.iter_mut().zip(&self.offsets) {
            for i in 0..chain.nodes.len() {
                if chain.nodes[i].touch.iter().all(Option::is_none) {
                    continue;
                }
                let (_, angle, law) = chain.around(i);
                let law = chain.laws[law];
                let k = chain.nodes[i].firm;
                let old = chain.nodes[i].at;
                let here = self.next[base + i];
                for touch in chain.nodes[i].touch.iter_mut().flatten() {
                    let Some(solid) = solids.get(touch.solid as usize) else {
                        continue;
                    };
                    let pose = match solid.body {
                        Some(b) => {
                            let b = b as usize;
                            solid.carried(self.bodies[b].at + self.turned[b][0], self.turn_of(b))
                        }
                        None => solid.pose(now),
                    };
                    let carry = match solid.body {
                        Some(b) => {
                            let [moved, w] = self.turned[b as usize];
                            moved + w.cross(old - self.bodies[b as usize].at)
                        }
                        None => solid.velocity_at(old, now) * h,
                    };
                    if pass < FOLLOWED {
                        // La surface est relevée tant que le point reste du bon côté : sinon c'est
                        // le dernier plan connu qui le ramène, et rien ne traverse.
                        // Un point qui va vite est arrêté là où son trajet entre dans le solide.
                        let from = old + carry;
                        let swept = (here - from).length_squared() > law.radius * law.radius;
                        let found = swept
                            .then(|| solid.crossing(&pose, from, here))
                            .flatten()
                            .or_else(|| solid.nearest(&pose, here, touch.normal));
                        if let Some(found) = found
                            && found.normal.dot(touch.normal) > 0.0
                        {
                            (touch.point, touch.normal) = (found.point, found.normal);
                        }
                    }
                    let depth = law.radius - touch.sunk - touch.normal.dot(here - touch.point);
                    if depth <= 0.0 {
                        (touch.push, touch.slips) = (0.0, false);
                        if pass == LAST {
                            touch.rub = DVec3::ZERO;
                        }
                        continue;
                    }
                    touch.push = k * depth;
                    let n = touch.normal;
                    // Déplacement par rapport à la surface depuis le début du pas.
                    let arm = |center: DVec3| touch.point - center;
                    let (carried, site) = match solid.body {
                        Some(b) => {
                            let b = b as usize;
                            let r = arm(self.bodies[b].at + self.turned[b][0]);
                            let [moved, w] = self.turned[b];
                            (moved + w.cross(r), Site::Body(self.body_row(b), r))
                        }
                        None => (solid.velocity_at(touch.point, now) * h, Site::Fixed),
                    };
                    let slide = here - old - carried;
                    let slide = slide - n * n.dot(slide);
                    let flat = DMat3::IDENTITY - outer(n, n);
                    let before = touch.held(n);
                    let wish = before - slide * k;
                    let friction = 0.5 * (law.friction + solid.friction);
                    // La force normale du pas précédent fixe la limite du frottement : le
                    // calcul devient convexe, et converge toujours.
                    let load = if touch.was { touch.load } else { touch.push };
                    let most = grip_on_bend(friction, angle) * load;

                    let mut stiff = outer(n, n) * k;
                    let size = wish.length();
                    let rub = if size <= most {
                        touch.slips = false;
                        stiff += flat * k;
                        wish
                    } else {
                        touch.slips = true;
                        let way = wish / size;
                        stiff += (flat - outer(way, way)) * (k * most / size);
                        wish * (most / size)
                    };
                    if pass == LAST {
                        touch.rub = rub;
                        touch.slid = slide.length();
                    }
                    let force = n * touch.push + rub;
                    couple(m, Site::node(base + i), site, &stiff, force);
                    if pass == LAST
                        && let Some(b) = solid.body
                    {
                        let r = arm(self.bodies[b as usize].at + self.turned[b as usize][0]);
                        let felt = &mut self.bodies[b as usize].felt;
                        felt[0] -= force * self.part;
                        felt[1] -= r.cross(force) * self.part;
                    }
                }
            }
        }
        self.chains = chains;
    }

    /// Contacts entre cordes.
    fn cross(&mut self, m: &mut Skyline, pass: usize) {
        let mut crossings = std::mem::take(&mut self.crossings);
        for c in &mut crossings {
            let sites = self.crossing_sites(c);
            let place = |s: Site| match s {
                Site::Nodes([(a, s), (b, t)]) => self.next[a] * s + self.next[b] * t,
                _ => DVec3::ZERO,
            };
            let mut old = [DVec3::ZERO; 2];
            let (mut firmness, mut friction) = (f64::MAX, 0.0);
            for (k, old) in old.iter_mut().enumerate() {
                let chain = &self.chains[c.sides[k].0 as usize];
                let segment = &chain.segments[c.sides[k].1 as usize];
                let law = &chain.laws[usize::from(segment.law)];
                let [a, b] = segment.ends.map(|e| chain.nodes[e as usize].at);
                *old = a.lerp(b, c.shares[k]);
                // Un nœud serré ne doit pas s'écraser au point que ses brins passent au travers.
                let own = law.firmness * segment.rest.min(8.0 * law.radius);
                firmness = firmness.min(own.max(HARD * segment.tension / law.radius));
                friction += 0.5 * law.friction;
            }
            let [a, b] = sites.map(place);
            let away = a - b;
            if away.dot(c.normal) > 0.2 * away.length() {
                c.normal = away.normalize_or(c.normal);
            }
            let n = c.normal;
            let depth = c.gap - n.dot(away);
            if depth <= 0.0 {
                c.push = 0.0;
                if pass == LAST {
                    c.rub = DVec3::ZERO;
                    c.load = 0.0;
                }
                continue;
            }
            c.push = firmness * depth;
            let slide = away - (old[0] - old[1]);
            let slide = slide - n * n.dot(slide);
            let held = c.rub - n * n.dot(c.rub);
            let wish = held - slide * firmness;
            let load = if c.load > 0.0 { c.load } else { c.push };
            let (size, most) = (wish.length(), friction * load);
            let flat = DMat3::IDENTITY - outer(n, n);
            let mut stiff = outer(n, n) * firmness;
            let rub = if size <= most {
                stiff += flat * firmness;
                wish
            } else {
                let way = wish / size;
                stiff += flat * (firmness * most / size);
                way * most
            };
            if pass == LAST {
                c.rub = rub;
                c.load = c.push;
            }
            let force = n * c.push + rub;
            if self.bound(&sites) {
                couple(m, sites[0], sites[1], &stiff, force);
            } else {
                // Deux fois la raideur : les deux brins avancent ensemble sans se dépasser.
                let stiff = stiff * 2.0;
                couple(m, sites[0], Site::Fixed, &stiff, force);
                couple(m, Site::Fixed, sites[1], &stiff, force);
            }
        }
        self.crossings = crossings;
    }

    /// Énergie (J) gardée dans les brins étirés et pliés, points placés par `at`.
    fn stored(&self, at: impl Fn(usize) -> DVec3) -> f64 {
        let mut sum = 0.0;
        for (chain, base) in self.chains.iter().zip(&self.offsets) {
            for s in chain.segments.iter().filter(|s| !s.cut()) {
                let law = &chain.laws[usize::from(s.law)];
                let [a, b] = s.ends.map(|e| at(base + e as usize));
                let strain = (a.distance(b) / (s.rest * s.arc) - 1.0).max(0.0);
                let force = (law.stretch * strain).min(law.most);
                sum += 0.5 * force * strain * s.rest;
            }
            for b in &chain.bends {
                let [p, q, r] = b.nodes.map(|n| at(base + n as usize));
                let turn = (q - p).angle_between(r - q);
                let long = 0.5 * (b.lengths[0] + b.lengths[1]);
                if turn.is_finite() {
                    sum += 0.5 * b.stiffness * turn * turn / long.max(1e-6);
                }
            }
        }
        sum
    }

    /// Une corde ne gagne d'élan que de la pesanteur, du vent, de ce qui la tire et de ce qu'elle
    /// gardait, étirée ou pliée. Le reste vient du calcul : serrée entre un objet et le sol, elle
    /// fouetterait sans fin. Ce surplus est repris aux points qui ont accéléré.
    fn keep_energy(&mut self, h: f64, solids: &[Solid], now: f64) {
        let speeds = || {
            let nodes = self.chains.iter().flat_map(|c| &c.nodes);
            (nodes.zip(&self.starts).zip(&self.next))
                .map(|((n, (s, from, _)), next)| (n, (*next - *from) / *s))
        };
        let has: f64 = speeds().map(|(n, v)| n.mass * v.length_squared()).sum();
        let mass: f64 = speeds().map(|(n, _)| n.mass).sum();
        if has < mass * BRISK * BRISK || self.chains.iter().any(|c| !c.line) {
            return;
        }
        let had: f64 = speeds()
            .map(|(n, _)| n.mass * n.velocity.length_squared())
            .sum();
        let mut given = 0.0;
        for ((node, _), next) in speeds().zip(&self.next) {
            let way = *next - node.at;
            given += way.dot(self.gravity * node.mass + node.load).max(0.0);
            for t in node.touch.iter().flatten().filter(|t| t.push > 0.0) {
                let carry = match solids.get(t.solid as usize) {
                    Some(solid) => match solid.body {
                        Some(b) => {
                            let [moved, w] = self.turned[b as usize];
                            moved + w.cross(t.point - self.bodies[b as usize].at)
                        }
                        None => solid.velocity_at(t.point, now) * h,
                    },
                    None => DVec3::ZERO,
                };
                given += carry.dot(t.normal * t.push + t.rub).max(0.0);
            }
        }
        for pin in &self.pins {
            if matches!(pin.ends[1], Hold::Node(..)) {
                continue;
            }
            // Le bout suit ce qui le tient : son chemin dit le travail reçu.
            if let Hold::Node(c, n) = pin.ends[0] {
                let way = self.next[self.offsets[c as usize] + n as usize]
                    - self.chains[c as usize].nodes[n as usize].at;
                given += way.dot(pin.force).max(0.0);
            }
        }
        let places: Vec<DVec3> = (self.chains.iter().flat_map(|c| &c.nodes))
            .map(|n| n.at)
            .collect();
        let kept = [self.stored(|i| places[i]), self.stored(|i| self.next[i])];
        let allowed = 0.5 * had + given + kept[0];
        if 0.5 * has + kept[1] <= SPARE_ENERGY * allowed {
            return;
        }
        // Aucun point ne repart plus vite qu'il n'arrivait, ou que ce qui tire la corde.
        let fall = 2.0 * self.gravity.length() * h;
        let bodies = (self.bodies.iter()).map(|b| b.velocity.length() + b.spin.length());
        let mut around = bodies.fold(0.0, f64::max);
        for pin in &self.pins {
            if let [Hold::Node(c, n), Hold::World(..)] = pin.ends {
                let i = self.offsets[c as usize] + n as usize;
                let (s, from, _) = self.starts[i];
                around = around.max(((self.next[i] - from) / s).length());
            }
        }
        let nodes = self.chains.iter().flat_map(|c| &c.nodes);
        for ((node, start), next) in nodes.zip(&mut self.starts).zip(&mut self.next) {
            let speed = (*next - start.1) / start.0;
            let most = node.velocity.length().max(around) + fall;
            if speed.length_squared() > most * most {
                *next = node.at + speed.clamp_length_max(most) * h;
                *start = (h, node.at, node.velocity);
            }
        }
    }

    /// De même, un corps ne gagne d'élan que de ce qui le pousse déjà et de ce que la corde lui
    /// cède.
    fn hold_bodies(&mut self, h: f64) {
        if !self.reeves.is_empty() || self.chains.iter().any(|c| !c.line) {
            return;
        }
        let (mut had, mut has, mut mass, mut given) = (0.0, 0.0, 0.0, 0.0);
        let speeds: Vec<[DVec3; 2]> = (self.bodies.iter().zip(&self.turned))
            .map(|(b, way)| {
                let k = if b.fresh { 0.0 } else { 1.0 / 3.0 };
                [0, 1].map(|i| (way[i] - b.moved[i] * k) / b.step(h))
            })
            .collect();
        for ((b, v), way) in self.bodies.iter().zip(&speeds).zip(&self.turned) {
            let axes = DMat3::from_quat(b.turn);
            let inertia = axes * b.inertia * axes.transpose();
            let energy =
                |v: DVec3, w: DVec3| 0.5 * (b.mass * v.length_squared() + w.dot(inertia * w));
            had += energy(b.velocity, b.spin);
            has += energy(v[0], v[1]);
            mass += b.mass;
            given += (b.pull[0] * b.mass).dot(way[0]).max(0.0);
            given += (inertia * b.pull[1]).dot(way[1]).max(0.0);
        }
        if has <= had + given || has < 0.5 * mass * BRISK * BRISK {
            return;
        }
        let places: Vec<DVec3> = (self.chains.iter().flat_map(|c| &c.nodes))
            .map(|n| n.at)
            .collect();
        let mut lost = self.stored(|i| places[i]) - self.stored(|i| self.next[i]);
        let nodes = self.chains.iter().flat_map(|c| &c.nodes);
        for ((node, (s, from, _)), next) in nodes.zip(&self.starts).zip(&self.next) {
            let gone = node.velocity.length_squared() - ((*next - *from) / *s).length_squared();
            lost += 0.5 * node.mass * gone;
            lost += (*next - node.at).dot(self.gravity * node.mass + node.load);
        }
        for pin in &self.pins {
            if let Hold::World(_, v) = pin.ends[1] {
                lost += (v * h).dot(-pin.force);
            }
        }
        let allowed = had + given + lost.max(0.0);
        if has <= SPARE_ENERGY * allowed {
            return;
        }
        let share = (allowed / has).sqrt();
        for ((body, v), way) in self.bodies.iter_mut().zip(speeds).zip(&mut self.turned) {
            *way = v.map(|v| v * share * h);
            body.fresh = true;
        }
        self.spin();
    }

    /// Frottement des croisements à la place trouvée, puis vitesses et places neuves.
    fn finish(&mut self, h: f64) {
        let bodies = (self.bodies.iter()).map(|b| b.velocity.length() + b.spin.length());
        let holds = self.pins.iter().flat_map(|p| p.ends).map(|e| match e {
            Hold::World(_, v) => v.length(),
            _ => 0.0,
        });
        let swiftest = bodies.chain(holds).fold(0.0, f64::max) + SWIFTEST;
        for p in 0..self.pins.len() {
            let pin = self.pins[p];
            for (hold, force) in pin.ends.into_iter().zip([pin.force, -pin.force]) {
                if let Hold::Body(b, local) = hold {
                    let b = b as usize;
                    let arm = self.turn_of(b) * local;
                    self.bodies[b].felt[0] += force * self.part;
                    self.bodies[b].felt[1] += arm.cross(force) * self.part;
                }
            }
        }
        for (b, body) in self.bodies.iter_mut().enumerate() {
            let s = body.step(h);
            let k = if body.fresh { 0.0 } else { 1.0 / 3.0 };
            let mut speeds = [0, 1].map(|i| (self.turned[b][i] - body.moved[i] * k) / s);
            let old = [body.velocity, body.spin];
            for i in 0..2 {
                // Une corde ne lance rien plus vite qu'elle ne fouette.
                let most = old[i].length().max(SWIFTEST);
                if speeds[i].length_squared() > most * most {
                    speeds[i] = speeds[i].clamp_length_max(most);
                    self.turned[b][i] = speeds[i] * h;
                }
            }
            body.gained = [speeds[0] - old[0], speeds[1] - old[1]];
            body.moved = self.turned[b];
            [body.velocity, body.spin] = speeds;
            body.at += self.turned[b][0];
            body.turn = (DQuat::from_scaled_axis(self.turned[b][1]) * body.turn).normalize();
            body.fresh = false;
        }
        let mut i = 0;
        for chain in &mut self.chains {
            for node in &mut chain.nodes {
                let (s, from, _) = self.starts[i];
                let mut speed = (self.next[i] - from) / s;
                if speed.length_squared() > swiftest * swiftest {
                    speed = speed.clamp_length_max(swiftest);
                    self.next[i] = node.at + speed * h;
                }
                node.gained = speed - node.velocity;
                node.moved = self.next[i] - node.at;
                (node.at, node.velocity) = (self.next[i], speed);
                let changed = |t: &Touch| (t.push > 0.0) != t.was;
                node.fresh = node.touch.iter().flatten().any(changed);
                // Posé et presque immobile : les fils frottent, il ne vibre pas sans fin.
                if speed.length_squared() < CALM * CALM
                    && node.touch.iter().flatten().any(|t| t.push > 0.0 || t.was)
                {
                    node.velocity *= 0.5;
                    node.fresh = true;
                }
                i += 1;
            }
            for s in &mut chain.segments {
                let taut = s.tension > 0.0;
                if taut != s.taut {
                    s.taut = taut;
                    for e in s.ends {
                        chain.nodes[e as usize].fresh = true;
                    }
                }
            }
        }
    }
}

impl Touch {
    /// Contact possible avec le solide `solid`, qui n'a encore rien poussé.
    #[must_use]
    pub fn new(key: u64, solid: u32, point: DVec3, normal: DVec3) -> Self {
        Self {
            key,
            normal,
            push: 0.0,
            rub: DVec3::ZERO,
            slips: false,
            solid,
            point,
            born: (point, normal),
            load: 0.0,
            was: false,
            slid: 0.0,
            sunk: 0.0,
        }
    }

    /// Glissement pendant le dernier pas (m).
    #[must_use]
    pub fn slide(&self) -> f64 {
        self.slid
    }

    /// Point enfoncé de `depth` (m) alors que son élan n'explique que `due` : posé dans le solide, il
    /// en sort sans hâte au lieu d'en jaillir.
    pub(crate) fn rise(&mut self, old: Option<&Self>, (depth, due): (f64, f64), h: f64) {
        self.sunk = match old {
            Some(old) => (old.sunk - RISING * h).min(depth),
            None => depth - due,
        }
        .max(0.0);
    }

    /// Même contact, retrouvé au pas suivant.
    pub fn follow(&mut self, old: &Self) {
        (self.push, self.rub, self.slips) = (old.push, old.held(self.normal), old.slips);
        self.load = old.push;
        self.was = old.push > 0.0;
    }

    /// Rang du solide dans la liste du pas.
    #[must_use]
    pub fn solid(&self) -> usize {
        self.solid as usize
    }

    /// Point de la surface.
    #[must_use]
    pub fn point(&self) -> DVec3 {
        self.point
    }

    /// Frottement gardé, ramené dans le plan de la surface sans perdre sa force.
    fn held(&self, normal: DVec3) -> DVec3 {
        let flat = self.rub - normal * normal.dot(self.rub);
        flat.normalize_or_zero() * self.rub.length()
    }
}

impl Chain {
    /// Vitesse de son centre de masse (m/s).
    #[must_use]
    pub fn drift(&self) -> DVec3 {
        let mass: f64 = self.nodes.iter().map(|n| n.mass).sum();
        let sum: DVec3 = self.nodes.iter().map(|n| n.velocity * n.mass).sum();
        sum / mass.max(1e-12)
    }

    /// Corde simple par les points `at`, de loi `law`, de longueur `length` (la distance entre les
    /// points à défaut).
    #[must_use]
    pub fn line(at: &[DVec3], law: Law, length: Option<f64>) -> Self {
        let drawn: f64 = at.windows(2).map(|w| w[0].distance(w[1])).sum();
        let scale = length.map_or(1.0, |l| l / drawn.max(1e-9));
        let mut chain = Self {
            nodes: at.iter().map(|p| Node::new(*p)).collect(),
            segments: (at.windows(2).enumerate())
                .map(|(i, w)| Segment {
                    ends: [i as u32, i as u32 + 1],
                    law: 0,
                    rest: (w[0].distance(w[1]) * scale).max(1e-6),
                    whole: 1.0,
                    tension: 0.0,
                    arc: 1.0,
                    taut: false,
                })
                .collect(),
            bends: Vec::new(),
            laws: vec![law],
            delay: 0.0,
            watched: None,
            line: true,
        };
        chain.renew();
        chain
    }

    /// Refait masses, numéros et flexions après un changement de points.
    pub fn renew(&mut self) {
        for n in &mut self.nodes {
            n.mass = n.extra;
        }
        if self.line {
            for (i, s) in self.segments.iter_mut().enumerate() {
                s.ends = [i as u32, i as u32 + 1];
            }
        }
        for s in &self.segments {
            let half = 0.5 * s.rest * self.laws[usize::from(s.law)].mass;
            for e in s.ends {
                self.nodes[e as usize].mass += half;
            }
        }
        if self.line {
            self.bends.clear();
            for (i, w) in self.segments.windows(2).enumerate() {
                let law = &self.laws[usize::from(w[0].law)];
                let whole = w[0].whole.min(w[1].whole);
                if law.bend <= 0.0 || whole <= 0.0 {
                    continue;
                }
                let i = i as u32;
                self.bends.push(Bend {
                    nodes: [i, i + 1, i + 2],
                    stiffness: law.bend * whole,
                    lengths: [w[0].rest, w[1].rest],
                    rest: DVec3::ZERO,
                });
            }
        }
    }

    /// Longueur portée par un point, angle dont la corde y tourne, et sa loi.
    fn harden(&mut self, h: f64) {
        for i in 0..self.nodes.len() {
            if !self.nodes[i].touch.iter().any(Option::is_some) {
                continue;
            }
            let (length, _, law) = self.around(i);
            let law = &self.laws[law];
            let near = [i.checked_sub(1), Some(i)].into_iter().flatten();
            let pull = near
                .filter_map(|k| self.segments.get(k))
                .fold(0.0, |most: f64, s| most.max(s.tension));
            let node = &mut self.nodes[i];
            let least = (HARD * pull / law.radius).max(SUDDEN * node.mass / (h * h));
            node.firm = least.min(law.firmness * length);
        }
    }

    fn around(&self, i: usize) -> (f64, f64, usize) {
        if !self.line {
            return (1.0, 0.0, 0);
        }
        let before = i.checked_sub(1).map(|k| &self.segments[k]);
        let after = self.segments.get(i);
        let length = 0.5 * (before.map_or(0.0, |s| s.rest) + after.map_or(0.0, |s| s.rest));
        let law = after.or(before).map_or(0, |s| usize::from(s.law));
        (length, self.angle(i), law)
    }

    /// Angle (rad) dont une corde simple tourne au point `i`.
    #[must_use]
    pub fn angle(&self, i: usize) -> f64 {
        let Some(before) = i.checked_sub(1) else {
            return 0.0;
        };
        if i + 1 >= self.nodes.len() || self.segments[before].cut() || self.segments[i].cut() {
            return 0.0;
        }
        let a = self.nodes[i].at - self.nodes[before].at;
        let b = self.nodes[i + 1].at - self.nodes[i].at;
        a.cross(b).length().atan2(a.dot(b))
    }

    /// Longueur sans effort (m).
    #[must_use]
    pub fn rest(&self) -> f64 {
        self.segments.iter().map(|s| s.rest).sum()
    }

    /// Plus forte tension (N).
    #[must_use]
    pub fn tension(&self) -> f64 {
        self.segments.iter().map(|s| s.tension).fold(0.0, f64::max)
    }
}
