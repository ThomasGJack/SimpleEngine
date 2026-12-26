//! Un arbre coupé : souche, partie qui tombe, bûches, et l'entaille de la hache.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::bark::srgb;
use crate::grow::{Growth, Node, ROOT};
use crate::math::{Dice, TAU, atan2, fractal, mix, smooth, unit};
use crate::mesh::Picture;
use crate::recipe::{Recipe, TreeError};
use crate::species::Habit;

/// Ce qu'on garde de l'arbre. Les hauteurs sont mesurées le long du tronc, depuis le pied (m).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Piece {
    /// L'arbre entier.
    #[default]
    Whole,
    /// L'arbre debout, entamé.
    Notched {
        /// Hauteur de l'entaille (m).
        at: f32,
        /// Côté frappé (degrés, 0 = -Z, 90 = +X).
        side: f32,
        /// Profondeur, en part du diamètre (0 à 0,9).
        depth: f32,
    },
    /// Ce qui reste en terre.
    Stump {
        /// Hauteur de coupe (m).
        at: f32,
    },
    /// Ce qui tombe : tout ce qui est au-dessus. L'origine est au milieu de la coupe.
    Top {
        /// Hauteur de coupe (m).
        at: f32,
    },
    /// Un tronçon de tronc sans ses branches. L'origine est au milieu de la coupe du bas.
    Log {
        /// Bas (m).
        from: f32,
        /// Haut (m).
        to: f32,
    },
}

/// Début du nom d'un modèle d'arbre qui n'a pas de fichier.
pub const MODEL_PREFIX: &str = "@pousse:";

/// Un arbre, ou un morceau d'arbre, à dessiner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    /// L'arbre.
    pub recipe: Recipe,
    /// Le morceau.
    #[serde(default)]
    pub piece: Piece,
}

impl From<Recipe> for Shape {
    fn from(recipe: Recipe) -> Self {
        Self {
            recipe,
            piece: Piece::Whole,
        }
    }
}

impl Shape {
    /// Nom du modèle, qui suffit à le redessiner sur n'importe quelle machine.
    #[must_use]
    pub fn model(&self) -> String {
        // La phrase ne change rien au dessin : deux arbres pareils partagent leur modèle.
        let bare = Self {
            recipe: Recipe {
                phrase: String::new(),
                ..self.recipe.clone()
            },
            piece: self.piece,
        };
        let text = serde_json::to_string(&bare).unwrap_or_default();
        format!("{MODEL_PREFIX}{text}")
    }

    /// Relit un nom de modèle, ou une phrase (`@pousse:un vieux sapin enneigé`) ; `None` si ce
    /// n'est pas celui d'un arbre.
    ///
    /// # Errors
    /// Arbre illisible ou valeur hors limites.
    pub fn from_model(name: &str) -> Option<Result<Self, TreeError>> {
        let text = name.strip_prefix(MODEL_PREFIX)?;
        if !text.starts_with('{') {
            return Some(Recipe::from_phrase(text, None).map(Self::from));
        }
        let shape = serde_json::from_str::<Self>(text)
            .map_err(|e| TreeError::Unreadable(e.to_string()))
            .and_then(|shape| shape.recipe.validate().map(|()| shape));
        Some(shape)
    }

    /// Fait pousser l'arbre et n'en garde que le morceau.
    ///
    /// # Errors
    /// Recette invalide, ou coupe hors du tronc.
    pub fn grow(&self) -> Result<Growth, TreeError> {
        self.recipe.grow()?.piece(self.piece)
    }
}

/// Entaille au milieu du tronc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Notch {
    /// Nœuds du haut, du creux et du bas.
    pub rows: [u32; 3],
    /// Côté frappé.
    pub side: Vec3,
    /// Profondeur, en part du diamètre.
    pub depth: f32,
}

/// Parties visibles d'un arbre coupé.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Cut {
    /// Nœuds visibles ; vide : tous.
    pub shown: Vec<bool>,
    /// Coupe du bas et coupe du haut.
    pub ends: [Option<u32>; 2],
    /// Entaille.
    pub notch: Option<Notch>,
    /// Origine du morceau dans l'arbre.
    pub origin: Vec3,
}

