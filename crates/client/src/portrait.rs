//! Phase 193 : portrait d'un personnage, dessiné par le jeu et par l'image de référence, avec
//! l'écart de lumière zone par zone (outil MCP `character_portrait`).
//!
//! L'image de référence ne connaît que des maillages immobiles : le personnage y entre figé dans
//! sa pose de repos, traits du visage et chevelure compris.

use std::path::PathBuf;

use glam::{Mat4, Vec3};
use se_character::{Character, Figure, Portrait, PortraitAsk, PortraitZone};
use se_render::{
    Camera3d, CompareSettings, Frame3d, HairModel, HdrImage, ImageData, InstanceList, LivingLook,
    ModelData, ModelInstance, Nature, OffscreenRenderer, PathTraceSettings, PointLight,
    PostSettings, Quality, Tonemap,
};

use crate::character_view::{CharacterSlot, push_character, resolve_characters};
use crate::people_view::pupil;

/// Images du temps réel rassemblées avant de garder la dernière.
const SETTLE: u32 = 12;
/// Carreaux comparés dans la hauteur de l'image : 9 mm de visage chacun, quelle que soit la taille.
const BLOCKS: u32 = 30;

/// Zones nommées : place sur la tête du catalogue (m), œil droit du personnage en −x.
const ZONES: [(&str, [f32; 3]); 8] = [
    ("front", [0.0, 1.732, 0.095]),
    ("joue droite", [-0.042, 1.628, 0.085]),
    ("joue gauche", [0.042, 1.628, 0.085]),
    ("nez", [0.0, 1.642, 0.125]),
    ("lèvres", [0.0, 1.592, 0.112]),
    ("menton", [0.0, 1.560, 0.100]),
    ("oreille droite", [-0.080, 1.655, 0.0]),
    ("oreille gauche", [0.080, 1.655, 0.0]),
];

/// Lumière `name` ([`se_character::PORTRAIT_LIGHTS`]) dirigée vers une tête en `head`, vue
/// depuis `side` (vecteur horizontal, de la tête vers l'œil).
fn light_up(frame: &mut Frame3d<'_>, lamps: &mut Vec<PointLight>, name: &str, side: Vec3) {
    frame.light.ambient = Vec3::ZERO;
    frame.clear_color = [0.25, 0.27, 0.3, 1.0];
    let across = side.cross(Vec3::Y);
    match name {
        "ombre" => frame.light.intensity = 0.0,
        "lampe" => {
            frame.light.intensity = 0.0;
            frame.clear_color = [0.02, 0.02, 0.025, 1.0];
            lamps.push(PointLight {
                position: across * 0.7 + Vec3::Y * 0.35 + side * 0.9,
                color: Vec3::new(1.0, 0.86, 0.7),
                intensity: 2.6,
                range: 12.0,
                ..PointLight::default()
            });
        }
        "contre-jour" => {
            frame.light.direction = (side * 0.95 - across * 0.25 - Vec3::Y * 0.25).normalize();
            frame.clear_color = [0.1, 0.11, 0.12, 1.0];
        }
        _ => frame.light.direction = (-side * 0.7 - across * 0.55 - Vec3::Y * 0.6).normalize(),
    }
}

/// Atelier de portraits hors écran.
pub struct PortraitStudio {
    asset_root: PathBuf,
}

/// Personnage figé, prêt à dessiner par les deux moteurs.
struct Sitter {
    instances: Vec<ModelInstance>,
    looks: Vec<LivingLook>,
    /// Peau de la tête : place d'origine, place et normale dans le monde.
    skin: Vec<(Vec3, Vec3, Vec3)>,
    /// Points des mèches et de la barbe, dans le monde.
    hair: Vec<Vec3>,
    age: f32,
    pupil: f32,
}

