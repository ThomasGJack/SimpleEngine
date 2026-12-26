//! `se_team` : serveur d'équipe SimpleEngine (Linux ; Windows et macOS pour essayer).

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use se_team::{CONFIG_FILE, INVITATION_SECONDS, Team, TeamConfig, TeamError, TeamServer};

const HELP: &str = "\
se_team : serveur d'équipe SimpleEngine

  se_team [--donnees DOSSIER] COMMANDE

  servir                    démarre le serveur (fait par le service système)
  code                      code pour créer le premier administrateur
  reinitialiser NOM         lien pour choisir un nouveau mot de passe
     --sans-telephone       retire aussi la double authentification
  sauvegarder               crée une sauvegarde maintenant
  sauvegardes               liste les sauvegardes
  restaurer FICHIER         remet le serveur dans l'état d'une sauvegarde 
  version

reinitialiser, sauvegarder et restaurer demandent un serveur arrêté ; la commande `se_team`
posée par l'installeur s'en occupe.

Dossier des données : --donnees, sinon SE_TEAM_DONNEES, sinon /var/lib/simpleengine-equipe.";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erreur : {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), TeamError> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut root = PathBuf::from(
        std::env::var("SE_TEAM_DONNEES")
            .unwrap_or_else(|_| "/var/lib/simpleengine-equipe".to_owned()),
    );
    if let Some(at) = args.iter().position(|a| a == "--donnees") {
        if at + 1 >= args.len() {
            return Err(TeamError::Invalid(
                "--donnees : dossier manquant".to_owned(),
            ));
        }
        args.remove(at);
        root = PathBuf::from(args.remove(at));
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = || TeamConfig::load(&root.join(CONFIG_FILE));
    match args.as_slice() {
        ["servir"] => serve(&root, config()?),
        ["code"] => {
            let code = Team::peek(&root)?.new_setup_code()?;
            println!("Panneau : {}", config()?.url());
            println!("Code d'installation (30 minutes) : {code}");
            println!("Lien direct : {}/#installation={code}", config()?.url());
            Ok(())
        }
        ["reinitialiser", name, rest @ ..] if rest.is_empty() || *rest == ["--sans-telephone"] => {
            let code = Team::open(&root)?.reset(name, !rest.is_empty())?;
            println!(
                "Lien pour {name}, valable {} heures :",
                INVITATION_SECONDS / 3600
            );
            let config = config()?;
            println!(
                "  {}/#invitation={code}&empreinte={}",
                config.url(),
                se_team::fingerprint(&root, &config.address)?
            );
            Ok(())
        }
        ["sauvegarder"] => {
            let b = Team::open(&root)?.backup_now("manuelle")?;
            println!("{} ({} octets)", b.name, b.bytes);
            Ok(())
        }
        ["sauvegardes"] => {
            for b in Team::peek(&root)?.list_backups() {
                println!(
                    "{}  {} projets, {} comptes",
                    b.name,
                    b.projects.len(),
                    b.accounts
                );
            }
            Ok(())
        }
        ["restaurer", file] => {
            let b = Team::open(&root)?.restore_archive(&PathBuf::from(file))?;
            println!(
                "équipe « {} » restaurée : {} comptes, {} projets",
                b.team,
                b.accounts,
                b.projects.len()
            );
            Ok(())
        }
        // Lancé par systemd pour chaque serveur de test, sans accès aux données.
        ["essai"] => {
            se_team::serve_trial();
            Ok(())
        }
        ["version" | "--version"] => {
            println!("se_team {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["aide" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(TeamError::Invalid(format!(
            "commande « {} » inconnue\n\n{HELP}",
            other.join(" ")
        ))),
    }
}

fn serve(root: &std::path::Path, config: TeamConfig) -> Result<(), TeamError> {
    let url = config.url();
    let server = TeamServer::start(Arc::new(Team::open(root)?), config)?;
    println!(
        "serveur d'équipe {} : {url} (écoute {})",
        env!("CARGO_PKG_VERSION"),
        server.addr()
    );
    println!("empreinte du certificat : {}", server.fingerprint());
    // Le service système arrête le programme par un signal ; toutes les écritures sont
    // atomiques, rien n'est à finir.
    loop {
        std::thread::park();
    }
}
