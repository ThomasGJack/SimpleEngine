//! Mesure d'un choix de réglages : la caméra marche un peu, puis s'arrête. Le temps de chaque
//! image est relevé, et l'image d'arrivée comme l'image arrêtée sont comparées à celles de
//! l'ultra, prises aux mêmes endroits, après le même nombre d'images.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;

use glam::{Quat, Vec3};
use se_core::Engine;
use se_ecs::{AdvancedRendering, RenderSettings, TuneView};
use se_render::{
    Camera3d, CompareSettings, CompareTarget, Frame3d, ImageData, OffscreenRenderer, PostSettings,
    RenderError,
};

use super::knobs::{Choice, Space};
use crate::view3d::{SceneModels, player_blur, project_light, with_offscreen_view};

/// Images d'un pas de marche : les premières servent à remplir l'historique.
const WARM_UP: u32 = 8;
/// Images de chaque essai.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pace {
    /// Pas de marche.
    walk: u32,
    /// À l'arrêt, avant de juger.
    stand: u32,
    /// D'une série de vérification.
    long: u32,
}

/// Assez d'images pour que la lumière et l'anticrénelage se posent.
const USUAL: Pace = Pace {
    walk: 24,
    stand: 12,
    long: 60,
};
/// Machine très lente : la recherche doit finir.
const SHORT: Pace = Pace {
    walk: 12,
    stand: 6,
    long: 24,
};
/// Temps d'une image de l'ultra à partir duquel les essais raccourcissent (ms).
const SLOW: f32 = 60.0;
/// Séries d'une vérification, au plus.
const SERIES: usize = 4;
/// Deux séries aussi proches se confirment.
const AGREE: f32 = 1.03;
/// Travail lourd avant chaque série (s) : une carte peu occupée baisse sa fréquence, et le même
/// réglage y paraît moitié plus lent.
const HEAT: f32 = 0.4;
/// Durée d'une image dans le monde mesuré (s).
const DT: f32 = 1.0 / 60.0;
/// Vitesse de côté (m/s) et rotation (rad/s) : un joueur qui marche en regardant autour de lui.
const SPEED: f32 = 1.5;
const TURN: f32 = 0.5;
/// Rotation du second point de vue.
const SECOND_VIEW: f32 = std::f32::consts::TAU / 3.0;
/// Écart type de la luminosité (0 à 255) sous lequel une vue ne montre rien.
const EMPTY: f32 = 3.0;

/// Temps d'une image (ms).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Times {
    /// Carte graphique.
    pub gpu: f32,
    /// Processeur, pour préparer l'image.
    pub cpu: f32,
}

impl Times {
    /// Les deux travaillent en même temps : le plus lent fixe la cadence.
    #[must_use]
    pub fn frame(self) -> f32 {
        self.gpu.max(self.cpu)
    }
}

/// Côté des carreaux comparés d'une grande image (pixels).
const TILE: usize = 128;
/// Carreaux comparés, à peu près : un million de pixels.
const TILES: usize = 64;

/// Carreaux répartis dans toute l'image, à sa pleine finesse, empilés en colonne : l'écart moyen
/// d'une image 4K s'y lit huit fois plus vite. Une petite image reste entière.
fn sample(image: ImageData, whole: bool) -> Result<ImageData, RenderError> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (across, down) = (w / TILE, h / TILE);
    let every = across * down / TILES;
    if whole || every < 2 {
        return Ok(image);
    }
    // Décalage d'une rangée à l'autre : ni colonnes ni lignes vides.
    let shift = (every as f32 * 0.38).round().max(1.0) as usize;
    let (pixels, _) = image.rgba().as_chunks::<4>();
    let mut out = Vec::new();
    for ty in 0..down {
        for tx in (0..across).filter(|tx| (tx + ty * shift).is_multiple_of(every)) {
            for y in ty * TILE..(ty + 1) * TILE {
                let start = y * w + tx * TILE;
                out.extend_from_slice(pixels[start..start + TILE].as_flattened());
            }
        }
    }
    let rows = out.len() / (TILE * 4);
    ImageData::from_rgba(TILE as u32, rows as u32, out)
}

/// Images de l'ultra dans une vue.
struct Target {
    moving: CompareTarget,
    still: CompareTarget,
}

/// Mesure d'une vue ; l'écart se calcule sur un autre fil.
pub struct Shot {
    pub times: Times,
    gap: Option<JoinHandle<Result<f32, String>>>,
}

