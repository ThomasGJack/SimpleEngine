//! Incendie : la nuit, un marché en bois et en toile. La chaleur se propage pour de vrai
//! (`se_heat`) ; toucher allume, tenir le doigt arrose.

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::{EntityId, MatterRequest, assign_ids, matter_command};
use se_core::Engine;
use se_ecs::{
    Environment, Heat, Material3d, ParticleBlend, ParticleEmitter, Pattern, PointLight, Spray,
    SprayAgent, Transform3d,
};
use se_heat::{HeatRequest, heat_command};
use se_physics::Physics3dConfig;

use crate::stage::{Ray, Result, Rig, Stage, TICKS, at, block, cuboid, model, paint, run};

/// Débit de la lance (L/min) et rayon mouillé (m).
const HOSE: (f32, f32) = (420.0, 1.1);
/// Flamme tenue contre l'objet touché (s).
const MATCH_SECONDS: f32 = 40.0;

/// Temps joué avant la première image (s) : le premier étal brûle déjà.
const HEAD_START: f32 = 50.0;

struct Part {
    entity: Entity,
    id: EntityId,
    /// Matière intacte, noircie à mesure que l'objet brûle.
    clean: Material3d,
}

pub struct Blaze {
    engine: Engine,
    rig: Rig,
    parts: Vec<Part>,
    hose: bool,
    /// Jet et point mouillé.
    jet: Option<[Entity; 2]>,
    liters: f32,
}

