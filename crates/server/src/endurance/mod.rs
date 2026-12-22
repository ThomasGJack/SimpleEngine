//! Essai d'endurance (phase 142) : un vrai serveur, 1000 bots et des joueurs témoins pendant
//! des heures, avec des coupures provoquées du réseau, de la base et du serveur, puis un
//! rapport.
//!
//! `server --endurance DOSSIER [--endurance-seconds 86400]`, ou outils MCP `endurance_start`,
//! `endurance_status` et `endurance_stop`. Le serveur témoin est un processus à part, sur un
//! port libre de la machine : ni la partie en cours ni ses joueurs ne sont touchés.

mod plan;
mod proxy;
mod report;
mod tools;
mod witness;

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_net::LinkSwitch;
use se_persist::{PlayerStore, PostgresWorldStore, WorldStore};
use serde::{Deserialize, Serialize};

pub use plan::{Cut, EndurancePlan};
pub use proxy::{DatabaseProxy, Link, split_url};
pub use report::{CutReport, EnduranceReport, MemoryLife, Point, Verdict};
pub use tools::{call, tool_defs};

use witness::{Fault, ITEM, NAME, Witness};

/// Fichier à créer dans le dossier de l'essai pour l'arrêter.
pub const STOP_FILE: &str = "arreter";
/// Mesures du serveur témoin, une ligne JSON par seconde.
const MEASURES: &str = "mesures.jsonl";
/// Démarrage du serveur écarté des mesures (s) : bots et joueurs arrivent tous ensemble.
const START_UP: f64 = 15.0;
/// Le serveur témoin doit tourner dans ce délai.
const FIRST_START: Duration = Duration::from_secs(180);
/// Au-delà, les joueurs ne reviendront plus : l'essai continue et le note.
const GIVE_UP_RETURN: Duration = Duration::from_secs(150);
const REPORT_EVERY: Duration = Duration::from_secs(20);
const MEMORY_EVERY: Duration = Duration::from_secs(if cfg!(target_os = "linux") { 2 } else { 30 });

/// Mesures d'une seconde, écrites par le serveur (`--metrics-file`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    /// Secondes depuis le démarrage du serveur.
    pub up: f64,
    /// Ticks de l'intervalle.
    pub ticks: u64,
    /// Dont plus longs que le pas.
    pub late: u64,
    /// Tick moyen (ms).
    pub mean_ms: f64,
    /// Tick le plus long (ms).
    pub worst_ms: f64,
    /// Joueurs.
    pub players: usize,
    /// Bots.
    pub bots: usize,
}

/// Écrit les mesures du serveur, une ligne par seconde.
#[derive(Debug)]
pub struct MeasureFile {
    file: File,
    started: Instant,
    last: Instant,
}

impl MeasureFile {
    /// Ouvre `path` en ajout.
    ///
    /// # Errors
    /// Fichier impossible à ouvrir.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            file: OpenOptions::new().create(true).append(true).open(path)?,
            started: Instant::now(),
            last: Instant::now(),
        })
    }

    /// À appeler en boucle : écrit la seconde écoulée.
    pub fn beat(&mut self, game: &mut crate::GameServer) {
        if self.last.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last = Instant::now();
        let interval = game.ticks.take_interval();
        let measure = Measure {
            up: self.started.elapsed().as_secs_f64(),
            ticks: interval.ticks,
            late: interval.late,
            mean_ms: interval.mean_ms(),
            worst_ms: interval.worst.as_secs_f64() * 1000.0,
            players: game.net.player_count(),
            bots: game.net.bot_count(),
        };
        if let Ok(mut line) = serde_json::to_vec(&measure) {
            line.push(b'\n');
            if let Err(e) = self.file.write_all(&line) {
                eprintln!("mesures du serveur non écrites : {e}");
            }
        }
    }
}

const RESOURCE: &str = r#"version = 1
name = "endurance"
description = "Serveur témoin des essais d'endurance"
resource_version = "1.0.0"
server_scripts = ["server/main.luau"]
"#;

