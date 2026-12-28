//! Paquet d'assets pour téléphone et tablette (phase 134).
//!
//! Le même projet donne un `data.sepak` dont les textures sont en ASTC (ou en ETC2) au lieu
//! de BC7 : les machines mobiles ne lisent pas les formats du PC. Le paquet ne contient pas
//! d'application : pour un `.apk` prêt à installer, voir [`crate::android`].

use std::fmt::Write as _;
use std::path::PathBuf;

use se_assetpipe::TextureTarget;

use crate::BuildError;
use crate::dist::{DIST_PAK_NAME, load_project, prepare_out_dir, write_assets};
use crate::pak::PakReport;
use crate::project::{MOBILE_TEXTURES, ProjectFile};

/// Paramètres d'un paquet mobile.
#[derive(Debug, Clone)]
pub struct MobileBuildOptions {
    /// Fichier `.seproj`.
    pub project: PathBuf,
    /// Dossier de sortie (créé ; vidé seulement s'il vient d'un build précédent).
    pub out: PathBuf,
    /// Racine du moteur (ressources officielles embarquées).
    pub workspace: PathBuf,
    /// `astc` ou `etc2` ; `None` : réglage `pipeline.mobile_textures` du projet.
    pub textures: Option<String>,
}

/// Bilan d'un paquet mobile.
#[derive(Debug, Clone)]
pub struct MobileBuildReport {
    /// Projet construit.
    pub project: ProjectFile,
    /// Dossier de sortie.
    pub out: PathBuf,
    /// Archive écrite.
    pub pak_path: PathBuf,
    /// Contenu de l'archive.
    pub pak: PakReport,
    /// Bilan du pipeline d'assets.
    pub pipeline: se_assetpipe::PipelineReport,
}

impl MobileBuildReport {
    /// Résumé lisible (aussi écrit dans `build_report.txt`).
    #[must_use]
    pub fn summary(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{} {} : paquet mobile terminé",
            self.project.name, self.project.game_version
        );
        let _ = writeln!(
            s,
            "{} : {} fichiers, {} Ko (empreinte {})",
            self.pak_path.display(),
            self.pak.files.len(),
            self.pak.pak_bytes.div_ceil(1024),
            self.pak.hash
        );
        let _ = writeln!(s, "pipeline : {}", self.pipeline.summary());
        for step in &self.pipeline.steps {
            let _ = writeln!(s, "  - {step}");
        }
        for (file, reference) in &self.pipeline.missing {
            let _ = writeln!(s, "  ! référence cassée dans {file} : « {reference} »");
        }
        let _ = writeln!(
            s,
            "assets seuls : l'application Android ou iOS n'est pas incluse"
        );
        s
    }
}

/// Famille de textures d'un réglage `astc` ou `etc2`.
pub(crate) fn texture_target(textures: &str) -> Result<TextureTarget, String> {
    match textures {
        "astc" => Ok(TextureTarget::Mobile),
        "etc2" => Ok(TextureTarget::MobileEtc2),
        other => Err(format!(
            "textures mobiles « {other} » ; valeurs possibles : {}",
            MOBILE_TEXTURES.join(", ")
        )),
    }
}

/// Construit le paquet d'assets mobile d'un projet.
///
/// # Errors
/// Projet invalide, format de texture inconnu, dossier de sortie non vide et inconnu, erreur
/// du pipeline, écriture impossible.
pub fn build_mobile(options: &MobileBuildOptions) -> Result<MobileBuildReport, BuildError> {
    let (project, assets_dir) = load_project(&options.project)?;
    let textures = options
        .textures
        .as_deref()
        .unwrap_or(&project.pipeline.mobile_textures);
    let target = texture_target(textures).map_err(|reason| BuildError::Project {
        path: options.project.display().to_string(),
        reason,
    })?;
    prepare_out_dir(&options.out)?;
    let pak_path = options.out.join(DIST_PAK_NAME);
    let (pak, pipeline) = write_assets(
        &project,
        &assets_dir,
        &options.workspace,
        &options.out,
        &pak_path,
        (target, crate::PakCompression::Zstd),
    )?;
    let report = MobileBuildReport {
        project,
        out: options.out.clone(),
        pak_path,
        pak,
        pipeline,
    };
    let path = options.out.join("build_report.txt");
    std::fs::write(&path, report.summary()).map_err(|e| BuildError::io(&path, &e))?;
    Ok(report)
}
