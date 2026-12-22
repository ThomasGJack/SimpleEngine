//! Morceaux de code GLSL assemblés par le générateur : fonctions communes, réglages, définitions
//! et code en ligne de chaque nœud.

use std::collections::BTreeMap;

use crate::text::{declaration_name, split_declarations};

/// Types de données qui circulent entre les nœuds, dans l'ordre de préférence.
pub const TYPES: [IoType; 10] = [
    IoType::new("f", "float", "vec2 uv", "uv", "gris"),
    IoType::new("rgb", "vec3", "vec2 uv", "uv", "couleur"),
    IoType::new("rgba", "vec4", "vec2 uv", "uv", "couleur et opacité"),
    IoType::new("sdf2d", "float", "vec2 uv", "uv", "forme 2D"),
    IoType::new("sdf3d", "float", "vec3 p", "p", "forme 3D"),
    IoType::new("sdf3dc", "vec2", "vec3 p", "p", "forme 3D colorée"),
    IoType::new("tex3d_gs", "float", "vec4 p", "p", "gris 3D"),
    IoType::new("tex3d", "vec3", "vec4 p", "p", "couleur 3D"),
    IoType::new("v4v4", "vec4", "vec4 p", "p", "fonction de quatre nombres"),
    IoType::new("fill", "vec4", "vec2 uv", "uv", "zones"),
];

/// Un type de donnée : son nom dans les fichiers, son type GLSL et ce dont il dépend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoType {
    /// Nom dans les fichiers (`f`, `rgb`, `sdf3d`…).
    pub name: &'static str,
    /// Type GLSL de la valeur.
    pub glsl: &'static str,
    /// Paramètre d'une fonction qui la calcule.
    pub arguments: &'static str,
    /// Nom de ce paramètre.
    pub argument: &'static str,
    /// Nom en français.
    pub label: &'static str,
}

impl IoType {
    const fn new(
        name: &'static str,
        glsl: &'static str,
        arguments: &'static str,
        argument: &'static str,
        label: &'static str,
    ) -> Self {
        Self {
            name,
            glsl,
            arguments,
            argument,
            label,
        }
    }

    /// Cherche un type par son nom.
    #[must_use]
    pub fn find(name: &str) -> Option<Self> {
        TYPES.into_iter().find(|t| t.name == name)
    }

    /// Une sortie de type `self` peut-elle alimenter une entrée de type `input` ?
    #[must_use]
    pub fn feeds(self, input: Self) -> bool {
        self.family() == input.family()
    }

    fn family(self) -> u8 {
        match self.name {
            "f" | "rgb" | "rgba" => 0,
            "sdf2d" => 1,
            "sdf3d" | "sdf3dc" => 2,
            "tex3d" | "tex3d_gs" => 3,
            "v4v4" => 4,
            _ => 5,
        }
    }

    /// Conversions automatiques vers les autres types de la même famille.
    fn conversions(self) -> &'static [(&'static str, &'static str)] {
        match self.name {
            "f" => &[("rgb", "vec3($)"), ("rgba", "vec4(vec3($), 1.0)")],
            "rgb" => &[("f", "(dot($, vec3(1.0))/3.0)"), ("rgba", "vec4($, 1.0)")],
            "rgba" => &[("f", "(dot(($).rgb, vec3(1.0))/3.0)"), ("rgb", "(($).rgb)")],
            "sdf3d" => &[("sdf3dc", "vec2($, 0.0)")],
            "sdf3dc" => &[("sdf3d", "($).x")],
            "tex3d_gs" => &[("tex3d", "vec3($)")],
            "tex3d" => &[("tex3d_gs", "(dot($, vec3(1.0))/3.0)")],
            _ => &[],
        }
    }
}

/// Type d'un réglage envoyé au shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UniformKind {
    /// Quatre nombres (couleur, point de spline).
    Vec4,
    /// Deux nombres.
    Vec2,
    /// Un nombre.
    Float,
    /// Un entier.
    Int,
    /// Une texture calculée par une passe précédente, ou une image.
    Texture,
}

impl UniformKind {
    /// Type GLSL.
    #[must_use]
    pub const fn glsl(self) -> &'static str {
        match self {
            Self::Vec4 => "vec4",
            Self::Vec2 => "vec2",
            Self::Float => "float",
            Self::Int => "int",
            Self::Texture => "sampler2D",
        }
    }

    /// Taille en octets.
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::Vec4 => 16,
            Self::Vec2 => 8,
            Self::Float | Self::Int => 4,
            Self::Texture => 0,
        }
    }
}

