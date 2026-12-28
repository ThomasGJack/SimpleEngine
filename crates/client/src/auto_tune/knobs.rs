//! Ce que la recherche peut changer : chaque réglage du rendu et ses niveaux, du plus fin au plus
//! léger.
//!
//! Les niveaux sont ceux des quatre préréglages, une fois les choix du créateur appliqués : ce
//! qu'il a fixé lui-même a le même niveau partout, et ne change donc jamais. S'y ajoutent quelques
//! niveaux qu'aucun préréglage n'a.

use se_ecs::{AdvancedRendering, RenderQuality, RenderSettings};
use se_render::{PostSettings, Quality};
use serde_json::{Map, Value, json};

use crate::view_quality::as_player;
use crate::view3d::{apply_ray_tracing_mode, resolve_post};

/// Préréglages, du plus beau au plus léger.
pub const PRESETS: [(Quality, RenderQuality); 4] = [
    (Quality::Ultra, RenderQuality::Ultra),
    (Quality::High, RenderQuality::High),
    (Quality::Medium, RenderQuality::Medium),
    (Quality::Low, RenderQuality::Low),
];

/// Un réglage : des champs de [`PostSettings`] qui changent ensemble.
pub struct Knob {
    /// Nom court (fichier, outil MCP).
    pub name: &'static str,
    /// Nom dans une phrase, avec son article.
    pub label: &'static str,
    /// Champs (`shadows.cascades`).
    fields: &'static [&'static str],
    /// Niveaux en plus, chacun avec toutes les valeurs de `fields`, écrits en JSON.
    extra: &'static [&'static str],
    /// Le réglage agit-il avec ces réglages-là ?
    acts: fn(&PostSettings) -> bool,
}

fn always(_: &PostSettings) -> bool {
    true
}

fn hybrid_rays(p: &PostSettings) -> bool {
    p.ray_tracing.wants_hybrid() || p.ray_tracing.wants_shadows()
}

const fn knob(name: &'static str, label: &'static str, fields: &'static [&'static str]) -> Knob {
    Knob {
        name,
        label,
        fields,
        extra: &[],
        acts: always,
    }
}

