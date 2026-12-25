//! Mods du serveur téléchargés à côté de la fenêtre (phase 180) : l'écran de chargement compte
//! leurs octets, et la connexion attend qu'ils soient là.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use se_net::HelloMod;

/// Temps avant de reprendre seul un téléchargement coupé.
const PATIENCE: Duration = Duration::from_secs(3);

/// Mods prêts : ce que le client annonce au serveur, et les lignes à afficher.
pub(crate) type ReadyMods = (Vec<HelloMod>, Vec<String>);

enum News {
    Bytes(u64, u64),
    End(Result<ReadyMods, String>),
}

/// État du téléchargement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FetchState {
    /// (octets reçus, octets à recevoir) ; `None` tant que la liste n'est pas arrivée.
    Running(Option<(u64, u64)>),
    /// `cut` : des octets étaient arrivés.
    Failed { cut: bool, detail: String },
}

/// Téléchargement en cours sur un autre fil.
pub(crate) struct ModsFetch {
    news: Receiver<News>,
    url: String,
    cache: PathBuf,
    state: FetchState,
    failed: Option<Instant>,
    /// Coupure dont le message reste à l'écran jusqu'aux premiers octets du nouvel essai.
    before: Option<FetchState>,
}

impl ModsFetch {
    /// Télécharge dans `cache` ce qui manque des mods publiés à l'adresse `url`.
    ///
    /// # Errors
    /// Aucun fil disponible.
    pub(crate) fn start(url: String, cache: &Path) -> Result<Self> {
        Ok(Self {
            news: Self::spawn(url.clone(), cache.to_path_buf())?,
            url,
            cache: cache.to_path_buf(),
            state: FetchState::Running(None),
            failed: None,
            before: None,
        })
    }

    fn spawn(url: String, cache: PathBuf) -> Result<Receiver<News>> {
        let (sender, news) = channel();
        std::thread::Builder::new()
            .name("mods du serveur".to_owned())
            .spawn(move || {
                let end = fetch(&url, &cache, &mut |done, total| {
                    let _ = sender.send(News::Bytes(done, total));
                });
                let _ = sender.send(News::End(end.map_err(|e| format!("{e:#}"))));
            })
            .context("téléchargement des mods du serveur impossible")?;
        Ok(news)
    }

    /// Ce que l'écran montre.
    pub(crate) fn state(&self) -> &FetchState {
        self.before.as_ref().unwrap_or(&self.state)
    }

    /// Recommence ; `keep` : garde le message de la coupure en attendant des octets.
    ///
    /// # Errors
    /// Aucun fil disponible.
    pub(crate) fn again(&mut self, keep: bool) -> Result<()> {
        self.news = Self::spawn(self.url.clone(), self.cache.clone())?;
        self.before = keep.then(|| self.state().clone());
        self.state = FetchState::Running(None);
        self.failed = None;
        Ok(())
    }

    /// Lit les nouvelles ; `Some` une seule fois, quand les mods sont prêts.
    pub(crate) fn poll(&mut self) -> Option<ReadyMods> {
        let cut = matches!(self.state(), FetchState::Failed { cut: true, .. });
        if cut
            && self.failed.is_some_and(|at| at.elapsed() >= PATIENCE)
            && self.again(true).is_err()
        {
            self.failed = Some(Instant::now());
        }
        loop {
            let FetchState::Running(bytes) = &mut self.state else {
                return None;
            };
            let detail = match self.news.try_recv() {
                Ok(News::Bytes(done, total)) => {
                    if done > bytes.map_or(0, |(before, _)| before) {
                        self.before = None;
                    }
                    *bytes = Some((done, total));
                    continue;
                }
                Ok(News::End(Ok(ready))) => return Some(ready),
                Ok(News::End(Err(detail))) => detail,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => "le téléchargement s'est interrompu".to_owned(),
            };
            // Une coupure reste une coupure tant que rien n'est revenu.
            let cut = bytes.is_some() || self.before.is_some();
            self.before = None;
            self.failed = Some(Instant::now());
            self.state = FetchState::Failed { cut, detail };
        }
    }
}

