//! Usure du terrain en jeu (phase 161) : ce que l'eau a creusé ou déposé depuis la création de
//! la carte. Le fichier de l'auteur n'est jamais réécrit ; l'usure s'ajoute à ses hauteurs dans
//! la physique, à l'écran et dans la sauvegarde de la partie.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glam::{Vec2, Vec3};
use se_ecs::component::Component;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Nom du composant dans le registre.
pub const TERRAIN_WEAR: &str = "TerrainWear";
/// Points par côté d'un carreau d'usure.
pub const WEAR_SIDE: usize = 16;
const POINTS: usize = WEAR_SIDE * WEAR_SIDE;
/// Profondeur sous la surface où un surplomb ne suit plus le sol usé (m).
const ROOTS: f32 = 4.0;
/// Limite d'usure (m).
const DEEPEST: f32 = 100.0;

/// Carreau d'usure (X, Z).
pub type WearKey = [i32; 2];

/// Hauteurs ajoutées (m) aux points d'un carreau.
#[derive(Debug, Clone, PartialEq)]
pub struct WearTile {
    /// Ligne par ligne, Z croissant.
    pub rise: [f32; POINTS],
    /// Change à chaque modification.
    pub revision: u64,
}

/// Usure d'un terrain (composant « `TerrainWear` », sur l'entité `Terrain`).
#[derive(Component, Debug, Clone, PartialEq)]
pub struct TerrainWear {
    spacing: f32,
    origin: Vec2,
    tiles: BTreeMap<WearKey, Arc<WearTile>>,
    revision: u64,
}

impl Default for TerrainWear {
    fn default() -> Self {
        Self::new(1.0, Vec2::ZERO)
    }
}

impl TerrainWear {
    /// Terrain intact, points espacés de `spacing` mètres à partir de `origin`.
    #[must_use]
    pub fn new(spacing: f32, origin: Vec2) -> Self {
        Self {
            spacing: if spacing.is_finite() {
                spacing.clamp(0.05, 64.0)
            } else {
                1.0
            },
            origin,
            tiles: BTreeMap::new(),
            revision: 0,
        }
    }

    /// Écart entre deux points (m).
    #[must_use]
    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    /// Premier point.
    #[must_use]
    pub fn origin(&self) -> Vec2 {
        self.origin
    }

    /// Change à chaque modification.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// `true` si rien n'a bougé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Carreaux touchés.
    pub fn tiles(&self) -> impl Iterator<Item = (WearKey, &WearTile)> {
        self.tiles.iter().map(|(k, t)| (*k, &**t))
    }

    /// Carreau `key`, s'il est touché.
    #[must_use]
    pub fn tile(&self, key: WearKey) -> Option<&WearTile> {
        self.tiles.get(&key).map(|t| &**t)
    }

    /// Rectangle (x, z) couvert par un carreau, avec un point de marge : là où il se voit.
    #[must_use]
    pub fn bounds(&self, key: WearKey) -> (Vec2, Vec2) {
        let side = WEAR_SIDE as f32 * self.spacing;
        let low = self.origin + Vec2::new(key[0] as f32, key[1] as f32) * side;
        (low - self.spacing, low + side)
    }

    /// Remplace un carreau (réseau). Les valeurs absurdes sont ramenées dans les limites.
    pub fn set_tile(&mut self, key: WearKey, rise: [f32; POINTS]) {
        self.revision += 1;
        let tile = WearTile {
            rise: rise.map(limited),
            revision: self.revision,
        };
        self.tiles.insert(key, Arc::new(tile));
    }

    fn place(i: i32, j: i32) -> (WearKey, usize) {
        let side = WEAR_SIDE as i32;
        let key = [i.div_euclid(side), j.div_euclid(side)];
        let at = j.rem_euclid(side) * side + i.rem_euclid(side);
        (key, at as usize)
    }

    /// Usure au point (i, j) de la grille (m).
    #[must_use]
    pub fn point(&self, i: i32, j: i32) -> f32 {
        let (key, at) = Self::place(i, j);
        self.tiles.get(&key).map_or(0.0, |t| t.rise[at])
    }