impl PortraitStudio {
    /// Atelier pour les assets de `asset_root` ; le GPU n'est pris que le temps d'un portrait.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            asset_root: asset_root.into(),
        }
    }

    fn seat(
        &self,
        renderer: &mut OffscreenRenderer,
        character: &Character,
        figure: Option<&Figure>,
    ) -> anyhow::Result<Sitter> {
        let catalog = se_character::Catalog::load(&self.asset_root)?;
        let mut data: Vec<ModelData> = Vec::new();
        let (mut posed, mut looks) = (InstanceList::default(), Vec::new());
        let root = &self.asset_root;
        let mut load = |path: &str| {
            let model = ModelData::from_glb_file(se_core::asset_path(root, path))?;
            let id = renderer.load_model(&model)?;
            data.push(model);
            Ok(id)
        };
        let mut slot: CharacterSlot = push_character(
            &mut posed,
            &catalog,
            character,
            Mat4::IDENTITY,
            (figure, None),
            (&mut looks, root),
            &mut load,
        )?;
        let (mut palette, mut weights) = (Vec::new(), Vec::new());
        let (_, three) = renderer.gpu_and_renderer_3d()?;
        let slots = std::slice::from_mut(&mut slot);
        let errors = resolve_characters(three, slots, &mut posed, &mut palette, &mut weights, 0.0);
        if let Some(e) = errors.first() {
            anyhow::bail!("{e}");
        }
        let hair = slot.hairdo.as_ref();
        // Sans mèches, la pièce « cheveux » du catalogue reste.
        let drop_cap = hair.is_some();
        let (mut instances, mut skin) = (Vec::new(), Vec::new());
        let mut threads: Vec<Vec3> = Vec::new();
        for ((part, model), instance) in slot.parts.iter().zip(&data).zip(&posed) {
            let span = |r: Option<[u32; 2]>| r.map_or(0..0, |[a, n]| a as usize..(a + n) as usize);
            let bones = palette.get(span(instance.joints)).unwrap_or_default();
            let traits = weights
                .get(span(instance.morph_weights))
                .unwrap_or_default();
            let still = model.frozen(bones, traits);
            let mut placed = ModelInstance::new(renderer.load_model(&still)?, instance.transform);
            placed.tint = instance.tint;
            placed.living = instance.living;
            if part.slot == "tete" {
                for (from, to) in model.meshes.iter().zip(&still.meshes) {
                    let nature = model.materials.get(from.material).map(|m| m.maps.nature);
                    if nature != Some(Nature::Skin) {
                        continue;
                    }
                    // L'intérieur de la bouche (premier masque au-delà de 1) ne se voit pas du dehors.
                    let shown = from.vertices.iter().zip(&to.vertices);
                    let shown = shown.filter(|(a, _)| a.uv[0] <= 1.0);
                    skin.extend(shown.map(|(a, b)| {
                        (
                            Vec3::from(a.position),
                            instance.transform.transform_point3(b.position.into()),
                            instance.transform.transform_vector3(b.normal.into()),
                        )
                    }));
                }
                let styles = hair.into_iter().flat_map(|h| [&h.hair, &h.beard]);
                for style in styles.flatten() {
                    if let Some(strands) = HairModel::new(&still, style, 0, false) {
                        let points = strands.model.meshes.iter().flat_map(|m| &m.vertices);
                        let world = |v: &se_render::Vertex3d| {
                            placed.transform.transform_point3(v.position.into())
                        };
                        threads.extend(points.map(world));
                        let id = renderer.load_hair(&strands)?;
                        instances.push(ModelInstance {
                            model: id,
                            ..placed
                        });
                    }
                }
            }
            if !(drop_cap && part.slot == "cheveux") {
                instances.push(placed);
            }
        }
        Ok(Sitter {
            instances,
            looks,
            skin,
            hair: threads,
            age: slot.age,
            pupil: slot.pupil,
        })
    }

    /// Portrait de `character` selon `ask`.
    ///
    /// # Errors
    /// Pas de GPU, pièce introuvable, ou tête sans peau.
    pub fn take(
        &mut self,
        character: &Character,
        figure: Option<&Figure>,
        ask: &PortraitAsk,
    ) -> anyhow::Result<Portrait> {
        let mut renderer = OffscreenRenderer::new(ask.size.0, ask.size.1)?;
        let mut sitter = self.seat(&mut renderer, character, figure)?;
        anyhow::ensure!(!sitter.skin.is_empty(), "cette tête n'a pas de peau");
        let (mut least, mut most) = (Vec3::MAX, Vec3::MIN);
        for (from, at, _) in &sitter.skin {
            // Du menton au sommet, sans le cou.
            if from.y > 1.55 {
                least = least.min(*at);
                most = most.max(*at);
            }
        }
        let head = (least + most) * 0.5;
        let turn = ask.turn.to_radians();
        let side = Vec3::new(turn.sin(), 0.0, turn.cos());
        // La tête remplit les deux tiers de l'image, en hauteur comme en largeur.
        let fov = 26f32.to_radians();
        let aspect = ask.size.0 as f32 / ask.size.1.max(1) as f32;
        let tall = (most.y - least.y).max(0.24 / aspect);
        let distance = tall * 0.75 / (fov * 0.5).tan() + 0.1;
        let mut camera = Camera3d::look_at(head + side * distance + Vec3::Y * 0.04, head);
        camera.fov_y = fov;
        camera.near = 0.05;
        let mut lamps = Vec::new();
        let mut frame = Frame3d::new(camera, &sitter.instances);
        light_up(&mut frame, &mut lamps, &ask.light, side);
        for lamp in &mut lamps {
            lamp.position += head;
        }
        frame.point_lights = &lamps;
        // La pupille suit la lumière que l'œil regarde : le fond, plus ce que rend un visage.
        let sun = frame.light.intensity * (-frame.light.direction.normalize().dot(side)).max(0.0);
        let lamp = lamps.iter().map(|l| l.intensity * 0.5).sum::<f32>();
        let back = frame.clear_color[1] as f32;
        let seen = (back + 0.3 * (sun + lamp)) * se_render::CANDELA_PER_UNIT;
        for look in &mut sitter.looks {
            look.pupil = pupil(seen, sitter.age, sitter.pupil) * 0.5;
        }
        frame.living = &sitter.looks;
        // Un portrait se juge en haute qualité : la moyenne simplifie la lumière à l'ombre.
        frame.post = PostSettings::preset(Quality::High);
        // Tête entière, comme dans la référence : une image fixe n'a pas à s'alléger.
        frame.post.culling.lod_error_px = 0.0;
        if ask.samples == 0 {
            let shown = settled(&mut renderer, &mut frame)?;
            return Ok(Portrait {
                png: shown.to_png()?,
                zones: Vec::new(),
                gap: None,
                note: Some("image du jeu seule".to_owned()),
            });
        }
        let settings = PathTraceSettings {
            samples: ask.samples,
            ..PathTraceSettings::default()
        };
        let report =
            match renderer.compare_with_reference(&frame, settings, CompareSettings::default()) {
                Ok(report) => report,
                Err(se_render::RenderError::RayTracingUnavailable(why)) => {
                    let shown = settled(&mut renderer, &mut frame)?;
                    return Ok(Portrait {
                        png: shown.to_png()?,
                        zones: Vec::new(),
                        gap: None,
                        note: Some(format!("image du jeu seule, sans référence : {why}")),
                    });
                }
                Err(e) => return Err(e.into()),
            };
        // La même image sans courbe de film : la lumière elle-même.
        let truth = &report.reference.hdr;
        let gain = 0.8 / bright(truth).max(1e-6);
        frame.post = frame.post.without_display_effects();
        frame.post.tonemap = Tonemap::None;
        frame.post.exposure.auto = false;
        frame.post.exposure.compensation = gain.log2();
        let light = settled(&mut renderer, &mut frame)?;
        let view = View {
            to_screen: camera.view_projection(aspect),
            eye: camera.position,
            size: ask.size,
        };
        let hair = view.nearest(&sitter.hair);
        let real = |x: u32, y: u32| {
            let at = ((y * light.width() + x) * 4) as usize;
            [0, 1, 2].map(|c| {
                let v = light.rgba().get(at + c).copied().unwrap_or(0);
                se_character::srgb_to_linear(f32::from(v) / 255.0) / gain
            })
        };
        let truth = |x: u32, y: u32| truth.pixel(x, y);
        let (zones, gap) = view.gaps((&sitter.skin, &hair), &real, &truth);
        Ok(Portrait {
            png: beside(&report.realtime, &report.reference.image)?.to_png()?,
            zones,
            gap,
            note: None,
        })
    }
}

