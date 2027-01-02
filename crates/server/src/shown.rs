//! Ce que les joueurs voient et entendent dans une scène en ligne : lampes, feux, eau,
//! particules, décalques, sons… comme en solo.

use se_audio::{AudioEmitter, MusicTrigger, ReverbZone};
use se_ecs::entity::EntityHashMap;
use se_ecs::prelude::*;
use se_ecs::query::{Changed, Or};
use se_ecs::resource::IsResource;
use se_ecs::world::EntityRef;
use se_ecs::{ComponentRegistry, EcsError, Transform, Transform3d};
use se_net::{AutoReach, Everywhere, NetReach, Player, Replicated};
use se_physics::{Collider, Collider3d};

use crate::model_size::ModelSizes;

/// Composants affichés ou entendus par le client, sans effet sur les règles du jeu. La caméra
/// reste locale (chaque client suit son joueur) et `Environment` voyage à part.
pub const SHOWN: &[&str] = &[
    // Rendu 3D.
    "AdvancedRendering",
    "AimTarget",
    "BakedLighting",
    "Billboard",
    "CameraLook",
    "CreaturePose",
    "CrowdLook",
    "CrowdOutfit",
    "Decal3d",
    "DetailSettings",
    "Flock",
    "GrassField",
    "LiquidTank",
    "LooseDebris",
    "LooseGround",
    "MachineMotion",
    "MachinePart",
    "MachineTurn",
    "Maille",
    "ParticleEmitter",
    "PhotoCamera",
    "PlayerCamera",
    "PointLight",
    "ReflectionProbe",
    "RenderSettings",
    "RenderStyle",
    "RopeLine",
    "ScatterField",
    "Sea",
    "SeaState",
    "SmokeFire",
    "SoilBench",
    "TyreEffects",
    "Water",
    "Wear",
    "WearSettings",
    "WetFilm",
    // Personnages.
    "Character",
    "Cloth",
    "Clothes",
    "BeastGait",
    "FootIk",
    "Stride",
    "Figure",
    // Ce qu'un personnage dit et ressent. Le visage filmé d'un joueur (`FaceCapture`) reste chez lui.
    "Expression",
    "LipSync",
    // Rendu 2D.
    "Light2d",
    "Lighting2d",
    "Occluder2d",
    "ParallaxLayer",
    "PixelStyle",
    "SpriteAnimation",
    "SpriteNormal",
    "Tilemap",
    "Weather2d",
    // Son.
    "AudioEmitter",
    "AudioOccluder",
    "EngineSound",
    "Horn",
    "MusicTrigger",
    "ReverbZone",
];

/// Enregistre les composants d'affichage et de son que la simulation n'utilise pas : sans eux,
/// une scène faite dans l'éditeur ne se charge pas sur le serveur.
///
/// # Errors
/// [`EcsError::DuplicateName`] si un autre composant porte l'un de ces noms.
pub fn register(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<NetReach>("NetReach")?;
    if !registry.contains("SpriteAnimation") {
        se_pixel::register_pixel_components(registry)?;
    }
    if !registry.contains("Character") {
        se_character::register_character_components(registry)?;
    }
    if !registry.contains("AudioEmitter") {
        se_audio::register_audio_components(registry)?;
    }
    se_populate::register_populate_components(registry)
}

type Moved = (
    With<Replicated>,
    Without<Player>,
    Without<IsResource>,
    Or<(Changed<Transform3d>, Changed<Transform>)>,
);