impl Blaze {
    /// # Errors
    /// Matière ou objet refusé par le moteur.
    pub fn new() -> Result<Self> {
        let mut engine = Engine::new(TICKS).map_err(|e| e.to_string())?;
        se_physics::register_physics3d_components(&mut engine.registry)
            .map_err(|e| e.to_string())?;
        se_liquid::install_liquids(&mut engine);
        se_wind::install_wind(&mut engine);
        se_heat::install_heat(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
        let mut demo = Self {
            engine,
            rig: Rig::new(Vec3::new(-0.2, 1.35, -0.6), -0.32, 0.17, 9.2),
            parts: Vec::new(),
            hose: false,
            jet: None,
            liters: 0.0,
        };
        demo.build()?;
        demo.engine.tick();
        // Un étal est déjà en feu quand le visiteur arrive.
        if let Some(first) = demo.parts.first().map(|p| p.id) {
            demo.light(first);
        }
        for _ in 0..(HEAD_START * TICKS as f32) as u32 {
            demo.tick();
        }
        Ok(demo)
    }

    /// Objet en vraie matière. `color` : teinture d'une toile, sinon l'aspect de la matière.
    fn piece(
        &mut self,
        matter: &str,
        center: Vec3,
        size: Vec3,
        color: Option<[f32; 3]>,
    ) -> Result<()> {
        let engine = &mut self.engine;
        let entity = engine
            .world
            .spawn((
                Transform3d {
                    scale: size,
                    ..at(center)
                },
                model("@cube"),
                cuboid(Vec3::ONE),
            ))
            .id();
        assign_ids(&mut engine.world, &engine.registry);
        let id = *engine
            .world
            .get::<EntityId>(entity)
            .ok_or("objet sans identifiant")?;
        let library = se_command::MatterLibrary::of(&engine.world).map_err(|e| e.to_string())?;
        let request = MatterRequest {
            material: matter,
            finish: None,
            wet: false,
        };
        let (command, _) =
            matter_command(&mut engine.world, &engine.registry, &library, id, request)
                .map_err(|e| e.to_string())?;
        run(engine, command)?;
        if let Some(color) = color {
            engine.world.entity_mut(entity).insert(paint(color, 0.95));
        }
        let clean = engine
            .world
            .get::<Material3d>(entity)
            .cloned()
            .unwrap_or_default();
        self.parts.push(Part { entity, id, clean });
        Ok(())
    }

    fn stall(&mut self, center: Vec3, cloth: [f32; 3]) -> Result<()> {
        let c = |x: f32, y: f32, z: f32| center + Vec3::new(x, y, z);
        // Toile du toit d'abord : c'est elle qui prend et passe le feu au voisin.
        self.piece(
            "cotton_curtain",
            c(0.0, 1.75, -0.62),
            Vec3::new(2.0, 1.15, 0.004),
            Some(cloth),
        )?;
        self.piece(
            "cotton_curtain",
            c(0.0, 2.36, 0.0),
            Vec3::new(2.3, 0.004, 1.5),
            Some(cloth),
        )?;
        for x in [-1.05, 1.05] {
            self.piece("pine", c(x, 1.18, -0.7), Vec3::new(0.07, 2.36, 0.07), None)?;
            self.piece("pine", c(x, 1.18, 0.7), Vec3::new(0.07, 2.36, 0.07), None)?;
        }
        self.piece("pine", c(0.0, 0.9, 0.15), Vec3::new(2.0, 0.025, 0.8), None)?;
        self.piece("pine", c(0.0, 0.5, 0.52), Vec3::new(2.0, 0.7, 0.012), None)?;
        for x in [-0.55, 0.1] {
            self.piece("pine", c(x, 1.05, 0.15), Vec3::new(0.46, 0.26, 0.4), None)?;
        }
        Ok(())
    }

    fn build(&mut self) -> Result<()> {
        let engine = &mut self.engine;
        engine.world.spawn(Environment {
            time_of_day: 22.3,
            day_length: 0.0,
            wind: [2.5, 0.0],
            gusts: 0.5,
            ..Environment::default()
        });
        let stones = Material3d {
            pattern: Pattern::Checker,
            pattern_color: [0.11, 0.105, 0.1],
            pattern_scale: 41.0,
            pattern_amount: 0.6,
            ..paint([0.17, 0.16, 0.15], 0.62)
        };
        block(
            engine,
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(60.0, 0.5, 60.0),
            stones,
        );
        // Façade de brique au fond, percée de fenêtres éclairées.
        let brick = Material3d {
            pattern: Pattern::Noise,
            pattern_color: [0.16, 0.07, 0.05],
            pattern_scale: 3.0,
            pattern_amount: 0.5,
            ..paint([0.24, 0.1, 0.07], 0.9)
        };
        block(
            engine,
            Vec3::new(0.0, 2.6, -4.6),
            Vec3::new(17.0, 5.2, 0.5),
            brick,
        );
        for x in [-6.0_f32, -2.0, 2.0, 6.0] {
            engine.world.spawn((
                Transform3d {
                    scale: Vec3::new(1.0, 1.4, 0.06),
                    ..at(Vec3::new(x, 3.7, -4.34))
                },
                model("@cube"),
                Material3d {
                    emissive: [1.5, 0.85, 0.35],
                    ..paint([0.1, 0.08, 0.05], 0.4)
                },
            ));
        }
        for (x, z) in [(-5.8_f32, 2.6_f32), (5.8, 2.6)] {
            block(
                engine,
                Vec3::new(x, 1.5, z),
                Vec3::new(0.09, 3.0, 0.09),
                paint([0.04, 0.045, 0.05], 0.5),
            );
            engine.world.spawn((
                Transform3d {
                    scale: Vec3::splat(0.26),
                    ..at(Vec3::new(x, 3.1, z))
                },
                model("@sphere"),
                Material3d {
                    emissive: [5.0, 3.4, 1.8],
                    ..paint([0.2; 3], 0.4)
                },
            ));
            engine.world.spawn((
                at(Vec3::new(x, 2.86, z)),
                PointLight {
                    color: [1.0, 0.72, 0.42],
                    intensity: 5.0,
                    range: 11.0,
                    shadows: true,
                    ..PointLight::default()
                },
            ));
        }
        for (i, cloth) in [[0.5, 0.05, 0.04], [0.55, 0.5, 0.42], [0.05, 0.16, 0.36]]
            .into_iter()
            .enumerate()
        {
            self.stall(Vec3::new(i as f32 * 2.75 - 2.75, 0.0, -0.9), cloth)?;
        }
        // Jet fermé : sa première goutte ne fait pas attendre la carte graphique.
        self.engine.world.spawn((
            at(Vec3::new(0.0, -2.0, 0.0)),
            ParticleEmitter {
                rate: 0.0,
                blend: ParticleBlend::Alpha,
                lit: true,
                streak: 0.7,
                ..ParticleEmitter::default()
            },
        ));
        // Caisses entassées devant, à portée des flammes.
        for (x, y, z) in [
            (-4.7, 0.3, -0.4),
            (-4.7, 0.3, 0.35),
            (-4.65, 0.9, -0.05),
            (4.75, 0.3, -0.5),
            (4.7, 0.3, 0.3),
        ] {
            self.piece("pine", Vec3::new(x, y, z), Vec3::splat(0.6), None)?;
        }
        Ok(())
    }

    fn light(&mut self, id: EntityId) {
        let request = HeatRequest {
            id: Some(id),
            ignite: true,
            seconds: Some(MATCH_SECONDS),
            ..HeatRequest::default()
        };
        // Un objet déjà consumé, ou la pierre : rien à allumer.
        if let Ok(plan) = heat_command(&mut self.engine.world, &request) {
            let _ = run(&mut self.engine, plan.command);
        }
    }

    fn close(&mut self) {
        for e in self.jet.take().into_iter().flatten() {
            self.engine.world.despawn(e);
        }
    }

    fn burning(&self) -> (usize, f32) {
        let heats = self
            .parts
            .iter()
            .filter_map(|p| self.engine.world.get::<Heat>(p.entity))
            .filter(|h| h.burning());
        heats.fold((0, 0.0), |(n, power), h| (n + 1, power + h.power))
    }
}

impl Stage for Blaze {
    fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    fn rig(&mut self) -> Option<&mut Rig> {
        Some(&mut self.rig)
    }

