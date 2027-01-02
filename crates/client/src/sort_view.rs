//! « Ce que le moteur dessine » : le tri d'une caméra, montré d'un autre point de vue.
//!
//! À chaque image, le moteur laisse de côté ce qui est hors du champ, caché derrière autre chose ou
//! trop petit pour se voir. On ne peut pas le voir par construction : l'image est la même. Ici, une
//! caméra est observée (figée sur place, ou celle du jeu qui continue de bouger) pendant qu'une autre
//! se promène : les objets laissés de côté sont en couleurs, ou retirés.

use std::borrow::Cow;

use anyhow::Result;
use glam::{DVec3, Mat3, Mat4, Quat, Vec3};
use se_render::{
    Camera3d, Fate, GpuContext, InstanceList, MaterialOverride, ModelData, ModelId, ModelInstance,
    Mover, PostSettings, Renderer3d, ShadingModel, SortReport,
};

/// Couleur (linéaire) des objets hors du champ.
pub const OUTSIDE: [f32; 3] = [0.75, 0.05, 0.07];
/// Couleur des objets cachés par d'autres.
pub const HIDDEN: [f32; 3] = [0.9, 0.48, 0.02];
/// Couleur des objets trop petits.
pub const SMALL: [f32; 3] = [0.42, 0.12, 0.85];
/// Couleur de la caméra observée et de son champ.
pub const FIELD: [f32; 3] = [0.1, 0.75, 1.0];

/// Caméra observée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Watched {
    /// Celle qui est à l'écran au moment de la demande : elle est figée à l'image suivante.
    Here,
    /// Une caméra figée. Ses positions sont mesurées depuis `origin`.
    Still {
        /// Point du monde.
        origin: DVec3,
        /// Caméra.
        camera: Camera3d,
        /// Taille de son image, en pixels.
        size: (u32, u32),
    },
    /// La caméra du jeu, suivie en direct.
    Game,
}

/// Ce que deviennent les objets non dessinés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Left {
    /// Peints : rouge hors du champ, jaune caché, violet trop petit.
    #[default]
    Colored,
    /// Retirés : il ne reste que ce que la caméra observée fait dessiner.
    Removed,
}

/// Affichage demandé et dernier bilan.
#[derive(Debug, Clone, PartialEq)]
pub struct SortView {
    /// Caméra observée.
    pub watched: Watched,
    /// Objets non dessinés.
    pub left: Left,
    /// Bilan de la dernière image ; `None` avant la première.
    pub report: Option<SortReport>,
    /// Caméra observée à la dernière image, dans les mêmes termes que [`Watched::Still`].
    pub seen: Option<(DVec3, Camera3d, (u32, u32))>,
    /// Une caméra vient d'être choisie : la vue libre peut reculer pour la montrer.
    pub fresh: bool,
}

impl SortView {
    /// Observe `watched`, objets non dessinés en couleurs.
    #[must_use]
    pub fn new(watched: Watched) -> Self {
        Self {
            watched,
            left: Left::default(),
            report: None,
            seen: None,
            fresh: true,
        }
    }

    /// Fige la caméra `camera`, si elle était à figer.
    pub fn freeze(&mut self, origin: DVec3, camera: Camera3d, size: (u32, u32)) {
        if self.watched == Watched::Here {
            self.watched = Watched::Still {
                origin,
                camera,
                size,
            };
            self.fresh = true;
        }
    }

    /// Fige la caméra suivie là où elle est.
    pub fn hold(&mut self) {
        if let Some((origin, camera, size)) = self.seen {
            self.watched = Watched::Still {
                origin,
                camera,
                size,
            };
        }
    }

    /// Caméra observée, mesurée depuis `origin`, et taille de son image. `game` : celle du jeu.
    fn camera(
        &self,
        origin: DVec3,
        size: (u32, u32),
        game: impl FnOnce() -> Camera3d,
    ) -> (Camera3d, (u32, u32)) {
        match self.watched {
            Watched::Still {
                origin: from,
                camera,
                size,
            } => (camera.moved((from - origin).as_vec3()), size),
            Watched::Game | Watched::Here => (game(), size),
        }
    }