fn settled(renderer: &mut OffscreenRenderer, frame: &mut Frame3d<'_>) -> anyhow::Result<ImageData> {
    frame.continuous = true;
    for k in 1..SETTLE {
        frame.time = k as f32 / 60.0;
        renderer.render_3d(frame)?;
    }
    Ok(renderer.render_3d(frame)?)
}

/// Luminance que 2 % des pixels dépassent.
fn bright(image: &HdrImage) -> f32 {
    let mut all: Vec<f32> = (image.pixels.iter())
        .map(|p| p[0].max(p[1]).max(p[2]))
        .collect();
    all.sort_by(f32::total_cmp);
    all.get(all.len() * 98 / 100).copied().unwrap_or(1.0)
}

/// Les deux images côte à côte.
fn beside(a: &ImageData, b: &ImageData) -> Result<ImageData, se_render::RenderError> {
    let row = |i: &ImageData, y: u32| {
        let w = i.width() as usize * 4;
        let at = y as usize * w;
        i.rgba().get(at..at + w).unwrap_or_default().to_vec()
    };
    let pixels = (0..a.height())
        .flat_map(|y| [row(a, y), row(b, y)].concat())
        .collect();
    ImageData::from_rgba(a.width() + b.width(), a.height(), pixels)
}

struct View {
    to_screen: Mat4,
    eye: Vec3,
    size: (u32, u32),
}

