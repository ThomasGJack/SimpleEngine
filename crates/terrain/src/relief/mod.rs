//! **Relief** (phase 83) : terrain en maillage volumique. Contrairement à la heightmap de la
//! phase 26 (une seule hauteur par point), Relief décrit la roche par une densité 3D :
//! surplombs, arches, falaises verticales et tunnels deviennent possibles.
//!
//! La densité vaut `y − hauteur_de_base(x, z)` (négatif = roche), puis chaque
//! [`SculptOp`] est rejouée dans l'ordre (ajout ou creusement, fondu doux). Rien n'est
//! stocké voxel par voxel : un relief de 4 km² tient en quelques kilo-octets de texte
//! (`.serelief`), et chaque morceau est maillé à la demande ([`relief_chunk_mesh`], Surface
//! Nets, coutures étanches entre morceaux) puis cuit en `.glb` ([`bake_relief`]) pour le
//! streaming par tuiles de la phase 27 ([`crate::TerrainTileLoader`]).
//!
//! Requêtes de sol pour la navigation, les véhicules et la construction :
//! [`Relief::ground_below`] (sol le plus haut sous un point, donc sous une arche c'est le sol
//! et pas la voûte), [`Relief::top_height`], [`Relief::normal_at`], [`ReliefView`].

pub mod bake;
pub mod mesher;
pub mod shape;

use std::path::Path;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::{Heightmap, Terrain, TerrainError};

pub use bake::{RELIEF_MATERIAL_COLOR, bake_relief, bake_relief_columns};
pub use mesher::{relief_chunk_mesh, relief_column_mesh};
pub use shape::{SculptMode, SculptOp, Shape, smooth_min};

/// Version du format `.serelief`.
pub const RELIEF_VERSION: u32 = 1;
/// Extension des fichiers de relief.
pub const RELIEF_EXTENSION: &str = "serelief";
/// Distance maximale à l'origine (m).
const MAX_COORDINATE: f32 = 100_000.0;
/// Voxels de haut en bas de la région, au plus.
const MAX_VERTICAL_VOXELS: f32 = 20_000.0;
/// Morceaux d'un relief, au plus.
const MAX_CHUNKS: u64 = 1 << 24;

/// Sol de départ, avant sculpture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReliefBase {
    /// Sol plat à `height` mètres.
    Flat {
        /// Altitude (m).
        height: f32,
    },
    /// Heightmap d'un terrain de la phase 26 (`.seterrain`, chemin relatif au `.serelief`).
    Terrain {
        /// Chemin du `.seterrain`.
        path: String,
    },
}

/// Coordonnées d'un morceau 3D du relief.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChunkKey {
    /// Colonne (vers l'est).
    pub x: u32,
    /// Étage (vers le haut).
    pub y: u32,
    /// Ligne (vers le sud).
    pub z: u32,
}

/// Terrain volumique sculptable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Relief {
    /// Version du format ([`RELIEF_VERSION`]).
    pub version: u32,
    /// Nom.
    pub name: String,
    /// Coin minimal de la région (m).
    pub min: [f32; 3],
    /// Coin maximal de la région (m).
    pub max: [f32; 3],
    /// Taille d'un voxel de maillage (m).
    pub voxel: f32,
    /// Voxels par côté de morceau.
    pub chunk_voxels: u32,
    /// Sol de départ.
    pub base: ReliefBase,
    /// Niveau de l'eau, s'il y en a (m).
    #[serde(default)]
    pub water_level: Option<f32>,
    /// Sculptures, rejouées dans l'ordre.
    #[serde(default)]
    pub ops: Vec<SculptOp>,
    /// Heightmap de base chargée (pour [`ReliefBase::Terrain`]).
    #[serde(skip)]
    heights: Option<Arc<Heightmap>>,
}

impl Relief {
    /// Relief sur sol plat.
    ///
    /// # Errors
    /// Région, voxel ou taille de morceau invalides.
    pub fn flat(
        name: &str,
        min: Vec3,
        max: Vec3,
        voxel: f32,
        chunk_voxels: u32,
        height: f32,
    ) -> Result<Self, TerrainError> {
        let relief = Self {
            version: RELIEF_VERSION,
            name: name.to_owned(),
            min: min.to_array(),
            max: max.to_array(),
            voxel,
            chunk_voxels,
            base: ReliefBase::Flat { height },
            water_level: None,
            ops: Vec::new(),
            heights: None,
        };
        relief.validate()?;
        Ok(relief)
    }

