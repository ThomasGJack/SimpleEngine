//! Phase 94 — Tamis 4 : modèles en mémoire vidéo sous un budget.
//!
//! Chaque modèle chargé garde une copie en mémoire vive (maillages, matériaux et une
//! pyramide de ses images, moitié de côté à chaque niveau). Le planificateur
//! ([`ResidencyPlanner`]) décide à chaque image, d'après ce que les vues ont trié :
//!
//! - quels modèles envoyer (ou renvoyer) au GPU, à quel niveau de texture, en commençant
//!   par les plus gros à l'écran, sans dépasser un débit d'envoi par image (pas de
//!   saccade) ;
//! - quels modèles décharger de la mémoire vidéo quand le budget serait dépassé : d'abord
//!   ceux qui ne sont plus vus depuis `keep_seconds` (le plus ancien d'abord), puis les
//!   textures plus fines que nécessaire, puis les autres modèles non vus, enfin les
//!   textures des modèles vus les moins importants (niveau plus grossier, jamais de
//!   géométrie qui disparaît à l'écran).
//!
//! « Niveau » = niveau de mip résident : 0 = image d'origine, 1 = moitié de côté, etc.
//! Le module est indépendant du GPU (testé sans carte graphique).

use serde::Serialize;

use crate::ImageData;

/// Attente (s) avant de réaffiner un modèle dont les textures viennent d'être rendues
/// plus grossières, et avant de dégrader un modèle qui vient d'être affiné : évite les
/// allers-retours (envoi, réduction, envoi…) quand le budget est serré.
const SETTLE_SECONDS: f64 = 2.0;

/// Côté minimal d'une image réduite (en dessous, on garde ce niveau).
pub const MIN_STREAMED_SIDE: u32 = 32;

/// Ce que les vues de l'image demandent pour un modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelNeed {
    /// Vu par la caméra cette image.
    pub visible: bool,
    /// Demi-diamètre maximal à l'écran (pixels) parmi ses instances vues ou proches.
    pub pixels: f32,
    /// Pixels d'écran que couvre un mètre du modèle, au plus près de la caméra.
    pub per_meter: f32,
}

/// Action décidée par le planificateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResidencyAction {
    /// Envoyer le modèle (maillages et textures) au GPU au niveau donné, ou changer le
    /// niveau de ses textures s'il est déjà résident.
    Load {
        /// Indice du modèle.
        model: u32,
        /// Niveau de mip des textures.
        level: u8,
    },
    /// Libérer toute la mémoire vidéo du modèle (il reste en mémoire vive).
    Evict {
        /// Indice du modèle.
        model: u32,
    },
}

/// Un modèle suivi par le planificateur.
#[derive(Debug, Clone, PartialEq)]
struct Slot {
    /// Jamais déchargé (maillage modifié hors du moteur de rendu, pas de copie CPU…).
    pinned: bool,
    /// Octets des maillages (sommets, indices, peau, blend shapes).
    mesh_bytes: u64,
    /// Octets de toutes les textures, par niveau (indice = niveau).
    tex_bytes: Vec<u64>,
    /// Pixels d'image par mètre du modèle au niveau 0, pour son image la plus fine (0 = pas de
    /// texture).
    density: f32,
    /// Niveau résident ; `None` = déchargé.
    resident: Option<u8>,
    /// Dernière fois (s) où le modèle était vu ou proche.
    last_seen: f64,
    /// Dernière fois (s) où ses textures ont été rendues plus grossières.
    coarsened_at: f64,
    /// Dernière fois (s) où il a été envoyé ou affiné.
    refined_at: f64,
    /// Besoin de l'image en cours.
    need: Option<ModelNeed>,
}

impl Slot {
    fn bytes_at(&self, level: Option<u8>) -> u64 {
        level.map_or(0, |l| {
            self.mesh_bytes + self.tex_bytes.get(l as usize).copied().unwrap_or(0)
        })
    }

    fn max_level(&self) -> u8 {
        self.tex_bytes.len().saturating_sub(1) as u8
    }