    /// Ajoute `rise` mètres au point (i, j).
    pub fn raise(&mut self, i: i32, j: i32, rise: f32) {
        if rise == 0.0 || !rise.is_finite() {
            return;
        }
        let (key, at) = Self::place(i, j);
        self.revision += 1;
        let tile = Arc::make_mut(self.tiles.entry(key).or_insert_with(|| {
            Arc::new(WearTile {
                rise: [0.0; POINTS],
                revision: 0,
            })
        }));
        tile.rise[at] = limited(tile.rise[at] + rise);
        tile.revision = self.revision;
    }

    /// Usure interpolée en (x, z) (m) : positive où la matière s'est déposée.
    #[must_use]
    pub fn at(&self, x: f32, z: f32) -> f32 {
        if self.tiles.is_empty() {
            return 0.0;
        }
        let g = (Vec2::new(x, z) - self.origin) / self.spacing;
        let low = g.floor();
        let t = g - low;
        let (i, j) = (low.x as i32, low.y as i32);
        let (key, at) = Self::place(i, j);
        let corners = if at % WEAR_SIDE + 1 < WEAR_SIDE && at + WEAR_SIDE < POINTS {
            // Les quatre points sont presque toujours dans le même carreau.
            let Some(tile) = self.tiles.get(&key) else {
                return 0.0;
            };
            [at, at + 1, at + WEAR_SIDE, at + WEAR_SIDE + 1].map(|at| tile.rise[at])
        } else {
            [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].map(|(i, j)| self.point(i, j))
        };
        let a = corners[0] * (1.0 - t.x) + corners[1] * t.x;
        let b = corners[2] * (1.0 - t.x) + corners[3] * t.x;
        a * (1.0 - t.y) + b * t.y
    }

    /// Dépose (ou enlève, si négatif) `volume` m³ autour de (x, z), étalé sur `reach` mètres.
    pub fn pile(&mut self, x: f32, z: f32, reach: f32, volume: f64) {
        let reach = (reach.max(self.spacing) / self.spacing).min(64.0);
        let g = (Vec2::new(x, z) - self.origin) / self.spacing;
        let span = |c: f32| (c - reach).ceil() as i32..=(c + reach).floor() as i32;
        let weight = |i: i32, j: i32| {
            let away = (Vec2::new(i as f32, j as f32) - g).abs() / reach;
            f64::from((1.0 - away.x).max(0.0) * (1.0 - away.y).max(0.0))
        };
        let total: f64 = span(g.y)
            .flat_map(|j| span(g.x).map(move |i| (i, j)))
            .map(|(i, j)| weight(i, j))
            .sum();
        if total <= 0.0 {
            return;
        }
        let rise = volume / f64::from(self.spacing) / f64::from(self.spacing) / total;
        for j in span(g.y) {
            for i in span(g.x) {
                self.raise(i, j, (rise * weight(i, j)) as f32);
            }
        }
    }

    /// Volume déposé moins volume creusé (m³).
    #[must_use]
    pub fn balance(&self) -> f64 {
        let area = f64::from(self.spacing) * f64::from(self.spacing);
        self.sum(f64::from) * area
    }

    /// Volume creusé (m³), sans compter les dépôts.
    #[must_use]
    pub fn dug(&self) -> f64 {
        let area = f64::from(self.spacing) * f64::from(self.spacing);
        self.sum(|r| f64::from((-r).max(0.0))) * area
    }

    fn sum(&self, of: impl Fn(f32) -> f64) -> f64 {
        self.tiles
            .values()
            .flat_map(|t| t.rise.iter())
            .map(|r| of(*r))
            .sum()
    }

    /// Creux le plus profond et dépôt le plus haut (m).
    #[must_use]
    pub fn extremes(&self) -> (f32, f32) {
        self.tiles
            .values()
            .flat_map(|t| t.rise.iter())
            .fold((0.0, 0.0), |(lo, hi), r| (lo.min(*r), hi.max(*r)))
    }

