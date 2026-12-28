//! Composants visibles → moteur de rendu, communs au client de bureau et au navigateur : une
//! matière, une lampe ou un feu a le même aspect partout. Aucun accès au disque ni à une fenêtre.

#[cfg(feature = "rubble")]
mod bench;
mod blades;
#[cfg(feature = "rubble")]
mod cracks;
mod fire;
mod heavens;
mod image;
mod lamp;
mod living;
mod material;
mod patine;
mod photo;
#[cfg(feature = "rubble")]
mod rubble;
mod scene;
mod tree;
mod tree_glb;

pub use blades::{blade_haze, blade_pose, blade_tint, take_blades};
pub use fire::{FIRE_WIND_HEIGHT, Hearth, HeatFires, volume_system};
pub use image::{BUILTIN_WHITE, MISSING_IMAGE, builtin_image};
pub use lamp::{flux_kept, lamp, push_surface};
pub use living::{LivingView, glow_at, weather_at};
pub use material::{
    decal_instance, material_override, particle_system, style_settings, surface_layers,
};
pub use patine::{PATINE_MAPS, patine_images, patine_scale};
pub use photo::{photo_reading, physical_camera};
#[cfg(feature = "rubble")]
pub use rubble::{RubbleScene, RubbleViews};
pub use scene::{grass_patch, sky_from_environment, sun, to_render_camera};
pub use tree::{
    TREE_VARIANTS, is_tree, tree_distances, tree_family, tree_mesh_model, tree_model, tree_shape,
    tree_sway,
};
pub use tree_glb::tree_glb;
