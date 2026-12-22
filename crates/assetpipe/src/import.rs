//! Import de fichiers sources : PSD (Photoshop), FBX (via Blender), Aseprite.
//!
//! - **PSD** → PNG : image aplatie, ou un PNG par calque visible (`layers = true`).
//! - **FBX** → `.glb` : conversion par Blender (`blender` dans le PATH, variable
//!   `SE_BLENDER`, ou module Python `bpy`), le seul convertisseur FBX fiable et gratuit.
//! - **Aseprite** → `.sesprite` + spritesheet `.png` + `.seanim` (via `se_pixel`).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::PipeError;

/// Fichier produit par un import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportedFile {
    /// Chemin relatif au dossier des assets.
    pub path: String,
    /// Contenu.
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

/// Type de fichier source reconnu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Photoshop.
    Psd,
    /// Autodesk FBX.
    Fbx,
    /// Aseprite.
    Aseprite,
}

impl SourceKind {
    /// Type d'après l'extension.
    ///
    /// # Errors
    /// Extension inconnue (avec les extensions acceptées).
    pub fn from_path(path: &str) -> Result<Self, PipeError> {
        let ext = Path::new(path)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "psd" => Ok(Self::Psd),
            "fbx" => Ok(Self::Fbx),
            "ase" | "aseprite" => Ok(Self::Aseprite),
            other => Err(PipeError::Invalid {
                what: path.to_owned(),
                reason: format!(
                    "extension « .{other} » non importable ; extensions acceptées : .psd, .fbx, .ase, .aseprite"
                ),
            }),
        }
    }
}

fn stem_of(rel: &str) -> &str {
    rel.rsplit_once('.').map_or(rel, |(s, _)| s)
}

fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() { "calque".to_owned() } else { s }
}

/// Importe un PSD : `<nom>.png` (image aplatie) ou, avec `layers`, `<nom>_<calque>.png` pour
/// chaque calque visible.
///
/// # Errors
/// Fichier PSD illisible ou non pris en charge (profondeur 16/32 bits, CMJN…).
pub fn import_psd(bytes: &[u8], rel: &str, layers: bool) -> Result<Vec<ImportedFile>, PipeError> {
    let bad = |reason: String| PipeError::Invalid {
        what: rel.to_owned(),
        reason,
    };
    let psd = psd::Psd::from_bytes(bytes).map_err(|e| bad(format!("PSD illisible : {e}")))?;
    let (w, h) = (psd.width(), psd.height());
    let stem = stem_of(rel);
    if !layers {
        let png = crate::encode_png(w, h, &psd.rgba())?;
        return Ok(vec![ImportedFile {
            path: format!("{stem}.png"),
            bytes: png,
        }]);
    }
    let mut out = Vec::new();
    for layer in psd.layers().iter().filter(|l| l.visible()) {
        let rgba = layer.rgba();
        if rgba.len() != w as usize * h as usize * 4 {
            return Err(bad(format!(
                "calque « {} » de taille inattendue",
                layer.name()
            )));
        }
        let mut name = format!("{stem}_{}.png", sanitize(layer.name()));
        let mut n = 2;
        while out.iter().any(|f: &ImportedFile| f.path == name) {
            name = format!("{stem}_{}_{n}.png", sanitize(layer.name()));
            n += 1;
        }
        out.push(ImportedFile {
            path: name,
            bytes: crate::encode_png(w, h, &rgba)?,
        });
    }
    if out.is_empty() {
        return Err(bad(
            "aucun calque visible (importer sans « layers » pour l'image aplatie)".to_owned(),
        ));
    }
    Ok(out)
}

/// Importe un fichier Aseprite : `.sesprite` éditable + spritesheet `.png` + `.seanim`.
///
/// # Errors
/// Fichier Aseprite illisible ou spritesheet trop large.
pub fn import_aseprite_files(bytes: &[u8], rel: &str) -> Result<Vec<ImportedFile>, PipeError> {
    let bad = |reason: String| PipeError::Invalid {
        what: rel.to_owned(),
        reason,
    };
    let doc = se_pixel::import_aseprite(bytes, rel).map_err(|e| bad(e.to_string()))?;
    let stem = stem_of(rel);
    let sprite = format!("{stem}.{}", se_pixel::SPRITE_EXTENSION);
    let (png, anim) = se_pixel::derived_paths(&sprite);
    let export = se_pixel::export_sheet(&doc, &png).map_err(|e| bad(e.to_string()))?;
    Ok(vec![
        ImportedFile {
            path: sprite,
            bytes: doc.to_json().into_bytes(),
        },
        ImportedFile {
            path: png,
            bytes: export.sheet.to_png().map_err(|e| bad(e.to_string()))?,
        },
        ImportedFile {
            path: anim,
            bytes: export.anim.to_json().into_bytes(),
        },
    ])
}

/// Script Python exécuté par Blender : FBX → GLB.
fn blender_script(src: &Path, dst: &Path) -> String {
    let esc = |p: &Path| {
        p.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('\'', "\\'")
    };
    format!(
        "import bpy\n\
         bpy.ops.wm.read_factory_settings(use_empty=True)\n\
         bpy.ops.import_scene.fbx(filepath='{}')\n\
         bpy.ops.export_scene.gltf(filepath='{}', export_format='GLB')\n",
        esc(src),
        esc(dst)
    )
}

/// Façon de lancer Blender trouvée sur la machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlenderRunner {
    /// Exécutable Blender.
    Executable(PathBuf),
    /// Python avec le module `bpy`.
    PythonModule(PathBuf),
}

