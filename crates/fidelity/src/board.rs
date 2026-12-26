//! Le tableau : mesurer, comparer, juger.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use crate::defect::Defect;
use crate::error::FidelityError;
use crate::file::{Line, Subject, Tolerance};
use crate::history::Change;
use crate::probe::{Ask, Cost, Curve, Picture, Probe, ProbeError, Reading};
use crate::probes;

/// Durée du tableau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Pour le travail de tous les jours : une seule qualité, sans les essais longs.
    #[default]
    Short,
    /// Avant une version : tout, à chaque préréglage de qualité.
    Full,
}

/// Ce que le tableau doit mesurer.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Court ou complet.
    pub mode: Mode,
    /// Un seul sujet.
    pub subject: Option<String>,
    /// Préréglages de qualité ; vide : « ultra » en mode court, tous en mode complet.
    pub qualities: Vec<String>,
    /// Défaut simulé, pour vérifier que le tableau le voit.
    pub defect: Option<Defect>,
    /// Dossier où chercher les scènes citées par les lignes.
    pub assets: Option<PathBuf>,
}

/// Préréglages mesurés en mode complet.
const QUALITIES: [&str; 4] = ["low", "medium", "high", "ultra"];
/// Préréglage du mode court : celui dont l'image promet d'être juste.
const EVERYDAY: &str = "ultra";

impl Options {
    fn presets(&self) -> Vec<&str> {
        if !self.qualities.is_empty() {
            self.qualities.iter().map(String::as_str).collect()
        } else if self.mode == Mode::Full {
            QUALITIES.to_vec()
        } else {
            vec![EVERYDAY]
        }
    }
}

/// État d'une ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Dans la tolérance.
    Within,
    /// Hors de la tolérance, à une qualité qui ne la promet pas : seule une hausse alerte.
    Followed,
    /// Hors de la tolérance : rouge.
    Outside,
    /// Dans la tolérance, mais l'écart a nettement grandi : rouge.
    Worse,
    /// Le banc a échoué : rouge.
    Failed,
    /// Pas encore branché.
    Pending,
    /// Cette machine ne peut pas la mesurer.
    Unavailable,
    /// Laissée au mode complet.
    Skipped,
}

impl Status {
    /// `true` si la ligne est rouge.
    #[must_use]
    pub fn red(self) -> bool {
        matches!(self, Self::Outside | Self::Worse | Self::Failed)
    }

    /// `true` si la ligne porte une mesure.
    #[must_use]
    pub fn measured(self) -> bool {
        matches!(
            self,
            Self::Within | Self::Followed | Self::Outside | Self::Worse
        )
    }

    /// En français.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Within => "juste",
            Self::Followed => "suivi",
            Self::Outside => "hors tolérance",
            Self::Worse => "écart en hausse",
            Self::Failed => "essai en échec",
            Self::Pending => "pas encore branché",
            Self::Unavailable => "impossible sur cette machine",
            Self::Skipped => "mode complet seulement",
        }
    }
}

/// Jugement d'un sujet, en un mot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Tout est dans la tolérance.
    Faithful,
    /// Aucun écart ne dépasse deux fois sa tolérance.
    Close,
    /// Au moins un écart plus grand, ou un essai en échec.
    Review,
    /// Rien n'a été mesuré.
    Unknown,
}

impl Verdict {
    /// En français.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Faithful => "fidèle",
            Self::Close => "proche",
            Self::Review => "à revoir",
            Self::Unknown => "pas mesuré",
        }
    }
}

/// Une ligne du tableau.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    /// Identifiant complet : « sujet/ligne », « @qualité » en plus si elle compte.
    pub id: String,
    /// Ce qui est comparé.
    pub title: String,
    /// Préréglage de qualité, si le résultat en dépend.
    pub quality: Option<String>,
    /// État.
    pub status: Status,
    /// Unité des valeurs.
    pub unit: String,
    /// Valeur attendue.
    pub expected: Option<f64>,
    /// Plage acceptée.
    pub accept: Option<[f64; 2]>,
    /// Valeur mesurée.
    pub measured: Option<f64>,
    /// Écart à la valeur attendue (à la plage, si elle n'a pas de centre).
    pub gap: Option<f64>,
    /// Écart relatif (%), quand il a un sens.
    pub gap_percent: Option<f64>,
    /// Part de la tolérance employée : 1 = à la limite.
    pub used: Option<f64>,
    /// Temps de calcul, aux mêmes réglages.
    pub cost: Option<Cost>,
    /// D'où vient la valeur attendue.
    pub source: String,
    /// Phase qui branchera la ligne.
    pub phase: Option<u32>,
    /// Vidéo ou image de la référence.
    pub look: Option<String>,
    /// Raison d'une ligne sans mesure.
    pub note: Option<String>,
    /// Évolution depuis la version précédente.
    pub change: Option<Change>,
    /// Courbe.
    pub curve: Option<Curve>,
    /// Images.
    pub pictures: Vec<Picture>,
    /// Dossiers du code mesuré.
    pub sources: Vec<String>,
    /// Durée : une hausse n'alerte pas tant que la tolérance tient.
    #[serde(skip)]
    pub(crate) noisy: bool,
    /// Défaut volontaire en cours : c'est lui la cause d'une ligne rouge.
    #[serde(skip)]
    pub(crate) simulated: Option<Defect>,
}

