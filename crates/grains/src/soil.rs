//! Portance d'un sol meuble : combien une roue ou un pied s'y enfonce, ce qui la freine et ce
//! qu'elle peut y pousser.
//!
//! Pression et enfoncement suivent Bekker (`p = (kc/b + kφ) zⁿ`), la poussée suit Mohr-Coulomb
//! et Janosi-Hanamoto. Les coefficients sont mesurés (Wong, *Theory of Ground Vehicles*, tableau
//! 2.3 : sable sec, neige).

use se_ecs::SoilKind;

const GRAVITY: f32 = 9.81;

/// Propriétés d'un sol meuble.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Soil {
    /// Masse volumique en place (kg/m³).
    pub density: f32,
    /// Ce qu'elle peut gagner au plus en se tassant (1 : rien).
    pub packing: f32,
    /// Pression portée sans s'enfoncer (Pa).
    pub hold: f32,
    /// Modules de Bekker (N/mⁿ⁺¹ et N/mⁿ⁺²) et exposant.
    pub cohesive: f32,
    pub frictional: f32,
    pub exponent: f32,
    /// Cohésion (Pa) et tangente du frottement interne : ce qu'une roue peut pousser.
    pub cohesion: f32,
    pub friction: f32,
    /// Glissement où la poussée atteint 63 % de son maximum (m).
    pub shift: f32,
    /// Pente où un tas s'arrête (hauteur sur longueur).
    pub talus: f32,
    /// Hauteur qui tient debout sans s'ébouler (m).
    pub stands: f32,
    /// Seuil d'écoulement (Pa) et viscosité (Pa·s) ; viscosité nulle : ne coule pas.
    pub yields: f32,
    pub thickness: f32,
}

const SAND: Soil = Soil {
    density: 1700.0,
    packing: 1.0,
    hold: 0.0,
    cohesive: 990.0,
    frictional: 1_528_430.0,
    exponent: 1.1,
    cohesion: 1040.0,
    friction: 0.532,
    shift: 0.025,
    talus: 0.6745,
    stands: 0.0,
    yields: 0.0,
    thickness: 0.0,
};

const SNOW: Soil = Soil {
    density: 200.0,
    packing: 2.75,
    hold: 0.0,
    cohesive: 4370.0,
    frictional: 196_720.0,
    exponent: 1.6,
    cohesion: 1030.0,
    friction: 0.358,
    shift: 0.04,
    talus: 0.8,
    stands: 0.6,
    yields: 0.0,
    thickness: 0.0,
};

/// Une pâte porte 5,14 fois son seuil (Prandtl), plus la poussée d'Archimède.
const MUD: Soil = Soil {
    density: 1601.0,
    packing: 1.0,
    hold: 5.14 * 200.0,
    cohesive: 0.0,
    frictional: 1601.0 * GRAVITY,
    exponent: 1.0,
    cohesion: 200.0,
    friction: 0.0,
    shift: 0.03,
    talus: 0.0,
    stands: 0.0,
    yields: 200.0,
    thickness: 15.0,
};

/// Ce qu'une roue trouve sous elle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Footing {
    /// Matière.
    pub kind: SoilKind,
    /// Épaisseur de matière (m).
    pub deep: f32,
    /// Enfoncement déjà subi (m) : une ornière porte mieux.
    pub sunk: f32,
    /// Part du tassement possible déjà faite (0 à 1).
    pub packed: f32,
}

/// Une roue ou un patin posé sur le sol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tread {
    /// Largeur et diamètre (m).
    pub width: f32,
    pub diameter: f32,
    /// Pression du pneu, gonflage et carcasse (Pa).
    pub inflation: f32,
}

/// Enfoncement d'une roue.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sinking {
    /// Enfoncement sous la surface (m).
    pub depth: f32,
    /// Force qui retient la roue (N).
    pub drag: f32,
    /// Longueur du contact (m).
    pub contact: f32,
}

impl Soil {
    /// Propriétés de `kind`.
    #[must_use]
    pub fn of(kind: SoilKind) -> &'static Self {
        match kind {
            SoilKind::Sand => &SAND,
            SoilKind::Snow => &SNOW,
            SoilKind::Mud => &MUD,
        }
    }

    /// Raideur de Bekker pour une empreinte large de `width`.
    fn stiffness(&self, width: f32) -> f32 {
        self.cohesive / width.max(0.01) + self.frictional
    }

    /// Enfoncement (m) d'un patin large de `width` sous la pression `pressure`, dans un sol sans
    /// fond.
    #[must_use]
    pub fn sink(&self, pressure: f32, width: f32) -> f32 {
        ((pressure - self.hold).max(0.0) / self.stiffness(width)).powf(1.0 / self.exponent)
    }

    /// Plus grand enfoncement possible dans `deep` mètres de matière.
    #[must_use]
    pub fn floor(&self, deep: f32) -> f32 {
        if self.packing > 1.0 {
            deep * (1.0 - 1.0 / self.packing)
        } else {
            // Une mince couche reste coincée dessous.
            (deep - 0.01).max(0.0)
        }
    }
}