impl Shot {
    /// Écart à l'ultra, une fois calculé.
    ///
    /// # Errors
    /// Comparaison impossible.
    pub fn gap(&mut self) -> Result<f32, String> {
        match self.gap.take() {
            None => Ok(0.0),
            Some(work) => (work.join()).unwrap_or_else(|_| Err("comparaison interrompue".into())),
        }
    }

    /// Attend la fin de la comparaison.
    pub fn wait(&mut self) {
        while !self.ready() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// L'écart est-il prêt ?
    #[must_use]
    pub fn ready(&self) -> bool {
        self.gap.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

/// Banc d'une scène : ses vues et ses images de référence.
pub struct Bench {
    pub size: (u32, u32),
    /// `None` : la caméra de la scène.
    pub views: Vec<Option<TuneView>>,
    targets: Vec<Arc<Target>>,
    pace: Pace,
    /// Millisecondes passées à préparer des shaders : au premier lancement, le pilote peut y
    /// mettre plus d'une minute.
    pub preparing: Arc<AtomicU64>,
    /// Temps de l'ultra dans la vue la plus lourde.
    pub ultra: Times,
    /// Le jeu dessine avec le programme de lumière taillé pour la scène. Sinon tous les essais
    /// gardent le programme général : l'autre arriverait en cours de route et fausserait les
    /// comparaisons.
    pub fitted: bool,
    whole: bool,
    /// Temps d'une image au-delà duquel un essai s'abrège (ms) : il ne tiendra pas la cadence.
    pub hopeless: f32,
}

fn on_path(end: &Camera3d, left: f32) -> Camera3d {
    let look = end.target - end.position;
    let side = look.cross(Vec3::Y).normalize_or(Vec3::X);
    let position = end.position - side * SPEED * left;
    Camera3d {
        position,
        target: position + Quat::from_rotation_y(TURN * left) * look,
        ..*end
    }
}

/// Réglages d'un essai : ceux du choix, avec ce que la caméra, le joueur ou le vaisseau imposent
/// à l'image du jeu.
fn trial_post(
    mut post: PostSettings,
    game: &PostSettings,
    blur: impl Fn(&mut PostSettings),
    fitted: bool,
) -> PostSettings {
    post.ray_tracing.path_fitted &= fitted;
    post.color_matrix = game.color_matrix;
    post.color_grading = game.color_grading.clone();
    post.exposure = game.exposure;
    post.depth_of_field = game.depth_of_field;
    blur(&mut post);
    // La mesure veut le prix de ces réglages-là, pas de ceux d'une qualité qui s'adapte.
    post.budget.enabled = false;
    post
}

/// Temps typique d'une série : moyenne sans les 10 % les plus longs, que d'autres programmes
/// causent.
fn typical(times: &mut [f32]) -> f32 {
    times.sort_by(f32::total_cmp);
    let kept = (times.len() * 9).div_ceil(10);
    times.iter().take(kept).sum::<f32>() / kept.max(1) as f32
}

fn steady(times: &mut [f32]) -> f32 {
    times.sort_by(f32::total_cmp);
    times.get(times.len() * 9 / 10).copied().unwrap_or(0.0)
}

/// Range les séries, la plus rapide d'abord ; vrai à partir de trois, quand les deux premières se
/// confirment : deux séries ralenties de suite se ressemblaient parfois.
fn confirmed(seen: &mut [Times]) -> bool {
    seen.sort_by(|a, b| a.frame().total_cmp(&b.frame()));
    matches!(seen, [a, b, _, ..] if b.frame() <= a.frame() * AGREE)
}

struct Series<'a> {
    gpu: Vec<f32>,
    cpu: Vec<f32>,
    /// Voir [`Bench::preparing`].
    preparing: &'a AtomicU64,
}

impl<'a> Series<'a> {
    fn new(preparing: &'a AtomicU64) -> Self {
        Self {
            gpu: Vec::new(),
            cpu: Vec::new(),
            preparing,
        }
    }

    /// Dessine une image sans garder son temps ; le renvoie (ms).
    fn skip(&self, r: &mut OffscreenRenderer, f: &Frame3d<'_>) -> Result<f32, RenderError> {
        self.shoot(r, f).map(|(whole, ..)| whole)
    }

    /// Dessine une image et relève son temps.
    fn draw(&mut self, r: &mut OffscreenRenderer, f: &Frame3d<'_>) -> Result<(), RenderError> {
        // Shader compilé en route : cette image ne dit rien des suivantes.
        if let (_, Some((gpu, cpu))) = self.shoot(r, f)? {
            self.gpu.push(gpu);
            self.cpu.push(cpu);
        }
        Ok(())
    }

    /// Temps entier d'une image, puis ceux de la carte et du processeur si ses shaders étaient
    /// prêts.
    fn shoot(
        &self,
        r: &mut OffscreenRenderer,
        f: &Frame3d<'_>,
    ) -> Result<(f32, Option<(f32, f32)>), RenderError> {
        let started = std::time::Instant::now();
        r.draw_3d(f)?;
        r.gpu().wait_idle()?;
        let whole = started.elapsed().as_secs_f32() * 1000.0;
        let (gpu, three) = r.gpu_and_3d()?;
        let profile = three.collect_profile(gpu);
        if profile.pipelines_created > 0 {
            self.preparing.fetch_add(whole as u64, Ordering::Relaxed);
            return Ok((whole, None));
        }
        // Sans horodatage de la carte, le temps vu du processeur.
        let gpu = if profile.gpu_timing {
            profile.gpu_ms
        } else {
            whole
        };
        Ok((whole, Some((gpu, profile.cpu_ms))))
    }

    fn times(mut self, pick: fn(&mut [f32]) -> f32) -> Times {
        Times {
            gpu: pick(&mut self.gpu),
            cpu: pick(&mut self.cpu),
        }
    }
}

/// Marche puis arrêt : images d'arrivée et à l'arrêt, et temps d'une image.
fn walk_and_stand(
    r: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    mut pace: Pace,
    hopeless: f32,
    preparing: &AtomicU64,
) -> Result<(ImageData, ImageData, Times), RenderError> {
    let mut f = frame.clone();
    let mut series = Series::new(preparing);
    f.camera = on_path(&frame.camera, pace.walk as f32 * DT);
    f.continuous = false;
    series.skip(r, &f)?;
    f.continuous = true;
    let mut left = pace.walk - 1;
    let mut quickest = f32::MAX;
    while left > 0 {
        f.camera = on_path(&frame.camera, left as f32 * DT);
        f.time = frame.time;
        if left + WARM_UP > pace.walk {
            quickest = quickest.min(series.skip(r, &f)?);
            if left + WARM_UP == pace.walk + 1 && quickest > hopeless {
                // Bien trop lent pour être choisi : son prix et son allure suffisent.
                left = left.min(SHORT.walk - WARM_UP + 1);
                pace.stand = pace.stand.min(SHORT.stand);
            }
        } else {
            series.draw(r, &f)?;
        }
        left -= 1;
    }
    f.camera = frame.camera;
    let moving = r.render_3d(&f)?;
    for _ in 0..pace.stand {
        series.draw(r, &f)?;
    }
    let still = r.render_3d(&f)?;
    Ok((moving, still, series.times(typical)))
}

/// Écart type de la luminosité d'une image, sur un pixel sur 64.
fn contrast(image: &ImageData) -> f32 {
    let light: Vec<f32> = (image.rgba().as_chunks::<4>().0.iter().step_by(64))
        .map(|p| f32::from(p[0]) * 0.3 + f32::from(p[1]) * 0.6 + f32::from(p[2]) * 0.1)
        .collect();
    let count = light.len().max(1) as f32;
    let mean = light.iter().sum::<f32>() / count;
    (light.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / count).sqrt()
}

/// Une scène prête à mesurer.
pub struct Stage<'a> {
    pub renderer: &'a mut OffscreenRenderer,
    pub engine: &'a mut Engine,
    pub models: &'a mut SceneModels,
}

impl Stage<'_> {
    fn with_frame<T>(
        &mut self,
        size: (u32, u32),
        view: Option<TuneView>,
        run: impl FnOnce(&mut OffscreenRenderer, &Frame3d<'_>) -> Result<T, RenderError>,
    ) -> Result<T, String> {
        let view = (
            view.map(|v| Vec3::from(v.eye)),
            view.map(|v| Vec3::from(v.look_at)),
        );
        with_offscreen_view(
            self.renderer,
            size,
            self.engine,
            self.models,
            view,
            |r, f| {
                let mut f = f.clone();
                f.dt = DT;
                // Tout est figé : rien ne laisse de traînée.
                f.movers = &[];
                run(r, &f)
            },
        )
        .map_err(|e| format!("{e:#}"))
    }

    /// Réglages du créateur dans cette scène, échelle de lumière du projet comprise.
    pub fn creator(&mut self) -> (RenderSettings, Option<AdvancedRendering>) {
        let world = &mut self.engine.world;
        let mut settings = (world.query::<&RenderSettings>().iter(world).next())
            .cloned()
            .unwrap_or_default();
        let advanced = (world.query::<&AdvancedRendering>().iter(world).next()).copied();
        if settings.light_scale.is_none() {
            settings.light_scale = project_light(world, &self.models.asset_root);
        }
        (settings, advanced)
    }
}

impl Bench {
    /// Prend les images de l'ultra dans chaque vue. Une seconde vue vide (un mur, le ciel) est
    /// laissée de côté. `whole` : compare chaque pixel des grandes images, huit fois plus lent
    /// en 4K.
    ///
    /// # Errors
    /// Scène impossible à dessiner.
    pub fn new(
        stage: &mut Stage<'_>,
        space: &Space,
        size: (u32, u32),
        views: &[TuneView],
        fitted: bool,
        whole: bool,
    ) -> Result<Self, String> {
        let mut bench = Self {
            size,
            views: views.iter().copied().map(Some).collect(),
            targets: Vec::new(),
            fitted,
            whole,
            hopeless: f32::MAX,
            pace: USUAL,
            preparing: Arc::default(),
            ultra: Times::default(),
        };
        if bench.views.is_empty() {
            // Le premier rendu charge aussi les modèles et les shaders.
            let (camera, origin) = stage.with_frame(size, None, |r, f| {
                r.draw_3d(f)?;
                Ok((f.camera, f.origin))
            })?;
            let turned = Quat::from_rotation_y(SECOND_VIEW) * (camera.target - camera.position);
            let place = |p: Vec3| (p.as_dvec3() + origin).as_vec3().to_array();
            bench.views = vec![
                None,
                Some(TuneView {
                    eye: place(camera.position),
                    look_at: place(camera.position + turned),
                }),
            ];
        }
        let ultra = space.post(&space.preset(0));
        let blur = player_blur(&stage.engine.world);
        let mut kept = Vec::new();
        for view in std::mem::take(&mut bench.views) {
            let first = kept.is_empty();
            let mut pace = bench.pace;
            let preparing = bench.preparing.clone();
            let (moving, still, times) = stage.with_frame(size, view, |r, f| {
                r.renderer_3d()?.fit_light_now = fitted;
                let mut f = f.clone();
                f.post = trial_post(ultra.clone(), &f.post, &blur, fitted);
                if first {
                    let mut one = Series::new(&preparing);
                    for _ in 0..3 {
                        one.draw(r, &f)?;
                    }
                    if one.times(typical).frame() > SLOW {
                        pace = SHORT;
                    }
                }
                walk_and_stand(r, &f, pace, f32::MAX, &preparing)
            })?;
            bench.pace = pace;
            if views.is_empty() && !kept.is_empty() && contrast(&still) < EMPTY {
                continue;
            }
            if times.frame() > bench.ultra.frame() {
                bench.ultra = times;
            }
            let compare = CompareSettings::default();
            let error = |e: RenderError| e.to_string();
            bench.targets.push(Arc::new(Target {
                moving: CompareTarget::new(&sample(moving, whole).map_err(error)?, compare),
                still: CompareTarget::new(&sample(still, whole).map_err(error)?, compare),
            }));
            kept.push(view);
        }
        bench.views = kept;
        Ok(bench)
    }

