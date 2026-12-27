//! Photos d'un objet connu, prises dans un studio simulé, puis mesurées (phase 216) : l'objet
//! retrouvé est comparé au vrai. Une photo sur dix est mise de côté : l'objet rendu depuis son
//! angle est comparé à elle.
//! Mesures : « objet/grandeur », par exemple « boite/longueur » ou « quille/image ».

use glam::{Vec2, Vec3};
use se_photo::chain::{Object, Order, Scale, measured};
use se_photo::shape::ground::Yardstick;
use se_photo::skin::paint::beside;
use se_photo::studio::{Model, Set, Shoot, orbit, parcel, skittle};

use super::timed;
use crate::file::Tolerance;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhotoObject;

/// Photos prises, et leur taille.
const PHOTOS: usize = 20;
const SIZE: [u32; 2] = [1200, 900];
/// La photo mise de côté : une sur dix, la sixième.
const fn kept(i: usize) -> bool {
    i % 10 != 5
}

fn shoot(model: &Model, reach: f32) -> Result<(Object, f64), String> {
    let set = Set {
        seed: 5,
        scale: reach,
        sheet: Some((Vec2::new(0.0, reach * 0.5 + 0.13), 0.2)),
    };
    let studio = Shoot::new(model, set);
    let cameras = orbit(&model.surface, PHOTOS, SIZE, 960.0, 5);
    let pictures: Vec<_> = cameras.iter().map(|c| studio.snap(c, 1.5)).collect();
    let masks: Vec<Vec<u8>> = cameras
        .iter()
        .map(|c| {
            studio
                .silhouette(c)
                .iter()
                .map(|on| u8::from(*on) * 255)
                .collect()
        })
        .collect();
    let order = Order {
        scale: Scale::Beside(Yardstick::Sheet),
        triangles: 8000,
        texture: 1024,
        lods: 0,
        hollow: false,
    };
    let kept: Vec<bool> = (0..PHOTOS).map(kept).collect();
    let object =
        measured(&pictures, &masks, &kept, &order, &mut |_, _| true).map_err(|e| e.to_string())?;
    let level = object.levels.first().ok_or("aucun modèle rendu")?;
    let gaps: Vec<f64> = (0..PHOTOS)
        .filter(|i| !kept[*i])
        .filter_map(|i| {
            let camera = object.cameras[i]?;
            let model = (&level.surface, level.uv.as_slice(), &level.paint);
            Some(beside(model, &camera, &pictures[i], &masks[i])?.gap)
        })
        .collect();
    if gaps.is_empty() {
        return Err("aucune photo mise de côté n'a pu être placée".to_owned());
    }
    let image = gaps.iter().sum::<f64>() / gaps.len() as f64;
    Ok((object, image))
}

impl Probe for PhotoObject {
    fn name(&self) -> &'static str {
        "photo-objet"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/photo"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let models = [
            ("boite", parcel(Vec3::new(0.24, 0.12, 0.15)), 0.24),
            ("quille", skittle(0.3), 0.3),
        ];
        let mut out = Vec::new();
        for (name, model, reach) in models {
            if !ask.wants(&format!("{name}/")) {
                continue;
            }
            let truth = model
                .surface
                .size()
                .ok_or_else(|| ProbeError::Failed("objet d'essai vide".to_owned()))?;
            let (seen, ms) = timed(|| shoot(&model, reach));
            let (object, image) = seen.map_err(ProbeError::Failed)?;
            for (what, value, expected, part) in [
                ("longueur", object.size.length, truth.length, 3.0),
                ("largeur", object.size.width, truth.width, 3.0),
                ("hauteur", object.size.height, truth.height, 3.0),
                ("volume", object.volume, model.surface.volume(), 10.0),
            ] {
                out.push(
                    Reading::new(format!("{name}/{what}"), value)
                        .expecting(expected)
                        .within(Tolerance::Percent(part))
                        .costing(ms, "essai"),
                );
            }
            out.push(Reading::new(format!("{name}/image"), image).costing(ms, "essai"));
        }
        Ok(out)
    }
}
