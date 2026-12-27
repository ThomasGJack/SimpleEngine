//! Archive et page web d'un jeu. La même page sert au service et au dossier à héberger soi-même.

use std::path::Path;

use se_build::{Program, ProjectFile, licences_text};
use serde::Serialize;
use serde_json::json;

use crate::engine::{Engine, PAGE_FILES, RUN_FILES};
use crate::sheet::image_kind;
use crate::{PageSheet, PublishError};

/// Un point transparent : une page sans image n'affiche pas d'image cassée.
const NO_IMAGE: &str =
    "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/// Archive du jeu dans la page.
pub(crate) const PAK_FILE: &str = "data.sepak";

/// Archive d'un jeu, prête à partir.
#[derive(Debug, Clone)]
pub struct Package {
    /// Projet archivé.
    pub project: ProjectFile,
    /// Fichiers du jeu.
    pub files: Vec<String>,
    /// Taille de l'archive (octets).
    pub bytes: u64,
    /// Le jeu a une scène en 3D : sa page demande WebGPU.
    pub three_d: bool,
    /// Licences du jeu et du moteur.
    pub licences: String,
}

/// Écrit l'archive du projet dans `out` : les fichiers dont le jeu se sert, et rien d'autre.
///
/// # Errors
/// Projet invalide, fichier illisible, disque plein.
pub fn pack(project: &Path, workspace: &Path, out: &Path) -> Result<Package, PublishError> {
    let (file, pak) = se_build::pack_for_page(project, workspace, out)?;
    let assets = crate::sheet::assets_of(project, &file);
    let three_d = pak
        .files
        .iter()
        .filter(|f| f.ends_with(".sescene") || f.ends_with(".seprefab"))
        .filter_map(|f| std::fs::read_to_string(assets.join(f)).ok())
        .any(|text| text.contains("\"Camera3d\"") || text.contains("\"Model3d\""));
    Ok(Package {
        licences: licences_text(project.parent().unwrap_or(Path::new(".")), Program::Page)?,
        project: file,
        files: pak.files,
        bytes: pak.pak_bytes,
        three_d,
    })
}

/// Fichier téléchargé avant de jouer (`jeu.json`).
#[derive(Debug, Serialize)]
struct Part {
    role: &'static str,
    url: String,
    bytes: u64,
    gzip: bool,
    /// Taille une fois décompressé : le service peut envoyer une version plus légère, dont la page
    /// ne voit passer que le contenu.
    unpacked: u64,
}

/// Taille du contenu d'un fichier gzip : ses quatre derniers octets.
fn unpacked(path: &Path) -> std::io::Result<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let mut size = [0; 4];
    if file.metadata()?.len() < 4 {
        return Ok(0);
    }
    file.seek(SeekFrom::End(-4))?;
    file.read_exact(&mut size)?;
    Ok(u32::from_le_bytes(size).into())
}

/// Ce qui distingue une page d'une autre.
pub(crate) struct Page<'a> {
    pub engine: &'a Engine,
    pub sheet: &'a PageSheet,
    /// Identifiant du jeu : ses parties y sont rangées, d'une version à l'autre.
    pub game: &'a str,
    /// Version montrée au joueur.
    pub version: &'a str,
    pub pak_bytes: u64,
    pub three_d: bool,
    /// Extension de l'image, s'il y en a une.
    pub image: Option<&'a str>,
    /// Dossier du moteur, vu de la page.
    pub engine_url: &'a str,
    /// Adresse complète de la page, si elle est connue.
    pub address: Option<&'a str>,
    /// Adresse du signalement et de la version à télécharger, vues de la page.
    pub report: Option<&'a str>,
    pub download: Option<&'a str>,
}

/// Texte d'auteur dans une page : rien n'y est du HTML.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Seul script en ligne que la page accepte.
fn script_hash(script: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    let hash = sha2::Sha256::digest(script.as_bytes());
    let text = base64::engine::general_purpose::STANDARD.encode(hash);
    format!("'sha256-{text}'")
}

/// Remplit les `{{NOMS}}` de `template` en une seule passe : un texte d'auteur qui en contient
/// n'est pas rempli à son tour.
fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len() * 2);
    let mut rest = template;
    while let Some((before, after)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((name, next)) = after.split_once("}}") else {
            out.push_str("{{");
            rest = after;
            continue;
        };
        if let Some((_, value)) = values.iter().find(|(n, _)| *n == name) {
            out.push_str(value);
        }
        rest = next;
    }
    out + rest
}

