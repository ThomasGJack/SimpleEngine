//! Phase 121 — profils photométriques IES (norme ANSI/IES LM-63) : la répartition de lumière
//! mesurée d'un vrai luminaire, donnée par son fabricant.
//!
//! La lecture couvre les goniophotométries de type C (luminaires courants) ; les angles
//! verticaux partent du nadir (0° = vers le bas, axe de la lampe) jusqu'au zénith (180°).

/// Lignes du tableau : directions autour de l'axe.
pub const PROFILE_ROWS: usize = 16;
/// Colonnes : angle depuis l'axe, de 0 à 180°.
pub const PROFILE_STEPS: usize = 64;

/// Répartition de lumière d'un luminaire.
#[derive(Debug, Clone, PartialEq)]
pub struct LightProfile {
    /// Intensité relative (1 = la plus forte), [`PROFILE_ROWS`] × [`PROFILE_STEPS`].
    pub table: Vec<f32>,
    /// Intensité la plus forte, en candelas, d'après le fichier.
    pub candela: f32,
    /// Flux total, en lumens, intégré sur les mesures.
    pub lumens: f32,
}

/// Fichier IES illisible.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum IesError {
    /// Ligne `TILT=` absente.
    #[error("fichier IES sans ligne « TILT= » : ce n'est pas un profil LM-63")]
    NoTilt,
    /// Inclinaison décrite dans un autre fichier.
    #[error("« {0} » n'est pas géré, valeurs acceptées : TILT=NONE et TILT=INCLUDE")]
    Tilt(String),
    /// Nombre manquant ou illisible.
    #[error("nombre n° {index} illisible ou absent ({what})")]
    Number {
        /// Rang du nombre après la ligne `TILT`.
        index: usize,
        /// Ce qu'il devait décrire.
        what: &'static str,
    },
    /// Type de goniophotométrie inconnu.
    #[error("photométrie de type {0} non gérée, seul le type C (1) l'est")]
    Type(i64),
    /// Taille ou angles impossibles.
    #[error("{0}")]
    Shape(String),
}

struct Numbers<'a> {
    words: Vec<&'a str>,
    at: usize,
}

impl Numbers<'_> {
    fn next(&mut self, what: &'static str) -> Result<f32, IesError> {
        let index = self.at + 1;
        let value = self
            .words
            .get(self.at)
            .and_then(|w| w.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .ok_or(IesError::Number { index, what })?;
        self.at += 1;
        Ok(value)
    }

    fn list(&mut self, count: usize, what: &'static str) -> Result<Vec<f32>, IesError> {
        (0..count).map(|_| self.next(what)).collect()
    }
}

