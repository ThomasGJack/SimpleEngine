//! Empaquetage d'une version : archive portable + installeur autonome.
//!
//! `simpleengine-setup --pack dist/SimpleEngine --version 0.1.0` produit :
//! - `SimpleEngine-0.1.0-<cible>.zip` : la charge utile (version portable, mises à jour du hub) ;
//! - `SimpleEngine-Setup-0.1.0-<cible>.exe` : ce binaire + la charge utile + le pied.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::{Result, SetupError};
use crate::install::sha256_reader;
use crate::payload::{
    Component, FILES_PREFIX, FOOTER_MAGIC, FileEntry, MANIFEST_NAME, MANIFEST_VERSION,
    PayloadManifest, program_len,
};

/// Paramètres de l'empaquetage.
#[derive(Debug, Clone)]
pub struct PackRequest {
    /// Dossier de distribution (contient `bin/`, `assets/`…).
    pub dist: PathBuf,
    pub version: String,
    pub target: String,
    /// Dossier de sortie.
    pub out_dir: PathBuf,
    /// Binaire d'installeur à utiliser comme base (en général l'exécutable courant).
    pub setup_exe: PathBuf,
}

/// Fichiers produits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOutput {
    pub zip: PathBuf,
    pub setup: PathBuf,
    pub manifest: PayloadManifest,
}

/// Les composants de SimpleEngine, dans l'ordre d'installation.
pub fn standard_components() -> Vec<Component> {
    let c = |id: &str, name: &str, required: bool, default: bool| Component {
        id: id.into(),
        name: name.into(),
        required,
        default,
    };
    vec![
        c("editor", "Éditeur", true, true),
        c("client", "Runtime client", true, true),
        c("server", "Serveur headless", false, true),
        c("examples", "Exemples", false, true),
        c("blender", "Outils Blender", false, false),
    ]
}

/// Range un fichier de la distribution dans un composant.
pub fn component_for(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    if path.starts_with("examples/") {
        "examples"
    } else if path.starts_with("tools/blender/") {
        "blender"
    } else if path.starts_with("bin/") && name.starts_with("server") {
        "server"
    } else if path.starts_with("bin/") && name.starts_with("client") {
        "client"
    } else {
        "editor"
    }
}