/// Un sujet et ses lignes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectReport {
    /// Identifiant.
    pub id: String,
    /// Titre.
    pub title: String,
    /// Jugement.
    pub verdict: Verdict,
    /// Le même, en une phrase.
    pub sentence: String,
    /// Fiche de la référence.
    pub sheet: Option<String>,
    /// Lignes.
    pub rows: Vec<Row>,
}

/// Le tableau rempli.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Version du moteur.
    pub engine: String,
    /// Mode.
    pub mode: Mode,
    /// Défaut simulé.
    pub defect: Option<Defect>,
    /// Durée du tableau (s).
    pub seconds: f64,
    /// Sujets.
    pub subjects: Vec<SubjectReport>,
}

/// Références et sondes.
pub struct Board {
    subjects: Vec<Subject>,
    probes: Vec<Box<dyn Probe>>,
}

impl Board {
    /// Références livrées avec le moteur, et sondes qui n'ont pas besoin de carte graphique.
    ///
    /// # Errors
    /// Référence illisible.
    pub fn builtin() -> Result<Self, FidelityError> {
        Self::new(Subject::builtin()?, probes::all())
    }

    /// Tableau de ces références et de ces sondes.
    ///
    /// # Errors
    /// Deux sujets de même identifiant.
    pub fn new(subjects: Vec<Subject>, probes: Vec<Box<dyn Probe>>) -> Result<Self, FidelityError> {
        let mut board = Self {
            subjects: Vec::new(),
            probes,
        };
        board.add_subjects(subjects)?;
        Ok(board)
    }

    /// Ajoute une sonde ; elle remplace celle du même nom.
    pub fn add_probe(&mut self, probe: Box<dyn Probe>) {
        self.probes.retain(|p| p.name() != probe.name());
        self.probes.push(probe);
    }

    /// Ajoute les `.seref` d'un dossier (références d'un jeu). Rend leur nombre.
    ///
    /// # Errors
    /// Fichier illisible, ou sujet déjà pris.
    pub fn add_folder(&mut self, folder: &Path) -> Result<usize, FidelityError> {
        let more = Subject::in_folder(folder)?;
        let count = more.len();
        self.add_subjects(more)?;
        Ok(count)
    }

    /// Ajoute un sujet écrit par le code, comme les images clés d'un projet.
    ///
    /// # Errors
    /// Sujet déjà pris.
    pub fn add_subject(&mut self, subject: Subject) -> Result<(), FidelityError> {
        self.add_subjects(vec![subject])
    }

    fn add_subjects(&mut self, more: Vec<Subject>) -> Result<(), FidelityError> {
        for subject in more {
            if self.subjects.iter().any(|s| s.id == subject.id) {
                return Err(FidelityError::File {
                    path: subject.id,
                    reason: "un autre fichier porte déjà cet `id` de sujet".to_owned(),
                });
            }
            self.subjects.push(subject);
        }
        self.subjects
            .sort_by(|a, b| (a.order, &a.id).cmp(&(b.order, &b.id)));
        Ok(())
    }

    /// Sujets, dans l'ordre du tableau.
    #[must_use]
    pub fn subjects(&self) -> &[Subject] {
        &self.subjects
    }