    /// Mesure un choix dans la vue `view`.
    ///
    /// # Errors
    /// Scène impossible à dessiner.
    pub fn shoot(
        &self,
        stage: &mut Stage<'_>,
        space: &Space,
        choice: &Choice,
        view: usize,
    ) -> Result<Shot, String> {
        let (Some(at), Some(target)) = (self.views.get(view), self.targets.get(view)) else {
            return Err(format!("point de vue {view} absent"));
        };
        let (pace, fitted, hopeless) = (self.pace, self.fitted, self.hopeless);
        let post = space.post(choice);
        let blur = player_blur(&stage.engine.world);
        let (moving, still, times) = stage.with_frame(self.size, *at, |r, f| {
            let mut f = f.clone();
            f.post = trial_post(post, &f.post, &blur, fitted);
            walk_and_stand(r, &f, pace, hopeless, &self.preparing)
        })?;
        let (target, whole) = (target.clone(), self.whole);
        let gap = std::thread::spawn(move || {
            let gap = |target: &CompareTarget, image| {
                (sample(image, whole).and_then(|i| target.difference(&i)))
                    .map_err(|e| e.to_string())
            };
            Ok((gap(&target.moving, moving)? + gap(&target.still, still)?) * 0.5)
        });
        Ok(Shot {
            times,
            gap: Some(gap),
        })
    }