/// Télécharge les mods de `url` dans `cache` ; `progress` : (octets reçus, à recevoir).
///
/// # Errors
/// Liste illisible, téléchargement impossible, empreinte ou signature fausse.
pub(crate) fn fetch(
    url: &str,
    cache: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<ReadyMods> {
    let list = se_mods::fetch_mod_list(url).map_err(|e| anyhow::anyhow!("{e}"))?;
    let summary = list.join_summary(&|m| se_mods::cached_archive(cache, m).is_file());
    let got = se_mods::download_mods_with(url, &list, cache, true, progress)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let lines = vec![
        format!("serveur {summary}"),
        format!(
            "mods prêts : {} téléchargé(s) ({} Ko), {} déjà en cache",
            list.mods.len() - got.reused,
            got.downloaded_bytes / 1024,
            got.reused
        ),
    ];
    let mods = got
        .hello_mods()
        .into_iter()
        .map(|(id, version, hash)| HelloMod {
            id,
            version,
            hash,
            native: false,
        })
        .collect();
    Ok((mods, lines))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// Relais vers `server` qui coupe la réponse après `budget` octets par connexion.
    fn relay(server: SocketAddr, budget: Arc<AtomicU64>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let budget = Arc::clone(&budget);
                std::thread::spawn(move || {
                    let (mut client, mut up) = (client, TcpStream::connect(server).unwrap());
                    let (mut from, mut to) = (client.try_clone().unwrap(), up.try_clone().unwrap());
                    std::thread::spawn(move || std::io::copy(&mut from, &mut to));
                    let mut left = budget.load(Ordering::Relaxed);
                    let mut part = [0; 4096];
                    while let Ok(n @ 1..) = up.read(&mut part) {
                        if n as u64 > left || client.write_all(&part[..n]).is_err() {
                            break;
                        }
                        left -= n as u64;
                    }
                    let _ = client.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        url
    }

    fn wait(fetch: &mut ModsFetch) -> (Option<ReadyMods>, Vec<u64>) {
        let (start, mut seen) = (Instant::now(), Vec::new());
        loop {
            let ready = fetch.poll();
            if let FetchState::Running(Some((done, _))) = fetch.state {
                seen.push(done);
            }
            if ready.is_some() || fetch.failed.is_some() {
                return (ready, seen);
            }
            assert!(start.elapsed() < Duration::from_secs(20), "sans fin");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_cut_download_says_so_and_starts_again() {
        let root = std::env::temp_dir().join(format!("se_mods_fetch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("mods/thomas.decor");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let manifest = se_mods::ModManifest::new("thomas.decor", "Décor", "demo");
        std::fs::write(dir.join("mod.toml"), manifest.to_toml()).unwrap();
        // Octets qui ne se compressent pas.
        let mut seed = 1_u32;
        let noise: Vec<u8> = (0..400_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        std::fs::write(dir.join("assets/decor.bin"), noise).unwrap();
        let (secret, _) = se_mods::generate_key().unwrap();
        se_mods::sign_mod(&dir, &secret).unwrap();
        let publish = root.join("publie");
        se_mods::publish_server_mods(&root.join("mods"), &publish, &root.join("c"), true, &[])
            .unwrap();
        let server = se_assets::AssetServer::start(&publish, "127.0.0.1:0".parse().unwrap());
        let server = server.unwrap();
        let budget = Arc::new(AtomicU64::new(200_000));
        let url = relay(server.addr(), Arc::clone(&budget));
        let cache = root.join("cache");

        let mut fetch = ModsFetch::start(url, &cache).unwrap();
        assert!(wait(&mut fetch).0.is_none());
        let FetchState::Failed { cut, detail } = &fetch.state else {
            panic!("{:?}", fetch.state);
        };
        assert!(*cut && detail.contains("thomas.decor"), "{detail}");

        budget.store(u64::MAX, Ordering::Relaxed);
        // La coupure finie, il reprend seul, sans nouvel appel.
        fetch.failed = fetch.failed.map(|at| at.checked_sub(PATIENCE).unwrap());
        let (ready, seen) = wait(&mut fetch);
        let (mods, _) = ready.unwrap();
        assert_eq!(mods[0].id, "thomas.decor");
        assert!(seen.is_sorted(), "{seen:?}");

        // Sans serveur : rien n'est arrivé, ce n'est pas une coupure.
        let mut fetch = ModsFetch::start("http://127.0.0.1:9".to_owned(), &cache).unwrap();
        assert!(wait(&mut fetch).0.is_none());
        assert!(matches!(fetch.state, FetchState::Failed { cut: false, .. }));
        let _ = std::fs::remove_dir_all(&root);
    }
}