    /// Mesure et compare. `progress` reçoit le nom de chaque essai qui commence.
    ///
    /// # Errors
    /// Sujet demandé inconnu. Un essai en échec ne coûte que ses lignes.
    pub fn run(
        &mut self,
        options: &Options,
        mut progress: impl FnMut(&str),
    ) -> Result<Report, FidelityError> {
        let start = Instant::now();
        if let Some(asked) = &options.subject
            && !self.subjects.iter().any(|s| s.id == *asked)
        {
            let known: Vec<&str> = self.subjects.iter().map(|s| s.id.as_str()).collect();
            return Err(FidelityError::Subject {
                asked: asked.clone(),
                known: known.join(", "),
            });
        }
        let presets = options.presets();
        let mut subjects = Vec::new();
        for subject in &self.subjects {
            if options.subject.as_ref().is_some_and(|a| *a != subject.id) {
                continue;
            }
            let active = |l: &&Line| l.wired() && (options.mode == Mode::Full || !l.full);
            let mut found: BTreeMap<(String, &str), Outcome> = BTreeMap::new();
            for probe in &mut self.probes {
                let lines: Vec<&Line> = subject
                    .lines
                    .iter()
                    .filter(active)
                    .filter(|l| l.probe_name() == probe.name())
                    .collect();
                if lines.is_empty() {
                    continue;
                }
                let qualities: &[&str] = if probe.per_quality() { &presets } else { &[""] };
                for quality in qualities {
                    progress(&if quality.is_empty() {
                        subject.title.clone()
                    } else {
                        format!("{} ({quality})", subject.title)
                    });
                    let outcome = probe.measure(&Ask {
                        lines: &lines,
                        quality,
                        defect: options.defect,
                        fresh: options.mode == Mode::Full,
                        assets: options.assets.as_deref(),
                    });
                    found.insert(((*quality).to_owned(), probe.name()), outcome);
                }
            }
            let mut rows = Vec::new();
            for line in &subject.lines {
                let blank = |quality: &str| Row::blank(subject, line, quality);
                if !line.wired() {
                    let mut row = blank("");
                    row.status = Status::Pending;
                    rows.push(row);
                    continue;
                }
                if !active(&line) {
                    let mut row = blank("");
                    row.status = Status::Skipped;
                    rows.push(row);
                    continue;
                }
                let Some(probe) = self.probes.iter().find(|p| p.name() == line.probe_name()) else {
                    let names: Vec<&str> = self.probes.iter().map(|p| p.name()).collect();
                    let mut row = blank("");
                    row.status = Status::Unavailable;
                    row.note = Some(format!(
                        "sonde « {} » absente ici ; sondes : {}",
                        line.probe_name(),
                        names.join(", ")
                    ));
                    rows.push(row);
                    continue;
                };
                for ((quality, _), outcome) in found.iter().filter(|((_, n), _)| *n == probe.name())
                {
                    let mut row = blank(quality);
                    row.sources = probe.sources().iter().map(|s| (*s).to_owned()).collect();
                    row.fill(line, outcome, options.defect);
                    rows.push(row);
                }
            }
            subjects.push(SubjectReport::new(subject, rows));
        }
        Ok(Report {
            engine: env!("CARGO_PKG_VERSION").to_owned(),
            mode: options.mode,
            defect: options.defect,
            seconds: start.elapsed().as_secs_f64(),
            subjects,
        })
    }
}

type Outcome = Result<Vec<Reading>, ProbeError>;

impl Line {
    fn probe_name(&self) -> &str {
        self.probe.as_deref().unwrap_or(probes::SCENE)
    }

    /// Nom de la mesure attendue : celle de la sonde, ou la ligne elle-même pour une scène.
    pub(crate) fn measure_name(&self) -> &str {
        self.measure.as_deref().unwrap_or(&self.id)
    }
}

impl Row {
    fn blank(subject: &Subject, line: &Line, quality: &str) -> Self {
        let id = format!("{}/{}", subject.id, line.id);
        Self {
            id: if quality.is_empty() {
                id
            } else {
                format!("{id}@{quality}")
            },
            title: line.title.clone(),
            quality: (!quality.is_empty()).then(|| quality.to_owned()),
            status: Status::Failed,
            unit: line.unit.clone(),
            expected: line.expected,
            accept: line.accept,
            measured: None,
            gap: None,
            gap_percent: None,
            used: None,
            cost: None,
            source: line.source.clone(),
            phase: line.phase,
            look: line.look.clone(),
            note: None,
            change: None,
            curve: None,
            pictures: Vec::new(),
            sources: Vec::new(),
            noisy: line.noisy,
            simulated: None,
        }
    }