    /// Niveau de texture voulu pour `per_meter` pixels d'écran par mètre : le plus réduit qui
    /// garde au moins un pixel d'image par pixel d'écran.
    fn wanted_level(&self, per_meter: f32) -> u8 {
        if self.density <= 0.0 || self.tex_bytes.len() <= 1 {
            return 0;
        }
        let ratio = self.density / per_meter.max(1e-3);
        let level = if ratio > 1.0 {
            ratio.log2().floor()
        } else {
            0.0
        };
        (level as u8).min(self.max_level())
    }
}

/// Réglages du planificateur pour une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResidencyLimits {
    /// Budget de mémoire vidéo des modèles, en octets.
    pub budget: u64,
    /// Octets envoyés au GPU par image au plus (un envoi plus gros passe seul).
    pub upload_per_frame: u64,
    /// Un modèle non vu depuis moins longtemps n'est déchargé qu'en dernier recours.
    pub keep_seconds: f64,
}

/// État du streaming après une image (profil, outil MCP `get_render_profile`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StreamingStats {
    /// Streaming actif.
    pub enabled: bool,
    /// Budget de mémoire vidéo des modèles, en Mo.
    pub budget_mb: f32,
    /// Mémoire vidéo occupée par les modèles, en Mo.
    pub resident_mb: f32,
    /// Plus haute occupation vue depuis le chargement, en Mo.
    pub peak_mb: f32,
    /// Ce qu'occuperaient tous les modèles à pleine résolution, en Mo.
    pub full_mb: f32,
    /// Ce que l'écran peut montrer des modèles vus ou proches, en Mo.
    pub useful_mb: f32,
    /// Modèles suivis.
    pub models: u32,
    /// Modèles en mémoire vidéo.
    pub resident_models: u32,
    /// Modèles déchargés (en mémoire vive seulement).
    pub evicted_models: u32,
    /// Modèles vus dont les textures sont plus grossières que voulu (budget serré).
    pub degraded_models: u32,
    /// Modèles vus ou proches pas encore en mémoire vidéo (envoi en attente).
    pub pending_models: u32,
    /// Octets envoyés cette image, en Mo.
    pub uploaded_mb: f32,
    /// Envois depuis le chargement.
    pub loads_total: u64,
    /// Déchargements depuis le chargement.
    pub evictions_total: u64,
    /// Le budget ne suffit même pas aux modèles vus (géométrie seule).
    pub over_budget: bool,
}

/// Planificateur de la mémoire vidéo des modèles (voir le module).
#[derive(Debug, Clone, Default)]
pub struct ResidencyPlanner {
    slots: Vec<Slot>,
    /// Instant de la dernière planification (s).
    now: f64,
    peak: u64,
    loads_total: u64,
    evictions_total: u64,
    last: StreamingStats,
}

const MB: f32 = 1024.0 * 1024.0;

impl ResidencyPlanner {
    /// Ajoute un modèle, résident au niveau 0 (juste envoyé) ou déchargé (`resident`
    /// faux : sera envoyé quand une vue le demandera). Renvoie son indice.
    /// `tex_bytes[l]` = octets de ses textures au niveau `l` (au moins un élément).
    pub fn add(
        &mut self,
        (mesh_bytes, tex_bytes, density): (u64, Vec<u64>, f32),
        pinned: bool,
        resident: bool,
    ) -> u32 {
        let tex_bytes = if tex_bytes.is_empty() {
            vec![0]
        } else {
            tex_bytes
        };
        self.slots.push(Slot {
            pinned,
            mesh_bytes,
            tex_bytes,
            density,
            resident: (resident || pinned).then_some(0),
            last_seen: f64::NEG_INFINITY,
            coarsened_at: f64::NEG_INFINITY,
            refined_at: f64::NEG_INFINITY,
            need: None,
        });
        let index = self.slots.len() as u32 - 1;
        self.peak = self.peak.max(self.resident_bytes());
        index
    }

    /// Nouvelles tailles des textures d'un modèle, par niveau ; son niveau reste le même.
    pub fn resize(&mut self, model: u32, tex_bytes: Vec<u64>) {
        if let Some(s) = self.slots.get_mut(model as usize)
            && !tex_bytes.is_empty()
        {
            s.tex_bytes = tex_bytes;
            let most = s.max_level();
            s.resident = s.resident.map(|level| level.min(most));
        }
    }