impl Footing {
    /// Part de son allure que garde un marcheur dont le pied presse de `pressure` pascals.
    ///
    /// Marcher coûte plus sur un sol mou : fois 2,1 dans le sable sec, 1,8 dans un marais, et
    /// 1,3 + 8,2 par mètre d'enfoncement dans la neige (Soule et Goldman, 1972 ; Pandolf et al.,
    /// 1976). L'effort croît comme le carré de la vitesse : à effort égal, on va moins vite.
    #[must_use]
    pub fn pace(&self, pressure: f32, width: f32) -> f32 {
        let soil = Soil::of(self.kind);
        let bottom = soil.floor(self.deep + self.sunk);
        let depth = (soil.sink(pressure, width).min(bottom) - self.sunk).max(0.0);
        // Une couche mince ou déjà tassée ne coûte presque rien.
        let share = (depth / 0.03).min(1.0);
        let cost = match self.kind {
            SoilKind::Sand => 1.0 + 1.1 * share,
            SoilKind::Snow => 1.0 + 0.3 * share + 8.2 * depth,
            SoilKind::Mud => 1.0 + 0.8 * share + 8.2 * (depth - 0.03).max(0.0),
        };
        cost.sqrt().recip()
    }

    /// Enfoncement supplémentaire d'une roue sous `load` newtons, et ce qui la freine.
    #[must_use]
    pub fn roll(&self, load: f32, tread: &Tread) -> Sinking {
        let soil = Soil::of(self.kind);
        let (width, across) = (tread.width.max(0.02), tread.diameter.max(0.05));
        if self.deep <= 0.0 || load <= 0.0 {
            return Sinking::default();
        }
        let n = soil.exponent;
        let stiff = soil.stiffness(width);
        // Roue rigide : la pression sous elle équilibre la charge (Bekker, 1956). Le sol qui
        // porte d'avance se retranche.
        let held = soil.hold * width * 0.2 * across;
        let rigid = (3.0 * (load - held).max(0.0) / (width * stiff * (3.0 - n) * across.sqrt()))
            .powf(2.0 / (2.0 * n + 1.0));
        // Pneu mou : il s'aplatit plutôt que d'écraser davantage.
        let soft = soil.sink(tread.inflation, width);
        let whole = rigid.min(soft).min(0.5 * across);
        // Le fond porte le reste ; ce qui est déjà tassé ne s'enfonce plus.
        let bottom = soil.floor(self.deep + self.sunk);
        let total = whole.min(bottom);
        let depth = (total - self.sunk).max(0.0);
        let work = |z: f32| width * (stiff * z.powf(n + 1.0) / (n + 1.0) + soil.hold * z);
        Sinking {
            depth,
            drag: (work(total) - work(self.sunk.min(total))).max(0.0),
            contact: (across * total.max(0.003)).sqrt().min(0.7 * across),
        }
    }

    /// Enfoncement supplémentaire d'une chenille ou d'un patin long de `length`, sous `load`
    /// newtons : la pression est la même partout.
    #[must_use]
    pub fn slab(&self, load: f32, width: f32, length: f32) -> Sinking {
        let soil = Soil::of(self.kind);
        let (width, length) = (width.max(0.02), length.max(0.05));
        if self.deep <= 0.0 || load <= 0.0 {
            return Sinking::default();
        }
        let bottom = soil.floor(self.deep + self.sunk);
        let total = soil.sink(load / (width * length), width).min(bottom);
        let n = soil.exponent;
        let work =
            |z: f32| width * (soil.stiffness(width) * z.powf(n + 1.0) / (n + 1.0) + soil.hold * z);
        Sinking {
            depth: (total - self.sunk).max(0.0),
            drag: (work(total) - work(self.sunk.min(total))).max(0.0),
            contact: length,
        }
    }

    /// Force (N) qui porte un ventre de `area` m² enfoncé de `depth` mètres sous la surface.
    #[must_use]
    pub fn belly(&self, area: f32, width: f32, depth: f32) -> f32 {
        if depth <= 0.0 || self.deep <= 0.0 {
            return 0.0;
        }
        let soil = Soil::of(self.kind);
        let reached = soil.stiffness(width) * (self.sunk + depth).powf(soil.exponent) + soil.hold;
        // Une matière déjà tassée reprend sa charge en un centimètre ou deux.
        area * reached.min(5e5 * depth)
    }

