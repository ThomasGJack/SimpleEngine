//! Du squelette au maillage : bois, feuilles et neige.

use glam::{Vec2, Vec3};

use crate::bark;
use crate::cut::{Cut, Notch, rings};
use crate::foliage;
use crate::grow::{Growth, Node, ROOT};
use crate::math::{TAU, across, cos, fractal, pow, sin, smooth, unit};
use crate::recipe::Season;
use crate::snow;
use crate::species::{Habit, Leaf};

/// Finesse voulue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detail {
    /// Vu de près : écorce et feuilles en images, neige en épaisseur.
    #[default]
    Near,
    /// Vu de plus loin (1 à [`STEPS`]) : moins de rameaux, plus grands, qui couvrent autant de
    /// ciel. Les matières sont celles de [`Detail::Near`], sans leurs images.
    Step(u8),
    /// Les arbres les plus proches d'une forêt semée : beaucoup de petites touffes, couleurs par
    /// sommet.
    Stand,
    /// Les suivants, jusqu'à l'image de loin.
    StandFar,
    /// Semé par milliers : quelques milliers de triangles, couleurs par sommet.
    Mass,
    /// Le même, plus loin : quelques centaines de triangles.
    MassFar,
    /// Tout au loin (1 à [`DISTANT_STEPS`]) : l'arbre ne fait plus que quelques dizaines de pixels et
    /// son tronc moins d'un. Il est épaissi, sinon le lissage entre images l'efface et la couronne
    /// flotte.
    Distant(u8),
}

/// Niveaux au-delà de [`Detail::MassFar`].
pub const DISTANT_STEPS: u8 = 5;

/// Niveaux entre l'arbre complet et le plus simple.
pub const STEPS: u8 = 3;

impl Detail {
    /// Rang du niveau : 0 pour l'arbre complet.
    pub(crate) fn step(self) -> u8 {
        match self {
            Self::Step(n) => n.min(STEPS),
            Self::Near
            | Self::Stand
            | Self::StandFar
            | Self::Mass
            | Self::MassFar
            | Self::Distant(_) => 0,
        }
    }

    /// Arbre semé : couleurs par sommet, sans images.
    pub(crate) fn seeded(self) -> bool {
        matches!(
            self,
            Self::Stand | Self::StandFar | Self::Mass | Self::MassFar | Self::Distant(_)
        )
    }

    /// Arbre semé vu de loin : peu de branches.
    pub(crate) fn sparse(self) -> bool {
        matches!(self, Self::StandFar | Self::MassFar | Self::Distant(_))
    }

    /// Écart avec l'arbre complet, en part de sa hauteur, d'un arbre semé vu de loin : l'arbre ne se
    /// montre ainsi que si cet écart tient dans un pixel environ.
    #[must_use]
    pub fn far_error(self) -> f32 {
        match self {
            Self::StandFar | Self::MassFar => 0.02,
            Self::Distant(n) => 0.02 * pow(2.0, f32::from(n.min(DISTANT_STEPS)) * 0.5),
            _ => 0.0,
        }
    }

    /// Rayon en dessous duquel le tronc, ou une palme, ne descend pas : l'écart que le niveau annonce. Vu de côté,
    /// ce tronc à trois faces fait 1,5 pixel quand le niveau commence, et un pixel quand le suivant
    /// prend la suite. Manqué une image sur trois, il s'effacerait déjà.
    pub(crate) fn thinnest(self, height: f32) -> f32 {
        match self {
            Self::Distant(_) => self.far_error() * height,
            _ => 0.0,
        }
    }

    /// Un rameau gardé sur combien ; `slender` : hauteur de l'arbre en longueurs de rameau. Sur un
    /// petit arbre, les rameaux agrandis déborderaient de la couronne.
    pub(crate) fn share(self, slender: f32) -> u64 {
        let (share, widest) =
            [(1.0f32, 1.0), (3.0, 0.12), (10.0, 0.14), (26.0, 0.17)][usize::from(self.step())];
        share.min(slender * widest * slender * widest).max(1.0) as u64
    }
}