    /// Octets du modèle `model` à pleine résolution (maillages et textures).
    #[must_use]
    pub fn full_bytes(&self, model: u32) -> u64 {
        self.slots
            .get(model as usize)
            .map_or(0, |s| s.bytes_at(Some(0)))
    }

    /// Empêche le déchargement d'un modèle (ex. sommets modifiés par une simulation GPU).
    pub fn pin(&mut self, model: u32) {
        if let Some(s) = self.slots.get_mut(model as usize) {
            s.pinned = true;
        }
    }

    /// Niveau résident d'un modèle (`None` = déchargé ou inconnu).
    #[must_use]
    pub fn resident(&self, model: u32) -> Option<u8> {
        self.slots.get(model as usize).and_then(|s| s.resident)
    }

    /// Octets du modèle `model` en mémoire vidéo.
    #[must_use]
    pub fn bytes(&self, model: u32) -> u64 {
        (self.slots.get(model as usize)).map_or(0, |s| s.bytes_at(s.resident))
    }

    /// Octets en mémoire vidéo.
    #[must_use]
    pub fn resident_bytes(&self) -> u64 {
        self.slots.iter().map(|s| s.bytes_at(s.resident)).sum()
    }

    /// Note le besoin d'un modèle pour l'image en cours (garde le plus exigeant).
    pub fn need(&mut self, model: u32, need: ModelNeed) {
        if let Some(s) = self.slots.get_mut(model as usize) {
            s.need = Some(match s.need {
                Some(old) => ModelNeed {
                    visible: old.visible || need.visible,
                    pixels: old.pixels.max(need.pixels),
                    per_meter: old.per_meter.max(need.per_meter),
                },
                None => need,
            });
        }
    }

    /// Confirme qu'une action a été appliquée (l'appelant l'a faite sur le GPU).
    pub fn applied(&mut self, action: ResidencyAction) {
        match action {
            ResidencyAction::Load { model, level } => {
                let now = self.now;
                if let Some(s) = self.slots.get_mut(model as usize) {
                    let level = level.min(s.max_level());
                    match s.resident {
                        Some(old) if old < level => s.coarsened_at = now,
                        _ => s.refined_at = now,
                    }
                    s.resident = Some(level);
                    self.loads_total += 1;
                }
            }
            ResidencyAction::Evict { model } => {
                if let Some(s) = self.slots.get_mut(model as usize) {
                    s.resident = None;
                    self.evictions_total += 1;
                }
            }
        }
        self.peak = self.peak.max(self.resident_bytes());
    }