impl Page<'_> {
    pub(crate) fn index(&self) -> Result<String, PublishError> {
        let sheet = self.sheet;
        let first_line = sheet.description.lines().next().unwrap_or_default();
        let image = self
            .image
            .map_or(NO_IMAGE.to_owned(), |e| format!("image.{e}"));
        let keys = if sheet.keys.is_empty() {
            String::new()
        } else {
            let lines = sheet.keys.iter().map(|k| {
                let (keys, action) = (escape(&k.keys), escape(&k.action));
                format!("<dt><kbd>{keys}</kbd></dt><dd>{action}</dd>")
            });
            format!("<h2>Commandes</h2><dl>{}</dl>", lines.collect::<String>())
        };
        let mut html = fill(
            &self.engine.text("index.html")?,
            &[
                ("LANG", "fr".to_owned()),
                ("FRAME_HASH", script_hash(&self.script()?)),
                ("TITLE", escape(&sheet.title)),
                ("DESCRIPTION", escape(first_line)),
                ("DESCRIPTION_HTML", escape(&sheet.description)),
                ("AGE", format!("{}+", sheet.age)),
                ("VERSION", escape(self.version)),
                ("KEYS", keys),
                (
                    "IMAGE",
                    if self.image.is_some() {
                        format!("./{image}")
                    } else {
                        image.clone()
                    },
                ),
                (
                    "IMAGE_URL",
                    (self.address.filter(|_| self.image.is_some()))
                        .map_or(String::new(), |a| format!("{}{image}", escape(a))),
                ),
                (
                    "ROBOTS",
                    if sheet.visibility == crate::Visibility::Public {
                        "index"
                    } else {
                        "noindex"
                    }
                    .to_owned(),
                ),
            ],
        );
        // Sans adresse connue, une image de partage relative ne servirait à personne.
        html = html.replace("  <meta property=\"og:image\" content=\"\">\n", "");
        Ok(html)
    }

    /// Cadre isolé du jeu : page et script en un seul texte.
    pub(crate) fn frame(&self) -> Result<String, PublishError> {
        Ok(fill(
            &self.engine.text("cadre.html")?,
            &[("SCRIPT", self.script()?)],
        ))
    }

    /// Script du cadre. Un navigateur lit les fins de ligne de Windows comme des « \n » : son
    /// empreinte se calcule sur le même texte.
    fn script(&self) -> Result<String, PublishError> {
        Ok(self.engine.text("cadre.js")?.replace("\r\n", "\n"))
    }

    pub(crate) fn info(&self) -> Result<String, PublishError> {
        let mut files = Vec::new();
        for (name, role) in RUN_FILES {
            let path = self.engine.dir().join(name);
            let bytes = std::fs::metadata(&path)
                .map_err(|e| PublishError::file(&path, e))?
                .len();
            let gzip = name.ends_with(".gz");
            let unpacked = if gzip {
                unpacked(&path).map_err(|e| PublishError::file(&path, e))?
            } else {
                bytes
            };
            files.push(Part {
                role,
                url: format!("{}{name}", self.engine_url),
                bytes,
                gzip,
                unpacked,
            });
        }
        files.push(Part {
            role: "pak",
            url: format!("./{PAK_FILE}"),
            bytes: self.pak_bytes,
            gzip: false,
            unpacked: self.pak_bytes,
        });
        Ok(json!({
            "version": 1,
            "id": self.game,
            "frame": "./cadre.html",
            "files": files,
            "webgpu": self.three_d,
            "qr": self.address.is_some(),
            "report": self.report,
            "download": self.download,
        })
        .to_string())
    }
}

/// Bilan d'un export.
#[derive(Debug, Clone, Serialize)]
pub struct ExportReport {
    /// Fichiers écrits.
    pub files: Vec<String>,
    /// Ce qu'un joueur télécharge avant de jouer (octets).
    pub download_bytes: u64,
}