type Pixel<'a> = &'a dyn Fn(u32, u32) -> [f32; 3];

impl View {
    /// Côté des carreaux comparés (pixels).
    fn block(&self) -> u32 {
        (self.size.1 / BLOCKS).max(4)
    }

    /// Pixel où se voit une peau en `at` tournée vers `normal` ; `None` : cachée ou hors champ.
    fn pixel(&self, at: Vec3, normal: Vec3) -> Option<(u32, u32)> {
        if (self.eye - at)
            .normalize_or_zero()
            .dot(normal.normalize_or_zero())
            < 0.3
        {
            return None;
        }
        let q = self.to_screen.project_point3(at);
        let x = (q.x * 0.5 + 0.5) * self.size.0 as f32;
        let y = (0.5 - q.y * 0.5) * self.size.1 as f32;
        let inside = x >= 0.0 && y >= 0.0 && x < self.size.0 as f32 && y < self.size.1 as f32;
        inside.then_some((x as u32, y as u32))
    }

    /// Distance de l'œil au point de cheveu le plus proche, pour chaque pixel (infini : aucun).
    fn nearest(&self, hair: &[Vec3]) -> Vec<f32> {
        let mut out = vec![f32::INFINITY; (self.size.0 * self.size.1) as usize];
        for at in hair {
            if let Some((x, y)) = self.pixel(*at, self.eye - *at)
                && let Some(d) = out.get_mut((y * self.size.0 + x) as usize)
            {
                *d = d.min(at.distance(self.eye));
            }
        }
        out
    }

    /// Des mèches passent devant la peau vue en `pixel` : ce carré ne juge plus la peau.
    fn covered(&self, hair: &[f32], skin: Vec3, (x, y): (u32, u32), side: u32) -> bool {
        let limit = skin.distance(self.eye) - 0.002;
        let half = (side / 2).max(1);
        let rows = y.saturating_sub(half)..(y + half).min(self.size.1);
        let mut before = 0;
        for j in rows {
            for i in x.saturating_sub(half)..(x + half).min(self.size.0) {
                let d = hair.get((j * self.size.0 + i) as usize);
                before += u32::from(d.is_some_and(|d| *d < limit));
            }
        }
        before * 20 > side * side
    }

