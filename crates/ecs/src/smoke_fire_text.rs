//! Phase 123 : phrase → feu, fumée ou explosion simulés (« une grosse explosion avec des
//! étincelles », « feu de camp », « fumigène rouge »).

use crate::material_text::{FILLERS, named_color, words};
use crate::{EmitterShape, Parsed, ParticleBlend, ParticleEmitter, SmokeFire};

/// Effet tiré d'une phrase : la simulation et, s'il y en a, ses étincelles.
#[derive(Debug, Clone, PartialEq)]
pub struct FireEffect {
    /// Fumée, feu ou explosion ; `None` si la phrase n'en nomme pas.
    pub fire: Option<SmokeFire>,
    /// Étincelles qui rebondissent, à mettre sur la même entité.
    pub sparks: Option<ParticleEmitter>,
}

/// Étincelles de `fire` : une gerbe pour une explosion, un filet pour un feu. Ce sont des
/// éclats incandescents : ils retombent, rebondissent et éclairent moins en refroidissant.
#[must_use]
pub fn sparks(fire: &SmokeFire) -> ParticleEmitter {
    let base = ParticleEmitter {
        gravity: [0.0, -9.81, 0.0],
        drag: 0.4,
        color_start: [1.0, 0.6, 0.2, 1.0],
        color_end: [1.0, 0.15, 0.02, 0.6],
        intensity: 12.0,
        blend: ParticleBlend::Additive,
        collide: true,
        bounce: 0.45,
        friction: 0.3,
        streak: 0.02,
        repeat: fire.repeat,
        seed: fire.seed,
        ..ParticleEmitter::default()
    };
    if fire.burst > 0.0 {
        // La vitesse d'éjection suit la racine cubique de la masse, comme la boule de feu.
        let scale = (fire.burst / 0.6).cbrt().clamp(0.4, 3.0);
        let burst = ((1200.0 * scale * scale) as u32).clamp(200, 8000);
        ParticleEmitter {
            rate: 0.0,
            burst,
            max_particles: burst + burst / 4,
            lifetime: [1.2, 3.0],
            speed: [4.0 * scale, 14.0 * scale],
            spread: 85.0,
            size: [0.05, 0.02],
            ..base
        }
    } else {
        let radius = fire.effective_radius();
        let rate = (30.0 * radius / 0.24).clamp(8.0, 400.0);
        ParticleEmitter {
            rate,
            max_particles: (rate * 3.0) as u32 + 8,
            lifetime: [0.6, 1.8],
            speed: [1.0, 3.5],
            spread: 35.0,
            shape: EmitterShape::Disk,
            radius: radius * 0.7,
            size: [0.018, 0.008],
            // Portées par l'air chaud qui monte.
            gravity: [0.0, -2.0, 0.0],
            turbulence: 3.0,
            ..base
        }
    }
}