    /// Déplace un sommet du terrain. `top` : hauteur du sol d'origine au-dessus de lui ; ce qui
    /// est enfoui (tunnel, dessous d'une arche) bouge de moins en moins.
    #[must_use]
    pub fn moved(&self, p: Vec3, top: f32) -> f32 {
        let rise = self.at(p.x, p.z);
        if rise == 0.0 {
            return p.y;
        }
        p.y + rise * (1.0 - (top - p.y - 0.5).max(0.0) / ROOTS).clamp(0.0, 1.0)
    }

    /// Fait glisser ce qui est plus raide que `talus` (pente : hauteur sur longueur) autour des
    /// points touchés de `keys`. `base` donne les hauteurs d'origine : une falaise voulue par
    /// l'auteur tient. Rien n'est créé ni perdu. Renvoie les carreaux où quelque chose a bougé.
    pub fn slump(
        &mut self,
        keys: &[WearKey],
        base: impl Fn(i32, i32) -> Option<f32> + Sync,
        talus: impl Fn(i32, i32) -> Option<f32> + Sync,
    ) -> Vec<WearKey> {
        let side = WEAR_SIDE as i32;
        let known = &*self;
        let moves = se_core::par_map(keys, 1, |_, key| {
            let mut moves: Vec<(i32, i32, f32)> = Vec::new();
            for j in key[1] * side - 1..(key[1] + 1) * side {
                for i in key[0] * side - 1..(key[0] + 1) * side {
                    let worn = known.point(i, j);
                    for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                        let other = known.point(ni, nj);
                        if worn == other {
                            continue;
                        }
                        let (Some(here), Some(there)) = (base(i, j), base(ni, nj)) else {
                            continue;
                        };
                        let drop = (here + worn) - (there + other);
                        let first = here - there;
                        let (from, to) = if drop > 0.0 {
                            ((i, j), (ni, nj))
                        } else {
                            ((ni, nj), (i, j))
                        };
                        let Some(slope) = talus(from.0, from.1) else {
                            continue;
                        };
                        let holds = (slope * self.spacing).max(first * drop.signum());
                        let extra = drop.abs() - holds;
                        if extra > 1e-3 {
                            // Un point peut donner à quatre voisins : jamais plus que son excès.
                            let slide = extra * 0.2;
                            moves.push((from.0, from.1, -slide));
                            moves.push((to.0, to.1, slide));
                        }
                    }
                }
            }
            moves
        });
        let mut touched = Vec::new();
        for (i, j, rise) in moves.into_iter().flatten() {
            self.raise(i, j, rise);
            touched.push(Self::place(i, j).0);
        }
        touched.sort_unstable();
        touched.dedup();
        touched
    }
}

fn limited(rise: f32) -> f32 {
    if rise.is_finite() {
        rise.clamp(-DEEPEST, DEEPEST)
    } else {
        0.0
    }
}

/// `true` si le modèle `model` est un morceau affiché du terrain `terrain` (chemin du
/// `.seterrain` ou du `.serelief`), tel que la cuisson les nomme.
#[must_use]
pub fn is_terrain_piece(model: &str, terrain: &str) -> bool {
    let stem = |p: &str| {
        let file = p.rsplit(['/', '\\']).next().unwrap_or(p);
        file.rsplit_once('.').map_or(file, |(s, _)| s).to_owned()
    };
    let (piece, name) = (stem(model), stem(terrain));
    let numbers = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    if let Some(rest) = piece.strip_prefix("chunk_") {
        // Le dossier de cuisson est au choix de l'auteur.
        return numbers(rest);
    }
    piece
        .strip_prefix(&name)
        .and_then(|r| r.strip_prefix('_'))
        .is_some_and(numbers)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    spacing: f32,
    origin: [f32; 2],
    /// Carreaux : place et hauteurs, `zstd` puis base64.
    #[serde(default)]
    tiles: String,
}

const TILE_BYTES: usize = 8 + POINTS * 4;
/// Carreaux au plus dans une sauvegarde (16 Mo de hauteurs).
const MOST: usize = 1 << 14;