    /// Décide des envois et déchargements de l'image (à appliquer dans l'ordre, puis à
    /// confirmer par [`Self::applied`]). Efface les besoins notés.
    pub fn plan(&mut self, now: f64, limits: ResidencyLimits) -> Vec<ResidencyAction> {
        self.now = now;
        for s in &mut self.slots {
            if s.need.is_some() {
                s.last_seen = now;
            }
        }
        // Copie de travail des niveaux (les actions sont confirmées plus tard).
        let mut level: Vec<Option<u8>> = self.slots.iter().map(|s| s.resident).collect();
        let mut total: u64 = self.slots.iter().map(|s| s.bytes_at(s.resident)).sum();
        let mut actions = Vec::new();
        let mut uploaded = 0u64;
        let mut over_budget = false;

        // Demandes : modèles vus ou proches qui manquent ou ont des textures trop
        // grossières. Les plus gros à l'écran d'abord (les vus avant les proches).
        let mut wanted: Vec<(u32, u8, f32, bool)> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let need = s.need?;
                let target = s.wanted_level(need.per_meter);
                let missing = match s.resident {
                    None => true,
                    Some(l) => l > target && now - s.coarsened_at >= SETTLE_SECONDS,
                };
                missing.then_some((i as u32, target, need.pixels, need.visible))
            })
            .collect();
        wanted.sort_by(|a, b| b.3.cmp(&a.3).then(b.2.total_cmp(&a.2)));

        for &(model, target, pixels, visible) in &wanted {
            let i = model as usize;
            if uploaded >= limits.upload_per_frame && uploaded > 0 {
                break;
            }
            // Du niveau voulu au plus grossier : le premier qui tient dans le budget.
            let slot = &self.slots[i];
            let current = slot.bytes_at(level[i]);
            let mut chosen = None;
            for l in target..=slot.max_level() {
                if level[i].is_some_and(|r| r <= l) {
                    break; // déjà au moins aussi fin
                }
                let cost = slot.bytes_at(Some(l));
                let free_needed = (total + cost)
                    .saturating_sub(current)
                    .saturating_sub(limits.budget);
                if free_needed == 0
                    || self.free(
                        &mut level,
                        &mut total,
                        &mut actions,
                        free_needed,
                        (now, limits.keep_seconds),
                        Some((model, pixels, visible)),
                    )
                {
                    chosen = Some(l);
                    break;
                }
            }
            // Rien à libérer pour un modèle vu : il vient quand même. Un objet absent de l'écran
            // serait pire qu'un budget dépassé.
            if chosen.is_none() && level[i].is_none() && visible {
                over_budget = true;
                chosen = Some(target);
            }
            let Some(l) = chosen else { continue };
            let cost = self.slots[i].bytes_at(Some(l));
            let upload = match level[i] {
                None => cost,
                Some(_) => self.slots[i]
                    .tex_bytes
                    .get(l as usize)
                    .copied()
                    .unwrap_or(0),
            };
            if uploaded > 0 && uploaded + upload > limits.upload_per_frame {
                // Attendra l'image suivante (les déchargements déjà décidés restent).
                continue;
            }
            total = total + cost - self.slots[i].bytes_at(level[i]);
            level[i] = Some(l);
            uploaded += upload;
            actions.push(ResidencyAction::Load { model, level: l });
        }

        // Budget baissé ou dépassé : libérer jusqu'à y revenir.
        if total > limits.budget {
            let excess = total - limits.budget;
            if !self.free(
                &mut level,
                &mut total,
                &mut actions,
                excess,
                (now, limits.keep_seconds),
                None,
            ) {
                over_budget = true;
            }
        }

        // Statistiques.
        let mut stats = StreamingStats {
            enabled: true,
            budget_mb: limits.budget as f32 / MB,
            resident_mb: total as f32 / MB,
            full_mb: self.slots.iter().map(|s| s.bytes_at(Some(0))).sum::<u64>() as f32 / MB,
            useful_mb: (self.slots.iter())
                .filter_map(|s| Some(s.bytes_at(Some(s.wanted_level(s.need?.per_meter)))))
                .sum::<u64>() as f32
                / MB,
            models: self.slots.len() as u32,
            uploaded_mb: uploaded as f32 / MB,
            over_budget,
            ..StreamingStats::default()
        };
        for (s, l) in self.slots.iter().zip(&level) {
            match l {
                Some(l) => {
                    stats.resident_models += 1;
                    if let Some(need) = s.need
                        && *l > s.wanted_level(need.per_meter)
                    {
                        stats.degraded_models += 1;
                    }
                }
                None => {
                    stats.evicted_models += 1;
                    if s.need.is_some() {
                        stats.pending_models += 1;
                    }
                }
            }
        }
        for s in &mut self.slots {
            s.need = None;
        }
        self.last = stats;
        actions
    }

    /// Libère au moins `amount` octets (dans la copie de travail `level`), sans toucher au
    /// modèle demandeur ni aux modèles vus plus importants que lui. Renvoie `false` (et ne
    /// change rien) si c'est impossible. Sans demandeur, le budget est dépassé : ce qui peut
    /// l'être sans que l'image change est libéré même si cela ne suffit pas.
    fn free(
        &self,
        level: &mut [Option<u8>],
        total: &mut u64,
        actions: &mut Vec<ResidencyAction>,
        amount: u64,
        (now, keep): (f64, f64),
        for_model: Option<(u32, f32, bool)>,
    ) -> bool {
        let (model, pixels, visible) = for_model.unwrap_or((u32::MAX, f32::INFINITY, true));
        // Candidats : (rang, clé de tri, modèle, nouveau niveau).
        let mut candidates: Vec<(u8, f64, u32, Option<u8>)> = Vec::new();
        for (i, s) in self.slots.iter().enumerate() {
            let Some(l) = level[i] else { continue };
            if s.pinned || i as u32 == model {
                continue;
            }
            match s.need {
                None if now - s.last_seen >= keep => {
                    candidates.push((0, s.last_seen, i as u32, None));
                }
                Some(need) => {
                    let target = s.wanted_level(need.per_meter);
                    if l < target {
                        // Plus fin que nécessaire : réduire sans perte visible.
                        candidates.push((1, f64::from(need.pixels), i as u32, Some(target)));
                    } else if l < s.max_level()
                        && now - s.refined_at >= SETTLE_SECONDS
                        && (!need.visible || visible)
                        && ((!need.visible && visible) || need.pixels < pixels)
                    {
                        // Moins important que le demandeur : un niveau plus grossier.
                        candidates.push((3, f64::from(need.pixels), i as u32, Some(l + 1)));
                    }
                }
                None => candidates.push((2, s.last_seen, i as u32, None)),
            }
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut freed = 0u64;
        let mut picked: Vec<(u8, u32, Option<u8>)> = Vec::new();
        for &(rank, _, model, new_level) in &candidates {
            if freed >= amount {
                break;
            }
            let s = &self.slots[model as usize];
            let before = s.bytes_at(level[model as usize]);
            let after = s.bytes_at(new_level);
            if after < before {
                freed += before - after;
                picked.push((rank, model, new_level));
            }
        }
        let enough = freed >= amount;
        if !enough {
            if for_model.is_some() {
                return false;
            }
            picked.retain(|&(rank, ..)| rank < 2);
        }
        for (_, model, new_level) in picked {
            let s = &self.slots[model as usize];
            *total = *total + s.bytes_at(new_level) - s.bytes_at(level[model as usize]);
            level[model as usize] = new_level;
            actions.push(match new_level {
                None => ResidencyAction::Evict { model },
                Some(level) => ResidencyAction::Load { model, level },
            });
        }
        enough
    }

    /// Tout remettre en mémoire vidéo à pleine résolution (streaming coupé).
    #[must_use]
    pub fn restore_all(&self) -> Vec<ResidencyAction> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.resident != Some(0))
            .map(|(i, _)| ResidencyAction::Load {
                model: i as u32,
                level: 0,
            })
            .collect()
    }

    /// Mémoire de tous les modèles en pleine résolution, en octets.
    #[must_use]
    pub fn total_full_bytes(&self) -> u64 {
        self.slots.iter().map(|s| s.bytes_at(Some(0))).sum()
    }

    /// Statistiques de la dernière planification (occupation après les actions).
    #[must_use]
    pub fn stats(&self) -> StreamingStats {
        StreamingStats {
            peak_mb: self.peak as f32 / MB,
            loads_total: self.loads_total,
            evictions_total: self.evictions_total,
            ..self.last.clone()
        }
    }
}