    /// Conversion depuis un terrain de la phase 26 : sa heightmap devient le sol de base,
    /// ses grottes deviennent des tunnels creusés, son eau est reprise. La région couvre le
    /// terrain, de `margin_below` mètres sous son point le plus bas à `margin_above` mètres
    /// au-dessus du plus haut.
    ///
    /// # Errors
    /// Voxel, taille de morceau ou marges invalides.
    pub fn from_terrain(
        terrain: &Terrain,
        source_path: &str,
        voxel: f32,
        chunk_voxels: u32,
        margin_below: f32,
        margin_above: f32,
    ) -> Result<Self, TerrainError> {
        let map = &terrain.heights;
        let (lo, hi) = map.min_max();
        let o = map.origin();
        let s = map.size();
        let mut relief = Self {
            version: RELIEF_VERSION,
            name: terrain.name.clone(),
            min: [o.x, lo - margin_below, o.y],
            max: [o.x + s.x, hi + margin_above, o.y + s.y],
            voxel,
            chunk_voxels,
            base: ReliefBase::Terrain {
                path: source_path.to_owned(),
            },
            water_level: (lo < terrain.water_level).then_some(terrain.water_level),
            ops: Vec::new(),
            heights: Some(Arc::new(map.clone())),
        };
        for cave in &terrain.caves {
            let curve = cave.curve(cave.radius.max(1.0));
            for w in curve.windows(2) {
                relief.ops.push(SculptOp {
                    mode: SculptMode::Subtract,
                    shape: Shape::Capsule {
                        a: w[0].to_array(),
                        b: w[1].to_array(),
                        radius: cave.radius,
                    },
                    smooth: 0.0,
                });
            }
        }
        relief.validate()?;
        Ok(relief)
    }

    /// Vérifie la région, le voxel, la base et les sculptures.
    ///
    /// # Errors
    /// Message lisible qui dit ce qui ne va pas.
    pub fn validate(&self) -> Result<(), TerrainError> {
        if self.version != RELIEF_VERSION {
            return Err(TerrainError::Invalid(format!(
                "version de relief {} inconnue (version gérée : {RELIEF_VERSION})",
                self.version
            )));
        }
        let (min, max) = (Vec3::from(self.min), Vec3::from(self.max));
        if !min.is_finite() || !max.is_finite() || (max - min).min_element() <= 0.0 {
            return Err(TerrainError::Invalid(format!(
                "région de relief invalide : min {:?}, max {:?} (attendu : max > min sur x, y et z)",
                self.min, self.max
            )));
        }
        if !(self.voxel.is_finite() && self.voxel >= 0.05) {
            return Err(TerrainError::Invalid(format!(
                "voxel {} m invalide (attendu : ≥ 0,05 m, typiquement 1 m)",
                self.voxel
            )));
        }
        if !(4..=128).contains(&self.chunk_voxels) {
            return Err(TerrainError::Invalid(format!(
                "chunk_voxels {} invalide (attendu : 4 à 128, typiquement 32)",
                self.chunk_voxels
            )));
        }
        self.validate_extent(min, max)?;
        if let ReliefBase::Flat { height } = self.base
            && !height.is_finite()
        {
            return Err(TerrainError::Invalid(format!(
                "hauteur de base {height} invalide"
            )));
        }
        for (i, op) in self.ops.iter().enumerate() {
            op.validate()
                .map_err(|e| TerrainError::Invalid(format!("sculpture n° {i} : {e}")))?;
        }
        Ok(())
    }

    /// Refuse une région trop loin de l'origine (la précision des positions s'y perd et la
    /// recherche du sol n'avance plus) ou trop découpée pour être parcourue.
    fn validate_extent(&self, min: Vec3, max: Vec3) -> Result<(), TerrainError> {
        if min.abs().max(max.abs()).max_element() > MAX_COORDINATE {
            return Err(TerrainError::Invalid(format!(
                "région de relief trop grande : min {:?}, max {:?} (attendu : à moins de {MAX_COORDINATE} m de l'origine)",
                self.min, self.max
            )));
        }
        let floors = (max.y - min.y) / self.voxel;
        if floors > MAX_VERTICAL_VOXELS {
            return Err(TerrainError::Invalid(format!(
                "relief trop fin pour sa hauteur : {floors:.0} voxels de haut ({MAX_VERTICAL_VOXELS} au plus), agrandir `voxel`"
            )));
        }
        let chunks: u64 = self.chunk_grid().iter().map(|n| u64::from(*n)).product();
        if chunks > MAX_CHUNKS {
            return Err(TerrainError::Invalid(format!(
                "relief de {chunks} morceaux ({MAX_CHUNKS} au plus) : agrandir `voxel` ou `chunk_voxels`"
            )));
        }
        Ok(())
    }