/// Sommet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    /// Place (m).
    pub at: Vec3,
    /// Normale.
    pub normal: Vec3,
    /// Tangente (sens des u).
    pub tangent: Vec3,
    /// Coordonnées dans l'image.
    pub uv: Vec2,
    /// Teinte (RGB linéaire), multipliée à l'image.
    pub tint: [f32; 3],
    /// Articulation qui l'emmène au vent (voir [`TreeMesh::sway`]).
    pub joint: u32,
}

/// Une image de matière, RGBA 8 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Largeur (pixels).
    pub width: u32,
    /// Hauteur (pixels).
    pub height: u32,
    /// Pixels, ligne par ligne depuis le haut.
    pub rgba: Vec<u8>,
}

/// Une matière et ses triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Nom de la matière : « écorce », « feuillage », « neige », « bois coupé », « fruits ».
    pub name: &'static str,
    /// Couleur de base (RGB linéaire).
    pub color: [f32; 3],
    /// Rugosité.
    pub roughness: f32,
    /// Feuille mince : part de lumière qui la traverse.
    pub thin: f32,
    /// Découpée par l'alpha de son image.
    pub cut: bool,
    /// Couleur, relief, puis occlusion (R) et rugosité (G).
    pub pictures: [Option<Picture>; 3],
    /// Sommets.
    pub vertices: Vec<Vertex>,
    /// Triangles.
    pub indices: Vec<u32>,
}

impl Part {
    pub(crate) fn new(name: &'static str, color: [f32; 3], roughness: f32) -> Self {
        Self {
            name,
            color,
            roughness,
            thin: 0.0,
            cut: false,
            pictures: [None, None, None],
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }

    /// Nombre de triangles.
    #[must_use]
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Bande de triangles entre deux rangées de `n` sommets.
    pub(crate) fn band(&mut self, a: u32, b: u32, n: u32) {
        for i in 0..n - 1 {
            self.indices
                .extend([a + i, b + i, a + i + 1, a + i + 1, b + i, b + i + 1]);
        }
    }
}

/// Une articulation : une grosse branche ou un tronçon du tronc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sway {
    /// Point fixe (m).
    pub pivot: Vec3,
    /// Tronçon du tronc.
    pub trunk: bool,
    /// Articulation qui la porte, d'indice inférieur.
    pub parent: Option<u32>,
    /// Vers le bout de la branche.
    pub axis: Vec3,
    /// Longueur (m).
    pub length: f32,
    /// Rayon à la base (m).
    pub radius: f32,
    /// Masse portée (kg).
    pub mass: f32,
    /// Surface offerte au vent (m²).
    pub area: f32,
    /// Pulsation propre (rad/s).
    pub pulse: f32,
    /// Raideur en rotation (N·m par radian).
    pub stiffness: f32,
}

/// Un arbre prêt à dessiner.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeMesh {
    /// Matières, dans un ordre fixe.
    pub parts: Vec<Part>,
    /// Articulations, la première est le pied.
    pub sway: Vec<Sway>,
}

impl TreeMesh {
    /// Nombre de triangles.
    #[must_use]
    pub fn triangles(&self) -> usize {
        self.parts.iter().map(Part::triangles).sum()
    }

    /// Boîte englobante.
    #[must_use]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.parts
            .iter()
            .flat_map(|p| &p.vertices)
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), v| {
                (a.min(v.at), b.max(v.at))
            })
    }
}

/// Enfant le plus épais de chaque nœud : la branche continue par lui.
pub(crate) fn main_child(nodes: &[Node]) -> Vec<u32> {
    let mut best = vec![ROOT; nodes.len()];
    for (n, node) in nodes.iter().enumerate().skip(1) {
        let slot = &mut best[node.parent as usize];
        let better = *slot == ROOT || {
            let old = nodes[*slot as usize];
            (node.trunk, node.tips) > (old.trunk, old.tips)
        };
        if better {
            *slot = n as u32;
        }
    }
    best
}