/// Un réglage du shader, modifiable sans le recompiler.
#[derive(Debug, Clone, PartialEq)]
pub struct Uniform {
    /// Nom dans le shader.
    pub name: String,
    /// Type.
    pub kind: UniformKind,
    /// Nombre d'éléments si c'est un tableau.
    pub count: Option<usize>,
    /// Valeurs (les entiers sont rangés tels quels, en bits).
    pub data: Vec<u32>,
}

impl Uniform {
    /// Un nombre.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn float(name: impl Into<String>, value: f64) -> Self {
        Self::list(name, UniformKind::Float, None, &[value as f32])
    }

    /// Un réglage quelconque, à partir de nombres.
    #[must_use]
    pub fn list(
        name: impl Into<String>,
        kind: UniformKind,
        count: Option<usize>,
        values: &[f32],
    ) -> Self {
        Self {
            name: name.into(),
            kind,
            count,
            data: values.iter().map(|v| v.to_bits()).collect(),
        }
    }

    /// Une texture.
    #[must_use]
    pub fn texture(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: UniformKind::Texture,
            count: None,
            data: Vec::new(),
        }
    }
}

/// Code produit par un nœud (et par tout ce qui l'alimente).
#[derive(Debug, Clone, Default)]
pub struct ShaderCode {
    /// Fonctions partagées par tous les nœuds du même genre.
    pub globals: Vec<String>,
    /// Réglages et textures.
    pub uniforms: Vec<Uniform>,
    /// Fonctions propres à chaque nœud.
    pub defs: String,
    /// Code en ligne.
    pub code: String,
    /// Type de la sortie.
    pub output_type: String,
    /// Expression de la sortie, par type.
    pub output_values: BTreeMap<String, String>,
    /// Sortie recopiée telle quelle depuis l'entrée (nœuds « aiguillage »).
    pub alias: Option<(String, BTreeMap<String, String>)>,
}

impl ShaderCode {
    /// Noir transparent : ce que donne une entrée qui n'est reliée à rien.
    #[must_use]
    pub fn black() -> Self {
        Self {
            output_type: "rgba".to_owned(),
            output_values: [
                ("f", "0.0"),
                ("rgb", "vec3(0.0)"),
                ("rgba", "vec4(0.0, 0.0, 0.0, 0.0)"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
            ..Self::default()
        }
    }

    /// Ajoute une fonction partagée, une seule fois.
    pub fn add_global(&mut self, code: &str) {
        if !code.is_empty() && !self.globals.iter().any(|g| g == code) {
            self.globals.push(code.to_owned());
        }
    }

    /// Ajoute un réglage, une seule fois.
    pub fn add_uniform(&mut self, uniform: Uniform) {
        if !self.uniforms.iter().any(|u| u.name == uniform.name) {
            self.uniforms.push(uniform);
        }
    }

    /// Reprend les définitions d'un autre morceau (pas son code en ligne).
    pub fn absorb(&mut self, other: &Self) {
        for uniform in &other.uniforms {
            self.add_uniform(uniform.clone());
        }
        self.defs.push_str(&other.defs);
        for global in &other.globals {
            self.add_global(global);
        }
    }

    /// Complète la sortie avec les types voisins (un gris se lit aussi comme une couleur).
    pub fn convert(&mut self) {
        let Some(ty) = IoType::find(&self.output_type) else {
            return;
        };
        let Some(value) = self.output_values.get(ty.name).cloned() else {
            return;
        };
        for (name, expression) in ty.conversions() {
            self.output_values
                .entry((*name).to_owned())
                .or_insert_with(|| expression.replace('$', &value));
        }
    }

    /// Fonctions partagées réellement utilisées par `code`, dans l'ordre.
    #[must_use]
    pub fn used_globals(&self, code: &str) -> String {
        let mut kept: Vec<String> = Vec::new();
        let mut text = String::new();
        for global in self.globals.iter().rev() {
            for declaration in split_declarations(global).into_iter().rev() {
                let name = declaration_name(&declaration);
                if matches!(name, "PI" | "TAU") {
                    continue;
                }
                if name.is_empty() || code.contains(name) || text.contains(name) {
                    text.push_str(&declaration);
                    text.push('\n');
                    kept.push(declaration);
                }
            }
        }
        kept.reverse();
        kept.join("\n")
    }
}