    /// Plus grande poussée (N) d'une roue qui glisse de la part `slip` (0 à 1).
    #[must_use]
    pub fn thrust(&self, load: f32, tread: &Tread, sinking: &Sinking, slip: f32) -> f32 {
        let soil = Soil::of(self.kind);
        // Une neige tassée est plus dure sous la gomme.
        let bite = 1.0 + self.packed;
        let most = tread.width * sinking.contact * soil.cohesion * bite + load * soil.friction;
        let k = slip.abs() * sinking.contact / soil.shift;
        if k < 1e-4 {
            return most * 0.5 * k;
        }
        most * (1.0 - (1.0 - (-k).exp()) / k)
    }

    /// Force (N) qui retient une caisse large de `width` qui pousse `high` mètres de matière à
    /// `speed` m/s : la butée de la matière (Rankine), et l'élan qu'il faut lui donner.
    #[must_use]
    pub fn plow(&self, width: f32, high: f32, speed: f32) -> f32 {
        let soil = Soil::of(self.kind);
        let high = high.min(self.deep).max(0.0);
        let push = {
            let a = std::f32::consts::FRAC_PI_4 + 0.5 * soil.friction.atan();
            a.tan()
        };
        width
            * high
            * (0.5 * soil.density * GRAVITY * high * push * push
                + 2.0 * soil.cohesion * push
                + soil.density * speed * speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAR: Tread = Tread {
        width: 0.2,
        diameter: 0.64,
        inflation: 250_000.0,
    };

    fn on(kind: SoilKind, deep: f32) -> Footing {
        Footing {
            kind,
            deep,
            ..Footing::default()
        }
    }

    #[test]
    fn plates_sink_as_measured() {
        // Sable sec, plaque de 10 cm : 20,7 kPa à 2 cm et 44,4 kPa à 4 cm (Bekker).
        let sand = Soil::of(SoilKind::Sand);
        assert!((sand.sink(20_700.0, 0.1) - 0.02).abs() < 0.001);
        assert!((sand.sink(44_400.0, 0.1) - 0.04).abs() < 0.001);
        // Neige, plaque de 23 cm : 5,7 à 6,7 kPa à 10 cm, 10,3 à 12,9 kPa à 15 cm.
        let snow = Soil::of(SoilKind::Snow);
        assert!((snow.sink(6200.0, 0.115) - 0.10).abs() < 0.01);
        assert!((snow.sink(11_600.0, 0.115) - 0.15).abs() < 0.015);
    }

    #[test]
    fn deep_snow_holds_a_car_and_a_track_frees_it() {
        let load = 3700.0;
        let deep = on(SoilKind::Snow, 0.45);
        let sinking = deep.roll(load, &CAR);
        assert!((0.2..0.35).contains(&sinking.depth), "{sinking:?}");
        // Deux roues motrices contre quatre roues et une caisse qui pousse la neige.
        let push = 2.0 * deep.thrust(load, &CAR, &sinking, 0.3);
        let held = 4.0 * sinking.drag + deep.plow(1.6, 0.45 - 0.15, 0.0);
        assert!(push < held, "{push} contre {held}");

        let thin = on(SoilKind::Snow, 0.08);
        let sinking = thin.roll(load, &CAR);
        let push = 2.0 * thin.thrust(load, &CAR, &sinking, 0.3);
        assert!(push > 4.0 * sinking.drag, "{push} contre {sinking:?}");

        let rut = Footing {
            sunk: 0.3,
            deep: 0.17,
            packed: 1.0,
            ..deep
        };
        assert!(rut.roll(load, &CAR).depth < 0.01);
        assert!(rut.roll(load, &CAR).drag < 1.0);
    }

    #[test]
    fn soft_tyres_float_on_sand() {
        let sand = on(SoilKind::Sand, 1.0);
        let hard = sand.roll(3700.0, &CAR);
        let soft = sand.roll(
            3700.0,
            &Tread {
                inflation: 80_000.0,
                ..CAR
            },
        );
        assert!((0.05..0.15).contains(&hard.depth), "{hard:?}");
        assert!(soft.depth < hard.depth && soft.drag < 0.6 * hard.drag);
    }

    #[test]
    fn mud_swallows_a_wheel_down_to_the_bottom() {
        let mud = on(SoilKind::Mud, 0.15);
        let sinking = mud.roll(3700.0, &CAR);
        assert!((sinking.depth - 0.14).abs() < 0.005, "{sinking:?}");
        assert!(SoilKind::parse("lave").is_err_and(|e| e.contains("sand, snow, mud")));
    }
}