    /// Temps d'une image sur un essai long, dans la vue `view` : la plus rapide de deux ou trois
    /// séries. Une carte qui a baissé sa fréquence avait du temps de reste : en jeu, elle la
    /// remonte avant de manquer la cadence.
    ///
    /// # Errors
    /// Scène impossible à dessiner.
    pub fn verify(
        &self,
        stage: &mut Stage<'_>,
        space: &Space,
        choice: &Choice,
        view: usize,
    ) -> Result<Times, String> {
        let at = self.views.get(view).copied().flatten();
        let (pace, fitted) = (self.pace, self.fitted);
        let post = space.post(choice);
        let ultra = space.post(&space.preset(0));
        let blur = player_blur(&stage.engine.world);
        stage.with_frame(self.size, at, |r, f| {
            let mut f = f.clone();
            f.post = trial_post(post, &f.post, &blur, fitted);
            let mut heavy = f.clone();
            heavy.post = trial_post(ultra, &heavy.post, &blur, fitted);
            let end = f.camera;
            let mut seen: Vec<Times> = Vec::new();
            for _ in 0..SERIES {
                let started = std::time::Instant::now();
                let mut series = Series::new(&self.preparing);
                while started.elapsed().as_secs_f32() < HEAT {
                    series.skip(r, &heavy)?;
                }
                f.continuous = false;
                f.camera = end;
                series.skip(r, &f)?;
                f.continuous = true;
                for i in 0..WARM_UP + pace.long {
                    // Aller et retour devant la scène.
                    f.camera = on_path(&end, (i as f32 * DT * 2.0).sin() * 0.25);
                    if i < WARM_UP {
                        series.skip(r, &f)?;
                    } else {
                        series.draw(r, &f)?;
                    }
                }
                seen.push(series.times(steady));
                if confirmed(&mut seen) {
                    break;
                }
            }
            Ok(seen.first().copied().unwrap_or_default())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_slow_frames_do_not_change_the_typical_time() {
        let mut times = vec![5.0; 27];
        times.extend([40.0, 60.0, 80.0]);
        assert_eq!(typical(&mut times), 5.0);
        assert_eq!(steady(&mut times), 40.0);
        assert_eq!(typical(&mut []), 0.0);
    }

    #[test]
    fn a_big_image_is_read_from_spread_tiles() {
        // Un écart plus fort en bas et à droite, sur un fond de détails.
        let (w, h) = (2560usize, 1440usize);
        let image = |wrong: bool| {
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let base = 60 + (x * 7 + y * 13) % 90;
                    let more = if wrong { (x + y) * 60 / (w + h) } else { 0 };
                    let v = (base + more) as u8;
                    out.extend([v, v, v / 2, 255]);
                }
            }
            ImageData::from_rgba(w as u32, h as u32, out).unwrap()
        };
        let part = sample(image(false), false).unwrap();
        assert_eq!(part.width() as usize, TILE);
        assert!(part.rgba().len() * 2 < w * h * 4);
        let gap = |whole| {
            let of = |wrong| sample(image(wrong), whole).unwrap();
            CompareTarget::new(&of(false), CompareSettings::default())
                .difference(&of(true))
                .unwrap()
        };
        let (all, some) = (gap(true), gap(false));
        assert!((some / all - 1.0).abs() < 0.03, "{some} au lieu de {all}");
        let small = ImageData::from_rgba(8, 4, vec![9; 128]).unwrap();
        assert_eq!(sample(small, false).unwrap().width(), 8);
    }

    #[test]
    fn a_slowed_down_card_does_not_decide() {
        let at = |gpu| Times { gpu, cpu: 1.0 };
        let mut seen = vec![at(6.2)];
        assert!(!confirmed(&mut seen));
        seen.push(at(6.1));
        assert!(!confirmed(&mut seen));
        seen.push(at(4.2));
        assert!(!confirmed(&mut seen));
        seen.push(at(4.25));
        assert!(confirmed(&mut seen));
        assert_eq!(seen[0], at(4.2));
    }

    #[test]
    fn the_walk_ends_at_the_camera() {
        let end = Camera3d::look_at(Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO);
        let last = on_path(&end, 0.0);
        assert!((last.position - end.position).length() < 1e-6);
        assert!((last.target - end.target).length() < 1e-5);
        assert!((on_path(&end, 1.0).position - end.position).length() > 1.4);
    }
}