    /// Branche la heightmap d'un [`ReliefBase::Terrain`] déjà chargée.
    pub fn attach_heightmap(&mut self, heights: Heightmap) {
        self.heights = Some(Arc::new(heights));
    }

    /// Coin minimal (m).
    #[must_use]
    pub fn min(&self) -> Vec3 {
        Vec3::from(self.min)
    }

    /// Coin maximal (m).
    #[must_use]
    pub fn max(&self) -> Vec3 {
        Vec3::from(self.max)
    }

    /// Côté d'un morceau (m).
    #[must_use]
    pub fn chunk_size(&self) -> f32 {
        self.voxel * self.chunk_voxels as f32
    }

    /// Nombre de morceaux sur x, y et z.
    #[must_use]
    pub fn chunk_grid(&self) -> [u32; 3] {
        let n = ((self.max() - self.min()) / self.chunk_size()).ceil();
        [n.x as u32, n.y as u32, n.z as u32]
    }

    /// Boîte `(min, max)` d'un morceau (m).
    #[must_use]
    pub fn chunk_bounds(&self, key: ChunkKey) -> (Vec3, Vec3) {
        let lo =
            self.min() + Vec3::new(key.x as f32, key.y as f32, key.z as f32) * self.chunk_size();
        (lo, lo + Vec3::splat(self.chunk_size()))
    }

    /// Point du réseau de voxels d'indice global `(i, j, k)` (calcul identique d'un morceau
    /// à l'autre : les coutures ont exactement les mêmes flottants).
    #[must_use]
    pub fn lattice_point(&self, i: i64, j: i64, k: i64) -> Vec3 {
        self.min() + Vec3::new(i as f32, j as f32, k as f32) * self.voxel
    }

    /// Hauteur du sol de base (avant sculpture).
    #[must_use]
    pub fn base_height(&self, x: f32, z: f32) -> f32 {
        match (&self.base, &self.heights) {
            (_, Some(h)) => h.height_at(x, z),
            (ReliefBase::Flat { height }, None) => *height,
            // Heightmap non chargée : sol au bas de la région (signalé par `validate_loaded`).
            (ReliefBase::Terrain { .. }, None) => self.min[1],
        }
    }

    /// Erreur si la base est un terrain dont la heightmap n'a pas été chargée.
    ///
    /// # Errors
    /// Message qui nomme le fichier attendu.
    pub fn validate_loaded(&self) -> Result<(), TerrainError> {
        match (&self.base, &self.heights) {
            (ReliefBase::Terrain { path }, None) => Err(TerrainError::Invalid(format!(
                "relief « {} » : heightmap de base « {path} » non chargée (utiliser Relief::load \
                 ou attach_heightmap)",
                self.name
            ))),
            _ => Ok(()),
        }
    }