    fn grabs(&self) -> bool {
        self.hose
    }

    fn tap(&mut self, ray: Ray) {
        if self.hose {
            return;
        }
        let Some(hit) = ray.hit(&self.engine) else {
            return;
        };
        if let Some(id) = self
            .parts
            .iter()
            .find(|p| p.entity == hit.entity)
            .map(|p| p.id)
        {
            self.light(id);
        }
    }

    fn hold(&mut self, ray: Option<Ray>) {
        let Some(ray) = ray.filter(|_| self.hose) else {
            self.close();
            return;
        };
        let to = ray
            .hit(&self.engine)
            .map_or(ray.origin + ray.dir * 12.0, |h| h.point);
        let side = ray.dir.cross(Vec3::Y).normalize_or(Vec3::X);
        let from = ray.origin + ray.dir * 2.2 + side * 0.7 - Vec3::Y * 0.9;
        let (speed, gravity) = (17.0_f32, 9.81_f32);
        let time = from.distance(to) / speed;
        let velocity = (to - from) / time.max(0.05) + Vec3::Y * (0.5 * gravity * time);
        let water = ParticleEmitter {
            max_particles: 2600,
            rate: 1900.0,
            lifetime: [time * 0.94, time * 1.06],
            speed: [velocity.length() * 0.98, velocity.length() * 1.02],
            direction: velocity.normalize_or(ray.dir).to_array(),
            spread: 2.2,
            gravity: [0.0, -gravity, 0.0],
            radius: 0.02,
            size: [0.035, 0.13],
            color_start: [0.72, 0.84, 0.95, 0.75],
            color_end: [0.8, 0.88, 0.95, 0.12],
            intensity: 1.0,
            blend: ParticleBlend::Alpha,
            lit: true,
            streak: 0.7,
            ..ParticleEmitter::default()
        };
        let spray = Spray {
            agent: SprayAgent::Water,
            liters_per_minute: HOSE.0,
            radius: HOSE.1,
            on: true,
            liters: None,
        };
        let world = &mut self.engine.world;
        if let Some([jet, wet]) = self.jet {
            world.entity_mut(jet).insert((at(from), water));
            world.entity_mut(wet).insert(at(to));
        } else {
            let jet = world.spawn((at(from), water)).id();
            let wet = world.spawn((at(to), spray)).id();
            self.jet = Some([jet, wet]);
            assign_ids(&mut self.engine.world, &self.engine.registry);
        }
    }

    fn set(&mut self, name: &str, value: f32) {
        match name {
            "outil" => {
                self.hose = value > 0.5;
                self.close();
            }
            "vent" => {
                let world = &mut self.engine.world;
                for mut env in world.query::<&mut Environment>().iter_mut(world) {
                    env.wind = [value.clamp(0.0, 12.0), 0.0];
                }
            }
            "recommencer" => {
                if let Ok(fresh) = Self::new() {
                    let (rig, hose) = (self.rig, self.hose);
                    *self = Self { rig, hose, ..fresh };
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        self.engine.tick();
        if self.jet.is_some() {
            self.liters += HOSE.0 / 60.0 / TICKS as f32;
        }
        let world = &mut self.engine.world;
        self.parts.retain(|part| {
            let Ok(mut e) = world.get_entity_mut(part.entity) else {
                return false;
            };
            let Some(char) = e.get::<Heat>().map(|h| h.char) else {
                return true;
            };
            // Le charbon remplace peu à peu la couleur d'origine.
            let [r, g, b, a] = part.clean.base_color;
            let keep = 1.0 - char.clamp(0.0, 1.0) * 0.93;
            if let Some(mut m) = e.get_mut::<Material3d>()
                && (m.base_color[0] - r * keep).abs() > 0.004
            {
                m.base_color = [r * keep, g * keep, b * keep, a];
                m.pattern_amount = part.clean.pattern_amount * keep;
            }
            true
        });
    }

    fn figures(&mut self) -> Vec<(&'static str, String)> {
        let (count, power) = self.burning();
        vec![
            ("Objets en feu", format!("{count} / {}", self.parts.len())),
            ("Puissance", format!("{:.1} MW", power * 1e-6)),
            ("Eau versée", format!("{:.0} L", self.liters)),
        ]
    }
}