fn script() -> String {
    format!(
        r#"--!strict
-- Serveur témoin : chaque joueur témoin gagne un objet et une pièce par seconde.
function on_start()
    data.load({{ path = "endurance/data/objets.json" }})
    timer.every(1, "gagner")
end

function on_player_join(player: EntityId, name: string)
    if string.sub(name, 1, {}) == "{NAME}" then
        inventory.open({{ entity = player, capacity = 4 }})
        entity.set(player, "Data", {{ temoin = true }})
    end
end

function gagner()
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d ~= nil and d.temoin then
            inventory.give({{ entity = id, item = "{ITEM}", count = 1 }})
            wallet.grant({{ entity = id, coins = 1 }})
        end
    end
end
"#,
        NAME.len()
    )
}

/// Nom du serveur témoin, et de son monde dans la base : propre à chaque essai.
fn world_name(plan: &EndurancePlan) -> String {
    let dir = plan.dir.file_name().unwrap_or_default().to_string_lossy();
    format!("Endurance {}", dir.replace(['"', '\\'], "_"))
}

/// Prépare le dossier du serveur témoin.
fn prepare(plan: &EndurancePlan, port: u16) -> Result<()> {
    let write = |name: &str, text: &str| -> Result<()> {
        let path = plan.dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("dossier « {} » impossible à créer", parent.display()))?;
        }
        std::fs::write(&path, text)
            .with_context(|| format!("« {} » impossible à écrire", path.display()))
    };
    if plan.dir.join(MEASURES).exists() {
        bail!(
            "le dossier « {} » contient déjà un essai : en choisir un autre",
            plan.dir.display()
        );
    }
    write(
        "temoin.seserver",
        &format!(
            "version = 1\nname = \"{}\"\nbind = \"127.0.0.1\"\nport = {port}\n\
             slots = {}\nspawn = [0.0, 0.0]\nrespawn_mode = \"last_position\"\n",
            world_name(plan),
            plan.players + 8
        ),
    )?;
    write("ressources/endurance/endurance.seres", RESOURCE)?;
    write("ressources/endurance/server/main.luau", &script())?;
    write(
        "ressources/endurance/data/objets.json",
        &format!(
            r#"{{ "version": 1, "items": [{{ "id": "{ITEM}", "name": "Jeton", "max_stack": 1000000000, "value": 1, "weight": 0.0, "tags": [] }}] }}"#
        ),
    )
}

/// Serveur témoin.
struct Host<'a> {
    plan: &'a EndurancePlan,
    url: String,
    child: Option<Child>,
    /// Vies du serveur ayant tourné avant celle-ci.
    life: usize,
    /// Un arrêt est attendu (mise à jour annoncée, fin de l'essai).
    stopping: bool,
    /// Prochain essai de démarrage.
    retry_at: Instant,
    began: Instant,
    read: u64,
}

impl<'a> Host<'a> {
    fn new(plan: &'a EndurancePlan, url: String) -> Self {
        Self {
            plan,
            url,
            child: None,
            life: 0,
            stopping: false,
            retry_at: Instant::now(),
            began: Instant::now(),
            read: 0,
        }
    }

