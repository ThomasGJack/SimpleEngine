//! Terrain usé par l'eau (phase 161) : les morceaux cuits par l'auteur, déformés par
//! [`TerrainWear`]. Le lit creusé montre la terre, un dépôt le sable.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use glam::{Vec2, Vec3};
use se_ecs::Model3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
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
    /// Le fichier de l'auteur a changé depuis : `base` est à relire.
    stale: bool,
}

/// Morceaux de terrain déformés, par chemin de modèle.
#[derive(Default)]
pub(crate) struct GroundViews {
    pieces: HashMap<String, Piece>,
    /// Usure déjà dessinée : terrain, révision, nombre de modèles de la scène.
    seen: Vec<(Entity, u64, usize)>,
}

impl GroundViews {
    /// Le fichier du morceau `path` a changé : il sera relu, puis usé de nouveau.
    pub fn forget(&mut self, path: &str) {
        if let Some(piece) = self.pieces.get_mut(path) {
            piece.stale = true;
            self.seen.clear();
        }
    }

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
            let old = self.pieces.drain().filter(|(_, p)| !p.stale);
            out.extend(old.map(|(path, p)| (path, p.first)));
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
        let mut waiting = false;
        for (entity, path, wear) in &lands {
            let mut names: Vec<&str> = (models.iter(world))
                .map(|m| m.model.as_str())
                .filter(|m| is_terrain_piece(m, path))
                .collect();
            names.sort_unstable();
            names.dedup();
            let solids = world.get_resource::<TerrainSolids>();
            for name in names {
                let old = self.pieces.get(name);
                if old.is_none_or(|p| p.stale) {
                    // Place du modèle déformé, à reprendre.
                    let slot = old.filter(|p| p.shown != p.first).map(|p| p.shown);
                    let Some(first) = known(name) else {
                        waiting |= old.is_some();
                        continue;
                    };
                    let Some((low, high)) = three.model_bounds(first) else {
                        continue;
                    };
                    let (low, high) = (Vec2::new(low.x, low.z), Vec2::new(high.x, high.z));
                    if newest(wear, low, high) == 0 {
                        self.pieces.remove(name);
                        continue;
                    }
                    let base = ModelData::from_glb_file(se_core::asset_path(root, name))?;
                    let piece = Piece {
                        base,
                        first,
                        low,
                        high,
                        shown: slot.unwrap_or(first),
                        seen: 0,
                        stale: false,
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
        if !waiting {
            self.seen = seen;
        }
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use se_ecs::Transform3d;

    /// Un terrain usé puis recuit (`river_age`) montre son nouveau sol, pas celui d'avant.
    #[test]
    fn worn_ground_baked_again_is_read_again() {
        let Ok(mut renderer) = se_render::OffscreenRenderer::new(64, 36) else {
            eprintln!("pas de carte graphique : essai sauté");
            return;
        };
        let root = std::env::temp_dir().join(format!("se_ground_{}", std::process::id()));
        let name = "terrains/pays_baked/chunk_0_0_lod0.glb";
        let write = |rise: f32| {
            let mut land = se_terrain::TerrainRecipe {
                size: [64.0, 64.0],
                resolution: 4.0,
                ..Default::default()
            }
            .generate()
            .unwrap();
            for h in land.heights.data_mut() {
                *h = rise;
            }
            let options = se_terrain::BakeOptions {
                chunk_size: 64.0,
                texture_size: 16,
                lods: 1,
                ..Default::default()
            };
            for (path, bytes) in se_terrain::bake(&land, "terrains/pays_baked", &options)
                .unwrap()
                .files
            {
                let file = root.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, bytes).unwrap();
            }
        };
        let mut world = World::new();
        let mut wear = TerrainWear::new(1.0, Vec2::ZERO);
        wear.raise(4, 4, -1.0);
        world.spawn((
            TerrainComponent {
                path: "terrains/pays.seterrain".into(),
                chunk_size: 64.0,
                lod: 0,
            },
            wear,
        ));
        world.spawn((Model3d::new(name), Transform3d::default()));
        let mut views = GroundViews::default();
        let mut shown = |views: &mut GroundViews, known: bool| {
            let (gpu, three) = renderer.gpu_and_renderer_3d().unwrap();
            let id = known.then(|| {
                let model = ModelData::from_glb_file(root.join(name)).unwrap();
                three.load_model(gpu, &model).unwrap()
            });
            let changed = views.sync(&mut world, (gpu, three), &root, |_| id).unwrap();
            changed
                .first()
                .map(|(_, id)| three.model_bounds(*id).unwrap())
        };
        write(20.0);
        let (low, high) = shown(&mut views, true).unwrap();
        assert!((low.y, high.y) == (19.0, 20.0), "{low} {high}");
        assert!(shown(&mut views, true).is_none(), "refait pour rien");

        write(50.0);
        views.forget(name);
        // Le nouveau fichier se lit à côté de l'image : rien ne change en attendant.
        assert!(shown(&mut views, false).is_none());
        let (low, high) = shown(&mut views, true).unwrap();
        assert!((low.y, high.y) == (49.0, 50.0), "{low} {high}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