/// Liste récursive des fichiers d'un dossier (chemins relatifs `/`, triés).
pub fn list_files(dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let rd = std::fs::read_dir(&d).map_err(|e| SetupError::io(&d, e))?;
        for entry in rd {
            let entry = entry.map_err(|e| SetupError::io(&d, e))?;
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(dir) {
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(rel);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Construit le manifeste d'un dossier de distribution.
pub fn build_manifest(dist: &Path, version: &str, target: &str) -> Result<PayloadManifest> {
    let exe = if target.starts_with("windows") {
        "bin/editor.exe"
    } else {
        "bin/editor"
    };
    let mut files = Vec::new();
    for rel in list_files(dist)? {
        crate::payload::check_relative(&rel)?;
        let path = dist.join(&rel);
        let f = std::fs::File::open(&path).map_err(|e| SetupError::io(&path, e))?;
        let size = f.metadata().map_err(|e| SetupError::io(&path, e))?.len();
        let sha256 = sha256_reader(f).map_err(|e| SetupError::io(&path, e))?;
        files.push(FileEntry {
            component: component_for(&rel).into(),
            path: rel,
            sha256,
            size,
        });
    }
    if !files.iter().any(|f| f.path == exe) {
        return Err(SetupError::BadPayload(format!(
            "{exe} absent de {} : lance d'abord le build de distribution \
             (scripts/package-installer.ps1 ou .sh)",
            dist.display()
        )));
    }
    let components: Vec<Component> = standard_components()
        .into_iter()
        .filter(|c| c.required || files.iter().any(|f| f.component == c.id))
        .collect();
    Ok(PayloadManifest {
        version: MANIFEST_VERSION,
        product: crate::PRODUCT.into(),
        engine_version: version.into(),
        target: target.into(),
        components,
        files,
        main_exe: exe.into(),
    })
}

/// Programme Linux (`bin/editor`, `bin/runtime/client`) ou script `.sh`.
fn is_program(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".sh") || (path.starts_with("bin/") && !name.contains('.'))
}

/// Écrit l'archive de charge utile.
pub fn write_payload_zip(dist: &Path, manifest: &PayloadManifest, out: &Path) -> Result<()> {
    let file = std::fs::File::create(out).map_err(|e| SetupError::io(out, e))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let zerr = |e| SetupError::Zip {
        context: out.display().to_string(),
        source: e,
    };
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    zip.start_file(MANIFEST_NAME, opts).map_err(zerr)?;
    let text = serde_json::to_vec_pretty(manifest).map_err(|e| SetupError::Json {
        context: MANIFEST_NAME.into(),
        source: e,
    })?;
    zip.write_all(&text).map_err(|e| SetupError::io(out, e))?;
    let mut buf = vec![0u8; 256 * 1024];
    for f in &manifest.files {
        // Dézippée à la main, la version Linux doit se lancer sans `chmod`.
        let mode = if is_program(&f.path) { 0o755 } else { 0o644 };
        let opts = opts.unix_permissions(mode);
        zip.start_file(format!("{FILES_PREFIX}{}", f.path), opts)
            .map_err(zerr)?;
        let src = dist.join(&f.path);
        let mut r = std::fs::File::open(&src).map_err(|e| SetupError::io(&src, e))?;
        loop {
            let n = r.read(&mut buf).map_err(|e| SetupError::io(&src, e))?;
            if n == 0 {
                break;
            }
            zip.write_all(&buf[..n])
                .map_err(|e| SetupError::io(out, e))?;
        }
    }
    zip.finish().map_err(zerr)?;
    Ok(())
}

/// Colle une charge utile au bout du programme `setup_exe` (sans son éventuelle
/// ancienne charge utile) et écrit le résultat dans `out`.
pub fn write_setup(setup_exe: &Path, payload_zip: &Path, out: &Path) -> Result<()> {
    let prog_len = program_len(setup_exe)?;
    let mut dst = std::fs::File::create(out).map_err(|e| SetupError::io(out, e))?;
    let src = std::fs::File::open(setup_exe).map_err(|e| SetupError::io(setup_exe, e))?;
    std::io::copy(&mut src.take(prog_len), &mut dst).map_err(|e| SetupError::io(out, e))?;
    let mut zip = std::fs::File::open(payload_zip).map_err(|e| SetupError::io(payload_zip, e))?;
    let len = std::io::copy(&mut zip, &mut dst).map_err(|e| SetupError::io(out, e))?;
    dst.write_all(FOOTER_MAGIC)
        .and_then(|_| dst.write_all(&prog_len.to_le_bytes()))
        .and_then(|_| dst.write_all(&len.to_le_bytes()))
        .and_then(|_| dst.flush())
        .map_err(|e| SetupError::io(out, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

/// Copie seulement la partie programme d'un exécutable (le hub, sans charge utile).
pub fn copy_program(setup_exe: &Path, out: &Path) -> Result<()> {
    let prog_len = program_len(setup_exe)?;
    let tmp = out.with_extension("new");
    {
        let src = std::fs::File::open(setup_exe).map_err(|e| SetupError::io(setup_exe, e))?;
        let mut dst = std::fs::File::create(&tmp).map_err(|e| SetupError::io(&tmp, e))?;
        std::io::copy(&mut src.take(prog_len), &mut dst).map_err(|e| SetupError::io(&tmp, e))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    if same_file(setup_exe, out) {
        // On tourne déjà depuis le hub installé : rien à remplacer.
        let _ = std::fs::remove_file(&tmp);
        return Ok(());
    }
    se_starter::replace_program(&tmp, out).map_err(|e| SetupError::io(out, e))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Empaquette une version complète.
pub fn pack(req: &PackRequest) -> Result<PackOutput> {
    std::fs::create_dir_all(&req.out_dir).map_err(|e| SetupError::io(&req.out_dir, e))?;
    let manifest = build_manifest(&req.dist, &req.version, &req.target)?;
    let zip = req.out_dir.join(format!(
        "{}-{}-{}.zip",
        crate::PRODUCT,
        req.version,
        req.target
    ));
    write_payload_zip(&req.dist, &manifest, &zip)?;
    let ext = if req.target.starts_with("windows") {
        ".exe"
    } else {
        ""
    };
    let setup = req.out_dir.join(format!(
        "{}-Setup-{}-{}{ext}",
        crate::PRODUCT,
        req.version,
        req.target
    ));
    write_setup(&req.setup_exe, &zip, &setup)?;
    Ok(PackOutput {
        zip,
        setup,
        manifest,
    })
}

#[cfg(test)]
mod tests {
    use super::is_program;

    #[test]
    fn linux_programs_are_executable_once_unzipped() {
        for path in [
            "bin/editor",
            "bin/server",
            "bin/runtime/client",
            "tools/lancer.sh",
        ] {
            assert!(is_program(path), "{path}");
        }
        for path in ["bin/editor.exe", "LICENSE", "assets/scenes/ville.sescene"] {
            assert!(!is_program(path), "{path}");
        }
    }
}