    fn start(&mut self) -> Result<()> {
        let dir = &self.plan.dir;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("serveur.log"))?;
        // Si l'essai est tué, son serveur ne tourne pas pour toujours.
        let left = self.plan.seconds as f64 + 900.0 - self.began.elapsed().as_secs_f64();
        let child = Command::new(&self.plan.server)
            .arg("--config")
            .arg(dir.join("temoin.seserver"))
            .arg("--save-dir")
            .arg(dir.join("sauvegarde"))
            .arg("--resources")
            .arg(dir.join("ressources"))
            .arg("--metrics-file")
            .arg(dir.join(MEASURES))
            .args(["--no-admin-web", "--update-exit", "--backup-every", "0"])
            .args(["--bots", &self.plan.bots.to_string()])
            .args(["--seconds", &format!("{:.0}", left.max(60.0))])
            // Par l'environnement : le mot de passe n'apparaît pas dans la liste des processus.
            .env(se_persist::DATABASE_URL_ENV, &self.url)
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| {
                format!(
                    "serveur « {} » impossible à lancer",
                    self.plan.server.display()
                )
            })?;
        self.child = Some(child);
        Ok(())
    }

    /// Relance le serveur s'il est arrêté. `Some` : il s'est arrêté sans qu'on l'ait demandé.
    fn tend(&mut self, expected: bool) -> Result<Option<String>> {
        let mut unexpected = None;
        if let Some(child) = &mut self.child
            && let Some(status) = child.try_wait()?
        {
            self.child = None;
            if !expected && !self.stopping {
                unexpected = Some(format!("le serveur s'est arrêté seul ({status})"));
            }
            self.life += 1;
            self.stopping = false;
            self.retry_at = Instant::now() + Duration::from_millis(500);
        }
        if self.child.is_none() && Instant::now() >= self.retry_at {
            self.start()?;
        }
        Ok(unexpected)
    }

    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            self.life += 1;
            self.retry_at = Instant::now();
        }
    }

    /// Annonce une mise à jour : le serveur prévient, sauvegarde et s'arrête.
    fn update(&mut self) {
        self.stopping = true;
        if let Some(input) = self.child.as_mut().and_then(|c| c.stdin.as_mut())
            && let Err(e) = input.write_all(b"update 2 essai d'endurance\n")
        {
            eprintln!("endurance : console du serveur injoignable : {e}");
        }
    }

    /// Mesures écrites depuis le dernier appel.
    fn measures(&mut self) -> Vec<Measure> {
        let read = || -> std::io::Result<Vec<u8>> {
            let mut file = File::open(self.plan.dir.join(MEASURES))?;
            file.seek(SeekFrom::Start(self.read))?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let bytes = read().unwrap_or_default();
        // Une ligne en cours d'écriture attend le prochain passage.
        let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.read += end as u64;
        bytes[..end]
            .split(|b| *b == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect()
    }
}

impl Drop for Host<'_> {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Mémoire résidente d'un processus (Mo).
#[must_use]
pub fn process_memory_mb(pid: u32) -> Option<f64> {
    let kilobytes = if cfg!(target_os = "linux") {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
        digits(line)?
    } else if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let out = Command::new("tasklist")
            .args(["/FI", &filter, "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        // Dernière colonne : « 123 456 Ko », avec les séparateurs de la langue du système.
        digits(
            String::from_utf8_lossy(&out.stdout)
                .rsplit("\",\"")
                .next()?,
        )?
    } else {
        let out = Command::new("ps")
            .args(["-o", "rss=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        digits(&String::from_utf8_lossy(&out.stdout))?
    };
    Some(kilobytes / 1024.0)
}

fn digits(text: &str) -> Option<f64> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Coupure en cours.
struct Active {
    cut: Cut,
    /// Rang dans le rapport.
    index: usize,
    began: Instant,
    /// Le serveur reste à tuer pendant la coupure de la base.
    kill_at: Option<Instant>,
    /// Coupure levée.
    lifted: Option<Instant>,
}

struct Trial<'a> {
    host: Host<'a>,
    proxy: DatabaseProxy,
    link: LinkSwitch,
    witnesses: Vec<Witness>,
    report: EnduranceReport,
    began: Instant,
    last: Instant,
    memory: Option<f64>,
    memory_at: Instant,
    active: Option<Active>,
}

impl Trial<'_> {
    fn elapsed(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    /// Un tour de boucle : joueurs, serveur, mesures.
    fn step(&mut self) -> Result<()> {
        std::thread::sleep(Duration::from_millis(5));
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        let at = self.elapsed();
        for i in 0..self.witnesses.len() {
            for fault in self.witnesses[i].update(dt) {
                let name = self.witnesses[i].name();
                let text = match fault {
                    Fault::Lost { seen, now } => {
                        self.report.items_lost += seen - now;
                        format!(
                            "{at:.0} s : {name} a perdu {} objets ({seen} → {now})",
                            seen - now
                        )
                    }
                    Fault::NewSession => {
                        self.report.sessions_lost += 1;
                        format!("{at:.0} s : {name} a été pris pour un nouveau joueur")
                    }
                };
                self.report.problem(text);
            }
        }
        self.measure();
        let expected = self.active.as_ref().is_some_and(|a| {
            // Sans base, le serveur relancé refuse de démarrer : c'est voulu, on réessaie.
            a.cut == Cut::ServerKilledWithoutDatabase && a.lifted.is_none()
        });
        if let Some(problem) = self.host.tend(expected)? {
            self.report
                .problem(format!("{at:.0} s : {problem}, voir serveur.log"));
        }
        Ok(())
    }

    fn measure(&mut self) {
        if self.memory_at.elapsed() >= MEMORY_EVERY {
            self.memory_at = Instant::now();
            self.memory = self
                .host
                .child
                .as_ref()
                .and_then(|c| process_memory_mb(c.id()));
        }
        let at = self.elapsed();
        for m in self.host.measures() {
            if m.up >= START_UP {
                let point = Point {
                    at,
                    life: self.host.life,
                    mean_ms: m.mean_ms,
                    worst_ms: m.worst_ms,
                    memory_mb: self.memory,
                };
                self.report.measure(point, m.ticks, m.late);
            }
        }
    }

    fn begin(&mut self, cut: Cut) {
        println!("endurance : {:.0} s : {}", self.elapsed(), cut.label());
        let now = Instant::now();
        let mut kill_at = None;
        // Les dernières mesures appartiennent à la vie qui s'achève.
        self.measure();
        match cut {
            Cut::NetworkBlink | Cut::NetworkShort | Cut::NetworkLong => self.link.set_up(false),
            Cut::DatabaseClosed => self.proxy.set(Link::Closed),
            Cut::DatabaseFrozen => self.proxy.set(Link::Frozen),
            Cut::ServerKilled => self.host.kill(),
            Cut::ServerUpdated => self.host.update(),
            Cut::ServerKilledWithoutDatabase => {
                self.proxy.set(Link::Closed);
                kill_at = Some(now + cut.duration() / 2);
            }
        }
        self.report.cuts.push(CutReport {
            at: self.elapsed(),
            cut,
            label: cut.label().to_owned(),
            disconnected: 0,
            back_after: None,
        });
        self.active = Some(Active {
            cut,
            index: self.report.cuts.len() - 1,
            began: now,
            kill_at,
            lifted: None,
        });
    }

    /// Fait avancer la coupure en cours, jusqu'au retour de tous les joueurs.
    fn advance_cut(&mut self) {
        let Some(active) = &mut self.active else {
            return;
        };
        let away = self.witnesses.iter().filter(|w| !w.is_connected()).count();
        let cut = &mut self.report.cuts[active.index];
        cut.disconnected = cut.disconnected.max(away);
        if active.kill_at.is_some_and(|t| Instant::now() >= t) {
            active.kill_at = None;
            self.host.kill();
        }
        let Some(lifted) = active.lifted else {
            if active.began.elapsed() >= active.cut.duration() {
                active.lifted = Some(Instant::now());
                self.link.set_up(true);
                self.proxy.set(Link::Open);
            }
            return;
        };
        let waited = lifted.elapsed();
        let back = !self.host.stopping && self.witnesses.iter().all(|w| w.progressed_since(lifted));
        if back || waited >= GIVE_UP_RETURN {
            cut.back_after = Some(waited.as_secs_f64());
            self.active = None;
        }
    }
}

/// Lance l'essai et attend sa fin. Le rapport est réécrit pendant l'essai dans `plan.dir`.
///
/// # Errors
/// Réglage hors limites, base injoignable, serveur témoin impossible à lancer.
pub fn run(plan: &EndurancePlan, database: &str) -> Result<EnduranceReport> {
    plan.check().map_err(anyhow::Error::msg)?;
    let (before, address, after) = split_url(database).map_err(anyhow::Error::msg)?;
    // La base est vérifiée tout de suite, sans passer par le relais.
    let mut store = se_persist::PostgresStore::connect(database)?;
    let port = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    prepare(plan, port)?;
    let proxy = DatabaseProxy::start(&address)
        .with_context(|| format!("relais vers la base {address} impossible"))?;
    let url = format!("{before}{}{after}", proxy.addr());
    let link = LinkSwitch::default();
    let server = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let now = Instant::now();
    let mut trial = Trial {
        host: Host::new(plan, url),
        proxy,
        witnesses: (0..plan.players)
            .map(|i| Witness::new(i, server, &link))
            .collect(),
        link,
        report: EnduranceReport::new(plan.clone(), se_persist::now_millis()),
        began: now,
        last: now,
        memory: None,
        memory_at: now,
        active: None,
    };
    trial.report.write(&plan.dir)?;
    while !trial.witnesses.iter().all(Witness::is_playing) {
        trial.step()?;
        if trial.began.elapsed() > FIRST_START {
            bail!(
                "les joueurs témoins ne sont pas entrés en jeu, ou ne gagnent rien, en {} s : \
                 voir « {} »",
                FIRST_START.as_secs(),
                plan.dir.join("serveur.log").display()
            );
        }
    }
    trial.began = Instant::now();
    println!(
        "endurance : {} bots et {} joueurs en jeu, essai de {} s dans « {} »",
        plan.bots,
        plan.players,
        plan.seconds,
        plan.dir.display()
    );
    let stop = plan.dir.join(STOP_FILE);
    let mut cuts = plan.schedule().into_iter().peekable();
    let mut written = Instant::now();
    loop {
        trial.step()?;
        trial.advance_cut();
        let elapsed = trial.began.elapsed();
        if trial.active.is_none()
            && let Some((_, cut)) = cuts.next_if(|(at, _)| elapsed >= *at)
        {
            trial.begin(cut);
        }
        if written.elapsed() >= REPORT_EVERY {
            written = Instant::now();
            trial.refresh();
            trial.report.write(&plan.dir)?;
        }
        trial.report.stopped_early = stop.exists();
        let over = elapsed.as_secs() >= plan.seconds || trial.report.stopped_early;
        if over && trial.active.is_none() {
            break;
        }
    }
    finish(trial, &mut store, database)
}

impl Trial<'_> {
    fn refresh(&mut self) {
        self.report.elapsed = self.elapsed();
        self.report.items_seen = self.witnesses.iter().map(|w| w.seen).sum();
        self.report.judge();
    }
}

/// Arrêt propre, puis comparaison de la base avec ce que chaque joueur a vu.
fn finish(
    mut trial: Trial<'_>,
    store: &mut se_persist::PostgresStore,
    database: &str,
) -> Result<EnduranceReport> {
    trial.refresh();
    trial.host.update();
    let deadline = Instant::now() + Duration::from_secs(60);
    if let Some(mut child) = trial.host.child.take() {
        while child.try_wait()?.is_none() {
            if Instant::now() > deadline {
                trial
                    .report
                    .problem("le serveur ne s'est pas arrêté en 60 s".to_owned());
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            // Les joueurs restent là jusqu'au bout : ce qu'ils voient encore compte.
            for witness in &mut trial.witnesses {
                witness.update(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let mut wrong = 0;
    for witness in &mut trial.witnesses {
        witness.leave();
        let Some(token) = &witness.token else {
            continue;
        };
        let saved = store.load(token)?.map(|r| r.data["state"].clone());
        let kept = saved.as_ref().map(kept_items);
        if !kept.is_some_and(|(items, coins)| items >= witness.seen && items == coins) {
            wrong += 1;
            let text = format!(
                "{} : {} objets vus, en base (objets, pièces) : {kept:?}",
                witness.name(),
                witness.seen
            );
            trial.report.problem(text);
        }
        // Les joueurs témoins ne restent pas dans la base.
        store.delete(token)?;
    }
    // Son monde non plus.
    let mut world = PostgresWorldStore::connect(database, &world_name(trial.host.plan))?;
    let objects: Vec<u64> = world.load_all()?.iter().map(|o| o.uid).collect();
    world.apply_batch(&[], &objects)?;
    trial.report.wrong_in_database = Some(wrong);
    trial.report.finished = true;
    trial.refresh_end();
    trial.report.write(&trial.host.plan.dir)?;
    println!("endurance : {}", trial.report.summary());
    Ok(trial.report.clone())
}

impl Trial<'_> {
    fn refresh_end(&mut self) {
        self.report.items_seen = self.witnesses.iter().map(|w| w.seen).sum();
        self.report.judge();
    }
}

/// Objets et pièces d'un état sauvegardé.
fn kept_items(state: &serde_json::Value) -> (u64, u64) {
    let items = state["Inventory"]["slots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["item"] == ITEM)
        .filter_map(|s| s["count"].as_u64())
        .sum();
    (items, state["Wallet"]["coins"].as_u64().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_of_this_process_is_known() {
        let mb = process_memory_mb(std::process::id()).unwrap();
        assert!((1.0..100_000.0).contains(&mb), "{mb}");
        assert_eq!(digits("VmRSS:\t  1234 kB"), Some(1234.0));
    }
}
