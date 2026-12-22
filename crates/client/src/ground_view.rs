//! Terrain usé par l'eau (phase 161) : les morceaux cuits par l'auteur, déformés par
//! [`TerrainWear`]. Le lit creusé montre la terre, un dépôt le sable.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::Model3d;
use se_render::{GpuContext, ImageData, ModelData, ModelId, Renderer3d};
use se_terrain::{TerrainComponent, TerrainSolids, TerrainWear, is_terrain_piece};

/// Couleurs sRGB du sol mis à nu et du sol déposé.
const BARE: [f32; 3] = [110.0, 84.0, 56.0];
const LAID: [f32; 3] = [176.0, 156.0, 118.0];
/// Usure où la couleur a fini de changer (m).
const STRIPPED: f32 = 0.12;
const COVERED: f32 = 0.06;

/// Morceau déformé.
struct Piece {
    /// Modèle de l'auteur.
    base: ModelData,
    first: ModelId,
    low: Vec2,
    high: Vec2,
    shown: ModelId,
    /// Révision de l'usure dessinée.
    seen: u64,
}

/// Morceaux de terrain déformés, par chemin de modèle.
#[derive(Default)]
pub(crate) struct GroundViews {
    pieces: HashMap<String, Piece>,
    /// Usure déjà dessinée : terrain, révision, nombre de modèles de la scène.
    seen: Vec<(Entity, u64, usize)>,
}

impl GroundViews {
    /// Refait ce que l'usure a changé. Renvoie les chemins dont le modèle est remplacé.
    pub fn sync(
        &mut self,
        world: &mut World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        root: &Path,
        known: impl Fn(&str) -> Option<ModelId>,
    ) -> Result<Vec<(String, ModelId)>> {
        let mut query = world.query::<(Entity, &TerrainComponent, &TerrainWear)>();
        let lands: Vec<(Entity, String, TerrainWear)> = (query.iter(world))
            .filter(|(_, _, w)| !w.is_empty())
            .map(|(e, t, w)| (e, t.path.clone(), w.clone()))
            .collect();
        let mut out = Vec::new();
        if lands.is_empty() {
            // Usure effacée : les modèles de l'auteur reviennent.
            out.extend(self.pieces.drain().map(|(path, p)| (path, p.first)));
            self.seen.clear();
            return Ok(out);
        }
        let mut models = world.query::<&Model3d>();
        let count = models.iter(world).len();
        let seen: Vec<_> = (lands.iter())
            .map(|(e, _, w)| (*e, w.revision(), count))
            .collect();
        if seen == self.seen {
            return Ok(out);
        }
        for (entity, path, wear) in &lands {
            let mut names: Vec<&str> = (models.iter(world))
                .map(|m| m.model.as_str())
                .filter(|m| is_terrain_piece(m, path))
                .collect();
            names.sort_unstable();
            names.dedup();
            let solids = world.get_resource::<TerrainSolids>();
            for name in names {
                if !self.pieces.contains_key(name) {
                    let Some(first) = known(name) else { continue };
                    let Some((low, high)) = three.model_bounds(first) else {
                        continue;
                    };
                    let (low, high) = (Vec2::new(low.x, low.z), Vec2::new(high.x, high.z));
                    if newest(wear, low, high) == 0 {
                        continue;
                    }
                    let base = ModelData::from_glb_file(se_core::asset_path(root, name))?;
                    let piece = Piece {
                        base,
                        first,
                        low,
                        high,
                        shown: first,
                        seen: 0,
                    };
                    self.pieces.insert(name.to_owned(), piece);
                }
                let Some(piece) = self.pieces.get_mut(name) else {
                    continue;
                };
                let revision = newest(wear, piece.low, piece.high);
                if revision == piece.seen {
                    continue;
                }
                piece.seen = revision;
                let top = |x: f32, z: f32| solids.and_then(|s| s.first_height(*entity, x, z));
                let model = worn_model(piece, wear, top);
                let slot = (piece.shown != piece.first).then_some(piece.shown);
                piece.shown = three.load_dynamic_model(gpu, &model, slot)?;
                out.push((name.to_owned(), piece.shown));
            }
        }
        self.seen = seen;
        Ok(out)
    }
}

/// Dernière révision de l'usure dans un rectangle ; 0 : intact.
fn newest(wear: &TerrainWear, low: Vec2, high: Vec2) -> u64 {
    (wear.tiles())
        .filter(|(key, _)| {
            let (a, b) = wear.bounds(*key);
            a.cmple(high).all() && b.cmpge(low).all()
        })
        .map(|(_, tile)| tile.revision)
        .max()
        .unwrap_or(0)
}

fn worn_model(
    piece: &Piece,
    wear: &TerrainWear,
    top: impl Fn(f32, f32) -> Option<f32>,
) -> ModelData {
    let mut model = piece.base.clone();
    let reach = wear.spacing();
    for mesh in &mut model.meshes {
        for v in &mut mesh.vertices {
            let p = Vec3::from(v.position);
            let sides = [(reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)]
                .map(|(x, z)| wear.at(p.x + x, p.z + z));
            let still = wear.at(p.x, p.z) == 0.0 && sides == [0.0; 4];
            if still {
                continue;
            }
            v.position[1] = wear.moved(p, top(p.x, p.z).unwrap_or(p.y));
            let n = Vec3::from(v.normal);
            // Pente d'origine plus celle de l'usure ; une paroi garde sa normale.
            if n.y > 0.1 {
                let rise = Vec2::new(sides[0] - sides[1], sides[2] - sides[3]) / (2.0 * reach);
                let slope = Vec2::new(-n.x, -n.z) / n.y + rise;
                v.normal = Vec3::new(-slope.x, 1.0, -slope.y).normalize().to_array();
            }
        }
    }
    // Un morceau à grille de hauteurs a une image qui le couvre d'un bord à l'autre.
    if let [image] = &mut model.images[..] {
        paint(image, wear, piece.low, piece.high);
        // Bord du morceau au centre du dernier pixel : sinon la couleur du bord d'en face, restée
        // intacte, dessine un trait entre deux morceaux.
        let size = Vec2::new(image.width() as f32, image.height() as f32);
        for v in model.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
            v.uv = ((Vec2::from(v.uv) * (size - 1.0) + 0.5) / size).to_array();
        }
    }
    model
}

fn paint(image: &mut ImageData, wear: &TerrainWear, low: Vec2, high: Vec2) {
    let (w, h) = (image.width() as usize, image.height() as usize);
    if w < 2 || h < 2 {
        return;
    }
    let mut pixels = image.rgba().to_vec();
    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let uv = Vec2::new(
            (i % w) as f32 / (w - 1) as f32,
            (i / w) as f32 / (h - 1) as f32,
        );
        let at = low + (high - low) * uv;
        let rise = wear.at(at.x, at.y);
        let (color, part) = if rise < 0.0 {
            (BARE, -rise / STRIPPED)
        } else {
            (LAID, rise / COVERED)
        };
        let part = part.min(1.0) * 0.85;
        for (value, to) in pixel.iter_mut().zip(color) {
            *value = (f32::from(*value) * (1.0 - part) + to * part) as u8;
        }
    }
    if let Ok(painted) = ImageData::from_rgba(image.width(), image.height(), pixels) {
        *image = painted;
    }
}
