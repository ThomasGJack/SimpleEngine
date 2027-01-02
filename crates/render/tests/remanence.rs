//! « Rémanence » : ne relire que les objets changés donne la même image que tout relire.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_render::{
    Camera3d, Frame3d, InstanceList, MaterialOverride, ModelData, ModelInstance, OffscreenRenderer,
    PostSettings, Quality, ShadingModel,
};

const SIZE: (u32, u32) = (320, 180);

fn renderer() -> Option<OffscreenRenderer> {
    let mut r = match OffscreenRenderer::new(SIZE.0, SIZE.1) {
        Ok(r) => r,
        Err(e) if std::env::var_os("SE_REQUIRE_GPU").is_none() => {
            eprintln!("pas de GPU, test ignoré : {e}");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    for color in [[0.8, 0.3, 0.2, 1.0], [0.3, 0.7, 0.4, 1.0]] {
        r.load_model(&ModelData::cube(1.0, color)).unwrap();
    }
    Some(r)
}

/// Tirages répétables.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.roll() * n as f32) as usize).min(n - 1)
    }

    /// Objet posé au hasard ; parfois du verre, un voile ou un aplat.
    fn object(&mut self) -> ModelInstance {
        let at = Vec3::new(
            (self.roll() - 0.5) * 700.0,
            self.roll() * 3.0,
            (self.roll() - 0.5) * 700.0,
        );
        let size = Vec3::new(1.0, 1.0 + self.roll() * 6.0, 1.0);
        let model = se_render::ModelId(self.below(2) as u32);
        let shading = match self.below(40) {
            0 => Some(ShadingModel::Glass),
            1 => Some(ShadingModel::Unlit),
            _ => None,
        };
        ModelInstance {
            tint: [0.5 + self.roll() * 0.5, 0.8, 0.9, 1.0],
            material: shading.map(|shading| MaterialOverride {
                shading,
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(model, Mat4::from_translation(at) * Mat4::from_scale(size))
        }
    }
}

#[test]
fn reading_only_what_changed_gives_the_same_image() {
    let (Some(mut kept), Some(mut whole)) = (renderer(), renderer()) else {
        return;
    };
    let mut dice = Dice(5);
    let mut list: InstanceList = (0..6000).map(|_| dice.object()).collect();
    list.settle(list.len());
    let mut post = PostSettings::preset(Quality::Low);
    post.culling.hlod_distance = 120.0;
    let (mut merged, mut least) = (0, u32::MAX);
    for step in 0..70 {
        // Des objets bougent, apparaissent, disparaissent, changent de matière.
        for k in 0..5 {
            if let Some(i) = list.get_mut(k * 7) {
                i.transform = Mat4::from_translation(Vec3::X * 0.3) * i.transform;
            }
        }
        match step {
            20 => list.extend([dice.object(), dice.object()]),
            24 => list.truncate(list.len() - 300),
            28 => list[3000] = dice.object(),
            32 => list.swap(40, 4000),
            34 => {
                for k in 0..30 {
                    list[k * 50] = ModelInstance::ABSENT;
                }
            }
            38 => list[100] = dice.object(),
            40 => list.shift_in(5000, list.len(), dice.object()),
            36 => list.settle(list.len()),
            45 => {
                for k in 0..600 {
                    list[k * 3] = dice.object();
                }
            }
            // Des objets fusionnés démarrent, d'autres arrivent : leur carré est réparé.
            55 | 60 => {
                for k in 0..25 {
                    let at = 2001 + k * 31 + step;
                    list[at].transform = Mat4::from_translation(Vec3::Y * 0.2) * list[at].transform;
                }
                for k in 0..5 {
                    list[2500 + k * 9 + step] = dice.object();
                }
            }
            _ => {}
        }
        if matches!(step, 50..70) {
            let now = kept.gpu_and_renderer_3d().unwrap().1.profile().hlod_merged;
            least = least.min(now);
        }
        let turn = step as f32 * 0.03;
        let eye = Vec3::new(turn * 20.0, 12.0, 0.0);
        let frame = Frame3d {
            continuous: step > 0,
            dt: 1.0 / 60.0,
            post: post.clone(),
            ..Frame3d::new(
                Camera3d::look_at(eye, eye + Vec3::new(turn.cos(), -0.1, turn.sin())),
                &list,
            )
        };
        let a = kept
            .render_3d(&Frame3d {
                unchanged: Some((&list).into()),
                ..frame.clone()
            })
            .unwrap();
        let b = whole.render_3d(&frame).unwrap();
        assert!(a == b, "image {step} différente");
        merged = merged.max(kept.gpu_and_renderer_3d().unwrap().1.profile().hlod_merged);
    }
    assert!(
        merged > 1000,
        "le décor lointain n'a pas été fusionné : {merged}"
    );
    // Le décor ne se défait pas quand des objets démarrent.
    assert!(least > merged / 2, "{least} objets fusionnés sur {merged}");
}

/// Un carré fusionné réparé montre la même chose qu'un carré fusionné sans l'objet parti.
#[test]
fn a_repaired_cell_shows_what_a_fresh_one_would() {
    let (Some(mut repaired), Some(mut fresh)) = (renderer(), renderer()) else {
        return;
    };
    // Un mur de cubes au loin, dans un seul carré ; ceux du milieu s'en vont.
    let cube = |k: usize| {
        let at = Vec3::new((k % 20) as f32 * 2.0 + 4.0, (k / 20) as f32 * 2.0, -190.0);
        let size = Mat4::from_scale(Vec3::splat(1.8));
        let model = se_render::ModelId((k % 2) as u32);
        ModelInstance::new(model, Mat4::from_translation(at) * size)
    };
    let full: InstanceList = (0..200).map(cube).collect();
    let mut holed = full.clone();
    for k in [48, 49, 50, 68, 69, 70, 88, 89, 90, 110] {
        holed[k] = ModelInstance::ABSENT;
    }
    let mut post = PostSettings::preset(Quality::Low);
    post.culling.hlod_distance = 100.0;
    let eye = Vec3::new(24.0, 10.0, -60.0);
    let draw = |r: &mut OffscreenRenderer, list: &InstanceList| {
        let image = r.render_3d(&Frame3d {
            continuous: true,
            dt: 1.0 / 60.0,
            post: post.clone(),
            unchanged: Some(list.into()),
            ..Frame3d::new(Camera3d::look_at(eye, eye - Vec3::Z), list)
        });
        let profile = r.gpu_and_renderer_3d().unwrap().1.profile();
        (image.unwrap(), profile.hlod_merged)
    };
    let (mut whole, mut a, mut b) = (None, None, None);
    for step in 0..90 {
        let list = if step < 40 { &full } else { &holed };
        let (image, merged) = draw(&mut repaired, list);
        if step >= 30 {
            assert_eq!(merged, if step < 40 { 200 } else { 190 }, "image {step}");
        }
        if step == 39 {
            whole = Some(image);
        } else {
            a = Some(image);
        }
        b = Some(draw(&mut fresh, &holed).0);
    }
    let bytes = |i: &Option<se_render::ImageData>| i.as_ref().unwrap().rgba().to_vec();
    let (whole, a, b) = (bytes(&whole), bytes(&a), bytes(&b));
    let far = |x: &[u8], y: &[u8]| x.iter().zip(y).filter(|(x, y)| x.abs_diff(**y) > 3).count();
    assert!(far(&whole, &a) > 200, "{}", far(&whole, &a));
    assert_eq!(far(&a, &b), 0);
}