/// Réglages essayés. Un nouvel effet coûteux de [`RenderSettings`] a sa ligne ici.
pub const KNOBS: [Knob; 27] = [
    Knob {
        extra: &["[0.85]", "[0.75]", "[0.67]", "[0.58]", "[0.5]"],
        ..knob("scale", "la finesse de calcul", &["render_scale"])
    },
    knob("anti_aliasing", "le lissage des bords", &["anti_aliasing"]),
    knob("msaa", "les points par pixel (MSAA)", &["msaa"]),
    Knob {
        extra: &["[true, true, 8]"],
        ..knob(
            "rays",
            "la lumière par rayons",
            &[
                "ray_tracing.enabled",
                "ray_tracing.path_lighting",
                "ray_tracing.path_bounces",
            ],
        )
    },
    Knob {
        acts: hybrid_rays,
        ..knob(
            "ray_count",
            "le nombre de rayons",
            &[
                "ray_tracing.shadow_samples",
                "ray_tracing.ao_samples",
                "ray_tracing.half_resolution",
            ],
        )
    },
    Knob {
        extra: &["[false]"],
        acts: hybrid_rays,
        ..knob(
            "ray_shadows",
            "les ombres par rayons",
            &["ray_tracing.shadows"],
        )
    },
    Knob {
        extra: &["[false]"],
        acts: hybrid_rays,
        ..knob(
            "ray_reflections",
            "les reflets par rayons",
            &["ray_tracing.reflections"],
        )
    },
    Knob {
        extra: &["[false]"],
        acts: hybrid_rays,
        ..knob(
            "ray_ao",
            "l'ombre des recoins par rayons",
            &["ray_tracing.ao"],
        )
    },
    Knob {
        extra: &["[false]"],
        acts: hybrid_rays,
        ..knob(
            "ray_bounces",
            "les rebonds calculés par pixel",
            &["ray_tracing.bounce_light"],
        )
    },
    Knob {
        extra: &["[true, 65536]", "[false, 262144]"],
        acts: |p| p.ray_tracing.enabled,
        ..knob(
            "caustics",
            "la lumière concentrée par le verre et l'eau",
            &["ray_tracing.caustics", "ray_tracing.caustic_photons"],
        )
    },
    knob(
        "lueur",
        "la lumière des rebonds",
        &[
            "lueur.enabled",
            "lueur.cascades",
            "lueur.voxel_size",
            "lueur.rays_per_probe",
            "lueur.response",
            "lueur.reflections",
        ],
    ),
    Knob {
        acts: |p| !p.lueur.enabled,
        ..knob(
            "gi",
            "les sondes de lumière",
            &["gi.enabled", "gi.probes_per_frame", "gi.probe_spacing"],
        )
    },
    knob(
        "reflections",
        "les reflets lointains",
        &["reflections.enabled", "reflections.resolution"],
    ),
    knob(
        "sun_shadows",
        "les ombres du soleil",
        &[
            "shadows.cascades",
            "shadows.resolution",
            "shadows.distance",
            "shadows.filter",
            "shadows.far_cascade_interval",
        ],
    ),
    knob(
        "lamp_shadows",
        "les ombres des lampes",
        &[
            "shadows.point_shadows",
            "shadows.point_resolution",
            "shadows.point_faces_per_frame",
        ],
    ),
    knob(
        "lamps",
        "l'éclairage des lampes",
        &[
            "myriade.shadow_rays",
            "myriade.ray_steps",
            "myriade.stochastic",
            "myriade.shadow_maps",
            "myriade.half_res",
        ],
    ),
    knob(
        "contact_shadows",
        "les ombres de contact",
        &["contact_shadows.enabled"],
    ),
    knob(
        "ssao",
        "l'ombre des recoins",
        &["ssao.enabled", "ssao.samples"],
    ),
    knob(
        "ssr",
        "les reflets de l'écran",
        &["ssr.enabled", "ssr.steps", "ssr.max_distance"],
    ),
    Knob {
        acts: |p| p.ssao.enabled || p.ssr.enabled,
        ..knob(
            "half_res",
            "la finesse des recoins et des reflets",
            &["half_res_effects"],
        )
    },
    knob(
        "sky",
        "le ciel et les nuages",
        &["sky.resolution", "sky.refresh", "sky.bounces"],
    ),
    knob(
        "relief",
        "le relief des matières",
        &["relief.enabled", "relief.steps"],
    ),
    knob(
        "detail",
        "le détail des objets lointains",
        &[
            "culling.min_screen_px",
            "culling.shadow_min_texels",
            "culling.lod_error_px",
            "culling.shadow_lod_scale",
            "culling.hlod_distance",
        ],
    ),
    knob("transparency", "la transparence", &["transparency.mode"]),
    knob("bloom", "le halo des lumières", &["bloom.levels"]),
    knob("vignette", "les coins assombris", &["vignette.enabled"]),
    knob(
        "motion_blur",
        "le flou de mouvement",
        &[
            "motion_blur.enabled",
            "motion_blur.intensity",
            "motion_blur.samples",
        ],
    ),
];

/// Niveau choisi pour chaque réglage du [`Space`], 0 étant celui de l'ultra ; le premier est le
/// préréglage de départ (liquides, mémoire des modèles).
pub type Choice = Vec<u8>;

/// Un niveau d'un réglage.
#[derive(Debug, Clone, PartialEq)]
struct Level {
    /// Préréglage dont il vient, ou sa valeur.
    name: String,
    values: Vec<Value>,
}

/// Un réglage que ce jeu laisse changer.
struct Dial {
    knob: &'static Knob,
    levels: Vec<Level>,
    /// Niveau de chaque préréglage de [`PRESETS`].
    presets: [u8; 4],
}

/// Tout ce qui peut changer dans une scène.
pub struct Space {
    creator: RenderSettings,
    /// Mode de ray tracing du créateur : il passe devant le préréglage.
    advanced: Option<AdvancedRendering>,
    /// Réglages complets de chaque préréglage de [`PRESETS`].
    full: [Value; 4],
    dials: Vec<Dial>,
}

fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, key| v.get(key))
}

fn set(target: &mut Value, path: &str, value: Value) {
    let mut slot = target;
    for key in path.split('.') {
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        slot = &mut slot[key];
    }
    *slot = value;
}