/// Branches entières : suites de nœuds, de la fourche au bout.
pub(crate) fn chains(nodes: &[Node]) -> Vec<Vec<u32>> {
    let next = main_child(nodes);
    let mut out = Vec::new();
    for (n, node) in nodes.iter().enumerate() {
        let starts = node.parent == ROOT || next[node.parent as usize] != n as u32;
        if !starts {
            continue;
        }
        let mut chain = Vec::new();
        if node.parent != ROOT {
            chain.push(node.parent);
        }
        let mut at = n as u32;
        while at != ROOT {
            chain.push(at);
            at = next[at as usize];
        }
        out.push(chain);
    }
    out
}

impl Growth {
    /// Maillage de l'arbre.
    #[must_use]
    pub fn mesh(&self, detail: Detail) -> TreeMesh {
        let (sway, joints) = self.joints(detail);
        let mut parts = self.wood(detail, &joints);
        let (leaves, cards) = foliage::parts(self, detail, &joints);
        if self.recipe.snow > 0.0 {
            let mask = leaves.first().and_then(|p| p.pictures[0].as_ref());
            parts.extend(snow::parts(self, detail, &joints, (&cards, mask)));
        }
        parts.extend(leaves);
        parts.retain(|p| !p.indices.is_empty());
        let mut sway = sway;
        let origin = self.cut.origin;
        if origin != Vec3::ZERO {
            for vertex in parts.iter_mut().flat_map(|p| &mut p.vertices) {
                vertex.at -= origin;
            }
            for joint in &mut sway {
                joint.pivot -= origin;
            }
        }
        TreeMesh { parts, sway }
    }

    /// Écart (m) entre le niveau `step` et l'arbre complet : ce qui décide de sa distance.
    #[must_use]
    pub fn step_error(&self, step: u8) -> f32 {
        let sprig = self.kind.sprig.min(self.height * 0.1);
        let sprig = if self.kind.habit == Habit::Palm {
            0.6
        } else {
            sprig
        };
        sprig * [0.0, 0.075, 0.16, 0.34][usize::from(step.min(STEPS))]
    }

    /// Articulations de l'arbre et celle de chaque nœud.
    fn joints(&self, detail: Detail) -> (Vec<Sway>, Vec<u32>) {
        const BRANCHES: usize = 44;
        const TRUNK: usize = 5;
        let nodes = &self.nodes;
        let count = nodes.len();
        let mut joint = vec![0u32; count];
        if detail.seeded() || count < 4 {
            return (vec![self.sway_of(0, None, self.height, 0.0)], joint);
        }
        // Surface de feuilles portée par chaque nœud (m²), et distance à la plus lointaine.
        let sprig = self.kind.sprig;
        let mut area: Vec<f32> = nodes
            .iter()
            .map(|n| f32::from(n.sprigs) * sprig * sprig * 0.35 + n.radius * 0.6)
            .collect();
        let mut reach = vec![0.0f32; count];
        for n in (1..count).rev() {
            let p = nodes[n].parent as usize;
            area[p] += area[n];
            reach[p] = reach[p].max(reach[n] + nodes[n].at.distance(nodes[p].at));
        }
        let mut starts: Vec<u32> = (1..count as u32)
            .filter(|&n| {
                let node = nodes[n as usize];
                let parent = nodes[node.parent as usize];
                !node.trunk && reach[n as usize] > 0.4 && (parent.trunk || parent.tips > node.tips)
            })
            .collect();
        starts.sort_by(|a, b| {
            let size = |n: &u32| reach[*n as usize] * area[*n as usize];
            size(b).total_cmp(&size(a)).then(a.cmp(b))
        });
        starts.truncate(BRANCHES);
        starts.sort_unstable();
        let mut sway = vec![self.sway_of(0, None, self.height, area[0])];
        let mut segment = 0usize;
        for n in 1..count {
            let node = nodes[n];
            let from = joint[node.parent as usize];
            let part = (node.at.y / self.height * TRUNK as f32) as usize;
            let new_trunk = node.trunk && part > segment && part < TRUNK;
            if new_trunk {
                segment = part;
            }
            joint[n] = from;
            if new_trunk || starts.binary_search(&(n as u32)).is_ok() {
                joint[n] = sway.len() as u32;
                sway.push(self.sway_of(n, Some(from), reach[n], area[n]));
            }
        }
        // Le tronc plie un peu à chaque tronçon et balance d'un seul mouvement.
        let whole = sway[0].pulse;
        let section = self.height / TRUNK as f32;
        for part in &mut sway {
            if part.parent.is_none() || part.trunk {
                let r = part.radius;
                let inertia = std::f32::consts::PI * r * r * r * r / 4.0;
                part.stiffness = self.kind.stiffness * 1e9 * inertia / section;
                part.pulse = whole;
            }
        }
        (sway, joint)
    }