impl Cut {
    pub(crate) fn shows(&self, n: u32) -> bool {
        self.shown.get(n as usize).copied().unwrap_or(true)
    }

    /// Nœud à garder à tous les niveaux de détail.
    pub(crate) fn holds(&self, n: u32) -> bool {
        self.ends.contains(&Some(n)) || self.notch.is_some_and(|c| c.rows.contains(&n))
    }
}

impl Growth {
    /// Longueur du tronc (m) : au-delà, il n'y a plus que des branches.
    #[must_use]
    pub fn trunk_length(&self) -> f32 {
        self.trunk_nodes()
            .windows(2)
            .map(|w| self.edge(w[0], w[1]))
            .sum()
    }

    /// Place et rayon du tronc à `at` mètres du pied, et sa direction.
    #[must_use]
    pub fn trunk_at(&self, at: f32) -> (Vec3, f32, Vec3) {
        let trunk = self.trunk_nodes();
        let mut run = 0.0;
        let mut last = (Vec3::ZERO, self.trunk * 0.5, Vec3::Y);
        for w in trunk.windows(2) {
            let (a, b) = (self.nodes[w[0] as usize], self.nodes[w[1] as usize]);
            let long = self.edge(w[0], w[1]).max(1e-4);
            let way = unit(b.at - a.at, Vec3::Y);
            if run + long >= at {
                let t = ((at - run) / long).clamp(0.0, 1.0);
                return (a.at.lerp(b.at, t), mix(a.radius, b.radius, t), way);
            }
            run += long;
            last = (b.at, b.radius, way);
        }
        last
    }

    /// Masse de bois vert et de feuilles (kg) du morceau.
    #[must_use]
    pub fn mass(&self) -> f32 {
        let wood: f32 = (self.nodes.iter().enumerate().skip(1))
            .filter(|(n, node)| self.cut.shows(*n as u32) && self.cut.shows(node.parent))
            .map(|(_, node)| {
                let from = self.nodes[node.parent as usize];
                let (a, b) = (from.radius.min(node.radius * 1.5), node.radius);
                std::f32::consts::PI / 3.0 * (a * a + a * b + b * b) * from.at.distance(node.at)
            })
            .sum();
        let leaves: f32 = (self.nodes.iter().enumerate())
            .filter(|(n, _)| self.cut.shows(*n as u32))
            .map(|(_, node)| f32::from(node.sprigs) * self.kind.sprig * self.kind.sprig * 0.25)
            .sum();
        wood * self.kind.density + leaves
    }

    /// Ne garde qu'un morceau de l'arbre.
    ///
    /// # Errors
    /// Coupe hors du tronc.
    pub fn piece(mut self, piece: Piece) -> Result<Self, TreeError> {
        let length = self.trunk_length();
        let check = |field, value: f32, low: f32, high: f32| {
            if (low..=high).contains(&value) {
                Ok(())
            } else {
                let value = value.to_string();
                Err(TreeError::OutOfRange {
                    field,
                    value,
                    low,
                    high,
                })
            }
        };
        match piece {
            Piece::Whole => {}
            Piece::Notched { at, side, depth } => {
                let open = (self.trunk_at(at).1 * depth * 1.1).clamp(0.02, 0.35);
                check("piece.at", at, open + 0.02, length - open)?;
                check("piece.depth", depth, 0.0, 0.9)?;
                let low = self.split(at - open);
                let middle = self.split(at);
                let high = self.split(at + open * 0.6);
                let a = side.to_radians();
                self.cut.notch = Some(Notch {
                    rows: [low, middle, high],
                    side: Vec3::new(crate::math::sin(a), 0.0, -crate::math::cos(a)),
                    depth,
                });
            }
            Piece::Stump { at } => {
                check("piece.at", at, 0.05, length)?;
                let end = self.split(at);
                self.cut.shown = self.above(end).into_iter().map(|a| !a).collect();
                self.cut.shown[end as usize] = true;
                self.cut.ends[1] = Some(end);
            }
            Piece::Top { at } => {
                check("piece.at", at, 0.05, length)?;
                let end = self.split(at);
                self.cut.shown = self.above(end);
                self.cut.ends[0] = Some(end);
                self.cut.origin = self.nodes[end as usize].at;
            }
            Piece::Log { from, to } => {
                check("piece.from", from, 0.0, length)?;
                check("piece.to", to, from + 0.1, length + 0.01)?;
                let low = self.split(from);
                let high = self.split(to.min(length));
                let above = (self.above(low), self.above(high));
                self.cut.shown = (self.nodes.iter().enumerate())
                    .map(|(n, node)| node.trunk && above.0[n] && (!above.1[n] || n as u32 == high))
                    .collect();
                self.cut.ends = [Some(low), Some(high)];
                self.cut.origin = self.nodes[low as usize].at;
            }
        }
        Ok(self)
    }

