//! Matériel de la machine et ce qui l'occupe : processeur, mémoire vive, carte graphique.
//!
//! Tout se lit dans un fil à part ([`MachineReader::read`]) : sous Windows, une lecture prend
//! plusieurs millisecondes, trop pour le fil qui dessine.

use serde::{Deserialize, Serialize};
use sysinfo::{
    CpuRefreshKind, Gpus, MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System,
};

const MB: f64 = 1024.0 * 1024.0;

/// Une carte graphique est lue une fois sur `GPU_EVERY` : elle demande plus de travail.
const GPU_EVERY: u32 = 2;

/// Matériel de la machine.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hardware {
    /// Système et version.
    pub system: String,
    /// Processeur.
    pub cpu: String,
    /// Cœurs physiques.
    pub cores: usize,
    /// Fils de calcul (cœurs logiques).
    pub threads: usize,
    /// Mémoire vive totale (Mo).
    pub ram_mb: f64,
    /// Carte graphique utilisée par le moteur, avec son pilote.
    pub gpu: String,
    /// Mémoire vidéo totale (Mo), si la carte la donne.
    pub vram_mb: Option<f64>,
}

/// Occupation de la machine à un instant.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MachineSample {
    /// Processeur pris par le moteur, en % de tous les cœurs.
    pub cpu_program_pct: f64,
    /// Processeur pris par tous les programmes.
    pub cpu_total_pct: f64,
    /// Cœur le plus chargé.
    pub cpu_busiest_pct: f64,
    /// Mémoire vive du moteur (Mo).
    pub ram_program_mb: f64,
    /// Mémoire vive de tous les programmes (Mo).
    pub ram_used_mb: f64,
    /// Part occupée de la mémoire vive (%).
    pub ram_pct: f64,
    /// Mémoire reportée sur le disque (Mo).
    pub swap_mb: f64,
    /// Charge de la carte graphique (%).
    pub gpu_pct: Option<f64>,
    /// Mémoire vidéo occupée (Mo) : par le moteur sous Windows, par tous sous Linux.
    pub vram_mb: Option<f64>,
    /// Part occupée de la mémoire vidéo (%).
    pub vram_pct: Option<f64>,
}

/// Un programme ouvert et sa mémoire.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Program {
    /// Nom.
    pub name: String,
    /// Mémoire vive (Mo), tous ses processus réunis.
    pub ram_mb: f64,
}

#[allow(clippy::cast_precision_loss)]
fn mb(bytes: u64) -> f64 {
    bytes as f64 / MB
}

fn share(part: f64, total: f64) -> f64 {
    if total > 0.0 {
        part / total * 100.0
    } else {
        0.0
    }
}

/// Lecteur des occupations. Une charge se mesure entre deux lectures : la première vaut zéro.
pub struct MachineReader {
    system: System,
    gpus: Option<Gpus>,
    pid: Option<Pid>,
    /// Nom de la carte du moteur, pour la reconnaître parmi plusieurs.
    gpu_name: String,
    reads: u32,
    last: MachineSample,
}

impl MachineReader {
    /// Prépare la lecture ; `None` si le système ne donne rien.
    #[must_use]
    pub fn new() -> Option<Self> {
        let mut system = System::new().ok()?;
        system.refresh_cpu_list(CpuRefreshKind::everything());
        system.refresh_memory();
        Some(Self {
            system,
            gpus: Gpus::new_with_refreshed_list().ok(),
            pid: sysinfo::get_current_pid().ok(),
            gpu_name: String::new(),
            reads: 0,
            last: MachineSample::default(),
        })
    }

    /// Carte graphique du moteur, telle que `wgpu` la nomme.
    pub fn set_gpu_name(&mut self, name: &str) {
        name.clone_into(&mut self.gpu_name);
    }

    /// Carte du moteur ; à défaut, celle qui a le plus de mémoire.
    fn gpu(&self) -> Option<&sysinfo::Gpu> {
        let gpus = self.gpus.as_ref()?;
        let name = self.gpu_name.to_lowercase();
        gpus.iter()
            .find(|g| {
                g.model()
                    .is_some_and(|m| !m.is_empty() && name.contains(&m.to_lowercase()))
            })
            .or_else(|| gpus.iter().max_by_key(|g| g.total_memory()))
    }

    /// Matériel.
    #[must_use]
    pub fn hardware(&self) -> Hardware {
        let cpu = self.system.cpus().first();
        let gpu = self.gpu();
        Hardware {
            system: System::long_os_version().unwrap_or_else(|_| std::env::consts::OS.to_owned()),
            cpu: cpu.map_or_else(String::new, |c| c.brand().trim().to_owned()),
            cores: System::physical_core_count().unwrap_or(0),
            threads: self.system.cpus().len(),
            ram_mb: mb(self.system.total_memory()).round(),
            gpu: if self.gpu_name.is_empty() {
                gpu.and_then(sysinfo::Gpu::model).unwrap_or("").to_owned()
            } else {
                self.gpu_name.clone()
            },
            vram_mb: (gpu.and_then(sysinfo::Gpu::total_memory))
                .filter(|m| *m > 0)
                .map(|m| mb(m).round()),
        }
    }