/// Image réduite de moitié (moyenne de 2×2 pixels, côtés impairs arrondis au-dessus).
#[must_use]
pub fn half_image(image: &ImageData) -> Option<ImageData> {
    let (w, h) = (image.width(), image.height());
    if w <= 1 && h <= 1 {
        return None;
    }
    let (nw, nh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let src = image.rgba();
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let y0 = (y * 2).min(h - 1);
        let y1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let x0 = (x * 2).min(w - 1);
            let x1 = (x * 2 + 1).min(w - 1);
            let at = |px: u32, py: u32| ((py * w + px) * 4) as usize;
            let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
            let o = ((y * nw + x) * 4) as usize;
            for k in 0..4 {
                let sum = u32::from(src[a + k])
                    + u32::from(src[b + k])
                    + u32::from(src[c + k])
                    + u32::from(src[d + k]);
                out[o + k] = ((sum + 2) / 4) as u8;
            }
        }
    }
    ImageData::from_rgba(nw, nh, out).ok()
}

/// Pyramide d'une image : niveaux 1, 2… jusqu'à [`MIN_STREAMED_SIDE`] (le niveau 0 est
/// l'image elle-même, non copiée). Une texture compressée au build les a déjà dans son
/// fichier : ils restent compressés.
#[must_use]
pub fn image_pyramid(image: &ImageData) -> Vec<ImageData> {
    if let Some(mips) = image.compressed_mips() {
        return mips;
    }
    let mut levels: Vec<ImageData> = Vec::new();
    loop {
        let source = levels.last().unwrap_or(image);
        if source.width().max(source.height()) <= MIN_STREAMED_SIDE {
            break;
        }
        let Some(next) = half_image(source) else {
            break;
        };
        levels.push(next);
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: ResidencyLimits = ResidencyLimits {
        budget: 1000,
        upload_per_frame: 10_000,
        keep_seconds: 2.0,
    };

    fn visible(pixels: f32) -> ModelNeed {
        ModelNeed {
            visible: true,
            pixels,
            per_meter: pixels * 4.0,
        }
    }

    /// Modèle de 100 octets de maillage, textures 400 / 100 / 25 octets, côté 256.
    fn planner(n: usize) -> ResidencyPlanner {
        let mut p = ResidencyPlanner::default();
        for _ in 0..n {
            p.add((100, vec![400, 100, 25], 256.0), false, true);
        }
        p
    }

    fn apply(p: &mut ResidencyPlanner, actions: &[ResidencyAction]) {
        for a in actions {
            p.applied(*a);
        }
    }

    #[test]
    fn under_budget_nothing_changes() {
        let mut p = planner(2);
        p.need(0, visible(500.0));
        let actions = p.plan(0.0, LIMITS);
        assert!(actions.is_empty(), "{actions:?}");
        assert_eq!(p.resident_bytes(), 1000);
    }

    #[test]
    fn over_budget_evicts_least_recently_seen_first() {
        let mut p = planner(3); // 1500 octets > 1000
        p.need(0, visible(500.0));
        p.need(1, visible(500.0));
        let a = p.plan(0.0, LIMITS);
        apply(&mut p, &a);
        // Le 2 n'a jamais été vu : déchargé.
        assert_eq!(p.resident(2), None, "{a:?}");
        assert!(p.resident_bytes() <= LIMITS.budget);
    }

    #[test]
    fn far_textures_are_reduced_before_evicting_visible_models() {
        let mut p = planner(3);
        // Tous vus, mais deux sont minuscules à l'écran : leurs textures descendent.
        p.need(0, visible(500.0));
        p.need(1, visible(4.0));
        p.need(2, visible(4.0));
        let a = p.plan(0.0, LIMITS);
        apply(&mut p, &a);
        assert_eq!(p.resident(0), Some(0));
        assert!(p.resident(1).is_some_and(|l| l > 0), "{a:?}");
        assert!(p.resident(2).is_some_and(|l| l > 0), "{a:?}");
        assert!(p.resident_bytes() <= LIMITS.budget);
    }

    #[test]
    fn evicted_model_comes_back_when_seen_and_respects_upload_rate() {
        let mut p = planner(3);
        p.need(0, visible(500.0));
        p.need(1, visible(500.0));
        let a = p.plan(0.0, LIMITS);
        apply(&mut p, &a);
        assert_eq!(p.resident(2), None);
        // Plus tard, seul le 2 est vu : il revient, le plus ancien part.
        let limits = ResidencyLimits {
            upload_per_frame: 1,
            ..LIMITS
        };
        p.need(2, visible(500.0));
        let a = p.plan(10.0, limits);
        apply(&mut p, &a);
        assert_eq!(p.resident(2), Some(0), "{a:?}");
        assert!(p.resident_bytes() <= LIMITS.budget);
        // Un seul envoi par image avec un débit minuscule.
        let loads = a
            .iter()
            .filter(|a| matches!(a, ResidencyAction::Load { .. }))
            .count();
        assert_eq!(loads, 1, "{a:?}");
    }

    #[test]
    fn recently_seen_models_are_kept_while_older_ones_exist() {
        let mut p = planner(4); // 2000 octets
        p.need(0, visible(500.0));
        let a = p.plan(
            0.0,
            ResidencyLimits {
                budget: 10_000,
                ..LIMITS
            },
        );
        assert!(a.is_empty());
        p.need(1, visible(500.0));
        let _ = p.plan(
            5.0,
            ResidencyLimits {
                budget: 10_000,
                ..LIMITS
            },
        );
        // Budget serré à 6 s : 0 (vu à 0 s, vieux) part avant 1 (vu à 5 s, récent).
        p.need(3, visible(500.0));
        let a = p.plan(6.0, LIMITS);
        apply(&mut p, &a);
        assert_eq!(p.resident(1), Some(0), "{a:?}");
        assert!(p.resident_bytes() <= LIMITS.budget);
    }

    #[test]
    fn pinned_models_stay_and_impossible_budget_is_reported() {
        let mut p = planner(2);
        p.pin(0);
        p.pin(1);
        let a = p.plan(
            0.0,
            ResidencyLimits {
                budget: 100,
                ..LIMITS
            },
        );
        apply(&mut p, &a);
        assert_eq!(p.resident(0), Some(0));
        assert_eq!(p.resident(1), Some(0));
        assert!(p.stats().over_budget);
    }

    #[test]
    fn a_visible_model_always_shows_even_when_nothing_fits() {
        // Onze modèles vus de 200 octets à leur taille à l'écran, et un douzième jamais vu.
        let mut p = planner(10);
        p.add((1000, vec![400, 100, 25], 256.0), false, true);
        p.add((100, vec![400, 100, 25], 256.0), false, false);
        let mut now = 10.0;
        for turn in 0..10 {
            for model in (0..10).chain([11]) {
                p.need(model, visible(32.0));
            }
            let actions = p.plan(now, LIMITS);
            // Le budget est hors d'atteinte : rien ne va et vient.
            assert!(turn == 0 || actions.is_empty(), "{actions:?}");
            apply(&mut p, &actions);
            now += 3.0;
        }
        assert!(p.stats().over_budget);
        // Le nouveau est là, celui qu'on ne voit pas est parti, et aucune texture n'est plus
        // grossière que l'écran ne le demande.
        assert_eq!(p.resident(11), Some(1));
        assert_eq!(p.resident(10), None);
        assert!((0..10).all(|m| p.resident(m) == Some(1)));
    }

    #[test]
    fn coarsened_textures_wait_before_coming_back() {
        let mut p = planner(3);
        // Tous vus et gros à l'écran : le budget force une réduction.
        for m in 0..3 {
            p.need(m, visible(500.0));
        }
        let a = p.plan(10.0, LIMITS);
        apply(&mut p, &a);
        let coarse: Vec<u32> = (0..3).filter(|&m| p.resident(m) != Some(0)).collect();
        assert!(!coarse.is_empty(), "{a:?}");
        // Image suivante, même demande : pas de réaffinage immédiat (pas d'aller-retour).
        for m in 0..3 {
            p.need(m, visible(500.0));
        }
        let a = p.plan(10.1, LIMITS);
        assert!(a.is_empty(), "aller-retour : {a:?}");
        assert!(p.resident_bytes() <= LIMITS.budget);
    }

    #[test]
    fn wanted_level_follows_screen_size() {
        let p = planner(1);
        let s = &p.slots[0];
        assert_eq!(s.wanted_level(4000.0), 0);
        assert_eq!(s.wanted_level(128.0), 1); // 256 / 128 = 2 → niveau 1
        assert_eq!(s.wanted_level(1.0), 2); // plafonné au dernier niveau
    }

    #[test]
    fn pyramid_halves_down_to_min_side() {
        let img = ImageData::from_rgba(256, 128, vec![200; 256 * 128 * 4]).unwrap();
        let levels = image_pyramid(&img);
        let sides: Vec<(u32, u32)> = levels.iter().map(|l| (l.width(), l.height())).collect();
        assert_eq!(sides, vec![(128, 64), (64, 32), (32, 16)]);
        assert_eq!(levels[2].pixel(3, 3), Some([200; 4]));
    }
}