/// Cherche Blender : `SE_BLENDER`, `blender` dans le PATH, puis `python3 -c "import bpy"`.
#[must_use]
pub fn find_blender() -> Option<BlenderRunner> {
    if let Some(path) = std::env::var_os("SE_BLENDER") {
        return Some(BlenderRunner::Executable(PathBuf::from(path)));
    }
    let works = |cmd: &str, args: &[&str]| {
        Command::new(cmd)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if works("blender", &["--version"]) {
        return Some(BlenderRunner::Executable(PathBuf::from("blender")));
    }
    for py in ["python3", "python"] {
        if works(py, &["-c", "import bpy"]) {
            return Some(BlenderRunner::PythonModule(PathBuf::from(py)));
        }
    }
    None
}

/// Convertit un FBX en `.glb` avec Blender. `dst` est écrit.
///
/// # Errors
/// Blender introuvable, ou conversion échouée (sortie de Blender incluse).
pub fn convert_fbx(src: &Path, dst: &Path) -> Result<(), PipeError> {
    let runner = find_blender().ok_or_else(|| PipeError::ToolMissing {
        tool: "Blender".to_owned(),
        hint: "installer Blender (blender.org) et l'ajouter au PATH, ou définir SE_BLENDER=chemin/vers/blender, ou « pip install bpy »".to_owned(),
    })?;
    let script = blender_script(src, dst);
    let output = match &runner {
        BlenderRunner::Executable(exe) => Command::new(exe)
            .args([
                "--background",
                "--factory-startup",
                "--python-expr",
                &script,
            ])
            .output(),
        BlenderRunner::PythonModule(py) => Command::new(py).args(["-c", &script]).output(),
    }
    .map_err(|e| PipeError::ToolMissing {
        tool: format!("Blender ({runner:?})"),
        hint: e.to_string(),
    })?;
    if !output.status.success() || !dst.is_file() {
        let log = String::from_utf8_lossy(&output.stderr);
        let tail: String = log
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(PipeError::Invalid {
            what: src.display().to_string(),
            reason: format!("conversion FBX → GLB échouée :\n{tail}"),
        });
    }
    Ok(())
}

/// Importe `rel` (relatif à `assets`) et renvoie les fichiers à écrire (relatifs à `assets`).
/// Pour un FBX, le `.glb` est écrit par Blender dans un dossier temporaire puis relu.
///
/// # Errors
/// Voir [`import_psd`], [`import_aseprite_files`], [`convert_fbx`].
pub fn import_file(
    assets: &Path,
    rel: &str,
    psd_layers: bool,
) -> Result<Vec<ImportedFile>, PipeError> {
    let path = assets.join(rel);
    let kind = SourceKind::from_path(rel)?;
    if !path.is_file() {
        return Err(PipeError::Missing {
            what: "fichier à importer".to_owned(),
            path: rel.to_owned(),
            hint: format!("dossier des assets : {}", assets.display()),
        });
    }
    match kind {
        SourceKind::Psd => {
            let bytes = std::fs::read(&path).map_err(|e| PipeError::io(&path, &e))?;
            import_psd(&bytes, rel, psd_layers)
        }
        SourceKind::Aseprite => {
            let bytes = std::fs::read(&path).map_err(|e| PipeError::io(&path, &e))?;
            import_aseprite_files(&bytes, rel)
        }
        SourceKind::Fbx => {
            let tmp = std::env::temp_dir().join(format!("se_fbx_{}.glb", std::process::id()));
            convert_fbx(&path, &tmp)?;
            let bytes = std::fs::read(&tmp).map_err(|e| PipeError::io(&tmp, &e))?;
            let _ = std::fs::remove_file(&tmp);
            Ok(vec![ImportedFile {
                path: format!("{}.glb", stem_of(rel)),
                bytes,
            }])
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// PSD minimal 2×2 RVB 8 bits sans calque, image fusionnée brute.
    pub(crate) fn tiny_psd() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"8BPS");
        b.extend_from_slice(&1_u16.to_be_bytes());
        b.extend_from_slice(&[0; 6]);
        b.extend_from_slice(&3_u16.to_be_bytes()); // canaux
        b.extend_from_slice(&2_u32.to_be_bytes()); // hauteur
        b.extend_from_slice(&2_u32.to_be_bytes()); // largeur
        b.extend_from_slice(&8_u16.to_be_bytes());
        b.extend_from_slice(&3_u16.to_be_bytes()); // RVB
        b.extend_from_slice(&0_u32.to_be_bytes()); // mode couleur
        b.extend_from_slice(&0_u32.to_be_bytes()); // ressources
        b.extend_from_slice(&0_u32.to_be_bytes()); // calques
        b.extend_from_slice(&0_u16.to_be_bytes()); // brut
        b.extend_from_slice(&[255, 0, 0, 255]); // R
        b.extend_from_slice(&[0, 255, 0, 255]); // V
        b.extend_from_slice(&[0, 0, 255, 255]); // B
        b
    }

    #[test]
    fn psd_flatten_to_png() {
        let files = import_psd(&tiny_psd(), "ui/logo.psd", false).unwrap();
        assert_eq!(files[0].path, "ui/logo.png");
        let img = image::load_from_memory(&files[0].bytes)
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (2, 2));
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 1).0, [255, 255, 255, 255]);
    }

    #[test]
    fn unknown_source_is_readable() {
        let e = SourceKind::from_path("a.tga").unwrap_err().to_string();
        assert!(e.contains(".psd") && e.contains(".fbx"), "{e}");
    }
}
