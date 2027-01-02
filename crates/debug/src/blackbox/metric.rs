//! Valeurs relevées à chaque instant, et leur écriture compacte.

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! metrics {
    ($($variant:ident $name:literal $unit:literal $help:literal;)*) => {
        /// Une valeur suivie par la boîte noire.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Metric { $(#[doc = $help] $variant,)* }

        impl Metric {
            /// Toutes les valeurs, dans l'ordre d'affichage.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// Nom dans le fichier et dans les outils.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }

            /// Unité.
            #[must_use]
            pub const fn unit(self) -> &'static str {
                match self { $(Self::$variant => $unit,)* }
            }

            /// Ce que la valeur veut dire.
            #[must_use]
            pub const fn help(self) -> &'static str {
                match self { $(Self::$variant => $help,)* }
            }
        }
    };
}

metrics! {
    Fps "fps" "images/s" "Images par seconde";
    FrameMs "frame_ms" "ms" "Temps moyen entre deux images";
    WorstMs "worst_ms" "ms" "Image la plus longue";
    LogicMs "logic_ms" "ms" "Logique du jeu, par image (processeur)";
    RenderMs "render_ms" "ms" "Préparation de l'image, par image (processeur), sans l'attente de l'écran";
    InterfaceMs "interface_ms" "ms" "Interface de l'éditeur, par image (processeur), sans l'attente de l'écran";
    McpMs "mcp_ms" "ms" "Outils de l'IA, par image";
    WaitMs "wait_ms" "ms" "Reste de l'image : attente de la carte graphique, de l'écran ou de la limite de FPS";
    GpuMs "gpu_ms" "ms" "Calcul de l'image sur la carte graphique";
    TickMs "tick_ms" "ms" "Durée moyenne d'un tick de logique (5 dernières secondes)";
    SubmitMs "submit_ms" "ms" "Envoi des commandes à la carte graphique";
    CpuProgramPct "cpu_program_pct" "%" "Processeur pris par le moteur (100 = tous les cœurs)";
    CpuTotalPct "cpu_total_pct" "%" "Processeur pris par tous les programmes";
    CpuBusiestPct "cpu_busiest_pct" "%" "Cœur le plus chargé";
    GpuPct "gpu_pct" "%" "Charge de la carte graphique, tous programmes";
    RamProgramMb "ram_program_mb" "Mo" "Mémoire vive prise par le moteur";
    RamUsedMb "ram_used_mb" "Mo" "Mémoire vive prise par tous les programmes";
    RamPct "ram_pct" "%" "Mémoire vive occupée, sur le total";
    SwapMb "swap_mb" "Mo" "Mémoire reportée sur le disque (très lente)";
    VramMb "vram_mb" "Mo" "Mémoire vidéo occupée";
    VramPct "vram_pct" "%" "Mémoire vidéo occupée, sur le total de la carte";
    ModelsVideoMb "models_video_mb" "Mo" "Mémoire vidéo des modèles";
    Entities "entities" "" "Objets dans le monde";
    Drawn "drawn" "" "Objets dessinés par la caméra";
    DrawCalls "draw_calls" "" "Appels de dessin";
    Triangles "triangles" "" "Triangles de l'image, avant ceux que le moteur écarte";
    Bodies "bodies" "" "Corps physiques";
    BodiesAwake "bodies_awake" "" "Corps physiques en mouvement";
    ScriptsMb "scripts_mb" "Mo" "Mémoire des scripts";
    Pipelines "pipelines" "" "Programmes graphiques compilés pendant cette demi-seconde";
}

impl Metric {
    /// Valeur de ce nom ; `None` si elle n'existe pas.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|m| m.name() == name)
    }

    /// Tous les noms, pour un message d'erreur.
    #[must_use]
    pub fn names() -> String {
        Self::ALL
            .iter()
            .map(|m| m.name())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Deux décimales : assez pour lire une mesure, et un fichier trois fois plus petit.
#[must_use]
pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Valeurs d'un instant. Une valeur que la machine ne sait pas mesurer est absente.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Values(Vec<(Metric, f64)>);

impl Values {
    /// Note une valeur ; un nombre invalide est ignoré.
    pub fn set(&mut self, metric: Metric, value: f64) {
        if !value.is_finite() {
            return;
        }
        let value = round2(value);
        match self.0.iter_mut().find(|(m, _)| *m == metric) {
            Some(slot) => slot.1 = value,
            None => self.0.push((metric, value)),
        }
    }

    /// Lit une valeur.
    #[must_use]
    pub fn get(&self, metric: Metric) -> Option<f64> {
        self.0.iter().find(|(m, _)| *m == metric).map(|(_, v)| *v)
    }

    /// Valeurs présentes.
    pub fn iter(&self) -> impl Iterator<Item = (Metric, f64)> + '_ {
        self.0.iter().copied()
    }
}

impl Serialize for Values {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (metric, value) in &self.0 {
            map.serialize_entry(metric.name(), value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Values {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Values;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("des valeurs nommées")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Values, A::Error> {
                let mut out = Values::default();
                while let Some((name, value)) = map.next_entry::<String, f64>()? {
                    // Une valeur ajoutée par une version plus récente est ignorée.
                    if let Some(metric) = Metric::parse(&name) {
                        out.set(metric, value);
                    }
                }
                Ok(out)
            }
        }
        deserializer.deserialize_map(Reader)
    }
}
