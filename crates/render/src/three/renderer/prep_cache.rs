//! Modèles préparés gardés sur le disque : les niveaux de détail, le champ de distance et les sols
//! d'un grand décor demandent une minute de calcul, les relire moins d'une seconde.
//!
//! L'entrée porte l'empreinte de tout ce dont la préparation dépend : géométrie, matières et
//! images. Un modèle changé, ou un moteur qui prépare autrement ([`VERSION`]), a une autre entrée.

use std::path::Path;
use std::time::{Duration, Instant};

use glam::Vec3;

use super::ModelPrep;
use crate::prepared::{Digest, read_blob, write_blob};
use crate::texture::Summary;
use crate::three::floors::Floors;
use crate::three::lueur::MeshField;
use crate::three::model::{MeshData, ModelData, MorphTarget};
use crate::three::raytrace::Cutout;
use crate::three::simplify::LodLevel;

/// À augmenter dès que `build_lods`, `MeshField::from_model`, `Floors::new` ou `Summary` donne un
/// autre résultat : l'ancien cache serait relu à sa place.
const VERSION: u32 = 2;

/// Une préparation plus courte se refait aussi vite qu'elle se relit.
const WORTH: Duration = Duration::from_millis(2);

/// Préparation gardée dans `dir`, ou calculée par `compute` puis gardée.
pub(super) fn get(dir: &Path, model: &ModelData, compute: impl FnOnce() -> ModelPrep) -> ModelPrep {
    let name = format!("{:032x}.semodel", fingerprint(model));
    if let Some((prep, summaries)) = read_blob(dir, &name).and_then(|raw| decode(&raw, model)) {
        for (image, summary) in model.images.iter().zip(summaries) {
            image.set_summary(summary);
        }
        return prep;
    }
    let start = Instant::now();
    let prep = compute();
    if start.elapsed() >= WORTH {
        write_blob(dir, &name, &encode(&prep, model));
    }
    prep
}

/// Empreinte de ce que lit la préparation.
fn fingerprint(model: &ModelData) -> u128 {
    let mut d = Digest::new(VERSION);
    d.add(&[
        u8::from(model.is_skinned()),
        u8::from(model.lods.is_empty()),
    ]);
    d.add(format!("{:?}", model.materials).as_bytes());
    for image in &model.images {
        image.digest(&mut d);
    }
    for mesh in &model.meshes {
        d.add(mesh.name.as_bytes());
        d.add(&(mesh.material as u64).to_le_bytes());
        d.add(bytemuck::cast_slice(&mesh.vertices));
        d.add(bytemuck::cast_slice(&mesh.indices));
        d.add(bytemuck::cast_slice(&mesh.skin));
        d.add(bytemuck::cast_slice(&mesh.detail));
        for morph in &mesh.morph_targets {
            d.add(morph.name.as_bytes());
            d.add(bytemuck::cast_slice(&morph.positions));
            d.add(bytemuck::cast_slice(&morph.normals));
        }
    }
    d.finish()
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn count(&mut self, n: usize) {
        self.0.extend_from_slice(&(n as u64).to_le_bytes());
    }

    fn one<T: bytemuck::NoUninit>(&mut self, value: &T) {
        self.0.extend_from_slice(bytemuck::bytes_of(value));
    }

    fn list<T: bytemuck::NoUninit>(&mut self, values: &[T]) {
        self.count(values.len());
        self.0.extend_from_slice(bytemuck::cast_slice(values));
    }

    fn mesh(&mut self, mesh: &MeshData) {
        self.list(mesh.name.as_bytes());
        self.count(mesh.material);
        self.list(&mesh.vertices);
        self.list(&mesh.indices);
        self.list(&mesh.skin);
        self.list(&mesh.detail);
        self.count(mesh.morph_targets.len());
        for morph in &mesh.morph_targets {
            self.list(morph.name.as_bytes());
            self.list(&morph.positions);
            self.list(&morph.normals);
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.one::<u64>()?).ok()
    }

    fn one<T: bytemuck::AnyBitPattern>(&mut self) -> Option<T> {
        let (head, rest) = self.0.split_at_checked(size_of::<T>())?;
        self.0 = rest;
        Some(bytemuck::pod_read_unaligned(head))
    }

    fn list<T: bytemuck::AnyBitPattern + bytemuck::NoUninit>(&mut self) -> Option<Vec<T>> {
        let count = self.count()?;
        let size = count.checked_mul(size_of::<T>())?;
        let (head, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        let mut values = vec![T::zeroed(); count];
        bytemuck::cast_slice_mut(&mut values).copy_from_slice(head);
        Some(values)
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.list()?).ok()
    }

    /// `count` éléments lus par `read`.
    fn many<T>(&mut self, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.count()?;
        (0..count).map(|_| read(self)).collect()
    }

    fn mesh(&mut self) -> Option<MeshData> {
        Some(MeshData {
            name: self.text()?,
            material: self.count()?,
            vertices: self.list()?,
            indices: self.list()?,
            skin: self.list()?,
            detail: self.list()?,
            morph_targets: self.many(|r| {
                Some(MorphTarget {
                    name: r.text()?,
                    positions: r.list()?,
                    normals: r.list()?,
                })
            })?,
        })
    }
}