    /// Hauteurs minimale et maximale du sol de base sur un rectangle `(x, z)`.
    #[must_use]
    pub fn base_range(&self, lo: Vec2, hi: Vec2) -> (f32, f32) {
        match &self.heights {
            Some(map) => {
                let a = map.grid_coords(lo.x, lo.y).floor();
                let b = map.grid_coords(hi.x, hi.y).ceil();
                let (mut mn, mut mx) = (f32::MAX, f32::MIN);
                let (i0, i1) = (a.x as isize - 1, b.x as isize + 1);
                let (j0, j1) = (a.y as isize - 1, b.y as isize + 1);
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let h = map.get(i, j);
                        mn = mn.min(h);
                        mx = mx.max(h);
                    }
                }
                (mn, mx)
            }
            None => {
                let h = self.base_height(lo.x, lo.y);
                (h, h)
            }
        }
    }

    /// Sculptures dont la zone d'influence touche la boîte `[lo, hi]`, dans l'ordre.
    #[must_use]
    pub fn ops_touching(&self, lo: Vec3, hi: Vec3) -> Vec<&SculptOp> {
        self.ops
            .iter()
            .filter(|op| {
                let (a, b) = op.influence();
                a.cmple(hi).all() && b.cmpge(lo).all()
            })
            .collect()
    }

    /// Densité avec une liste de sculptures déjà filtrée.
    #[must_use]
    pub fn density_with(&self, p: Vec3, ops: &[&SculptOp]) -> f32 {
        let mut d = p.y - self.base_height(p.x, p.z);
        for op in ops {
            d = op.apply(d, p);
        }
        d
    }

    /// Densité au point `p` : négative dans la roche, positive dans l'air.
    #[must_use]
    pub fn density(&self, p: Vec3) -> f32 {
        let ops = self.ops_touching(p, p);
        self.density_with(p, &ops)
    }

    /// Vrai si `p` est dans la roche.
    #[must_use]
    pub fn is_solid(&self, p: Vec3) -> bool {
        self.density(p) < 0.0
    }

    /// Normale de la surface près de `p` (gradient de la densité).
    #[must_use]
    pub fn normal_at(&self, p: Vec3) -> Vec3 {
        let e = self.voxel * 0.5;
        let ops = self.ops_touching(p - Vec3::splat(e), p + Vec3::splat(e));
        let g = Vec3::new(
            self.density_with(p + Vec3::X * e, &ops) - self.density_with(p - Vec3::X * e, &ops),
            self.density_with(p + Vec3::Y * e, &ops) - self.density_with(p - Vec3::Y * e, &ops),
            self.density_with(p + Vec3::Z * e, &ops) - self.density_with(p - Vec3::Z * e, &ops),
        );
        g.try_normalize().unwrap_or(Vec3::Y)
    }

    /// Sol le plus haut sous `(x, y, z)` : on descend depuis `y` jusqu'à entrer dans la
    /// roche. Sous une arche ou un surplomb, c'est donc le sol et pas la voûte. Si `y` est
    /// déjà dans la roche (marche, pente raide), on remonte au plus de 2 m pour trouver la
    /// surface. `None` = aucun sol (hors région, ou vide jusqu'en bas).
    #[must_use]
    pub fn ground_below(&self, x: f32, y: f32, z: f32) -> Option<f32> {
        let (lo, hi) = (self.min(), self.max());
        if x < lo.x || x > hi.x || z < lo.z || z > hi.z {
            return None;
        }
        let step = self.voxel * 0.5;
        let column_lo = Vec3::new(x, lo.y, z);
        let column_hi = Vec3::new(x, hi.y, z);
        let ops = self.ops_touching(column_lo, column_hi);
        let dens = |yy: f32| self.density_with(Vec3::new(x, yy, z), &ops);
        let mut top = y.min(hi.y);
        if dens(top) < 0.0 {
            // Dans la roche : chercher l'air juste au-dessus.
            let mut up = top;
            let limit = (top + 2.0).min(hi.y);
            while up < limit && dens(up) < 0.0 {
                up += step;
            }
            if dens(up) < 0.0 {
                return None;
            }
            top = up;
        }
        let mut air = top;
        let mut probe = top - step;
        while probe >= lo.y {
            if dens(probe) < 0.0 {
                let mut solid = probe;
                for _ in 0..14 {
                    let mid = (air + solid) * 0.5;
                    if dens(mid) < 0.0 {
                        solid = mid;
                    } else {
                        air = mid;
                    }
                }
                return Some((air + solid) * 0.5);
            }
            air = probe;
            probe -= step;
        }
        None
    }

    /// Plus haute surface en `(x, z)` (sommet d'une arche compris).
    #[must_use]
    pub fn top_height(&self, x: f32, z: f32) -> Option<f32> {
        self.ground_below(x, self.max[1], z)
    }

    /// Morceaux touchés par une boîte (pour savoir quoi remailler).
    #[must_use]
    pub fn chunks_touching(&self, lo: Vec3, hi: Vec3) -> Vec<ChunkKey> {
        let grid = self.chunk_grid();
        let cs = self.chunk_size();
        // Un voxel de marge : les sommets de bord dépendent des voisins.
        let a = ((lo - self.min()) / cs - Vec3::splat(self.voxel / cs))
            .floor()
            .max(Vec3::ZERO);
        let b = ((hi - self.min()) / cs + Vec3::splat(self.voxel / cs)).floor();
        let mut out = Vec::new();
        for y in a.y as u32..=(b.y.max(0.0) as u32).min(grid[1].saturating_sub(1)) {
            for z in a.z as u32..=(b.z.max(0.0) as u32).min(grid[2].saturating_sub(1)) {
                for x in a.x as u32..=(b.x.max(0.0) as u32).min(grid[0].saturating_sub(1)) {
                    out.push(ChunkKey { x, y, z });
                }
            }
        }
        out
    }

    /// Ajoute une sculpture et renvoie les morceaux à remailler.
    ///
    /// # Errors
    /// Forme invalide (rien n'est modifié).
    pub fn sculpt(&mut self, op: SculptOp) -> Result<Vec<ChunkKey>, TerrainError> {
        op.validate()?;
        let (lo, hi) = op.influence();
        let dirty = self.chunks_touching(lo, hi);
        self.ops.push(op);
        Ok(dirty)
    }

    /// Vrai si le morceau peut contenir de la surface (les autres sont sautés).
    #[must_use]
    pub fn chunk_may_have_surface(&self, key: ChunkKey) -> bool {
        let (lo, hi) = self.chunk_bounds(key);
        let m = Vec3::splat(self.voxel * 2.0);
        let (lo, hi) = (lo - m, hi + m);
        let (bmin, bmax) = self.base_range(Vec2::new(lo.x, lo.z), Vec2::new(hi.x, hi.z));
        (bmax >= lo.y && bmin <= hi.y) || !self.ops_touching(lo, hi).is_empty()
    }

    /// Texte JSON (`.serelief`).
    ///
    /// # Errors
    /// Sérialisation impossible.
    pub fn to_json(&self) -> Result<String, TerrainError> {
        serde_json::to_string_pretty(self)
            .map_err(|e| TerrainError::Invalid(format!("relief vers JSON : {e}")))
    }

    /// Lecture d'un texte `.serelief` (heightmap de base non chargée).
    ///
    /// # Errors
    /// JSON ou contenu invalide.
    pub fn from_json(json: &str, origin: &str) -> Result<Self, TerrainError> {
        let relief: Self =
            serde_json::from_str(json).map_err(|e| TerrainError::format(origin, e))?;
        relief
            .validate()
            .map_err(|e| TerrainError::format(origin, e))?;
        Ok(relief)
    }

    /// Charge un `.serelief` et, si besoin, le `.seterrain` de base (chemin relatif).
    ///
    /// # Errors
    /// Fichier illisible ou invalide, terrain de base introuvable.
    pub fn load(path: &Path) -> Result<Self, TerrainError> {
        let json =
            std::fs::read_to_string(path).map_err(|e| TerrainError::io(path.display(), e))?;
        let mut relief = Self::from_json(&json, &path.display().to_string())?;
        if let ReliefBase::Terrain { path: base } = &relief.base {
            let dir = path.parent().unwrap_or(Path::new(""));
            let terrain = Terrain::load(&dir.join(base))?;
            relief.attach_heightmap(terrain.heights);
        }
        Ok(relief)
    }

    /// Écrit le `.serelief` (le terrain de base n'est pas réécrit).
    ///
    /// # Errors
    /// Extension incorrecte ou écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), TerrainError> {
        if path.extension().and_then(|e| e.to_str()) != Some(RELIEF_EXTENSION) {
            return Err(TerrainError::Invalid(format!(
                "« {} » : extension .{RELIEF_EXTENSION} attendue",
                path.display()
            )));
        }
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir).map_err(|e| TerrainError::io(dir.display(), e))?;
        }
        std::fs::write(path, self.to_json()?).map_err(|e| TerrainError::io(path.display(), e))
    }
}