    fn fill(&mut self, line: &Line, outcome: &Outcome, defect: Option<Defect>) {
        let readings = match outcome {
            Ok(r) => r,
            Err(e) => {
                self.status = match e {
                    ProbeError::Unavailable(_) => Status::Unavailable,
                    ProbeError::Failed(_) => Status::Failed,
                };
                self.note = Some(e.to_string());
                return;
            }
        };
        let name = line.measure_name();
        let Some(reading) = readings.iter().find(|r| r.measure == name) else {
            let known: Vec<&str> = readings.iter().map(|r| r.measure.as_str()).collect();
            self.note = Some(format!(
                "mesure « {name} » inconnue ; mesures de cette sonde : {}",
                known.join(", ")
            ));
            return;
        };
        self.expected = line.expected.or(reading.expected);
        self.cost = reading.cost;
        self.simulated = defect.filter(|_| reading.faulty);
        self.curve.clone_from(&reading.curve);
        self.pictures.clone_from(&reading.pictures);
        if !reading.value.is_finite() {
            self.note = Some("le banc n'a pas trouvé de valeur".to_owned());
            return;
        }
        self.measured = Some(reading.value);
        let tolerance = line.tolerance().ok().flatten().or(reading.tolerance);
        let Some((gap, used)) = judge(reading.value, self.expected, self.accept, tolerance) else {
            self.note = Some("ni la ligne ni le banc ne donnent de tolérance".to_owned());
            return;
        };
        self.gap = Some(gap);
        self.gap_percent = self
            .expected
            .filter(|e| e.abs() > f64::EPSILON)
            .map(|e| 100.0 * gap / e.abs());
        self.used = Some(used);
        let promised = line.promised.is_empty()
            || self
                .quality
                .as_ref()
                .is_none_or(|q| line.promised.contains(q));
        self.status = if used <= 1.0 {
            Status::Within
        } else if !promised {
            Status::Followed
        } else {
            Status::Outside
        };
    }
}

/// Écart, et part de la tolérance qu'il emploie.
fn judge(
    value: f64,
    expected: Option<f64>,
    accept: Option<[f64; 2]>,
    tolerance: Option<Tolerance>,
) -> Option<(f64, f64)> {
    if let Some([low, high]) = accept {
        // Sans valeur visée, toute la plage se vaut : l'écart part de son bord.
        let (from, to) = expected.map_or((low, high), |e| (e, e));
        let width = high - low;
        return Some(if value > to {
            let room = high - to;
            let used = if room > 0.0 {
                (value - to) / room
            } else {
                1.0 + (value - high) / width
            };
            (value - to, used)
        } else if value < from {
            let room = from - low;
            let used = if room > 0.0 {
                (from - value) / room
            } else {
                1.0 + (low - value) / width
            };
            (from - value, used)
        } else {
            (0.0, 0.0)
        });
    }
    let expected = expected?;
    let gap = (value - expected).abs();
    let room = match tolerance? {
        Tolerance::Percent(p) => expected.abs() * p / 100.0,
        Tolerance::Absolute(a) => a,
    };
    // Aucun écart permis (« zéro caisse déplacée ») : le moindre écart est hors tolérance.
    let used = if room > 0.0 {
        gap / room
    } else if gap == 0.0 {
        0.0
    } else {
        1.0 + gap
    };
    Some((gap, used))
}

impl SubjectReport {
    fn new(subject: &Subject, rows: Vec<Row>) -> Self {
        let mut report = Self {
            id: subject.id.clone(),
            title: subject.title.clone(),
            verdict: Verdict::Unknown,
            sentence: String::new(),
            sheet: subject.sheet.clone(),
            rows,
        };
        report.conclude();
        report
    }

    /// Refait le jugement d'après l'état des lignes.
    pub(crate) fn conclude(&mut self) {
        let count = |f: fn(Status) -> bool| self.rows.iter().filter(|r| f(r.status)).count();
        let measured = count(Status::measured) + count(|s| s == Status::Failed);
        let red = count(Status::red);
        let far = self.rows.iter().any(|r| {
            r.status == Status::Failed || r.status.red() && r.used.is_some_and(|u| u > 2.0)
        });
        self.verdict = match (measured, red) {
            (0, _) => Verdict::Unknown,
            (_, 0) => Verdict::Faithful,
            _ if far => Verdict::Review,
            _ => Verdict::Close,
        };
        let worst = self.rows.iter().filter(|r| r.status.red()).max_by(|a, b| {
            let rank = |r: &Row| r.used.unwrap_or(f64::INFINITY);
            rank(a).total_cmp(&rank(b))
        });
        let mut text = match (self.verdict, worst) {
            (Verdict::Unknown, _) => {
                let why = self.rows.iter().find_map(|r| match r.status {
                    Status::Unavailable => r.note.clone(),
                    Status::Skipped => Some("essais longs, en mode complet seulement".to_owned()),
                    _ => None,
                });
                match (why, self.rows.iter().find_map(|r| r.phase)) {
                    (Some(why), _) => format!("Pas mesuré : {why}."),
                    (None, Some(phase)) => format!("Pas encore branché : phase {phase}."),
                    (None, None) => "Aucune référence.".to_owned(),
                }
            }
            (Verdict::Faithful, _) if measured == 1 => {
                "Fidèle : la mesure est dans sa tolérance.".to_owned()
            }
            (Verdict::Faithful, _) => {
                format!("Fidèle : les {measured} mesures sont dans leur tolérance.")
            }
            (verdict, Some(row)) => {
                let head = if verdict == Verdict::Close {
                    "Proche"
                } else {
                    "À revoir"
                };
                format!(
                    "{head} : {red} mesure{} sur {measured} à regarder, d'abord « {} » ({}).",
                    if red > 1 { "s" } else { "" },
                    row.title,
                    row.complaint()
                )
            }
            (_, None) => String::new(),
        };
        let pending = count(|s| s == Status::Pending);
        if pending > 0 && self.verdict != Verdict::Unknown {
            text.push_str(&format!(
                " {pending} référence{} pas encore branchée{}.",
                if pending > 1 { "s" } else { "" },
                if pending > 1 { "s" } else { "" }
            ));
        }
        self.sentence = text;
    }
}