    /// Part des triangles que le tri évite (0 à 1).
    #[must_use]
    pub fn spared(report: &SortReport) -> f64 {
        if report.triangles == 0 {
            return 0.0;
        }
        1.0 - report.triangles_drawn as f64 / report.triangles as f64
    }

    /// Trie les objets pour la caméra observée, puis les peint ou les retire.
    pub(crate) fn apply(
        &mut self,
        (gpu, three, beam): (&GpuContext, &mut Renderer3d, &mut Option<ModelId>),
        (origin, size): (DVec3, (u32, u32)),
        game: impl FnOnce(&Renderer3d) -> Camera3d,
        (instances, movers): (&mut Cow<'_, InstanceList>, &mut Vec<Mover>),
        post: &mut PostSettings,
    ) -> Result<()> {
        let (camera, size) = self.camera(origin, size, || game(three));
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let report = three.sort_report(gpu, instances, &camera, size, &post.culling);
        // Les objets peints changent de matière : les fusions lointaines seraient à refaire.
        post.culling.hlod_distance = 0.0;
        three.massive_mut().watched = (self.left == Left::Removed).then_some((camera, aspect));
        let mut shown = match self.left {
            Left::Colored => paint(instances, &report.fates),
            Left::Removed => remove(instances, &report.fates, movers),
        };
        let beam = match *beam {
            Some(beam) => beam,
            None => {
                let cube = ModelData::builtin("@cube")
                    .ok_or_else(|| anyhow::anyhow!("forme « @cube » absente du moteur"))?;
                *beam.insert(three.load_model(gpu, &cube)?)
            }
        };
        shown.extend(field(&camera, aspect, report.reach).map(|(a, b, side)| {
            let material = MaterialOverride {
                shading: ShadingModel::Unlit,
                base_color: [FIELD[0], FIELD[1], FIELD[2], 1.0],
                ..MaterialOverride::default()
            };
            ModelInstance {
                material: Some(material),
                ..ModelInstance::new(beam, beam_between(a, b, side))
            }
        }));
        *instances = Cow::Owned(shown.into());
        self.report = Some(report);
        self.seen = Some((origin, camera, size));
        Ok(())
    }
}

fn paint(instances: &[ModelInstance], fates: &[Fate]) -> Vec<ModelInstance> {
    let mut out = instances.to_vec();
    for (instance, fate) in out.iter_mut().zip(fates) {
        let [r, g, b] = match fate {
            Fate::Drawn => continue,
            Fate::Outside => OUTSIDE,
            Fate::Hidden => HIDDEN,
            Fate::Small => SMALL,
        };
        instance.tint = [1.0; 4];
        instance.material = Some(MaterialOverride {
            base_color: [r, g, b, 1.0],
            roughness: 0.9,
            ..MaterialOverride::default()
        });
    }
    out
}

/// Les objets dessinés seuls ; `movers` suit leurs nouvelles places.
fn remove(
    instances: &[ModelInstance],
    fates: &[Fate],
    movers: &mut Vec<Mover>,
) -> Vec<ModelInstance> {
    let mut places = vec![None; instances.len()];
    let mut out = Vec::new();
    for (i, instance) in instances.iter().enumerate() {
        if fates.get(i).is_none_or(|f| *f == Fate::Drawn) {
            places[i] = Some(out.len() as u32);
            out.push(*instance);
        }
    }
    movers.retain_mut(|m| match places.get(m.instance as usize) {
        Some(Some(place)) => {
            m.instance = *place;
            true
        }
        _ => false,
    });
    out
}

/// Arêtes du champ de `camera` jusqu'à `reach` mètres : départ, arrivée, épaisseur.
fn field(camera: &Camera3d, aspect: f32, reach: f32) -> impl Iterator<Item = (Vec3, Vec3, f32)> {
    let far = reach.clamp(4.0, camera.far.max(4.0));
    let half = (camera.fov_y * 0.5).tan();
    let back = camera.view().inverse();
    let corner =
        |x: f32, y: f32| back.transform_point3(Vec3::new(x * half * aspect, y * half, -1.0) * far);
    let corners = [
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ];
    let eye = camera.position;
    let side = (far * 0.002).clamp(0.01, 0.25);
    let body = (far * 0.01).clamp(0.15, 1.2);
    let ahead = (corners[0] + corners[2]) * 0.5 - eye;
    let ahead = ahead.normalize_or(Vec3::NEG_Z);
    let rays = corners.map(|c| (eye, c, side));
    let rim = std::array::from_fn::<_, 4, _>(|i| (corners[i], corners[(i + 1) % 4], side));
    // Le corps de la caméra, derrière l'œil.
    let body = [(eye - ahead * body * 1.5, eye, body)];
    rays.into_iter().chain(rim).chain(body)
}

/// Cube d'un mètre étiré de `a` à `b`, de côté `side`.
fn beam_between(a: Vec3, b: Vec3, side: f32) -> Mat4 {
    let along = b - a;
    let length = along.length().max(1e-4);
    let turn = Quat::from_mat3(&frame_along(along / length));
    Mat4::from_scale_rotation_translation(Vec3::new(side, side, length), turn, (a + b) * 0.5)
}

fn frame_along(z: Vec3) -> Mat3 {
    let x = z.any_orthonormal_vector();
    Mat3::from_cols(x, z.cross(x), z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_camera_keeps_its_place_when_the_origin_moves() {
        let mut view = SortView::new(Watched::Here);
        let camera = Camera3d::look_at(Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO);
        view.freeze(DVec3::new(1000.0, 0.0, 0.0), camera, (640, 360));
        let (seen, size) = view.camera(DVec3::new(900.0, 0.0, 0.0), (10, 10), Camera3d::default);
        assert_eq!(seen.position, Vec3::new(101.0, 2.0, 3.0));
        assert_eq!(size, (640, 360));
    }

    #[test]
    fn removing_objects_keeps_the_movers_on_their_object() {
        let at = |x: f32| ModelInstance::new(ModelId(0), Mat4::from_translation(Vec3::X * x));
        let all = [at(0.0), at(1.0), at(2.0)];
        let mover = |instance, key| Mover { instance, key };
        let mut movers = vec![mover(0, 7), mover(2, 9)];
        let fates = [Fate::Outside, Fate::Drawn, Fate::Drawn];
        let left = remove(&all, &fates, &mut movers);
        assert_eq!(left.len(), 2);
        assert_eq!(movers.len(), 1);
        assert_eq!((movers[0].instance, movers[0].key), (1, 9));
        assert_eq!(left[1].transform.w_axis.x, 2.0);
    }

    #[test]
    fn the_field_starts_at_the_eye_and_follows_the_view() {
        let camera = Camera3d::look_at(Vec3::new(0.0, 1.0, 5.0), Vec3::new(0.0, 1.0, 0.0));
        let edges: Vec<_> = field(&camera, 2.0, 50.0).collect();
        assert_eq!(edges.len(), 9);
        let (eye, corner, _) = edges[0];
        assert_eq!(eye, camera.position);
        let clip = camera.view_projection(2.0) * corner.extend(1.0);
        assert!((clip.x / clip.w + 1.0).abs() < 1e-3 && (clip.y / clip.w + 1.0).abs() < 1e-3);
        assert!((clip.w - 50.0).abs() < 1e-2);
        let beam = beam_between(eye, corner, 0.1);
        assert!((beam.transform_point3(Vec3::Z * 0.5) - corner).length() < 1e-3);
    }
}
