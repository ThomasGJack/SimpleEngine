//! Phase 206 : usure d'un objet telle que le shader la lit. Une petite carte par objet, écrite
//! dans le tampon des matériaux d'instance et gardée d'une image à l'autre : rien ne part vers la
//! carte graphique tant que l'objet ne change pas.

use glam::Vec3;

/// Dessin de l'usure, commun à l'image tramée et aux rayons (WGSL).
pub(crate) const WEAR_WGSL: &str = include_str!("wear.wgsl");

/// Cases d'une face et de l'objet.
const FACE: usize = 16;
/// Cases d'un objet.
pub const WEAR_CELLS: usize = 6 * FACE;
/// Rayures dessinées par objet.
pub const WEAR_SCRATCHES: usize = 12;
const HEAD: usize = 5;
/// Vec4 d'un objet usé : onze entrées de sept (voir `apply_wear` dans wear.wgsl).
pub(crate) const WEAR_ROWS: usize = HEAD + WEAR_CELLS / 2 + 2 * WEAR_SCRATCHES;
/// Entrées du tampon des matériaux prises par un objet usé.
pub(crate) const WEAR_ENTRIES: usize = 11;
const _: () = assert!(WEAR_ROWS == 7 * WEAR_ENTRIES);

/// Une case : chaque part va de 0 à 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WearCell {
    /// Surface dont la peinture est partie.
    pub bare: f32,
    /// Surface nue couverte de corrosion.
    pub tarnish: f32,
    /// Surface cachée par la poussière.
    pub dust: f32,
    /// Surface cachée par la boue.
    pub mud: f32,
    /// Lustre.
    pub shine: f32,
}

/// Une rayure.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WearScratch {
    /// Un bout, dans le repère du modèle.
    pub from: Vec3,
    /// L'autre bout.
    pub to: Vec3,
    /// Axe de la face rayée (0 : X, 1 : Y, 2 : Z).
    pub axis: u8,
    /// Largeur (m).
    pub width: f32,
    /// Elle traverse la peinture.
    pub through: bool,
    /// Part du fond couverte de corrosion (0 à 1).
    pub tarnish: f32,
}

/// Usure d'un objet, prête à dessiner.
#[derive(Debug, Clone, PartialEq)]
pub struct WearSkin {
    /// Coin bas de la boîte (repère du modèle).
    pub low: Vec3,
    /// Taille de la boîte.
    pub size: Vec3,
    /// Mètres par unité du modèle.
    pub scale: f32,
    /// L'objet est peint : la matière nue n'apparaît que là où la peinture est partie.
    pub painted: bool,
    /// Peinture ternie (0 à 1).
    pub chalk: f32,
    /// Couleur de la corrosion (RGB linéaire).
    pub tarnish: [f32; 3],
    /// Couleur de la matière sous la peinture.
    pub under: [f32; 3],
    /// Couleur de la boue.
    pub mud: [f32; 3],
    /// La corrosion coule en traînées sous les taches : 1 pour la rouille, 0 si elle ne coule pas.
    /// Négatif : bois, dont le veinage reste visible sous le gris.
    pub runs: f32,
    /// Faces −X, +X, −Y, +Y, −Z, +Z, de seize cases.
    pub cells: [WearCell; WEAR_CELLS],
    /// Rayures ([`WEAR_SCRATCHES`] au plus).
    pub scratches: Vec<WearScratch>,
}

/// Trois parts de 8 bits dans un nombre entier qu'un `f32` garde exactement.
fn pack(a: f32, b: f32, c: f32) -> f32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    byte(a) + 256.0 * byte(b) + 65_536.0 * byte(c)
}

