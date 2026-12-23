//! Géométrie massive (phase 21) : des millions d'occurrences d'un même modèle (forêts,
//! rochers, herbe haute…) dessinées avec :
//!
//! - **instancing massif** : une seule liste d'occurrences sur le GPU par champ, aucun objet
//!   ECS par arbre (un champ d'un million d'arbres tient dans un composant `ScatterField`) ;
//! - **culling GPU** : un compute shader teste chaque occurrence contre le cône de vue et la
//!   distance, puis remplit les arguments de dessin indirect (aucun aller-retour CPU) ;
//! - **LOD automatiques** : maillage complet de près, maillage simplifié automatiquement
//!   (regroupement de sommets) à moyenne distance ;
//! - **imposteurs** : au loin, un panneau qui montre le modèle pré-rendu sous 8 angles
//!   (couleur + normales, donc éclairé comme le vrai modèle) ;
//! - **streaming de géométrie** : le champ est découpé en cellules ; seules celles proches de
//!   la caméra sont envoyées au GPU (budget d'envoi par image), les lointaines sont libérées.
//!
//! C'est une première étape vers un équivalent de Nanite : l'unité est l'occurrence entière,
//! pas encore le groupe de triangles.

mod gpu;
mod lod;

use glam::{DVec3, Vec2, Vec3};

pub(crate) use gpu::LampInputs;
pub use gpu::{FieldId, FieldModel, MassiveRenderer, MassiveStats};
pub use lod::{LodChain, LodMesh, LodVertex};

/// Occurrences par page du réservoir GPU.
pub const PAGE_SIZE: usize = 1024;

/// Aspects d'un champ au plus.
pub const MAX_LOOKS: usize = 1 << 20;

/// Une occurrence d'un champ : position du pied, rotation autour de Y, échelle uniforme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScatterInstance {
    /// Position (monde) en mètres.
    pub position: Vec3,
    /// Rotation autour de Y, en radians.
    pub yaw: f32,
    /// Échelle uniforme (0 à 16).
    pub scale: f32,
    /// Numéro d'aspect dans le champ ([`MassiveRenderer::set_looks`]), moins de
    /// [`MAX_LOOKS`] ; 0 par défaut.
    pub look: u32,
    /// Fragilité (0 à 1) : l'occurrence disparaît quand [`FieldLook::present`] passe dessous.
    pub rank: f32,
}

impl Default for ScatterInstance {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            yaw: 0.0,
            scale: 1.0,
            look: 0,
            rank: 0.0,
        }
    }
}

/// Aspect partagé par un groupe d'occurrences d'un champ (phase 162) : il change sans renvoyer
/// les occurrences au GPU. Les parties d'un modèle se reconnaissent au nom de leur matériau
/// (« feuille », « fleur », « fruit »).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FieldLook {
    /// Part des occurrences présentes (0 à 1).
    pub present: f32,
    /// Échelle, multipliée à celle de chaque occurrence.
    pub scale: f32,
    /// Part des feuilles (0 à 1).
    pub leaves: f32,
    /// 1 : plante vivante, qui suit les champs suivants ; 0 : décor teinté par la saison.
    pub living: f32,
    /// Couleur des feuilles jaunies (RGB linéaire).
    pub turned: [f32; 3],
    /// Part de feuilles jaunies (0 à 1).
    pub turn: f32,
    /// Part de fleurs (0 à 1).
    pub bloom: f32,
    /// Part de fruits (0 à 1) ; mûrs à 1.
    pub fruit: f32,
    /// Feuilles encore tendres, plus claires (0 à 1).
    pub fresh: f32,
    /// Bois noirci par le feu (0 à 1).
    pub charred: f32,
}

impl Default for FieldLook {
    /// Décor : tout est présent.
    fn default() -> Self {
        Self {
            present: 1.0,
            scale: 1.0,
            leaves: 1.0,
            living: 0.0,
            turned: [1.0; 3],
            turn: 0.0,
            bloom: 0.0,
            fruit: 0.0,
            fresh: 0.0,
            charred: 0.0,
        }
    }
}

