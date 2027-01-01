//! Fil de la boîte noire : lit la machine deux fois par seconde et écrit le fichier.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::record::{BLACKBOX_EXTENSION, Header, Holder, Line};
use super::{KEPT_FILES, Metric, Values, list};
use crate::machine::{Hardware, MachineReader, MachineSample};

/// Lit ce qui occupe la mémoire vidéo ; appelé dans le fil de la boîte noire.
pub type VideoProbe = Arc<dyn Fn() -> Vec<Holder> + Send + Sync>;

/// Temps entre deux lectures de la machine.
const READ_EVERY: Duration = Duration::from_millis(500);
/// Taille à laquelle un fichier cesse de grandir : une dizaine d'heures de jeu.
const MAX_BYTES: usize = 64 * 1024 * 1024;

enum Job {
    Gpu(String),
    Probe(Option<VideoProbe>),
    Video,
    Open(PathBuf, Box<Header>),
    Write(Line),
    Close,
    Flush(Sender<()>),
}

/// Dernières lectures.
#[derive(Default)]
struct Latest {
    hardware: Hardware,
    sample: Option<MachineSample>,
    video: Vec<Holder>,
}

pub(super) struct Worker {
    jobs: Sender<Job>,
    latest: Arc<Mutex<Latest>>,
}

fn lock(latest: &Mutex<Latest>) -> MutexGuard<'_, Latest> {
    latest.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Worker {
    /// Lance le fil ; il s'arrête tout seul quand ce [`Worker`] disparaît.
    pub fn new() -> Self {
        let (jobs, inbox) = channel();
        let latest = Arc::new(Mutex::new(Latest::default()));
        let shared = Arc::clone(&latest);
        let started = std::thread::Builder::new()
            .name("boite-noire".to_owned())
            .spawn(move || run(&inbox, &shared));
        if let Err(e) = started {
            eprintln!("boîte noire : fil impossible à lancer ({e}), machine non mesurée");
        }
        Self { jobs, latest }
    }

    fn send(&self, job: Job) {
        // Fil arrêté : les mesures restent en mémoire.
        let _ = self.jobs.send(job);
    }

    pub fn set_gpu(&self, name: &str) {
        self.send(Job::Gpu(name.to_owned()));
    }

    pub fn set_probe(&self, probe: VideoProbe) {
        self.send(Job::Probe(Some(probe)));
    }

    pub fn forget_probe(&self) {
        self.send(Job::Probe(None));
    }

    pub fn ask_video(&self) {
        self.send(Job::Video);
    }

    pub fn open(&self, folder: PathBuf, header: Header) {
        self.send(Job::Open(folder, Box::new(header)));
    }

    pub fn write(&self, line: Line) {
        self.send(Job::Write(line));
    }

    pub fn close(&self) {
        self.send(Job::Close);
    }

    pub fn flush(&self) -> Receiver<()> {
        let (done, wait) = channel();
        self.send(Job::Flush(done));
        wait
    }

    pub fn hardware(&self) -> Hardware {
        lock(&self.latest).hardware.clone()
    }

    pub fn video(&self) -> Vec<Holder> {
        lock(&self.latest).video.clone()
    }

    /// Ajoute l'occupation de la machine à `values`.
    pub fn fill(&self, values: &mut Values) {
        let Some(s) = lock(&self.latest).sample else {
            return;
        };
        for (metric, value) in [
            (Metric::CpuProgramPct, Some(s.cpu_program_pct)),
            (Metric::CpuTotalPct, Some(s.cpu_total_pct)),
            (Metric::CpuBusiestPct, Some(s.cpu_busiest_pct)),
            (Metric::RamProgramMb, Some(s.ram_program_mb)),
            (Metric::RamUsedMb, Some(s.ram_used_mb)),
            (Metric::RamPct, Some(s.ram_pct)),
            (Metric::SwapMb, Some(s.swap_mb)),
            (Metric::GpuPct, s.gpu_pct),
            (Metric::VramMb, s.vram_mb),
            (Metric::VramPct, s.vram_pct),
        ] {
            if let Some(value) = value {
                values.set(metric, value);
            }
        }
    }
}