impl WearSkin {
    pub(crate) fn rows(&self) -> [[f32; 4]; WEAR_ROWS] {
        let mut rows = [[0.0; 4]; WEAR_ROWS];
        let count = self.scratches.len().min(WEAR_SCRATCHES);
        let low = self.low;
        let inverse = self.size.max(Vec3::splat(1e-4)).recip();
        let flag = |on: bool| f32::from(u8::from(on));
        let [r, g, b] = self.tarnish;
        let [ur, ug, ub] = self.under;
        let [mr, mg, mb] = self.mud;
        rows[0] = [low.x, low.y, low.z, count as f32];
        rows[1] = [inverse.x, inverse.y, inverse.z, self.scale.max(1e-4)];
        rows[2] = [r, g, b, flag(self.painted)];
        rows[3] = [ur, ug, ub, self.chalk.clamp(0.0, 1.0)];
        rows[4] = [mr, mg, mb, self.runs.clamp(-1.0, 1.0)];
        for (i, c) in self.cells.iter().enumerate() {
            let row = &mut rows[HEAD + i / 2];
            row[2 * (i % 2)] = pack(c.bare, c.tarnish, c.dust);
            row[2 * (i % 2) + 1] = pack(c.mud, c.shine, 0.0);
        }
        for (k, s) in self.scratches.iter().take(count).enumerate() {
            let first = HEAD + WEAR_CELLS / 2 + 2 * k;
            rows[first] = [s.from.x, s.from.y, s.from.z, s.width.max(1e-6)];
            // Axe, traversée et corrosion dans un seul nombre.
            let kind = f32::from(s.axis.min(2)) + 4.0 * flag(s.through);
            let look = kind + 0.99 * s.tarnish.clamp(0.0, 1.0);
            rows[first + 1] = [s.to.x, s.to.y, s.to.z, look];
        }
        rows
    }
}

/// Cartes de tous les objets usés, une place par objet.
#[derive(Debug)]
pub(crate) struct WearArena {
    /// Différent pour chaque moteur de rendu.
    pub(crate) id: u64,
    rows: Vec<[[f32; 4]; WEAR_ROWS]>,
    /// Places à renvoyer : de la première à la dernière, exclue.
    dirty: Option<(usize, usize)>,
    /// Compte les places écrites.
    pub(crate) revision: u64,
}

impl Default for WearArena {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            rows: Vec::new(),
            dirty: None,
            revision: 0,
        }
    }
}

impl WearArena {
    /// Écrit une place, en agrandissant s'il le faut.
    pub(crate) fn set(&mut self, slot: u32, skin: &WearSkin) {
        let slot = slot as usize;
        if slot >= self.rows.len() {
            // Par paquets : un objet de plus ne déplace pas tous les matériaux.
            let more = (slot + 1).next_multiple_of(64);
            self.rows.resize(more, [[0.0; 4]; WEAR_ROWS]);
        }
        self.rows[slot] = skin.rows();
        self.revision += 1;
        let (a, b) = self.dirty.unwrap_or((slot, slot + 1));
        self.dirty = Some((a.min(slot), b.max(slot + 1)));
    }

    /// Entrées de sept vec4 que prennent toutes les places.
    pub(crate) fn entries(&self) -> u32 {
        (self.rows.len() * WEAR_ENTRIES) as u32
    }

    /// Octets à renvoyer et leur place, `all` si le tampon est neuf.
    pub(crate) fn upload(&mut self, all: bool) -> Option<(u64, &[u8])> {
        let dirty = self.dirty.take();
        let (a, b) = if all { (0, self.rows.len()) } else { dirty? };
        let size = std::mem::size_of::<[[f32; 4]; WEAR_ROWS]>();
        (a < b).then(|| ((a * size) as u64, bytemuck::cast_slice(&self.rows[a..b])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skin() -> WearSkin {
        WearSkin {
            low: Vec3::new(-1.0, 0.0, -2.0),
            size: Vec3::new(2.0, 1.5, 4.0),
            scale: 1.0,
            painted: true,
            chalk: 0.5,
            tarnish: [0.2, 0.06, 0.02],
            under: [0.5; 3],
            mud: [0.1, 0.07, 0.04],
            runs: 1.0,
            cells: [WearCell::default(); WEAR_CELLS],
            scratches: Vec::new(),
        }
    }

    #[test]
    fn a_cell_survives_its_packing() {
        let mut skin = skin();
        skin.cells[7] = WearCell {
            bare: 1.0,
            tarnish: 0.5,
            dust: 1.0,
            mud: 0.25,
            shine: 1.0,
        };
        let rows = skin.rows();
        let v = rows[HEAD + 3][2] as u32;
        assert_eq!([v & 255, v >> 8 & 255, v >> 16], [255, 128, 255]);
        let v = rows[HEAD + 3][3] as u32;
        assert_eq!([v & 255, v >> 8 & 255], [64, 255]);
    }

    #[test]
    fn only_changed_places_are_sent() {
        let mut arena = WearArena::default();
        arena.set(3, &skin());
        assert_eq!(arena.entries(), 64 * WEAR_ENTRIES as u32);
        let size = 16 * WEAR_ROWS;
        let (at, bytes) = arena.upload(false).unwrap();
        assert_eq!((at as usize, bytes.len()), (3 * size, size));
        assert!(arena.upload(false).is_none());
        assert_eq!(arena.upload(true).unwrap().1.len(), 64 * size);
    }
}