impl ScatterInstance {
    /// Format GPU : position + rotation/échelle quantifiées sur 16 bits chacune.
    fn packed(&self) -> GpuInstance {
        let yaw = self.yaw.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        let yaw = (yaw * 65535.0).round() as u32 & 0xffff;
        let scale = (self.scale.clamp(0.0, 15.99) * 4096.0).round() as u32 & 0xffff;
        GpuInstance {
            position: self.position.to_array(),
            packed: (scale << 16) | yaw,
            look: (self.look.min(MAX_LOOKS as u32 - 1) << 12)
                | (self.rank.clamp(0.0, 1.0) * 4095.0).round() as u32,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuInstance {
    position: [f32; 3],
    packed: u32,
    look: u32,
}

/// Placement procédural déterministe d'occurrences sur une zone rectangulaire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScatterSettings {
    /// Nombre d'occurrences.
    pub count: usize,
    /// Centre de la zone (monde). Les occurrences sont posées à la hauteur `center.y`.
    pub center: Vec3,
    /// Taille de la zone (X, Z) en mètres.
    pub area: Vec2,
    /// Graine : même graine = même forêt, sur toutes les machines.
    pub seed: u64,
    /// Échelle minimale et maximale.
    pub scale: (f32, f32),
}

impl ScatterSettings {
    /// Génère les occurrences : grille jittérée (répartition naturelle, sans amas ni trous).
    #[must_use]
    pub fn generate(&self) -> Vec<ScatterInstance> {
        let n = self.count;
        if n == 0 || self.area.x <= 0.0 || self.area.y <= 0.0 {
            return Vec::new();
        }
        let aspect = self.area.x / self.area.y;
        let cols = ((n as f32 * aspect).sqrt().ceil() as usize).max(1);
        let rows = n.div_ceil(cols);
        let cell = Vec2::new(self.area.x / cols as f32, self.area.y / rows as f32);
        let origin = Vec2::new(self.center.x, self.center.z) - self.area * 0.5;
        let mut rng = SplitMix(self.seed ^ 0x5eed_f0e5_7000_0001);
        let (lo, hi) = (
            self.scale.0.min(self.scale.1),
            self.scale.0.max(self.scale.1),
        );
        (0..n)
            .map(|i| {
                let (cx, cz) = ((i % cols) as f32, (i / cols) as f32);
                let x = origin.x + (cx + rng.next_f32()) * cell.x;
                let z = origin.y + (cz + rng.next_f32()) * cell.y;
                ScatterInstance {
                    position: Vec3::new(x, self.center.y, z),
                    yaw: rng.next_f32() * std::f32::consts::TAU,
                    scale: lo + (hi - lo) * rng.next_f32(),
                    ..ScatterInstance::default()
                }
            })
            .collect()
    }
}

/// Générateur pseudo-aléatoire SplitMix64 (déterministe, sans dépendance).
struct SplitMix(u64);

impl SplitMix {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Réglages d'affichage d'un champ.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldSettings {
    /// Au-delà, plus rien n'est dessiné (mètres).
    pub draw_distance: f32,
    /// Côté des cellules de streaming (mètres).
    pub cell_size: f32,
    /// Distance du passage au maillage simplifié ; `None` = automatique (selon la taille).
    pub lod1_distance: Option<f32>,
    /// Distance du passage à l'imposteur ; `None` = automatique.
    pub impostor_distance: Option<f32>,
    /// Début de l'éclaircissement lointain des imposteurs (moins d'occurrences, plus
    /// grosses) ; `None` = automatique, `Some(0.0)` = désactivé.
    pub thin_distance: Option<f32>,
    /// Occurrences envoyées au GPU au maximum par image (streaming).
    pub upload_budget: usize,
    /// Occurrences résidentes au maximum sur le GPU.
    pub max_resident: usize,
    /// Phase 73 : en deçà de cette distance (mètres, position de l'occurrence), rien n'est
    /// dessiné ici : Maille Sylve dessine ces arbres en vraie géométrie. 0 = désactivé.
    pub near_cutoff: f32,
    /// Phase 113 : point du monde d'où sont mesurées les positions des occurrences ; un champ
    /// posé loin du centre du monde garde des positions fines.
    pub origin: DVec3,
    /// Phase 162 : aspects du champ ([`MassiveRenderer::set_looks`]) ; 1 au moins.
    pub looks: usize,
    /// Phase 162 : pages de [`PAGE_SIZE`] occurrences prévues en plus de celles du départ,
    /// pour les cellules de [`MassiveRenderer::replace_cell`].
    pub spare_pages: usize,
    /// Phase 162 : le feuillage se fait de l'ombre (couleurs cuites, sans coût par image).
    pub crown_shade: bool,
}

impl Default for FieldSettings {
    fn default() -> Self {
        Self {
            draw_distance: 1500.0,
            cell_size: 64.0,
            lod1_distance: None,
            impostor_distance: None,
            thin_distance: None,
            upload_budget: 262_144,
            max_resident: 4_194_304,
            near_cutoff: 0.0,
            origin: DVec3::ZERO,
            looks: 1,
            spare_pages: 0,
            crown_shade: false,
        }
    }
}

impl FieldSettings {
    /// Distances (LOD 1, imposteur) pour un modèle de rayon `radius`.
    #[must_use]
    pub fn lod_distances(&self, radius: f32) -> (f32, f32) {
        let lod1 = self.lod1_distance.unwrap_or(radius * 6.0);
        let impostor = self.impostor_distance.unwrap_or(radius * 18.0).max(lod1);
        (lod1, impostor)
    }

    /// Début de l'éclaircissement lointain pour un modèle de rayon `radius`.
    #[must_use]
    pub fn thin_distance(&self, radius: f32) -> f32 {
        self.thin_distance
            .unwrap_or_else(|| self.lod_distances(radius).1 * 3.0)
            .max(0.0)
    }
}

/// Une cellule de streaming : ses occurrences et ses pages GPU.
#[derive(Debug, Clone)]
struct Cell {
    /// Nom donné par [`StreamGrid::replace`] ; absent pour les cellules de la grille.
    key: Option<u32>,
    min: Vec2,
    max: Vec2,
    instances: Vec<ScatterInstance>,
    pages: Vec<u32>,
}

impl Cell {
    fn distance(&self, p: Vec2) -> f32 {
        let d = (self.min - p).max(p - self.max).max(Vec2::ZERO);
        d.length()
    }
}

/// Envoi au GPU décidé par le streaming : écrire `cells[cell].instances[range]` dans `page`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PageUpload {
    page: u32,
    cell: usize,
    range: std::ops::Range<usize>,
}

/// Grille de streaming d'un champ (partie CPU, testable sans GPU).
#[derive(Debug)]
struct StreamGrid {
    cells: Vec<Cell>,
    free_pages: Vec<u32>,
    page_counts: Vec<u32>,
    resident: usize,
    /// Une cellule proche attend, faute de page libre.
    short: bool,
    /// Des pages ont été rendues par [`StreamGrid::replace`] depuis le dernier envoi.
    replaced: bool,
}

impl StreamGrid {
    fn new(
        mut instances: Vec<ScatterInstance>,
        cell_size: f32,
        spare_pages: usize,
        max_pages: usize,
    ) -> Self {
        let cell_size = cell_size.max(1.0);
        let key = |i: &ScatterInstance| {
            (
                (i.position.z / cell_size).floor() as i64,
                (i.position.x / cell_size).floor() as i64,
            )
        };
        instances.sort_by_key(key);
        let mut cells: Vec<Cell> = Vec::new();
        let mut start = 0;
        while start < instances.len() {
            let k = key(&instances[start]);
            let mut end = start + 1;
            while end < instances.len() && key(&instances[end]) == k {
                end += 1;
            }
            let min = Vec2::new(k.1 as f32, k.0 as f32) * cell_size;
            cells.push(Cell {
                key: None,
                min,
                max: min + Vec2::splat(cell_size),
                instances: instances[start..end].to_vec(),
                pages: Vec::new(),
            });
            start = end;
        }
        let needed: usize = cells
            .iter()
            .map(|c| c.instances.len().div_ceil(PAGE_SIZE))
            .sum();
        let pages = (needed + spare_pages).min(max_pages.max(1));
        Self {
            cells,
            free_pages: (0..pages as u32).rev().collect(),
            page_counts: vec![0; pages],
            resident: 0,
            replaced: false,
            short: false,
        }
    }

    /// Remplace les occurrences de la cellule `key` (créée au besoin, enlevée si `instances`
    /// est vide), sans toucher aux autres.
    fn replace(&mut self, key: u32, instances: Vec<ScatterInstance>) {
        let at = self.cells.iter().position(|c| c.key == Some(key));
        if let Some(at) = at {
            let old = self.cells.swap_remove(at);
            if !old.pages.is_empty() {
                self.resident -= old.instances.len();
                self.replaced = true;
            }
            for page in old.pages {
                self.page_counts[page as usize] = 0;
                self.free_pages.push(page);
            }
        }
        if instances.is_empty() {
            return;
        }
        let (mut min, mut max) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for i in &instances {
            let p = Vec2::new(i.position.x, i.position.z);
            (min, max) = (min.min(p), max.max(p));
        }
        self.cells.push(Cell {
            key: Some(key),
            min,
            max,
            instances,
            pages: Vec::new(),
        });
    }

    /// Met à jour la résidence autour de `camera` ; renvoie les pages à envoyer et `true` si
    /// la table des pages a changé.
    fn update(&mut self, camera: Vec2, radius: f32, budget: usize) -> (Vec<PageUpload>, bool) {
        let mut changed = std::mem::take(&mut self.replaced);
        let evict = radius * 1.15 + 1.0;
        for cell in &mut self.cells {
            if !cell.pages.is_empty() && cell.distance(camera) > evict {
                for page in cell.pages.drain(..) {
                    self.page_counts[page as usize] = 0;
                    self.free_pages.push(page);
                }
                self.resident -= cell.instances.len();
                changed = true;
            }
        }
        self.short = false;
        let mut wanted: Vec<(f32, usize)> = self
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| c.pages.is_empty() && c.distance(camera) <= radius)
            .map(|(i, c)| (c.distance(camera), i))
            .collect();
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut uploads = Vec::new();
        let mut sent = 0;
        for (_, index) in wanted {
            let cell = &mut self.cells[index];
            let need = cell.instances.len().div_ceil(PAGE_SIZE);
            if self.free_pages.len() < need {
                self.short = true;
                break;
            }
            if sent >= budget {
                break;
            }
            for chunk in 0..need {
                let Some(page) = self.free_pages.pop() else {
                    break;
                };
                let start = chunk * PAGE_SIZE;
                let end = (start + PAGE_SIZE).min(cell.instances.len());
                self.page_counts[page as usize] = (end - start) as u32;
                cell.pages.push(page);
                uploads.push(PageUpload {
                    page,
                    cell: index,
                    range: start..end,
                });
            }
            sent += cell.instances.len();
            self.resident += cell.instances.len();
            changed = true;
        }
        (uploads, changed)
    }

    fn resident_cells(&self) -> usize {
        self.cells.iter().filter(|c| !c.pages.is_empty()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forest(count: usize, size: f32) -> Vec<ScatterInstance> {
        ScatterSettings {
            count,
            center: Vec3::ZERO,
            area: Vec2::splat(size),
            seed: 7,
            scale: (0.8, 1.2),
        }
        .generate()
    }

    #[test]
    fn scatter_is_deterministic_and_inside_area() {
        let a = forest(10_000, 500.0);
        let b = forest(10_000, 500.0);
        assert_eq!(a, b);
        assert_eq!(a.len(), 10_000);
        assert!(
            a.iter()
                .all(|i| i.position.x.abs() <= 250.0 && i.position.z.abs() <= 250.0)
        );
        assert!(a.iter().all(|i| (0.8..=1.2).contains(&i.scale)));
        let other = ScatterSettings {
            seed: 8,
            ..ScatterSettings {
                count: 10,
                center: Vec3::ZERO,
                area: Vec2::splat(10.0),
                seed: 0,
                scale: (1.0, 1.0),
            }
        };
        assert_ne!(other.generate()[0], forest(10, 10.0)[0]);
    }

    #[test]
    fn packing_round_trips() {
        let i = ScatterInstance {
            position: Vec3::new(1.0, 2.0, 3.0),
            yaw: 1.0,
            scale: 1.5,
            ..ScatterInstance::default()
        };
        let p = i.packed();
        let scale = (p.packed >> 16) as f32 / 4096.0;
        let yaw = (p.packed & 0xffff) as f32 / 65535.0 * std::f32::consts::TAU;
        assert!((scale - 1.5).abs() < 1e-3 && (yaw - 1.0).abs() < 1e-3);
    }

    #[test]
    fn streaming_loads_near_cells_first_and_evicts_far_ones() {
        let mut grid = StreamGrid::new(forest(200_000, 2000.0), 64.0, 0, usize::MAX);
        let total_cells = grid.cells.len();
        assert!(total_cells > 900, "{total_cells}");
        // Budget limité : il faut plusieurs images pour tout charger, les plus proches d'abord.
        let (first, changed) = grid.update(Vec2::ZERO, 300.0, 5_000);
        assert!(changed && !first.is_empty());
        let near = grid.resident_cells();
        let (_, _) = grid.update(Vec2::ZERO, 300.0, 1_000_000);
        let all_near = grid.resident_cells();
        assert!(near < all_near);
        assert!(all_near < total_cells / 4, "{all_near} / {total_cells}");
        let resident_before = grid.resident;
        // La caméra part loin : l'ancienne zone est libérée, la nouvelle chargée.
        grid.update(Vec2::new(900.0, 900.0), 300.0, 1_000_000);
        assert!(
            grid.cells
                .iter()
                .filter(|c| !c.pages.is_empty())
                .all(|c| c.distance(Vec2::new(900.0, 900.0)) <= 300.0)
        );
        assert!(grid.resident > 0 && grid.resident <= resident_before * 2);
        let used: u32 = grid.page_counts.iter().sum();
        assert_eq!(used as usize, grid.resident);
    }

    #[test]
    fn one_cell_is_replaced_without_touching_the_others() {
        let mut grid = StreamGrid::new(Vec::new(), 64.0, 8, usize::MAX);
        grid.replace(1, forest(3000, 50.0));
        grid.replace(2, forest(500, 50.0));
        let (sent, _) = grid.update(Vec2::ZERO, 300.0, usize::MAX);
        assert_eq!((sent.len(), grid.resident), (4, 3500));
        grid.replace(1, forest(100, 50.0));
        let (sent, changed) = grid.update(Vec2::ZERO, 300.0, usize::MAX);
        assert!(changed);
        assert_eq!((sent.len(), grid.resident), (1, 600));
        grid.replace(2, Vec::new());
        let (sent, changed) = grid.update(Vec2::ZERO, 300.0, usize::MAX);
        assert!(changed && sent.is_empty());
        assert_eq!(grid.page_counts.iter().sum::<u32>(), 100);
        assert!(!grid.short);
        grid.replace(3, forest(9 * PAGE_SIZE, 50.0));
        grid.update(Vec2::ZERO, 300.0, usize::MAX);
        assert!(grid.short, "il manque une page");
    }

    #[test]
    fn lod_distances_scale_with_model() {
        let s = FieldSettings::default();
        let (a, b) = s.lod_distances(5.0);
        assert!(a < b && a >= 20.0);
        let fixed = FieldSettings {
            lod1_distance: Some(10.0),
            impostor_distance: Some(5.0),
            ..s
        };
        assert_eq!(fixed.lod_distances(5.0), (10.0, 10.0));
    }
}