    fn sway_of(&self, n: usize, parent: Option<u32>, length: f32, area: f32) -> Sway {
        let node = self.nodes[n];
        let from = if node.parent == ROOT {
            node.at
        } else {
            self.nodes[node.parent as usize].at
        };
        let length = length.max(0.1);
        let r = node.radius.max(0.002);
        // Poutre encastrée : elle s'amincit vers le bout, sa masse vaut un tiers du cylindre.
        let wood = self.kind.density * std::f32::consts::PI * r * r * length * 0.4;
        let mass = wood + area * 0.35;
        let inertia = std::f32::consts::PI * r * r * r * r / 4.0;
        let stiffness = 3.0 * self.kind.stiffness * 1e9 * inertia / length * 0.35;
        Sway {
            trunk: node.trunk,
            pivot: from,
            parent,
            axis: unit(node.at - from, Vec3::Y),
            length,
            radius: r,
            mass,
            area,
            pulse: (stiffness / (mass * length * length * 0.25)).sqrt(),
            stiffness,
        }
    }

    /// L'arbre porte des feuilles en cette saison.
    fn leafy(&self) -> bool {
        self.kind.evergreen || self.recipe.season != Season::Winter
    }

    fn wood(&self, detail: Detail, joints: &[u32]) -> Vec<Part> {
        let near = !detail.seeded();
        let step = usize::from(detail.step());
        let kind = self.kind;
        let middle: [f32; 3] =
            std::array::from_fn(|i| kind.bark_colors[0][i] * 0.35 + kind.bark_colors[1][i] * 0.65);
        let mut part = Part::new("écorce", if near { [1.0; 3] } else { middle }, 0.9);
        if detail == Detail::Near {
            part.pictures = bark::paint(kind, self.recipe.age).map(Some);
        }
        let mut inside = Part::new(
            "bois coupé",
            if near { [1.0; 3] } else { [0.5, 0.36, 0.21] },
            0.8,
        );
        if detail == Detail::Near && self.cut != Cut::default() {
            inside.pictures[0] = Some(rings(self));
        }
        // Largeur d'écorce couverte par une image (m), et hauteur : deux fois plus.
        let tile = bark::tile(kind, self.trunk);
        let thinnest = if near {
            let bare = self.kind.leaf != Leaf::Frond && !self.leafy();
            // Sans feuilles, ce sont les brindilles qui font la silhouette.
            let limits: [f32; 4] = if bare {
                [0.0, 0.004, 0.007, 0.012]
            } else {
                [0.0, 0.006, 0.014, 0.03]
            };
            limits[step].min(self.trunk * 0.2)
        } else {
            let part = if detail.sparse() { 0.2 } else { 0.09 };
            (self.trunk * part).max(0.012)
        };
        for chain in chains(&self.nodes) {
            let first = self.nodes[chain[usize::from(chain.len() > 1)] as usize];
            if first.radius < thinnest {
                continue;
            }
            let skip = match detail {
                Detail::Stand | Detail::Mass => 4,
                Detail::StandFar | Detail::MassFar | Detail::Distant(_) => 12,
                _ => [1, 2, 3, 4][step],
            };
            let last = chain.len() - 1;
            let kept: Vec<u32> = chain
                .iter()
                .enumerate()
                .filter(|(i, n)| {
                    let node = self.nodes[**n as usize];
                    let foot =
                        node.trunk && *i < 6 && matches!(detail, Detail::Stand | Detail::Mass);
                    *i == 0
                        || *i == last
                        || self.cut.holds(**n)
                        || (node.radius >= thinnest && (i % skip == 0 || (foot && i % 2 == 0)))
                })
                .map(|(_, n)| *n)
                .collect();
            if kept.iter().any(|n| self.cut.shows(*n)) {
                self.tube((&mut part, &mut inside), &kept, first, detail, tile, joints);
            }
        }
        vec![part, inside]
    }

