//! `se_assetpipe` — pipeline d'assets de SimpleEngine (phase 60).
//!
//! - [`refs`] : graphe des références, assets inutilisés et références cassées ;
//! - [`atlas`] : atlas de textures et réécriture des `Sprite` ;
//! - [`textures`] : images → KTX2 au format de la machine visée (codec dans `se_render::ktx2`) ;
//! - [`glb`] : la même chose pour les textures d'un modèle `.glb` (phase 134) ;
//! - [`relief`] : vrai creux d'une matière de `.glb`, par carte de hauteur ;
//! - [`ids`] : fiches `.semeta`, déplacements, réparation des liens, réimport (phase 133) ;
//! - [`folders`] : dossiers des assets, rangement automatique ;
//! - [`import`] : PSD, FBX (Blender), Aseprite ;
//! - [`optimize`] : le tout appliqué à une copie des assets avant l'archive `.sepak`.
//!
//! Les prefabs imbriqués et variantes sont dans `se_core` (`resolve_prefab`), le chargement
//! des `.ktx2` dans `se_render` (`ImageData::from_file`).

pub mod atlas;
mod error;
pub mod folders;
pub mod glb;
pub mod ids;
pub mod import;
pub mod optimize;
pub mod refs;
pub mod relief;
pub mod textures;

pub use error::PipeError;
pub use ids::{FileOp, FilePlan, SyncReport, plan_move, plan_sync};
pub use optimize::{PipelineOptions, PipelineReport, optimize};
pub use refs::{UsageReport, analyze};
pub use textures::{TextureMode, TextureTarget, TextureUsage};

/// Encode des pixels RGBA en PNG.
///
/// # Errors
/// Taille incohérente ou échec de l'encodeur.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, PipeError> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut out,
        rgba,
        width,
        height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|e| PipeError::Invalid {
        what: "encodage PNG".to_owned(),
        reason: e.to_string(),
    })?;
    Ok(out.into_inner())
}