impl Serialize for TerrainWear {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut raw = Vec::with_capacity(self.tiles.len() * TILE_BYTES);
        for (key, tile) in &self.tiles {
            key.iter()
                .for_each(|k| raw.extend_from_slice(&k.to_le_bytes()));
            tile.rise
                .iter()
                .for_each(|r| raw.extend_from_slice(&r.to_le_bytes()));
        }
        let tiles = if raw.is_empty() {
            String::new()
        } else {
            STANDARD.encode(zstd::bulk::compress(&raw, 3).map_err(serde::ser::Error::custom)?)
        };
        Saved {
            spacing: self.spacing,
            origin: self.origin.to_array(),
            tiles,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TerrainWear {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bad = |e: String| {
            <D::Error as serde::de::Error>::custom(format!("usure du terrain illisible : {e}"))
        };
        let saved = Saved::deserialize(deserializer)?;
        let mut wear = Self::new(saved.spacing, Vec2::from(saved.origin));
        if saved.tiles.is_empty() {
            return Ok(wear);
        }
        let packed = STANDARD
            .decode(&saved.tiles)
            .map_err(|e| bad(e.to_string()))?;
        let raw =
            zstd::bulk::decompress(&packed, MOST * TILE_BYTES).map_err(|e| bad(e.to_string()))?;
        let (tiles, rest) = raw.as_chunks::<TILE_BYTES>();
        if !rest.is_empty() {
            return Err(bad("carreau incomplet".to_owned()));
        }
        for bytes in tiles {
            let word = |at: usize| [0, 1, 2, 3].map(|b| bytes[at * 4 + b]);
            let key = [i32::from_le_bytes(word(0)), i32::from_le_bytes(word(1))];
            wear.set_tile(
                key,
                std::array::from_fn(|i| f32::from_le_bytes(word(i + 2))),
            );
        }
        Ok(wear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piles_keep_their_volume_and_survive_a_save() {
        let mut wear = TerrainWear::new(2.0, Vec2::new(-100.0, -50.0));
        wear.pile(3.3, 7.1, 0.5, 2.5);
        wear.pile(-40.0, 12.0, 7.0, -4.0);
        assert!((wear.balance() + 1.5).abs() < 1e-5, "{}", wear.balance());
        assert!(wear.at(3.3, 7.1) > 0.1);
        let text = serde_json::to_string(&wear).unwrap();
        let back: TerrainWear = serde_json::from_str(&text).unwrap();
        for (x, z) in [(3.3, 7.1), (-40.0, 12.0), (80.0, 80.0)] {
            assert_eq!(wear.at(x, z), back.at(x, z));
        }
    }

    #[test]
    fn a_steep_heap_slides_to_its_slope_and_a_cliff_stands() {
        let mut wear = TerrainWear::new(1.0, Vec2::ZERO);
        wear.raise(20, 20, 10.0);
        // Falaise de 30 m voulue par l'auteur en x = 40.
        let base = |i: i32, _: i32| Some(if i < 40 { 0.0 } else { 30.0 });
        for _ in 0..800 {
            let keys: Vec<WearKey> = wear.tiles().map(|(k, _)| k).collect();
            wear.slump(&keys, base, |_, _| Some(0.65));
        }
        assert!((wear.balance() - 10.0).abs() < 1e-3, "{}", wear.balance());
        let steep = (0..39)
            .map(|i| (wear.point(i, 20) - wear.point(i + 1, 20)).abs())
            .fold(0.0, f32::max);
        assert!(steep < 0.67, "{steep}");
        assert_eq!(wear.point(40, 20), 0.0);
    }

    #[test]
    fn baked_pieces_are_recognised() {
        let land = "terrains/vallee.seterrain";
        assert!(is_terrain_piece(
            "terrains/vallee_baked/chunk_0_3_lod0.glb",
            land
        ));
        assert!(is_terrain_piece("cuit/vallee_2_1.glb", land));
        assert!(!is_terrain_piece("terrains/vallee_baked/water.glb", land));
        assert!(!is_terrain_piece("props/vallee_rocher.glb", land));
    }
}