impl Space {
    /// Niveaux possibles d'une scène. `creator` : ses réglages, échelle de lumière du projet
    /// comprise. `scaled` : un agrandissement réglé par le créateur fixe déjà la finesse.
    ///
    /// # Errors
    /// Réglages refusés par le moteur.
    pub fn new(creator: &RenderSettings, scaled: bool) -> Result<Self, String> {
        let mut full = [Value::Null, Value::Null, Value::Null, Value::Null];
        for (slot, (quality, asked)) in full.iter_mut().zip(PRESETS) {
            let post = resolve_post(Some(&as_player(Some(creator), asked)), quality)?;
            *slot = serde_json::to_value(post).map_err(|e| e.to_string())?;
        }
        let own = serde_json::to_value(creator).map_err(|e| e.to_string())?;
        let mut dials = Vec::new();
        for knob in &KNOBS {
            if scaled && knob.name == "scale" {
                continue;
            }
            let mut levels: Vec<Level> = Vec::new();
            let mut presets = [0; 4];
            for ((all, (quality, _)), level) in full.iter().zip(PRESETS).zip(&mut presets) {
                let values: Vec<Value> = (knob.fields.iter())
                    .map(|f| at(all, f).cloned().unwrap_or_default())
                    .collect();
                let known = levels.iter().position(|l| l.values == values);
                *level = known.unwrap_or(levels.len()) as u8;
                if known.is_none() {
                    levels.push(Level {
                        name: quality.name().to_owned(),
                        values,
                    });
                }
            }
            // Un champ réglé par le créateur reste à sa valeur.
            if knob.fields.iter().all(|f| at(&own, f).is_none()) {
                for text in knob.extra {
                    let values: Vec<Value> =
                        serde_json::from_str(text).map_err(|e| format!("{} : {e}", knob.name))?;
                    let coarser_than_all = levels.iter().all(|l| l.values != values);
                    if coarser_than_all {
                        let name = match values.as_slice() {
                            [Value::Bool(false)] => "off".to_owned(),
                            [one] => one.to_string(),
                            _ => "light".to_owned(),
                        };
                        levels.push(Level { name, values });
                    }
                }
            }
            if levels.len() > 1 {
                dials.push(Dial {
                    knob,
                    levels,
                    presets,
                });
            }
        }
        Ok(Self {
            creator: creator.clone(),
            advanced: None,
            full,
            dials,
        })
    }

    /// Avec les réglages avancés du créateur.
    #[must_use]
    pub fn with_advanced(mut self, advanced: Option<AdvancedRendering>) -> Self {
        self.advanced = advanced;
        self
    }

    /// Nombre de réglages, préréglage de départ compris.
    #[must_use]
    pub fn len(&self) -> usize {
        self.dials.len() + 1
    }

