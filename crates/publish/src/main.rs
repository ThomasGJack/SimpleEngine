//! Service de publication en ligne de commande (chez soi, ou en ligne derrière HTTPS).
//!
//! ```text
//! se_publish --root publication --moteur target/moteur-navigateur --programme target/release/client
//! se_publish --root publication --moderation
//! se_publish --exporter mon-jeu/mon-jeu.seproj --vers dossier --moteur target/moteur-navigateur
//! se_publish --root publication --bind 127.0.0.1:7960 --adresse https://jeux.exemple.fr
//! ```

use std::net::SocketAddr;
use std::path::PathBuf;

use se_publish::server::{PublishServer, install, new_moderator};
use se_publish::{Engine, PageSheet, export};

fn main() -> Result<(), String> {
    let mut root = PathBuf::from("publication");
    let mut bind = "127.0.0.1:7960".to_owned();
    let (mut address, mut engine, mut program, mut moderation) = (None, None, None, false);
    let (mut project, mut out) = (None, PathBuf::from("jeu-web"));
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} attend une valeur"));
        match arg.as_str() {
            "--root" => root = value()?.into(),
            "--bind" => bind = value()?,
            "--adresse" => address = Some(value()?),
            "--moteur" => engine = Some(PathBuf::from(value()?)),
            "--programme" => program = Some(PathBuf::from(value()?)),
            "--exporter" => project = Some(PathBuf::from(value()?)),
            "--vers" => out = value()?.into(),
            "--moderation" => moderation = true,
            other => {
                return Err(format!(
                    "option « {other} » inconnue ; options : --root, --bind, --adresse, --moteur, \
                     --programme, --moderation, --exporter, --vers"
                ));
            }
        }
    }
    let text = |e: se_publish::PublishError| e.to_string();
    if let Some(project) = project {
        let root = se_build::default_workspace();
        let engine = engine.map_or_else(|| Engine::find(&root), |dir| Engine::open(&dir));
        let sheet = PageSheet::open(&project).map_err(text)?;
        let to = (out.as_path(), address.as_deref());
        let report = export(&project, &sheet, &engine.map_err(text)?, &root, to).map_err(text)?;
        println!(
            "{} : {} fichiers, {} à télécharger avant de jouer. Déposer ce dossier chez \
             n'importe quel hébergeur de pages.",
            out.display(),
            report.files.len(),
            se_publish::size_text(report.download_bytes)
        );
        return Ok(());
    }
    if let Some(dir) = engine {
        let engine = Engine::open(&dir).map_err(text)?;
        install(&root, &engine, program.as_deref()).map_err(text)?;
        println!("moteur {} installé dans {}", engine.id(), root.display());
        return Ok(());
    }
    if moderation {
        let key = new_moderator(&root).map_err(text)?;
        println!("clé de modération, montrée une seule fois :\n{key}");
        return Ok(());
    }
    let bind: SocketAddr = bind
        .parse()
        .map_err(|e| format!("--bind « {bind} » : {e}"))?;
    let server = PublishServer::start(&root, bind, address.as_deref()).map_err(text)?;
    println!(
        "service de publication sur {} (données : {})",
        server.url(),
        root.display()
    );
    loop {
        std::thread::park();
    }
}