/// Valeur de `table` (croissante dans `angles`) à `x`, interpolée ; `None` hors des mesures.
fn sample(angles: &[f32], x: f32) -> Option<(usize, usize, f32)> {
    let (first, last) = (*angles.first()?, *angles.last()?);
    if x < first - 1e-3 || x > last + 1e-3 {
        return None;
    }
    let high = angles.partition_point(|a| *a < x).min(angles.len() - 1);
    let low = high.saturating_sub(1);
    let span = angles[high] - angles[low];
    let f = if span > 0.0 {
        ((x - angles[low]) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some((low, high, f))
}

/// Angle horizontal ramené dans les mesures selon la symétrie du luminaire.
fn fold(turn: f32, last: f32) -> f32 {
    let turn = turn.rem_euclid(360.0);
    if last <= 0.5 {
        0.0
    } else if last <= 90.5 {
        let t = turn % 180.0;
        if t > 90.0 { 180.0 - t } else { t }
    } else if last <= 180.5 {
        if turn > 180.0 { 360.0 - turn } else { turn }
    } else {
        turn
    }
}

impl LightProfile {
    /// Lit un fichier IES (LM-63-1986 à 2019).
    ///
    /// # Errors
    /// [`IesError`] : ce qui manque ou n'est pas géré.
    pub fn parse(text: &str) -> Result<Self, IesError> {
        let mut lines = text.lines();
        let tilt = lines
            .find_map(|l| l.trim().strip_prefix("TILT="))
            .ok_or(IesError::NoTilt)?
            .trim();
        let rest: Vec<&str> = lines.collect();
        let rest = rest.join(" ");
        let mut n = Numbers {
            words: rest
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|w| !w.is_empty())
                .collect(),
            at: 0,
        };
        match tilt {
            "NONE" => {}
            "INCLUDE" => {
                n.next("position de la lampe")?;
                let pairs = n.next("nombre d'inclinaisons")?.max(0.0) as usize;
                n.list(pairs.min(1000) * 2, "inclinaisons")?;
            }
            other => return Err(IesError::Tilt(other.to_owned())),
        }
        n.next("nombre de lampes")?;
        n.next("lumens par lampe")?;
        let multiplier = n.next("facteur des candelas")?;
        let vertical = n.next("nombre d'angles verticaux")? as usize;
        let horizontal = n.next("nombre d'angles horizontaux")? as usize;
        let kind = n.next("type de photométrie")? as i64;
        n.list(4, "unité et dimensions")?;
        let ballast = n.next("facteur du ballast")?;
        n.list(2, "facteur d'usage et puissance")?;
        if kind != 1 {
            return Err(IesError::Type(kind));
        }
        if !(1..=1000).contains(&vertical) || !(1..=1000).contains(&horizontal) {
            return Err(IesError::Shape(format!(
                "{vertical} angles verticaux et {horizontal} horizontaux : 1 à 1000 attendus"
            )));
        }
        let down = n.list(vertical, "angles verticaux")?;
        let around = n.list(horizontal, "angles horizontaux")?;
        if !down.is_sorted() || !around.is_sorted() {
            return Err(IesError::Shape(
                "les angles doivent aller en croissant".to_owned(),
            ));
        }
        let candela = n.list(vertical * horizontal, "candelas")?;
        let last = around[horizontal - 1];
        let at = |down_angle: f32, turn: f32| -> f32 {
            let Some((v0, v1, fv)) = sample(&down, down_angle) else {
                return 0.0;
            };
            let folded = fold(turn, last).clamp(around[0], last);
            let (h0, h1, fh) = sample(&around, folded).unwrap_or((0, 0, 0.0));
            let get = |h: usize, v: usize| candela[h * vertical + v];
            let near = get(h0, v0) * (1.0 - fv) + get(h0, v1) * fv;
            let far = get(h1, v0) * (1.0 - fv) + get(h1, v1) * fv;
            ((near * (1.0 - fh) + far * fh) * multiplier * ballast).max(0.0)
        };
        let mut table = Vec::with_capacity(PROFILE_ROWS * PROFILE_STEPS);
        for row in 0..PROFILE_ROWS {
            let turn = 360.0 * row as f32 / PROFILE_ROWS as f32;
            for step in 0..PROFILE_STEPS {
                table.push(at(180.0 * step as f32 / (PROFILE_STEPS - 1) as f32, turn));
            }
        }
        let strongest = table.iter().copied().fold(0.0, f32::max);
        if strongest <= 0.0 {
            return Err(IesError::Shape(
                "toutes les intensités sont nulles".to_owned(),
            ));
        }
        // Flux : somme des candelas × angle solide, sur une grille fine.
        const FINE: usize = 720;
        let mut lumens = 0.0f64;
        for i in 0..FINE {
            let a = (i as f64 + 0.5) / FINE as f64 * std::f64::consts::PI;
            let ring = 2.0 * std::f64::consts::PI * a.sin() * std::f64::consts::PI / FINE as f64;
            let mean = (0..48)
                .map(|k| f64::from(at(a.to_degrees() as f32, k as f32 * 7.5)))
                .sum::<f64>()
                / 48.0;
            lumens += mean * ring;
        }
        for v in &mut table {
            *v /= strongest;
        }
        Ok(Self {
            table,
            candela: strongest,
            lumens: lumens as f32,
        })
    }

    /// Flux (lumens) d'une lampe dont l'intensité la plus forte vaut 1 candela.
    #[must_use]
    pub fn lumens_per_candela(&self) -> f32 {
        self.lumens / self.candela
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const HEAD: &str = "IESNA:LM-63-2002\n[MANUFAC] essai\nTILT=NONE\n";

    #[test]
    fn a_uniform_lamp_gives_four_pi() {
        let text = format!("{HEAD}1 -1 1 2 1 1 2 0 0 0 1 1 10\n0 180\n0\n100 100\n");
        let p = LightProfile::parse(&text).unwrap();
        assert!((p.candela - 100.0).abs() < 1e-3);
        assert!(
            (p.lumens - 400.0 * std::f32::consts::PI).abs() < 0.5,
            "{}",
            p.lumens
        );
        assert!(p.table.iter().all(|v| (*v - 1.0).abs() < 1e-5));
    }

    #[test]
    fn a_downlight_lights_only_below_and_keeps_its_symmetry() {
        // 0 à 90° mesurés, quatre quarts identiques, deux fois plus fort de côté que de face.
        let text =
            format!("{HEAD}1 1000 2 3 2 1 2 0 0 0 1 1 10\n0 45 90\n0 90\n10 10 0\n20 20 0\n");
        let p = LightProfile::parse(&text).unwrap();
        assert!((p.candela - 40.0).abs() < 1e-3);
        let at = |row: usize, step: usize| p.table[row * PROFILE_STEPS + step];
        assert!((at(0, 0) - 0.5).abs() < 1e-5);
        assert!((at(4, 0) - 1.0).abs() < 1e-5);
        assert_eq!(at(12, 5), at(4, 5));
        assert_eq!(at(8, 5), at(0, 5));
        assert_eq!(at(4, PROFILE_STEPS - 1), 0.0);
    }

    #[test]
    fn errors_say_what_is_wrong() {
        assert_eq!(LightProfile::parse("bonjour"), Err(IesError::NoTilt));
        let short = LightProfile::parse(&format!("{HEAD}1 1000 1 3"));
        assert!(
            short
                .unwrap_err()
                .to_string()
                .contains("angles horizontaux")
        );
        let kind = format!("{HEAD}1 1 1 1 1 2 2 0 0 0 1 1 10\n0\n0\n5\n");
        assert_eq!(LightProfile::parse(&kind), Err(IesError::Type(2)));
    }
}