fn encode(prep: &ModelPrep, model: &ModelData) -> Vec<u8> {
    let mut w = Writer::default();
    // Des niveaux livrés avec le modèle y sont déjà.
    let lods = if model.lods.is_empty() {
        prep.lods.as_slice()
    } else {
        &[]
    };
    for levels in [lods, &prep.shapes] {
        w.count(levels.len());
        for level in levels {
            w.one(&level.error);
            w.count(level.meshes.len());
            level.meshes.iter().for_each(|m| w.mesh(m));
        }
    }
    w.count(usize::from(prep.field.is_some()));
    if let Some(field) = &prep.field {
        w.one(&field.origin.to_array());
        w.one(&field.voxel);
        w.one(&field.dims);
        w.list(&field.data);
        w.list(&field.emission);
        w.one(&field.surface_voxels);
    }
    w.count(usize::from(prep.floors.is_some()));
    if let Some(floors) = &prep.floors {
        let (place, starts, faces) = floors.parts();
        w.one(&place);
        w.list(starts);
        w.list(&faces);
    }
    w.count(model.images.len());
    for image in &model.images {
        let summary = image.summary();
        w.one(&summary.light);
        w.one(&summary.raw);
        w.list(&summary.alphas);
    }
    w.0
}

fn decode(raw: &[u8], model: &ModelData) -> Option<(ModelPrep, Vec<Summary>)> {
    let mut r = Reader(raw);
    let mut levels = || {
        r.many(|r| {
            Some(LodLevel {
                error: r.one()?,
                meshes: r.many(Reader::mesh)?,
            })
        })
    };
    let (mut lods, shapes) = (levels()?, levels()?);
    if !model.lods.is_empty() {
        lods.clone_from(&model.lods);
    }
    let field = match r.count()? {
        0 => None,
        _ => Some(MeshField {
            origin: Vec3::from_array(r.one()?),
            voxel: r.one()?,
            dims: r.one()?,
            data: r.list()?,
            emission: r.list()?,
            surface_voxels: r.one()?,
        }),
    };
    let floors = match r.count()? {
        0 => None,
        _ => Some(Floors::from_parts(r.one()?, r.list()?, r.list()?)?),
    };
    let summaries = r.many(|r| {
        Some(Summary {
            light: r.one()?,
            raw: r.one()?,
            alphas: r.list()?,
        })
    })?;
    let whole = r.0.is_empty() && summaries.len() == model.images.len();
    let prep = ModelPrep {
        lods,
        shapes,
        field,
        floors,
        // Plus vite refait que relu.
        cutout: Cutout::new(model),
    };
    whole.then_some((prep, summaries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImageData;

    fn textured() -> ModelData {
        let mut model = ModelData::sphere(2.0, [0.5, 0.6, 0.7, 1.0]);
        let pixels =
            (0..64_u32 * 64).flat_map(|i| [i as u8, (i / 7) as u8, 9, 255 - (i % 3) as u8]);
        model.images = vec![ImageData::from_rgba(64, 64, pixels.collect()).unwrap()];
        model.materials[0].base_color_texture = Some(0);
        model.materials[0].emissive = [0.2, 0.0, 0.1];
        model
    }

    /// Copie dont aucun calcul n'est partagé.
    fn fresh(model: &ModelData) -> ModelData {
        let mut copy = model.clone();
        for image in &mut copy.images {
            *image = ImageData::from_rgba(64, 64, image.rgba().to_vec()).unwrap();
        }
        copy
    }

    #[test]
    fn a_prepared_model_comes_back_identical() {
        let model = textured();
        let mut prep = ModelPrep::compute(&model);
        assert!(!prep.lods.is_empty() && prep.field.is_some());
        // Une boule n'a pas de sol à relever.
        let faces = vec![[0.25, 1.0], [3.0, 0.0]];
        prep.floors =
            Floors::from_parts([-1.0, 2.0, 0.5, 0.5, 1.0, 1.0], vec![0, 1, 1, 2, 2], faces);
        assert!(prep.floors.is_some());
        let raw = encode(&prep, &model);
        let (back, summaries) = decode(&raw, &model).unwrap();
        assert_eq!(back, prep);
        assert_eq!(&summaries[0], fresh(&model).images[0].summary());
        // Coupé n'importe où, il est refusé.
        for end in (0..raw.len()).step_by(997).chain([raw.len() - 1]) {
            assert!(decode(&raw[..end], &model).is_none(), "{end} octets");
        }
    }

    #[test]
    fn a_kept_model_is_not_computed_again_until_it_changes() {
        let dir = std::env::temp_dir().join(format!("se_prep_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let model = textured();
        let slow = |model: &ModelData| {
            std::thread::sleep(WORTH);
            ModelPrep::compute(model)
        };
        let first = get(&dir, &model, || slow(&model));
        let copy = fresh(&model);
        let again = get(&dir, &copy, || unreachable!("déjà gardé"));
        assert_eq!(first, again);
        let mut changes: Vec<ModelData> = (0..4).map(|_| fresh(&model)).collect();
        changes[0].meshes[0].vertices[3].position[1] += 1e-4;
        changes[1].materials[0].emissive[0] = 0.25;
        changes[2].images[0] = ImageData::from_rgba(64, 64, vec![7; 64 * 64 * 4]).unwrap();
        changes[3].meshes[0].indices.swap(0, 1);
        for (i, changed) in changes.iter().enumerate() {
            let mut computed = false;
            get(&dir, changed, || {
                computed = true;
                slow(changed)
            });
            assert!(computed, "changement {i}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