impl Row {
    /// Cause probable d'une ligne rouge : ce qui a changé depuis la dernière mesure juste.
    #[must_use]
    pub fn cause(&self) -> String {
        if let Some(defect) = self.simulated {
            return format!("défaut volontaire « {} »", defect.name());
        }
        match &self.change {
            Some(change) if change.commits.is_empty() => format!(
                "rien n'a changé dans {} depuis la version {}",
                self.sources.join(", "),
                change.version
            ),
            Some(change) => change.commits.join(" ; "),
            None => self.note.clone().unwrap_or_else(|| {
                "aucune mesure juste gardée sur cette machine : l'écart est peut-être ancien"
                    .to_owned()
            }),
        }
    }

    /// Ce qui ne va pas, en quelques mots.
    #[must_use]
    pub fn complaint(&self) -> String {
        match (self.status, self.used, &self.change) {
            (Status::Outside, Some(used), _) if used < 1.1 => {
                format!("écart à {} de la tolérance", share(used))
            }
            (Status::Outside, Some(used), _) => {
                format!("écart de {} fois la tolérance", number(used))
            }
            (Status::Worse, Some(used), Some(change)) => format!(
                "écart en hausse, de {} à {} % de la tolérance",
                number(change.used * 100.0),
                number(used * 100.0)
            ),
            _ => self
                .note
                .clone()
                .unwrap_or_else(|| self.status.text().to_owned()),
        }
    }
}

impl Report {
    /// Toutes les lignes.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.subjects.iter().flat_map(|s| &s.rows)
    }

    /// Lignes rouges.
    pub fn red(&self) -> impl Iterator<Item = &Row> {
        self.rows().filter(|r| r.status.red())
    }

    /// Le résultat en une phrase.
    #[must_use]
    pub fn summary(&self) -> String {
        let count = |f: fn(Status) -> bool| self.rows().filter(|r| f(r.status)).count();
        let (measured, red) = (count(Status::measured), count(Status::red));
        let mut text = if red == 0 {
            format!("moteur fidèle : {measured} mesures dans leur tolérance")
        } else {
            format!("{red} ligne(s) rouge(s) sur {measured} mesures")
        };
        for (n, what) in [
            (count(|s| s == Status::Pending), "pas encore branchées"),
            (
                count(|s| s == Status::Unavailable),
                "impossibles sur cette machine",
            ),
            (count(|s| s == Status::Skipped), "laissées au mode complet"),
        ] {
            if n > 0 {
                text.push_str(&format!(", {n} {what}"));
            }
        }
        text
    }
}

/// Part de la tolérance en pour cent. Un dépassement très faible garde deux
/// décimales : arrondi à « 100 % », il aurait l'air juste.
#[must_use]
pub(crate) fn share(used: f64) -> String {
    if used > 1.0 && used < 1.01 {
        let percent = (used * 10_000.0).ceil() / 100.0;
        format!("{percent:.2} %").replace('.', ",")
    } else {
        format!("{} %", number(used * 100.0))
    }
}

/// Nombre court, à trois chiffres utiles.
#[must_use]
pub(crate) fn number(v: f64) -> String {
    if v == 0.0 {
        return "0".to_owned();
    }
    let size = v.abs().log10().floor();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let decimals = (2.0 - size).clamp(0.0, 6.0) as usize;
    let text = format!("{v:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    text.replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn a_tiny_overshoot_never_reads_as_the_limit() {
        assert_eq!(share(0.995), "99,5 %");
        assert_eq!(share(1.0), "100 %");
        assert_eq!(share(1.000_001), "100,01 %");
        assert_eq!(share(1.002_76), "100,28 %");
        assert_eq!(share(2.41), "241 %");
    }
}