    fn trunk_nodes(&self) -> Vec<u32> {
        (self.nodes.iter().enumerate())
            .filter(|(_, n)| n.trunk)
            .map(|(n, _)| n as u32)
            .collect()
    }

    fn edge(&self, a: u32, b: u32) -> f32 {
        self.nodes[a as usize]
            .at
            .distance(self.nodes[b as usize].at)
    }

    /// Nœuds nourris à travers `from`, lui compris.
    fn above(&self, from: u32) -> Vec<bool> {
        let mut out = vec![false; self.nodes.len()];
        out[from as usize] = true;
        for (n, node) in self.nodes.iter().enumerate() {
            if node.parent != ROOT && out[node.parent as usize] {
                out[n] = true;
            }
        }
        out
    }

    /// Ajoute un nœud sur le tronc à `at` mètres du pied et renvoie son rang.
    fn split(&mut self, at: f32) -> u32 {
        let trunk = self.trunk_nodes();
        let mut run = 0.0;
        for w in trunk.windows(2) {
            let long = self.edge(w[0], w[1]);
            if at <= run + 1e-3 {
                return w[0];
            }
            if at < run + long - 1e-3 {
                let t = (at - run) / long;
                let (a, b) = (self.nodes[w[0] as usize], self.nodes[w[1] as usize]);
                let rank = w[1];
                self.nodes.insert(
                    rank as usize,
                    Node {
                        at: a.at.lerp(b.at, t),
                        parent: w[0],
                        radius: mix(a.radius, b.radius, t),
                        sprigs: 0,
                        ..b
                    },
                );
                for (n, node) in self.nodes.iter_mut().enumerate() {
                    if n as u32 > rank && node.parent != ROOT && node.parent >= rank {
                        node.parent += 1;
                    }
                }
                self.nodes[rank as usize + 1].parent = rank;
                if let Some(notch) = &mut self.cut.notch {
                    for row in &mut notch.rows {
                        *row += u32::from(*row >= rank);
                    }
                }
                return rank;
            }
            run += long;
        }
        trunk.last().copied().unwrap_or(0)
    }
}

/// Bois de bout : cernes, aubier clair et fentes, vus de dessus.
pub(crate) fn rings(growth: &Growth) -> Picture {
    const SIDE: u32 = 256;
    let palm = growth.kind.habit == Habit::Palm;
    let seed = growth.recipe.seed as u32;
    let mut dice = Dice::new(growth.recipe.seed, 90);
    // Au-delà, les cernes seraient plus fins que les pixels.
    let count = growth.recipe.age.clamp(4.0, 60.0);
    let cracks: Vec<(f32, f32)> = (0..5)
        .map(|_| (dice.around() * TAU * 0.5, dice.range(0.3, 0.95)))
        .collect();
    let dark = growth.kind.bark_colors[1];
    let heart: [f32; 3] = [0.27, 0.165, 0.085];
    let sap: [f32; 3] = [0.42, 0.30, 0.17];
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let p = [x, y].map(|v| (v as f32 + 0.5) / SIDE as f32 * 2.0 - 1.0);
            let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
            let a = atan2(p[1], p[0]);
            let noise = |scale: f32, layer: u32| {
                let at = glam::Vec2::new(p[0] * scale + 8.0, p[1] * scale + 8.0);
                fractal(at, [4096, 4096], 3, seed.wrapping_add(layer))
            };
            let tone = if palm {
                // Un palmier n'a pas de cernes, mais des faisceaux de fibres.
                0.75 + 0.5 * smooth(0.45, 0.7, noise(60.0, 2))
            } else {
                let ring = (r + 0.05 * (noise(2.5, 1) - 0.5)) * count;
                let part = ring - ring.floor();
                1.08 - 0.42 * smooth(0.55, 0.98, part)
            };
            let split = (cracks.iter())
                .map(|(way, far)| {
                    let mut gap = (a - way).abs();
                    gap = gap.min(TAU - gap) * r;
                    let width = 0.022 * (1.0 - r / far).max(0.0) * (0.6 + noise(9.0, 4));
                    1.0 - smooth(width * 0.4, width + 1e-4, gap)
                })
                .fold(0.0, f32::max);
            let aged = smooth(0.62, 0.72, r);
            let rough = 0.86 + 0.28 * noise(38.0, 3);
            let color: [f32; 3] = std::array::from_fn(|i| {
                let wood = mix(heart[i], sap[i], aged) * tone * rough * (1.0 - 0.8 * split);
                mix(wood, dark[i] * 0.6, smooth(0.94, 0.965, r))
            });
            rgba.extend(color.map(srgb));
            rgba.push(255);
        }
    }
    Picture {
        width: SIDE,
        height: SIDE,
        rgba,
    }
}