    /// Le bord de la silhouette passe dans ce carré : dix à quarante fois plus clair que la peau à
    /// contre-jour, le fond y compterait plus qu'elle. Le fond uni est celui du coin de l'image.
    fn touches_sky(&self, truth: Pixel<'_>, x: u32, y: u32) -> bool {
        let sky = truth(0, 0);
        let same = |p: [f32; 3]| (0..3).all(|c| (p[c] - sky[c]).abs() <= 0.005 * sky[c]);
        let half = self.block() / 2 + 1;
        (y.saturating_sub(half)..(y + half).min(self.size.1)).any(|j| {
            (x.saturating_sub(half)..(x + half).min(self.size.0)).any(|i| same(truth(i, j)))
        })
    }

    /// Lumière moyenne d'un carré de côté `side` autour de (`x`, `y`).
    fn mean(&self, of: Pixel<'_>, x: u32, y: u32, side: u32) -> [f32; 3] {
        let half = side / 2;
        let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
        for j in y.saturating_sub(half)..(y + half.max(1)).min(self.size.1) {
            for i in x.saturating_sub(half)..(x + half.max(1)).min(self.size.0) {
                let p = of(i, j);
                sum = [0, 1, 2].map(|c| sum[c] + p[c]);
                n += 1.0;
            }
        }
        sum.map(|s| s / n.max(1.0))
    }

    /// Écarts par zone, puis écart moyen sur toute la peau visible du visage.
    fn gaps(
        &self,
        (skin, hair): (&[(Vec3, Vec3, Vec3)], &[f32]),
        real: Pixel<'_>,
        truth: Pixel<'_>,
    ) -> (Vec<PortraitZone>, Option<f32>) {
        let sum = |c: [f32; 3]| c[0] + c[1] + c[2];
        let side = (self.size.1 / 25).max(4);
        let block = self.block();
        let zones = (ZONES.iter())
            .filter_map(|(name, place)| {
                let far = |p: &Vec3| p.distance_squared(Vec3::from(*place));
                let near = |a: &&(Vec3, Vec3, Vec3), b: &&(Vec3, Vec3, Vec3)| {
                    far(&a.0).total_cmp(&far(&b.0))
                };
                let (_, at, normal) = skin.iter().min_by(near)?;
                let (x, y) = self.pixel(*at, *normal)?;
                if self.covered(hair, *at, (x, y), side) {
                    return None;
                }
                let realtime = self.mean(real, x, y, side);
                let reference = self.mean(truth, x, y, side);
                Some(PortraitZone {
                    name: (*name).to_owned(),
                    realtime,
                    reference,
                    gap: sum(realtime) / sum(reference).max(1e-6) - 1.0,
                })
            })
            .collect();
        let face = (skin.iter()).filter(|(from, _, _)| {
            from.x.abs() < 0.072 && (1.555..1.75).contains(&from.y) && from.z > 0.02
        });
        let mut blocks: Vec<(u32, u32)> = face
            .filter_map(|(_, at, normal)| {
                let pixel = self.pixel(*at, *normal)?;
                (!self.covered(hair, *at, pixel, block)).then_some(pixel)
            })
            .map(|(x, y)| (x / block, y / block))
            .collect();
        blocks.sort_unstable();
        blocks.dedup();
        let (mut off, mut all) = (0.0, 0.0);
        for (x, y) in blocks {
            let (x, y) = (x * block + block / 2, y * block + block / 2);
            if self.touches_sky(truth, x, y) {
                continue;
            }
            let (a, b) = (self.mean(real, x, y, block), self.mean(truth, x, y, block));
            off += (sum(a) - sum(b)).abs();
            all += sum(b);
        }
        (zones, (all > 0.0).then(|| off / all))
    }
}