/// Vue « sol 2D » d'un relief pour les systèmes qui demandent une hauteur par `(x, z)`
/// (navigation, véhicules) : la hauteur rendue est le sol sous `reference_y + step_up`.
/// L'appelant met `reference_y` à l'altitude de l'agent ou du véhicule ; sous une arche,
/// il obtient donc le sol du passage et pas le sommet de l'arche.
#[derive(Debug, Clone)]
pub struct ReliefView {
    /// Relief partagé.
    pub relief: Arc<Relief>,
    /// Altitude de référence (pieds de l'agent, bas du véhicule) (m).
    pub reference_y: f32,
    /// Marche maximale qu'on peut monter d'un coup (m).
    pub step_up: f32,
}

impl ReliefView {
    /// Vue à l'altitude `reference_y`, marche de 0,6 m.
    #[must_use]
    pub fn new(relief: Arc<Relief>, reference_y: f32) -> Self {
        Self {
            relief,
            reference_y,
            step_up: 0.6,
        }
    }

    /// Sol sous l'altitude de référence (`None` = trou ou hors région).
    #[must_use]
    pub fn ground(&self, x: f32, z: f32) -> Option<f32> {
        self.relief
            .ground_below(x, self.reference_y + self.step_up, z)
    }

    /// Hauteur du sol (bas de la région s'il n'y en a pas).
    #[must_use]
    pub fn height(&self, x: f32, z: f32) -> f32 {
        self.ground(x, z).unwrap_or(self.relief.min[1])
    }