/// Feu, fumée ou explosion décrits en mots (FR/EN).
#[must_use]
pub fn fire_from_text(text: &str) -> Parsed<FireEffect> {
    let list = words(text);
    let (mut recognized, mut ignored) = (Vec::new(), Vec::new());
    let mut fire: Option<SmokeFire> = None;
    let (mut sparks_wanted, mut scale, mut tint) = (None, 1.0f32, None);
    let (mut dark, mut thick) = (false, false);
    let set = |fire: &mut Option<SmokeFire>, new: SmokeFire| {
        // Le mot le plus fort l'emporte : « explosion et fumée » reste une explosion, « feu
        // de camp » précise « feu ».
        let rank = |f: &SmokeFire| {
            if f.burst > 0.0 {
                2
            } else {
                u8::from(f.power > 0.0)
            }
        };
        if fire.as_ref().is_none_or(|f| rank(&new) >= rank(f)) {
            *fire = Some(new);
        }
    };
    let mut denied = false;
    for word in list {
        let no = std::mem::take(&mut denied);
        let known = match word.as_str() {
            "sans" | "without" | "no" => {
                denied = true;
                true
            }
            "feu" | "flamme" | "flammes" | "fire" | "flames" | "flame" => {
                if fire.is_none_or(|f| f.power <= 0.0) {
                    set(&mut fire, SmokeFire::fire(100.0));
                }
                true
            }
            "camp" | "campfire" | "bivouac" | "bois" | "wood" => {
                set(&mut fire, SmokeFire::fire(100.0));
                true
            }
            "torche" | "torch" | "flambeau" => {
                set(&mut fire, SmokeFire::fire(5.0));
                true
            }
            "cheminee" | "fireplace" | "foyer" | "poele" => {
                set(&mut fire, SmokeFire::fire(20.0));
                true
            }
            "brasero" | "tonneau" | "barrel" => {
                set(&mut fire, SmokeFire::fire(60.0));
                true
            }
            "incendie" | "brasier" | "blaze" | "inferno" | "bucher" | "bonfire" => {
                set(&mut fire, SmokeFire::fire(2000.0));
                true
            }
            "voiture" | "car" => {
                set(
                    &mut fire,
                    SmokeFire {
                        soot: 0.09,
                        ..SmokeFire::fire(4000.0)
                    },
                );
                true
            }
            "explosion" | "explose" | "boom" | "deflagration" | "bombe" | "bomb" => {
                set(&mut fire, SmokeFire::explosion(0.6));
                true
            }
            "grenade" => {
                set(&mut fire, SmokeFire::explosion(0.15));
                true
            }
            "fumee" | "smoke" => {
                if fire.is_none() {
                    set(&mut fire, SmokeFire::smoke(1.0));
                }
                true
            }
            "fumigene" | "flare" => {
                set(
                    &mut fire,
                    SmokeFire {
                        smoke_color: [0.8; 3],
                        ..SmokeFire::smoke(2.5)
                    },
                );
                true
            }
            "vapeur" | "steam" => {
                set(
                    &mut fire,
                    SmokeFire {
                        smoke_color: [0.97; 3],
                        smoke_temperature: 100.0,
                        ..SmokeFire::smoke(1.0)
                    },
                );
                true
            }
            "etincelle" | "etincelles" | "spark" | "sparks" | "braises" | "embers" => {
                sparks_wanted = Some(!no);
                true
            }
            "noir" | "noire" | "black" | "sombre" => {
                dark = true;
                true
            }
            "epais" | "epaisse" | "dense" | "thick" => {
                thick = true;
                true
            }
            "grand" | "grande" | "gros" | "grosse" | "big" | "large" => {
                scale = 4.0;
                true
            }
            "enorme" | "geant" | "geante" | "huge" | "giant" => {
                scale = 15.0;
                true
            }
            "petit" | "petite" | "small" | "tiny" => {
                scale = 0.25;
                true
            }
            "vent" | "wind" if no => {
                fire = fire.map(|f| SmokeFire {
                    wind: Some([0.0; 3]),
                    ..f
                });
                true
            }
            w => {
                if let Some(c) = named_color(w) {
                    tint = Some(c);
                    true
                } else {
                    false
                }
            }
        };
        if known {
            recognized.push(word);
        } else if !FILLERS.contains(&word.as_str()) {
            ignored.push(word);
        }
    }
    if let Some(f) = &mut fire {
        f.power *= scale;
        f.burst *= scale;
        f.smoke *= scale;
        if let Some(c) = tint {
            f.smoke_color = c.map(|v| v.clamp(0.02, 0.97));
        }
        if dark {
            f.smoke_color = [0.05; 3];
            f.soot = f.soot.max(0.1);
        }
        if thick {
            f.smoke *= 3.0;
            f.soot = (f.soot * 2.0).min(0.2);
        }
    }
    let wanted = sparks_wanted.unwrap_or(fire.is_some_and(|f| f.burst > 0.0));
    let sparks = wanted.then(|| match &fire {
        Some(f) => sparks(f),
        None => sparks(&SmokeFire::fire(60.0)),
    });
    Parsed {
        value: FireEffect { fire, sparks },
        recognized,
        ignored,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn sentences_give_physical_sources() {
        let parsed = fire_from_text("une grosse explosion de nuit avec des étincelles");
        let (fire, sparks) = (parsed.value.fire.unwrap(), parsed.value.sparks.unwrap());
        assert!((fire.burst - 2.4).abs() < 1e-4 && fire.power == 0.0);
        assert!(sparks.collide && sparks.burst > 1000);
        assert_eq!(parsed.ignored, ["nuit"]);
        assert!(fire.validate().is_ok() && sparks.validate().is_ok());

        let camp = fire_from_text("feu de camp").value;
        assert_eq!(camp.fire.unwrap().power, 100.0);
        assert!(camp.sparks.is_none());
        let quiet = fire_from_text("explosion sans étincelles").value;
        assert!(quiet.sparks.is_none() && quiet.fire.is_some());
        let red = fire_from_text("fumigène rouge").value.fire.unwrap();
        assert!(red.smoke > 0.0 && red.smoke_color[0] > red.smoke_color[2]);
        let car = fire_from_text("voiture en feu, fumée noire").value;
        assert!(car.fire.unwrap().power > 1000.0 && car.fire.unwrap().soot >= 0.1);
        assert!(fire_from_text("licorne").value.fire.is_none());
    }

    #[test]
    fn every_scale_stays_valid() {
        for kind in ["torche", "feu", "incendie", "grenade", "explosion", "fumée"] {
            for size in ["petit", "", "gros", "énorme"] {
                let v = fire_from_text(&format!("{size} {kind} étincelles")).value;
                v.fire.unwrap().validate().unwrap();
                v.sparks.unwrap().validate().unwrap();
            }
        }
    }
}