    /// Un tube le long de `chain`.
    fn tube(
        &self,
        (part, inside): (&mut Part, &mut Part),
        chain: &[u32],
        first: Node,
        detail: Detail,
        tile: f32,
        joints: &[u32],
    ) {
        if chain.len() < 2 {
            return;
        }
        let r = first.radius;
        let near = !detail.seeded();
        let sides: u32 = match (near, r) {
            (true, r) if r > 0.12 => 24,
            (true, r) if r > 0.05 => 12,
            (true, r) if r > 0.02 => 7,
            (true, r) if r > 0.007 => 4,
            (true, _) => 3,
            (false, _) if first.trunk && matches!(detail, Detail::Stand | Detail::Mass) => 6,
            (false, _) => 3,
        };
        let sides = (sides >> detail.step()).max(3);
        let turns = (TAU * r / tile).round().max(1.0);
        let place = |i: usize| self.nodes[chain[i] as usize].at;
        let branch = !first.trunk;
        let mut side = Vec3::ZERO;
        let mut run = 0.0;
        let mut before: Option<u32> = None;
        let bark = self.kind.habit;
        for i in 0..chain.len() {
            let n = chain[i];
            let node = self.nodes[n as usize];
            let ahead = place((i + 1).min(chain.len() - 1));
            let back = place(i.saturating_sub(1));
            let way = unit(ahead - back, Vec3::Y);
            side = if i == 0 {
                across(way)
            } else {
                run += place(i).distance(place(i - 1));
                unit(side - way * side.dot(way), across(way))
            };
            let other = way.cross(side);
            // La première rangée est cachée dans la branche qui la porte.
            let own = if i == 0 && branch {
                r * 1.12
            } else if i + 1 == chain.len() && !node.trunk {
                node.radius * 0.35
            } else if i + 1 == chain.len() && bark != Habit::Palm {
                node.radius * 0.4
            } else {
                node.radius
            };
            let joint = if i == 0 && branch {
                joints[chain[1] as usize]
            } else {
                joints[n as usize]
            };
            let start = part.vertices.len() as u32;
            let shown = self.cut.shows(n);
            if !shown {
                before = None;
                continue;
            }
            let notch = self.cut.notch.filter(|c| c.rows[1] == n && near);
            for k in 0..=sides {
                let a = k as f32 / sides as f32 * TAU;
                let out = side * cos(a) + other * sin(a);
                let mut radius = own;
                if node.trunk {
                    // Dans la couronne, plus fin en montant, comme le vrai. Celle d'un palmier est
                    // au-dessus du tronc.
                    let base = self.crown[0].min(self.height * 0.9);
                    let inside = smooth(base, self.height, node.at.y);
                    radius = radius.max(detail.thinnest(self.height) * (1.0 - 0.8 * inside));
                }
                if near && node.trunk && bark != Habit::Palm {
                    // Un vrai tronc n'est pas rond : côtes en bas, là où partent les racines.
                    let lobe = fractal(
                        Vec2::new(a / TAU * 5.0, node.at.y * 0.35 + 3.0),
                        [5, 512],
                        2,
                        self.recipe.seed as u32,
                    ) - 0.5;
                    let foot = 1.0 - smooth(0.0, r * 6.0, node.at.y);
                    radius *= 1.0 + lobe * (0.16 + 0.75 * foot);
                }
                if let Some(notch) = notch {
                    // La hache enlève un coin : le creux est une ligne droite en travers.
                    let toward = out.dot(notch.side);
                    let line = 1.0 - 2.0 * notch.depth;
                    if toward > line.max(0.05) {
                        radius *= (line / toward).max(0.04);
                    }
                }
                part.vertices.push(Vertex {
                    at: node.at + out * radius,
                    normal: out,
                    tangent: way.cross(out),
                    uv: Vec2::new(k as f32 / sides as f32 * turns, run / (tile * 2.0)),
                    tint: [1.0; 3],
                    joint,
                });
            }
            if let Some(before) = before {
                part.band(before, start, sides + 1);
                if let Some(notch) = self.cut.notch.filter(|c| near && c.rows[1..].contains(&n)) {
                    chipped(part, inside, (before, start, sides), &notch);
                }
            }
            before = Some(start);
            if let Some(end) = self.cut.ends.iter().position(|e| *e == Some(n)) {
                let up = if end == 0 { -way } else { way };
                cap(part, inside, (start, sides), (node.at, up, joint));
            }
        }
    }
}