type Resized = (
    With<Replicated>,
    Without<Player>,
    Or<(
        Added<Replicated>,
        Or<(
            Changed<Collider3d>,
            Changed<Collider>,
            Changed<se_ecs::Model3d>,
        )>,
        Or<(
            Changed<se_ecs::Water>,
            Changed<se_ecs::Planting>,
            Changed<se_ecs::LiquidFlow>,
            Changed<Everywhere>,
            Changed<se_ecs::GrassField>,
            Or<(Changed<se_ecs::LooseGround>, Changed<se_ecs::SoilBench>)>,
            Or<(Changed<se_ecs::ScatterField>, Changed<se_ecs::Flock>)>,
            Changed<se_ecs::PointLight>,
            Changed<se_ecs::WindSource>,
            Changed<se_ecs::Tilemap>,
            Changed<se_ecs::Light2d>,
            Changed<se_ecs::Sprite>,
        )>,
        Or<(
            Changed<AudioEmitter>,
            Changed<MusicTrigger>,
            Changed<ReverbZone>,
            Changed<se_ecs::RenderSettings>,
            Or<(Changed<se_ecs::PlayerCamera>, Changed<se_ecs::PhotoCamera>)>,
            Changed<se_ecs::AdvancedRendering>,
            Changed<se_ecs::RenderStyle>,
            Changed<se_ecs::MapMarker>,
            Changed<se_ecs::WorldPanel>,
            Changed<se_ecs::Bolt>,
            Changed<se_ecs::Cable>,
            Changed<se_ecs::RopeLine>,
            Changed<se_ecs::MachinePart>,
        )>,
    )>,
);

/// Tient à jour le rayon de chaque entité, pour qu'un grand sol ou le soleil restent là quand
/// un joueur s'éloigne de leur centre.
///
/// `known` : échelle, au tick précédent, des objets qui bougeaient. Une foule bouge à chaque tick
/// sans changer de taille : la remesurer coûtait plus que la faire marcher.
pub fn update_reach(
    mut commands: Commands,
    changed: Query<EntityRef, (Resized, Without<IsResource>)>,
    moved: Query<(EntityRef, Has<se_ecs::Cable>), Moved>,
    mut models: ResMut<ModelSizes>,
    mut known: Local<EntityHashMap<f32>>,
    mut next: Local<EntityHashMap<f32>>,
    mut turn: Local<u32>,
) {
    *turn = turn.wrapping_add(1);
    next.clear();
    let moved = moved.iter().filter_map(|(entity, cable)| {
        let (id, scale) = (entity.id(), scale_of(&entity));
        next.insert(id, scale);
        // De temps en temps quand même, chacun son tour : son modèle a pu être refait. La portée
        // d'un câble dépend, elle, de sa position.
        let again = turn
            .wrapping_add(id.index_u32())
            .is_multiple_of(RECHECK_TICKS);
        (cable || again || known.get(&id) != Some(&scale)).then_some(entity)
    });
    for entity in changed.iter().chain(moved) {
        let reach = reach_of(&entity, &mut models);
        let old = entity.get::<AutoReach>().map_or(0.0, |r| r.0);
        // Un petit objet garde la zone d'intérêt ordinaire, qui compte déjà 50 m de marge.
        let reach = if reach < 25.0 { 0.0 } else { reach };
        if reach != old {
            commands.entity(entity.id()).insert(AutoReach(reach));
        }
    }
    std::mem::swap(&mut *known, &mut *next);
}

/// Ticks entre deux mesures d'un objet qui bouge sans changer de taille (5 s à 20 Hz).
const RECHECK_TICKS: u32 = 100;

fn scale_of(entity: &EntityRef) -> f32 {
    match (entity.get::<Transform3d>(), entity.get::<Transform>()) {
        (Some(t), _) => t.scale.abs().max_element(),
        (None, Some(t)) => t.scale.abs().max_element(),
        (None, None) => 1.0,
    }
}

/// Distance (m) à laquelle on voit un éclair tomber.
const BOLT_REACH: f32 = 10_000.0;
/// Distance (m) à laquelle on suit des yeux une nuée, et un animal d'un troupeau.
const FLOCK_REACH: f32 = 1_500.0;
const HERD_REACH: f32 = 120.0;