    /// Le créateur a tout fixé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dials.is_empty()
    }

    /// Choix qui redonne exactement le préréglage `index` de [`PRESETS`].
    #[must_use]
    pub fn preset(&self, index: usize) -> Choice {
        let index = index.min(3);
        std::iter::once(index as u8)
            .chain(self.dials.iter().map(|d| d.presets[index]))
            .collect()
    }

    /// Réglage `i` d'un choix ; `None` pour le préréglage de départ.
    #[must_use]
    pub fn knob(&self, i: usize) -> Option<&'static Knob> {
        Some(self.dials.get(i.checked_sub(1)?)?.knob)
    }

    /// Nom du niveau `level` du réglage `i`.
    #[must_use]
    pub fn level_name(&self, i: usize, level: u8) -> &str {
        match i.checked_sub(1) {
            None => PRESETS[usize::from(level).min(3)].0.name(),
            Some(i) => (self.dials.get(i))
                .and_then(|d| d.levels.get(usize::from(level)))
                .map_or("", |l| l.name.as_str()),
        }
    }

    /// Réglages à poser par-dessus ceux du créateur : le préréglage de départ et ce qui s'en
    /// écarte.
    #[must_use]
    pub fn settings(&self, choice: &Choice) -> RenderSettings {
        let base = usize::from(choice.first().copied().unwrap_or(0)).min(3);
        let mut patch = json!({ "quality": PRESETS[base].0.name() });
        for (dial, level) in self.dials.iter().zip(choice.iter().skip(1)) {
            let Some(level) = dial.levels.get(usize::from(*level)) else {
                continue;
            };
            for (field, value) in dial.knob.fields.iter().zip(&level.values) {
                if at(&self.full[base], field) != Some(value) {
                    set(&mut patch, field, value.clone());
                }
            }
        }
        serde_json::from_value(patch).unwrap_or_default()
    }

    /// Réglages complets d'un choix.
    #[must_use]
    pub fn post(&self, choice: &Choice) -> PostSettings {
        let settings = over(&self.creator, &self.settings(choice));
        let mut post = resolve_post(Some(&settings), Quality::Low)
            .unwrap_or_else(|_| PostSettings::preset(Quality::Low));
        apply_ray_tracing_mode(&mut post, self.advanced.as_ref());
        post
    }

    /// Choix qui donne `settings`, écrits par [`Self::settings`] ; `None` si un niveau n'existe
    /// plus.
    #[must_use]
    pub fn find(&self, settings: &RenderSettings) -> Option<Choice> {
        let all = resolve_post(Some(&over(&self.creator, settings)), Quality::Low).ok()?;
        let base = PRESETS.iter().position(|(q, _)| *q == all.quality)?;
        let all = serde_json::to_value(all).ok()?;
        let mut choice = vec![base as u8];
        for dial in &self.dials {
            let same = |l: &Level| {
                (dial.knob.fields.iter().zip(&l.values)).all(|(f, v)| at(&all, f) == Some(v))
            };
            choice.push(dial.levels.iter().position(same)? as u8);
        }
        Some(choice)
    }

    /// `from` avec la lumière par rayons au plus fin, à chaque finesse de calcul plus basse, la moins chère d'abord. Seule,
    /// cette lumière est trop chère, et une image plus petite n'aide que si elle est allumée :
    /// aucun des deux changements ne montre que l'ensemble tient. Vide si elle est déjà allumée.
    #[must_use]
    pub fn lit_by_rays(&self, from: &Choice) -> Vec<Choice> {
        let dial = |name: &str| {
            let i = self.dials.iter().position(|d| d.knob.name == name)?;
            Some((i + 1, &self.dials[i]))
        };
        let (Some((rays, _)), Some((scale, fineness))) = (dial("rays"), dial("scale")) else {
            return Vec::new();
        };
        let mut lit = from.clone();
        lit[rays] = 0;
        if self.post(from).ray_tracing.path_lighting || !self.post(&lit).ray_tracing.path_lighting {
            return Vec::new();
        }
        let mut out: Vec<(f32, Choice)> = (0..fineness.levels.len() as u8)
            .map(|level| {
                let mut choice = lit.clone();
                choice[scale] = level;
                (self.post(&choice).render_scale, choice)
            })
            .filter(|(size, _)| *size < 1.0)
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, choice)| choice).collect()
    }

    /// `from` avec les rayons du préréglage « high », réglés au plus léger : allumés seuls, ils
    /// reprendraient des réglages que `from` n'utilise pas, souvent les plus chers. `None` si des
    /// rayons servent déjà.
    #[must_use]
    pub fn with_light_rays(&self, from: &Choice) -> Option<Choice> {
        let before = self.post(from);
        if hybrid_rays(&before) || before.ray_tracing.path_lighting {
            return None;
        }
        let rays = self.dials.iter().position(|d| d.knob.name == "rays")?;
        let mut choice = from.clone();
        choice[rays + 1] = self.dials[rays].presets[1];
        let after = self.post(&choice);
        for (i, dial) in self.dials.iter().enumerate() {
            // Ce qui n'agit qu'avec les rayons.
            if i != rays && (dial.knob.acts)(&after) && !(dial.knob.acts)(&before) {
                choice[i + 1] = dial.presets[3];
            }
        }
        hybrid_rays(&after).then_some(choice)
    }

    /// Choix voisins de `from` : un seul réglage change, parmi ceux qui agissent.
    #[must_use]
    pub fn moves(&self, from: &Choice) -> Vec<(usize, u8)> {
        let post = self.post(from);
        let mut out = Vec::new();
        for (i, dial) in self.dials.iter().enumerate() {
            if (dial.knob.acts)(&post) {
                let now = from.get(i + 1).copied().unwrap_or(0);
                out.extend(
                    (0..dial.levels.len() as u8)
                        .filter(|l| *l != now)
                        .filter(|l| {
                            // Un niveau que le créateur annule ne se mesure pas.
                            let mut choice = from.clone();
                            choice[i + 1] = *l;
                            self.post(&choice) != post
                        })
                        .map(|l| (i + 1, l)),
                );
            }
        }
        out
    }
}