/// Tronçon de bois, du plus gros bout au plus fin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bone {
    /// Gros bout (m, dans le repère du morceau).
    pub from: Vec3,
    /// Petit bout.
    pub to: Vec3,
    /// Rayon moyen (m).
    pub radius: f32,
}

impl Growth {
    /// Squelette simple du morceau, pour les chocs : le tronc en `trunk` tronçons au plus, puis
    /// ses `limbs` plus grosses branches.
    #[must_use]
    pub fn bones(&self, trunk: usize, limbs: usize) -> Vec<Bone> {
        let origin = self.cut.origin;
        let bone = |a: u32, b: u32| {
            let (a, b) = (self.nodes[a as usize], self.nodes[b as usize]);
            Bone {
                from: a.at - origin,
                to: b.at - origin,
                radius: (a.radius + b.radius) * 0.5,
            }
        };
        let stem: Vec<u32> = (self.trunk_nodes().into_iter())
            .filter(|n| self.cut.shows(*n))
            .collect();
        let step = stem.len().saturating_sub(1).div_ceil(trunk.max(1)).max(1);
        let mut out: Vec<Bone> = (0..stem.len().saturating_sub(1))
            .step_by(step)
            .map(|i| bone(stem[i], stem[(i + step).min(stem.len() - 1)]))
            .collect();
        // Une branche se suit par son plus gros rameau.
        let mut thickest: Vec<Option<u32>> = vec![None; self.nodes.len()];
        let mut starts = Vec::new();
        for (n, node) in self.nodes.iter().enumerate().skip(1) {
            let n = n as u32;
            if node.trunk || node.parent == ROOT || !self.cut.shows(n) {
                continue;
            }
            if self.nodes[node.parent as usize].trunk {
                starts.push(n);
                continue;
            }
            let slot = &mut thickest[node.parent as usize];
            if slot.is_none_or(|k| self.nodes[k as usize].radius < node.radius) {
                *slot = Some(n);
            }
        }
        let mut branches: Vec<Bone> = (starts.into_iter())
            .map(|start| {
                let mut end = start;
                while let Some(next) = thickest[end as usize] {
                    // Le bout, trop fin, plie au lieu de porter.
                    if self.nodes[next as usize].radius < 0.012 {
                        break;
                    }
                    end = next;
                }
                bone(self.nodes[start as usize].parent, end)
            })
            .filter(|b| b.from.distance(b.to) > 0.3)
            .collect();
        let size = |b: &Bone| b.radius * b.from.distance(b.to);
        branches.sort_by(|a, b| size(b).total_cmp(&size(a)));
        branches.truncate(limbs);
        for branch in &mut branches {
            // Le pied de la branche a le rayon du tronc : seul celui du bois compte.
            branch.radius = branch.radius.min(self.trunk * 0.25);
        }
        out.extend(branches);
        out
    }
}