/// Fichier en cours d'écriture.
struct Output {
    file: BufWriter<File>,
    written: usize,
}

impl Output {
    fn create(folder: &Path, header: Header) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        // Une place pour celui qui arrive.
        for old in list(folder).iter().skip(KEPT_FILES - 1) {
            let _ = std::fs::remove_file(folder.join(format!("{old}.{BLACKBOX_EXTENSION}")));
        }
        let name = file_name(header.started_unix);
        let mut path = folder.join(format!("{name}.{BLACKBOX_EXTENSION}"));
        let mut n = 2;
        while path.exists() {
            path = folder.join(format!("{name}-{n}.{BLACKBOX_EXTENSION}"));
            n += 1;
        }
        let mut out = Self {
            file: BufWriter::new(File::create(path)?),
            written: 0,
        };
        out.write(&Line::Blackbox(Box::new(header)))?;
        Ok(out)
    }

    fn write(&mut self, line: &Line) -> std::io::Result<()> {
        if self.written >= MAX_BYTES {
            return Ok(());
        }
        let mut text = serde_json::to_string(line)?;
        text.push('\n');
        self.written += text.len();
        self.file.write_all(text.as_bytes())?;
        // Chaque mesure part tout de suite : un plantage ne perd que la dernière.
        self.file.flush()
    }
}

/// Date et heure universelles, `2027-01-01_18-55-49` : l'ordre des noms est celui des parties.
fn file_name(unix: u64) -> String {
    let (days, rest) = (unix / 86_400, unix % 86_400);
    // Calendrier grégorien compté depuis le 1er mars de l'an 0 (algorithme de H. Hinnant).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}_{:02}-{:02}-{:02}",
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

fn run(inbox: &Receiver<Job>, latest: &Mutex<Latest>) {
    let mut reader = MachineReader::new();
    if let Some(reader) = &mut reader {
        let hardware = reader.hardware();
        // Point de départ des charges.
        reader.read();
        lock(latest).hardware = hardware;
    }
    let mut probe: Option<VideoProbe> = None;
    let mut output: Option<Output> = None;
    let mut next = Instant::now() + READ_EVERY;
    // Windows donne une première charge presque nulle : elle est lue, pas montrée.
    let mut settled = false;
    let failed = |e: &std::io::Error| eprintln!("boîte noire : écriture impossible ({e})");
    let ask = |probe: &Option<VideoProbe>| {
        if let Some(probe) = probe {
            let video = probe();
            lock(latest).video = video;
        }
    };
    loop {
        match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Job::Gpu(name)) => {
                if let Some(reader) = &mut reader {
                    reader.set_gpu_name(&name);
                    lock(latest).hardware = reader.hardware();
                }
            }
            Ok(Job::Probe(new)) => {
                probe = new;
                ask(&probe);
            }
            Ok(Job::Video) => ask(&probe),
            Ok(Job::Open(folder, mut header)) => {
                // L'application a pu lancer la partie avant la fin de la première lecture.
                header.hardware = lock(latest).hardware.clone();
                output = Output::create(&folder, *header).inspect_err(failed).ok();
            }
            Ok(Job::Write(line)) => {
                if let Some(out) = &mut output
                    && let Err(e) = out.write(&line)
                {
                    failed(&e);
                    output = None;
                }
            }
            Ok(Job::Close) => output = None,
            Ok(Job::Flush(done)) => {
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if Instant::now() >= next {
            if let Some(reader) = &mut reader {
                let sample = reader.read();
                if settled {
                    lock(latest).sample = Some(sample);
                }
                settled = true;
            }
            next = Instant::now() + READ_EVERY;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_follow_the_calendar() {
        assert_eq!(super::file_name(0), "1970-01-01_00-00-00");
        assert_eq!(super::file_name(1_709_210_096), "2024-02-29_12-34-56");
        assert_eq!(super::file_name(1_798_829_749), "2027-01-01_18-55-49");
    }
}