    /// Lit l'occupation de la machine.
    pub fn read(&mut self) -> MachineSample {
        self.system
            .refresh_cpu_specifics(CpuRefreshKind::nothing().with_usage());
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::everything());
        if let Some(pid) = self.pid {
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing().with_cpu().with_memory(),
            );
        }
        let threads = self.system.cpus().len().max(1);
        let process = self.pid.and_then(|pid| self.system.process(pid));
        let ram_used_mb = mb(self.system.used_memory());
        let mut out = MachineSample {
            #[allow(clippy::cast_precision_loss)]
            cpu_program_pct: process.map_or(0.0, |p| f64::from(p.cpu_usage()) / threads as f64),
            cpu_total_pct: f64::from(self.system.global_cpu_usage()),
            cpu_busiest_pct: self
                .system
                .cpus()
                .iter()
                .map(|c| f64::from(c.usage()))
                .fold(0.0, f64::max),
            ram_program_mb: process.map_or(0.0, |p| mb(p.memory())),
            ram_used_mb,
            ram_pct: share(ram_used_mb, mb(self.system.total_memory())),
            swap_mb: mb(self.system.used_swap()),
            ..self.last
        };
        if self.reads.is_multiple_of(GPU_EVERY) {
            if let Some(gpus) = &mut self.gpus {
                gpus.refresh(true);
            }
            let gpu = self.gpu();
            let vram = gpu.and_then(sysinfo::Gpu::used_memory).map(mb);
            let total = (gpu.and_then(sysinfo::Gpu::total_memory)).map_or(0.0, mb);
            // Windows additionne les moteurs de la carte (3D, calcul, copie) : plus de 100 possible.
            out.gpu_pct = (gpu.and_then(sysinfo::Gpu::usage)).map(|u| f64::from(u).min(100.0));
            out.vram_mb = vram;
            out.vram_pct = vram.filter(|_| total > 0.0).map(|used| share(used, total));
        }
        self.reads = self.reads.wrapping_add(1);
        self.last = out;
        out
    }
}

/// Les `limit` programmes ouverts qui prennent le plus de mémoire vive, celui-ci compris.
/// Parcourt tous les programmes : des dizaines de millisecondes.
#[must_use]
pub fn largest_programs(limit: usize) -> Vec<Program> {
    let Ok(mut system) = System::new() else {
        return Vec::new();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory().without_tasks(),
    );
    let mut by_name = std::collections::BTreeMap::<String, u64>::new();
    for process in system.processes().values() {
        // Sous Linux, un fil d'un programme montre la mémoire du programme entier.
        if process.thread_kind().is_none() {
            *by_name
                .entry(process.name().to_string_lossy().into_owned())
                .or_default() += process.memory();
        }
    }
    let mut out: Vec<Program> = by_name
        .into_iter()
        .map(|(name, bytes)| Program {
            name,
            ram_mb: mb(bytes).round(),
        })
        .collect();
    out.sort_by(|a, b| b.ram_mb.total_cmp(&a.ram_mb));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_is_read() {
        let mut reader = MachineReader::new().unwrap();
        let hardware = reader.hardware();
        assert!(
            hardware.threads >= 1 && hardware.ram_mb > 100.0,
            "{hardware:?}"
        );
        // Du travail et de la mémoire, pour que les deux se voient.
        let held = vec![1u8; 64 * 1024 * 1024];
        let work = |ms| {
            let start = std::time::Instant::now();
            while start.elapsed().as_millis() < ms {
                std::hint::black_box(held.iter().map(|b| u64::from(*b)).sum::<u64>());
            }
        };
        // Linux ne compare rien à un programme qui n'a pas encore travaillé.
        work(50);
        reader.read();
        work(400);
        let busy = reader.read();
        assert!(busy.cpu_program_pct > 0.0, "{busy:?}");
        assert!(busy.ram_program_mb > 64.0, "{busy:?}");
        assert!(busy.ram_pct > 0.0 && busy.ram_pct <= 100.0, "{busy:?}");
        assert!(busy.ram_used_mb <= hardware.ram_mb, "{busy:?}");
    }

    #[test]
    fn programs_are_sorted_by_memory() {
        let list = largest_programs(5);
        assert!(!list.is_empty() && list.len() <= 5);
        assert!(list.windows(2).all(|p| p[0].ram_mb >= p[1].ram_mb));
    }
}