/// Ferme un tronc coupé : le bois de bout, cerné, sur la rangée de sommets `start`.
fn cap(
    bark: &Part,
    inside: &mut Part,
    (start, sides): (u32, u32),
    (center, up, joint): (Vec3, Vec3, u32),
) {
    let side = across(up);
    let other = up.cross(side);
    let first = inside.vertices.len() as u32;
    let mut push = |at: Vec3, uv: Vec2| {
        inside.vertices.push(Vertex {
            at,
            normal: up,
            tangent: side,
            uv,
            tint: [1.0; 3],
            joint,
        });
    };
    push(center, Vec2::splat(0.5));
    for k in 0..=sides {
        let at = bark.vertices[(start + k) as usize].at;
        let way = unit(at - center, side);
        let uv = Vec2::new(way.dot(side), way.dot(other)) * 0.5 + 0.5;
        push(at, uv);
    }
    for k in 1..=sides {
        let at = |i: u32| inside.vertices[(first + i) as usize].at - center;
        let face = at(k).cross(at(k + 1)).dot(up) > 0.0;
        let (a, b) = if face { (k, k + 1) } else { (k + 1, k) };
        inside.indices.extend([first, first + a, first + b]);
    }
}

/// Bois mis à nu par la hache, entre deux rangées de sommets de l'écorce.
fn chipped(bark: &Part, inside: &mut Part, (low, high, sides): (u32, u32, u32), notch: &Notch) {
    let line = (1.0 - 2.0 * notch.depth).max(0.05);
    for k in 0..sides {
        let ring =
            [low + k, low + k + 1, high + k, high + k + 1].map(|i| bark.vertices[i as usize]);
        if ring.iter().any(|v| v.normal.dot(notch.side) < line) {
            continue;
        }
        let start = inside.vertices.len() as u32;
        let face = (ring[1].at - ring[0].at).cross(ring[2].at - ring[0].at);
        let normal = unit(face, notch.side);
        let normal = if normal.dot(notch.side) < 0.0 {
            -normal
        } else {
            normal
        };
        for (i, v) in ring.into_iter().enumerate() {
            let across = v.normal.cross(notch.side).y;
            inside.vertices.push(Vertex {
                at: v.at + normal * 0.002,
                normal,
                // Une bande du bois de cœur : des fibres claires, sans les cernes.
                uv: Vec2::new(0.5 + 0.2 * across, if i < 2 { 0.12 } else { 0.2 }),
                ..v
            });
        }
        let turned = face.dot(notch.side) < 0.0;
        inside.indices.extend(if turned {
            [0, 2, 1, 1, 2, 3].map(|i| start + i)
        } else {
            [0, 1, 2, 1, 3, 2].map(|i| start + i)
        });
    }
}
