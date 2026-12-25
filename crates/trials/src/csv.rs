//! Les CSV de référence (`docs/reference-physique/csv`), lus par nom de colonne.

/// Une ligne sur soixante par seconde : `t = image / 60`.
pub(crate) const FRAMES: f64 = 60.0;

/// Fichier de référence.
pub(crate) struct Csv {
    columns: Vec<&'static str>,
    rows: Vec<Vec<&'static str>>,
}

macro_rules! file {
    ($name:literal) => {
        include_str!(concat!("../../../docs/reference-physique/csv/", $name))
    };
}

/// Texte du CSV d'un essai. Celui des caisses (« 07 ») n'est pas embarqué : le moteur n'a pas à
/// les poser au même endroit que lui.
fn text(trial: &str) -> &'static str {
    match trial {
        "01" => file!("01_chute_vide_air.csv"),
        "02" => file!("02_rebonds.csv"),
        "03" => file!("03_gravite_mondes.csv"),
        "04" => file!("04_frottement.csv"),
        "05" => file!("05_pente_inertie.csv"),
        "06" => file!("06_tir_trainee.csv"),
        "08" => file!("08_flottaison.csv"),
        "09" => file!("09_portance_decollage.csv"),
        "10" => file!("10_decrochage.csv"),
        _ => "",
    }
}

/// Assiette imposée à l'avion (°), image par image. À part de [`Csv::of`] : un jeu ne garde
/// ainsi que ces deux fichiers-là dans son programme.
pub(crate) fn attitude(take_off: bool) -> Vec<f64> {
    let text = if take_off {
        file!("09_portance_decollage.csv")
    } else {
        file!("10_decrochage.csv")
    };
    Csv::parse(text).series(&[], "assiette_deg")
}

impl Csv {
    pub(crate) fn of(trial: &str) -> Self {
        Self::parse(text(trial))
    }

    fn parse(text: &'static str) -> Self {
        let mut lines = text.lines().map(|l| l.trim().split(',').collect());
        Self {
            columns: lines.next().unwrap_or_default(),
            rows: lines.collect(),
        }
    }

    fn rank(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| *c == name)
    }

    /// Colonne `value`, image par image, des lignes dont chaque colonne citée a cette valeur.
    pub(crate) fn series(&self, which: &[(&str, &str)], value: &str) -> Vec<f64> {
        let Some(at) = self.rank(value) else {
            return Vec::new();
        };
        let keys: Vec<(usize, &str)> = which
            .iter()
            .filter_map(|(name, wanted)| Some((self.rank(name)?, *wanted)))
            .collect();
        self.rows
            .iter()
            .filter(|row| keys.iter().all(|(i, wanted)| row.get(*i) == Some(wanted)))
            .filter_map(|row| row.get(at)?.parse().ok())
            .collect()
    }
}

/// Valeur d'une série à l'instant `t` (s), entre deux images.
pub(crate) fn at(series: &[f64], t: f64) -> f64 {
    let place = (t * FRAMES).max(0.0);
    let i = place.floor() as usize;
    match (series.get(i), series.get(i + 1)) {
        (Some(a), Some(b)) => a + (b - a) * place.fract(),
        _ => series.last().copied().unwrap_or(f64::NAN),
    }
}