    /// Normale du sol.
    #[must_use]
    pub fn normal(&self, x: f32, z: f32) -> Vec3 {
        self.relief.normal_at(Vec3::new(x, self.height(x, z), z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arch_relief() -> Relief {
        let mut r = Relief::flat(
            "test",
            Vec3::new(-64.0, -16.0, -64.0),
            Vec3::new(64.0, 48.0, 64.0),
            1.0,
            16,
            0.0,
        )
        .expect("relief");
        r.sculpt(SculptOp {
            mode: SculptMode::Add,
            shape: Shape::Arch {
                center: [0.0, 0.0, 0.0],
                span: 10.0,
                height: 8.0,
                thickness: 3.0,
                width: 4.0,
                yaw_degrees: 0.0,
            },
            smooth: 0.5,
        })
        .expect("arche");
        r
    }

    #[test]
    fn ground_below_an_arch_is_the_floor() {
        let r = arch_relief();
        let floor = r.ground_below(0.0, 1.0, 0.0).expect("sol");
        assert!(floor.abs() < 0.2, "sol sous l'arche : {floor}");
        let top = r.top_height(0.0, 0.0).expect("sommet");
        assert!(top > 10.0, "sommet de l'arche : {top}");
        let view = ReliefView::new(Arc::new(r.clone()), 0.0);
        assert!(view.height(0.0, 0.0).abs() < 0.2);
        assert!(view.normal(0.0, 0.0).y > 0.9);
        assert!(r.ground_below(500.0, 0.0, 0.0).is_none(), "hors région");
    }

    #[test]
    fn json_round_trip_and_errors() {
        let r = arch_relief();
        let json = r.to_json().expect("json");
        let back = Relief::from_json(&json, "mem").expect("relecture");
        assert_eq!(back, r);
        let bad = json.replace("\"voxel\": 1.0", "\"voxel\": 0.0");
        let err = Relief::from_json(&bad, "mem").expect_err("voxel nul");
        assert!(err.to_string().contains("voxel"), "{err}");
        for (from, to, voxel) in [(-1.0, 1e20, 1.0), (0.0, 90_000.0, 0.05)] {
            Relief::flat("x", Vec3::splat(from), Vec3::splat(to), voxel, 32, 0.0)
                .expect_err("région démesurée");
        }
        let flat = Relief::flat("x", Vec3::ZERO, Vec3::ONE, 1.0, 2, 0.0).expect_err("chunk");
        assert!(flat.to_string().contains("chunk_voxels"));
    }

    #[test]
    fn terrain_conversion_keeps_heights_and_caves() {
        let mut t = Terrain::flat("t", Vec2::splat(256.0), 4.0, 10.0).expect("terrain");
        t.caves.push(crate::Cave {
            points: vec![[-50.0, 8.0, 0.0], [50.0, 8.0, 0.0]],
            radius: 3.0,
        });
        let r = Relief::from_terrain(&t, "t.seterrain", 1.0, 16, 20.0, 40.0).expect("relief");
        assert!((r.top_height(80.0, 80.0).expect("sol") - 10.0).abs() < 0.1);
        assert!(!r.is_solid(Vec3::new(0.0, 8.0, 0.0)), "tunnel creusé");
        assert!(r.is_solid(Vec3::new(0.0, 8.0, 20.0)));
        assert!(!r.ops.is_empty());
        let dirty = r.chunks_touching(Vec3::splat(-1.0), Vec3::splat(1.0));
        assert!(!dirty.is_empty());
    }
}