/// Distance (m) entre le centre de l'entité et le point le plus éloigné qu'elle montre, touche,
/// éclaire ou fait entendre. Infinie pour ce qui règle toute la scène.
fn reach_of(entity: &EntityRef, models: &mut ModelSizes) -> f32 {
    if entity.contains::<se_ecs::DirectionalLight>()
        || entity.contains::<se_ecs::RenderSettings>()
        || entity.contains::<se_ecs::PlayerCamera>()
        || entity.contains::<se_ecs::PhotoCamera>()
        || entity.contains::<se_ecs::AdvancedRendering>()
        || entity.contains::<se_ecs::RenderStyle>()
        || entity.contains::<se_ecs::Lighting2d>()
        || entity.contains::<se_ecs::Weather2d>()
        // Forêts et étendues d'eau se voient d'aussi loin que porte la vue.
        || entity.contains::<se_ecs::Planting>()
        || entity.contains::<se_ecs::Water>()
        || entity.contains::<se_ecs::LiquidFlow>()
        || entity.contains::<se_ecs::LooseGround>()
        // Voies ferrées (phase 167).
        || entity.contains::<Everywhere>()
        || entity.contains::<se_ecs::ParallaxLayer>()
        || entity.contains::<se_terrain::TerrainComponent>()
        // La grande carte et le bord de la minimap montrent un objectif où qu'il soit.
        || entity.get::<se_ecs::MapMarker>().is_some_and(|m| m.visible)
    {
        return f32::INFINITY;
    }
    let scale = scale_of(entity);
    let half = |size: [f32; 2]| 0.5 * size[0].hypot(size[1]);
    let mut reach = 0.0f32;
    let mut add = |r: f32| reach = reach.max(r);
    if let Some(m) = entity.get::<se_ecs::Model3d>() {
        // Une forme de base (`@cube`, `@sol`…) mesure 1 m avant sa mise à l'échelle.
        add(if m.model.starts_with('@') {
            scale
        } else {
            models.reach(&m.model) * scale
        });
    }
    if let Some(c) = entity.get::<Collider3d>() {
        let (low, high) = c.shape.bounds();
        add((low.abs().max(high.abs()) + c.offset.abs()).length() * scale);
    }
    if let Some(c) = entity.get::<Collider>() {
        add(c.shape.half_size().length() * 2.0 * scale);
    }
    if let Some(s) = entity.get::<se_ecs::Sprite>() {
        add(half(s.size.to_array()) * scale);
    }
    if let Some(g) = entity.get::<se_ecs::GrassField>() {
        add(half(g.area) * scale);
    }
    if let Some(s) = entity.get::<se_ecs::ScatterField>() {
        add(half(s.area) * scale);
    }
    if let Some(m) = entity.get::<se_ecs::Tilemap>() {
        let size = [
            m.width as f32 * m.cell_size[0],
            m.height as f32 * m.cell_size[1],
        ];
        add(2.0 * half(size) * scale);
    }
    if let Some(l) = entity.get::<se_ecs::PointLight>() {
        add(l.range);
    }
    if let Some(l) = entity.get::<se_ecs::Light2d>() {
        add(l.radius);
    }
    if let Some(p) = entity.get::<se_ecs::WorldPanel>() {
        add(p.range);
    }
    if let Some(f) = entity.get::<se_ecs::Flock>() {
        add(f.radius + FLOCK_REACH);
    }
    if entity.contains::<se_ecs::HerdMember>() {
        add(HERD_REACH);
    }
    if entity.contains::<se_ecs::Bolt>() {
        add(BOLT_REACH);
    }
    if let Some(c) = entity.get::<se_ecs::Cable>() {
        let from = entity
            .get::<Transform3d>()
            .map_or(glam::Vec3::ZERO, |t| t.translation);
        for point in &c.path {
            add(from.distance(glam::Vec3::from_array(*point)));
        }
        add(c.length.unwrap_or(0.0));
    }
    // Une corde ou un pont se voit d'aussi loin que son point le plus éloigné.
    if let Some(line) = entity.get::<se_ecs::RopeLine>() {
        let far = |m: f32, p: &glam::Vec3| m.max(p.length());
        add(line.points().iter().flatten().fold(0.0, far));
    }
    if let Some(p) = entity.get::<se_ecs::MachinePart>() {
        add(p.part.reach() * scale);
    }
    if let Some(w) = entity.get::<se_ecs::WindSource>() {
        add(w.radius.max(w.height));
    }
    if let Some(a) = entity.get::<AudioEmitter>() {
        add(a.max_distance);
    }
    if let Some(m) = entity.get::<MusicTrigger>() {
        add(m.radius);
    }
    if let Some(z) = entity.get::<ReverbZone>() {
        add(z.size.length());
    }
    reach
}