/// Écrit dans `out` le dossier complet d'un jeu, à déposer chez n'importe quel hébergeur : il ne
/// dépend d'aucun service. `address` : son adresse future, pour l'image de partage et le code à
/// photographier.
///
/// # Errors
/// Projet, fiche ou image refusés ; dossier impossible à écrire.
pub fn export(
    project: &Path,
    sheet: &PageSheet,
    engine: &Engine,
    workspace: &Path,
    (out, address): (&Path, Option<&str>),
) -> Result<ExportReport, PublishError> {
    sheet.validate()?;
    let used = std::fs::read_dir(out).is_ok_and(|mut d| d.next().is_some());
    if used && !out.join("jeu.json").is_file() {
        return Err(PublishError::file(
            out,
            "ce dossier contient autre chose qu'un jeu exporté ; choisir un dossier vide",
        ));
    }
    let engine_dir = out.join("moteur");
    std::fs::create_dir_all(&engine_dir).map_err(|e| PublishError::file(&engine_dir, e))?;
    let package = pack(project, workspace, &out.join(PAK_FILE))?;
    let image = sheet.read_image(project)?;
    let kind = image.as_deref().and_then(|data| image_kind(data).ok());
    let address = address.map(|a| format!("{}/", a.trim_end_matches('/')));
    let game = game_id(sheet, &package.project);
    let page = Page {
        engine,
        sheet,
        game: &game,
        version: &package.project.game_version,
        pak_bytes: package.bytes,
        three_d: package.three_d,
        image: kind,
        engine_url: "./moteur/",
        address: address.as_deref(),
        report: None,
        download: None,
    };
    let mut files = vec![
        ("index.html".to_owned(), page.index()?.into_bytes()),
        ("cadre.html".to_owned(), page.frame()?.into_bytes()),
        ("jeu.json".to_owned(), page.info()?.into_bytes()),
        (
            se_build::LICENCES_FILE.to_owned(),
            package.licences.clone().into_bytes(),
        ),
    ];
    for name in PAGE_FILES {
        files.push((name.to_owned(), engine.text(name)?.into_bytes()));
    }
    if let (Some(data), Some(kind)) = (image, kind) {
        files.push((format!("image.{kind}"), data));
    }
    if let Some(address) = &address {
        files.push(("qr.svg".to_owned(), qr_svg(address).into_bytes()));
    }
    for (name, data) in &files {
        let path = out.join(name);
        std::fs::write(&path, data).map_err(|e| PublishError::file(&path, e))?;
    }
    let mut names: Vec<String> = files.into_iter().map(|(name, _)| name).collect();
    names.push(PAK_FILE.to_owned());
    let mut download_bytes = package.bytes;
    for name in Engine::served() {
        let to = engine_dir.join(name);
        download_bytes +=
            std::fs::copy(engine.dir().join(name), &to).map_err(|e| PublishError::file(&to, e))?;
        names.push(format!("moteur/{name}"));
    }
    names.sort();
    Ok(ExportReport {
        files: names,
        download_bytes,
    })
}

/// Nom sous lequel le navigateur range les parties du jeu.
fn game_id(sheet: &PageSheet, project: &ProjectFile) -> String {
    sheet.published.as_ref().map_or_else(
        || project.executable_name().to_lowercase(),
        |place| place.game.clone(),
    )
}

/// Cases noires du code à photographier qui ouvre `address`, ligne par ligne ; vide si l'adresse
/// est trop longue.
#[must_use]
pub fn qr_cells(address: &str) -> Vec<Vec<bool>> {
    let Ok(code) = qrcodegen::QrCode::encode_text(address, qrcodegen::QrCodeEcc::Medium) else {
        return Vec::new();
    };
    let side = 0..code.size();
    side.clone()
        .map(|y| side.clone().map(|x| code.get_module(x, y)).collect())
        .collect()
}

/// Le même code en SVG, avec sa marge blanche.
#[must_use]
pub fn qr_svg(address: &str) -> String {
    use std::fmt::Write as _;
    let cells = qr_cells(address);
    if cells.is_empty() {
        return String::new();
    }
    let side = cells.len() + 8;
    let mut path = String::new();
    for (y, line) in cells.iter().enumerate() {
        for x in (0..line.len()).filter(|x| line[*x]) {
            let _ = write!(path, "M{},{}h1v1h-1z", x + 4, y + 4);
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" \
         shape-rendering=\"crispEdges\"><path fill=\"#fff\" d=\"M0 0h{side}v{side}H0z\"/>\
         <path d=\"{path}\"/></svg>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_author_text_is_never_html_nor_a_template() {
        let text = escape("<script>alert('x')</script> {{VERSION}}");
        let page = fill(
            "<h1>{{TITLE}}</h1>{{VERSION}}",
            &[("TITLE", text), ("VERSION", "2".into())],
        );
        assert_eq!(
            page,
            "<h1>&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; {{VERSION}}</h1>2"
        );
        assert_eq!(fill("a {{b", &[]), "a {{b");
    }

    #[test]
    fn a_code_holds_the_address() {
        let svg = qr_svg("https://exemple.fr/j/mon-jeu-abc123/");
        assert!(svg.starts_with("<svg") && svg.contains("M4,4h1v1h-1z"));
        assert!(qr_svg(&"x".repeat(9000)).is_empty());
    }
}