/// Réglages trouvés posés sous ceux du créateur : son allure et ce qu'il a fixé restent, sauf le
/// préréglage.
#[must_use]
pub fn over(creator: &RenderSettings, tuned: &RenderSettings) -> RenderSettings {
    fn merge(base: &mut Value, over: Value) {
        match (base, over) {
            (Value::Object(base), Value::Object(over)) => {
                for (key, value) in over {
                    merge(base.entry(key).or_insert(Value::Null), value);
                }
            }
            (base, over) => *base = over,
        }
    }
    let read = |s: &RenderSettings| serde_json::to_value(s).unwrap_or_default();
    let (mut all, mut creator) = (read(tuned), read(creator));
    if let Some(map) = creator.as_object_mut() {
        map.remove("quality");
    }
    merge(&mut all, creator);
    serde_json::from_value(all).unwrap_or_else(|_| tuned.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_exists_and_extra_levels_fit() {
        let all = serde_json::to_value(PostSettings::preset(Quality::Low)).unwrap();
        for knob in &KNOBS {
            for field in knob.fields {
                assert!(at(&all, field).is_some(), "{} : {field}", knob.name);
                // Le même nom existe dans les réglages d'une scène.
                let mut patch = json!({});
                set(&mut patch, field, at(&all, field).unwrap().clone());
                serde_json::from_value::<RenderSettings>(patch).unwrap();
            }
            for text in knob.extra {
                let values: Vec<Value> = serde_json::from_str(text).unwrap();
                assert_eq!(values.len(), knob.fields.len(), "{}", knob.name);
            }
        }
    }

    #[test]
    fn a_preset_choice_gives_the_preset_itself() {
        let creator: RenderSettings = serde_json::from_str(
            r#"{"tonemap": "agx", "ssr": {"enabled": false}, "bloom": {"intensity": 0.3}}"#,
        )
        .unwrap();
        let space = Space::new(&creator, false).unwrap();
        for (i, (quality, asked)) in PRESETS.into_iter().enumerate() {
            let choice = space.preset(i);
            let wanted = resolve_post(Some(&as_player(Some(&creator), asked)), quality).unwrap();
            assert_eq!(space.post(&choice), wanted);
            assert_eq!(space.settings(&choice), as_player(None, asked));
            assert_eq!(space.find(&space.settings(&choice)), Some(choice));
        }
    }

    #[test]
    fn every_choice_can_be_written_and_read_back() {
        let space = Space::new(&RenderSettings::default(), false).unwrap();
        for start in 0..4 {
            let from = space.preset(start);
            for (i, level) in space.moves(&from) {
                let mut choice = from.clone();
                choice[i] = level;
                let written = space.settings(&choice);
                assert_eq!(space.find(&written), Some(choice), "{written:?}");
            }
        }
    }

    #[test]
    fn what_the_creator_fixed_never_changes() {
        let creator: RenderSettings = serde_json::from_str(
            r#"{"render_scale": 0.9, "shadows": {"resolution": 512}, "ssr": {"enabled": false}}"#,
        )
        .unwrap();
        let space = Space::new(&creator, false).unwrap();
        assert!((1..space.len()).all(|i| space.knob(i).unwrap().name != "scale"));
        let from = space.preset(1);
        for (i, level) in space.moves(&from) {
            let mut choice = from.clone();
            choice[i] = level;
            let post = space.post(&choice);
            assert_eq!(post.render_scale, 0.9);
            assert_eq!(post.shadows.resolution, 512);
            assert!(!post.ssr.enabled);
        }
    }
}
