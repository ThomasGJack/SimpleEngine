//! Programme : les images à calculer, dans l'ordre, pour obtenir une matière.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

use crate::PatineError;
use crate::generate::{Generator, buffer_texture, loop_textures};
use crate::graph::{Graph, Kind, Socket};
use crate::shader::{ShaderCode, Uniform, UniformKind};
use crate::text::sized_arrays;

/// Fonctions communes à tous les nœuds.
const COMMON: &str = include_str!("common.glsl");
/// Aperçu d'une forme 3D éclairée.
const PREVIEW_3D: &str = include_str!("preview_3d.glsl");

/// Emplacement de la première texture ; avant : les réglages et les deux façons de lire.
pub const FIRST_TEXTURE: usize = 3;

/// Une carte de la matière.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Map {
    /// Couleur et opacité.
    Color,
    /// Relief, vert vers le haut.
    Normal,
    /// Occlusion (rouge), rugosité (vert), métal (bleu).
    Surface,
    /// Lumière émise.
    Emission,
    /// Hauteur : blanc en haut.
    Height,
}

impl Map {
    /// Toutes les cartes.
    pub const ALL: [Self; 5] = [
        Self::Color,
        Self::Normal,
        Self::Surface,
        Self::Emission,
        Self::Height,
    ];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Normal => "normal",
            Self::Surface => "surface",
            Self::Emission => "emission",
            Self::Height => "height",
        }
    }
}

/// Un shader et ses réglages.
#[derive(Debug, Clone, Default)]
pub struct Pass {
    /// GLSL complet.
    pub glsl: String,
    /// Réglages, rangés dans l'ordre du tampon.
    pub uniforms: Vec<Uniform>,
    /// Textures lues, dans l'ordre des emplacements.
    pub textures: Vec<String>,
}

/// Image intermédiaire.
#[derive(Debug, Clone)]
pub struct Buffer {
    /// Shader qui la remplit.
    pub pass: Pass,
    /// Côté en pixels.
    pub size: u32,
    /// Précision de 32 bits par nombre.
    pub precise: bool,
    /// Des nœuds lisent ses versions réduites.
    pub mips: bool,
}

/// Une étape de calcul.
#[derive(Debug, Clone)]
pub enum Step {
    /// Remplit une texture.
    Fill {
        /// Texture remplie.
        texture: String,
        /// Contenu.
        buffer: Buffer,
    },
    /// Boucle : départ, puis N tours.
    Loop {
        /// Résultat.
        texture: String,
        /// Étape précédente, relue par le tour suivant.
        previous: String,
        /// Réglage qui porte le numéro du tour.
        counter: String,
        /// Image de départ.
        start: Buffer,
        /// Images recalculées à chaque tour.
        inner: Vec<Step>,
        /// Un tour.
        turn: Buffer,
        /// Nombre de tours.
        turns: u32,
        /// Divise le côté par deux à chaque tour.
        shrink: bool,
    },
}

/// Matière prête à être calculée.
#[derive(Debug, Clone, Default)]
pub struct Program {
    /// Images intermédiaires, dans l'ordre.
    pub steps: Vec<Step>,
    /// Cartes finales (celles que le graphe alimente).
    pub maps: BTreeMap<Map, Pass>,
    /// Images du projet : texture et chemin.
    pub images: BTreeMap<String, String>,
    /// Ce qui n'a pas pu être repris.
    pub warnings: Vec<String>,
    /// Matière partiellement transparente.
    pub transparent: bool,
}

struct Builder<'g> {
    graph: &'g Graph,
    images: BTreeMap<String, String>,
    warnings: Vec<String>,
    buffers: BTreeMap<String, ShaderCode>,
}

impl Program {
    /// Prépare toutes les cartes de la matière.
    ///
    /// # Errors
    /// Le graphe n'a pas de nœud de sortie.
    pub fn material(graph: &Graph) -> Result<Self, PatineError> {
        let material = graph.material().ok_or(PatineError::NoMaterial)?;
        let mut builder = Builder::new(graph);
        let mut out = Self::default();
        for map in Map::ALL {
            if let Some((code, value)) = builder.map(material, map) {
                if map == Map::Color {
                    out.transparent = graph.flag(material, "flags_transparent", false)
                        && builder.input(material, "opacity_tex").is_some();
                }
                let pass = builder.assemble(&code, &value);
                out.maps.insert(map, pass);
            }
        }
        builder.finish(&mut out)?;
        Ok(out)
    }

    /// Prépare l'aperçu d'une sortie d'un nœud.
    ///
    /// # Errors
    /// Boucle impossible à ordonner.
    pub fn preview(graph: &Graph, socket: Socket) -> Result<Self, PatineError> {
        let mut builder = Builder::new(graph);
        let mut generator = Generator::new(graph);
        let kind = graph
            .outputs(socket.0)
            .get(socket.1)
            .map(|o| o.kind.clone())
            .unwrap_or_default();
        let Some(socket) = graph.resolve(socket) else {
            return Err(PatineError::NothingThere);
        };
        let (code, value) = match kind.as_str() {
            "sdf3d" | "sdf3dc" => {
                let mut code = generator.socket(socket, "p");
                let value = code.output_values.get("sdf3d").cloned().unwrap_or_default();
                let body = std::mem::take(&mut code.code);
                let _ = writeln!(
                    code.defs,
                    "float mm_shape(vec3 p) {{\nfloat _seed_variation_ = 0.0;\nvec4 _controlled_variation_ = vec4(0.0);\n{body}\nreturn {value};\n}}\n{PREVIEW_3D}"
                );
                (code, "mm_preview(uv)".to_owned())
            }
            "tex3d" | "tex3d_gs" | "v4v4" => {
                let code = generator.socket(socket, "vec4(uv, 0.0, 0.0)");
                let value = code
                    .output_values
                    .get("tex3d")
                    .map(|v| format!("vec4({v}, 1.0)"))
                    .or_else(|| code.output_values.get("v4v4").cloned())
                    .unwrap_or_else(|| "vec4(0.0)".to_owned());
                (code, value)
            }
            _ => {
                let code = generator.socket(socket, "uv");
                let value = if let Some(shape) = code.output_values.get("sdf2d") {
                    format!(
                        "vec4(mix(vec3(0.12, 0.14, 0.2), vec3(0.95), smoothstep(0.002, -0.002, {shape})) * (0.85 + 0.15*cos({shape}*200.0)), 1.0)"
                    )
                } else if let Some(zones) = code.output_values.get("fill") {
                    format!("vec4(rand3(vec2(float(({zones}).x), float(({zones}).y))), 1.0)")
                } else {
                    code.output_values
                        .get("rgba")
                        .cloned()
                        .unwrap_or_else(|| "vec4(0.0)".to_owned())
                };
                (code, value)
            }
        };
        builder.keep(generator);
        builder.need(&code);
        let mut out = Self::default();
        let pass = builder.assemble(&code, &value);
        out.maps.insert(Map::Color, pass);
        builder.finish(&mut out)?;
        Ok(out)
    }

    /// Tous les shaders du programme.
    #[must_use]
    pub fn passes(&self) -> Vec<&Pass> {
        fn walk<'a>(steps: &'a [Step], out: &mut Vec<&'a Pass>) {
            for step in steps {
                match step {
                    Step::Fill { buffer, .. } => out.push(&buffer.pass),
                    Step::Loop {
                        start, inner, turn, ..
                    } => {
                        out.push(&start.pass);
                        walk(inner, out);
                        out.push(&turn.pass);
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.steps, &mut out);
        out.extend(self.maps.values());
        out
    }
}

impl<'g> Builder<'g> {
    fn new(graph: &'g Graph) -> Self {
        Self {
            graph,
            images: BTreeMap::new(),
            warnings: Vec::new(),
            buffers: BTreeMap::new(),
        }
    }

    fn assemble(&self, code: &ShaderCode, value: &str) -> Pass {
        assemble(code, value, &|texture| {
            node_of(texture).is_some_and(|id| {
                self.graph.flag(id, "f32", false) || !self.graph.flag(id, "filter", true)
            })
        })
    }

    fn keep(&mut self, generator: Generator<'g>) {
        self.images.extend(generator.images);
        for warning in generator.warnings {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
    }

    fn input(&self, material: usize, name: &str) -> Option<Socket> {
        let index = self
            .graph
            .inputs(material)
            .iter()
            .position(|i| i.name == name)?;
        self.graph.source(material, index)
    }

    /// Code d'une carte finale, si elle est alimentée (ou réglée).
    fn map(&mut self, material: usize, map: Map) -> Option<(ShaderCode, String)> {
        let mut generator = Generator::new(self.graph);
        let mut out = ShaderCode::default();
        let mut read = |this: &Self, input: &str, kind: &str| {
            let code = generator.socket(this.input(material, input)?, "uv");
            out.absorb(&code);
            out.code.push_str(&code.code);
            code.output_values.get(kind).cloned()
        };
        let value = match map {
            Map::Color => {
                let color = read(self, "albedo_tex", "rgb").unwrap_or_else(|| "vec3(1.0)".into());
                let alpha = read(self, "opacity_tex", "f").unwrap_or_else(|| "1.0".into());
                format!("vec4(({color})*p_albedo.rgb, ({alpha})*p_albedo.a)")
            }
            Map::Surface => {
                let ao = read(self, "ao_tex", "f").unwrap_or_else(|| "1.0".into());
                let rough = read(self, "roughness_tex", "f").unwrap_or_else(|| "1.0".into());
                let metal = read(self, "metallic_tex", "f").unwrap_or_else(|| "1.0".into());
                format!(
                    "vec4(mix(1.0, {ao}, p_occlusion), ({rough})*p_roughness, ({metal})*p_metallic, 1.0)"
                )
            }
            Map::Normal => {
                let normal = read(self, "normal_tex", "rgb")?;
                // Material Maker range le relief X et Z retournés ; SE suit glTF (vert en haut).
                // Un relief réglé sur « OpenGL » a déjà le bon Z (bleu au-dessus de la moitié).
                let _ = writeln!(
                    out.code,
                    "vec3 mm_normal = {normal};\nmm_normal = vec3(1.0-mm_normal.x, mm_normal.y, max(mm_normal.z, 1.0-mm_normal.z));"
                );
                "vec4(mm_normal, 1.0)".into()
            }
            Map::Emission => {
                let light = read(self, "emission_tex", "rgb")?;
                format!("vec4({light}, 1.0)")
            }
            Map::Height => {
                let depth = read(self, "depth_tex", "f")?;
                // 16 bits par pixel, rangés sur le rouge et le vert.
                let _ = writeln!(
                    out.code,
                    "float mm_height = floor(clamp(1.0-({depth}), 0.0, 1.0)*65535.0+0.5);"
                );
                "vec4(floor(mm_height/256.0)/255.0, mod(mm_height, 256.0)/255.0, 0.0, 1.0)".into()
            }
        };
        let number = |name: &str| self.graph.number(material, name, 1.0);
        let albedo =
            crate::values::color(&self.graph.value(material, "albedo_color")).unwrap_or([1.0; 4]);
        out.add_uniform(Uniform::list("p_albedo", UniformKind::Vec4, None, &albedo));
        out.add_uniform(Uniform::float("p_roughness", number("roughness")));
        out.add_uniform(Uniform::float("p_metallic", number("metallic")));
        out.add_uniform(Uniform::float("p_occlusion", number("ao").min(1.0)));
        self.keep(generator);
        self.need(&out);
        Some((out, value))
    }

    /// Prépare toutes les images intermédiaires lues par un morceau de code.
    fn need(&mut self, code: &ShaderCode) {
        let textures: Vec<String> = textures(code).map(str::to_owned).collect();
        for texture in textures {
            let Some(id) = node_of(&texture) else {
                continue;
            };
            match self.graph.nodes[id].kind {
                Kind::Buffer(_) if !self.buffers.contains_key(&texture) => {
                    self.buffer(&texture, (id, 0));
                }
                Kind::Iterate => {
                    let (result, previous) = loop_textures(id);
                    if !self.buffers.contains_key(&result) {
                        self.buffer(&result, (id, 0));
                        self.buffer(&previous, (id, 1));
                    }
                }
                _ => {}
            }
        }
    }

    fn buffer(&mut self, texture: &str, (id, input): Socket) {
        // Réservé avant le calcul : une boucle se relit elle-même.
        self.buffers.insert(texture.to_owned(), ShaderCode::black());
        let mut generator = Generator::new(self.graph);
        let code = self
            .graph
            .source(id, input)
            .map_or_else(ShaderCode::black, |s| generator.socket(s, "uv"));
        self.keep(generator);
        self.need(&code);
        self.buffers.insert(texture.to_owned(), code);
    }

    fn finish(mut self, out: &mut Program) -> Result<(), PatineError> {
        let mips = self.mipmapped(out);
        let wanted: BTreeSet<String> = out
            .maps
            .values()
            .flat_map(|p| p.textures.iter().cloned())
            .collect();
        let mut done = HashSet::new();
        out.steps = self.order(&wanted, &mut done, &mut Vec::new(), &mips)?;
        out.images = std::mem::take(&mut self.images);
        out.warnings = std::mem::take(&mut self.warnings);
        Ok(())
    }

    /// Textures dont un nœud lit lui-même les versions réduites.
    fn mipmapped(&self, out: &Program) -> HashSet<String> {
        let mut all = String::new();
        for text in self
            .buffers
            .values()
            .flat_map(|c| [&c.defs, &c.code])
            .chain(out.maps.values().map(|p| &p.glsl))
        {
            for line in text.lines().filter(|l| l.contains("textureLod(")) {
                if !line.trim_end().ends_with(", 0.0);") {
                    all.push_str(line);
                    all.push('\n');
                }
            }
        }
        self.buffers
            .keys()
            .filter(|t| all.contains(t.as_str()))
            .cloned()
            .collect()
    }

    fn dependencies(&self, texture: &str) -> BTreeSet<String> {
        let read = |name: &str| -> BTreeSet<String> {
            self.buffers
                .get(name)
                .map(|c| {
                    textures(c)
                        .filter(|t| self.buffers.contains_key(*t))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        read(texture)
    }

    /// `texture` dépend-elle, de près ou de loin, d'une étape de boucle ?
    fn depends(&self, texture: &str, on: &str, seen: &mut HashSet<String>) -> bool {
        texture == on
            || (seen.insert(texture.to_owned())
                && self
                    .dependencies(texture)
                    .iter()
                    .any(|t| self.depends(t, on, seen)))
    }

    fn order(
        &self,
        wanted: &BTreeSet<String>,
        done: &mut HashSet<String>,
        stack: &mut Vec<String>,
        mips: &HashSet<String>,
    ) -> Result<Vec<Step>, PatineError> {
        let mut steps = Vec::new();
        for texture in wanted {
            if done.contains(texture) || !self.buffers.contains_key(texture) {
                continue;
            }
            let Some(id) = node_of(texture) else {
                continue;
            };
            if stack.contains(texture) {
                return Err(PatineError::Cycle(self.graph.nodes[id].name.clone()));
            }
            stack.push(texture.clone());
            let make = |texture: &str| {
                let code = self.buffers.get(texture).cloned().unwrap_or_default();
                let value = code
                    .output_values
                    .get("rgba")
                    .cloned()
                    .unwrap_or_else(|| "vec4(0.0)".to_owned());
                Buffer {
                    pass: self.assemble(&code, &value),
                    size: Generator::new(self.graph).size(id),
                    precise: self.graph.flag(id, "f32", false),
                    mips: mips.contains(texture) && self.graph.flag(id, "mipmap", true),
                }
            };
            if matches!(self.graph.nodes[id].kind, Kind::Iterate) {
                let (result, previous) = loop_textures(id);
                let (inside, outside): (BTreeSet<String>, BTreeSet<String>) = self
                    .dependencies(&previous)
                    .into_iter()
                    .filter(|t| *t != previous)
                    .partition(|t| self.depends(t, &previous, &mut HashSet::new()));
                steps.extend(self.order(&self.dependencies(&result), done, stack, mips)?);
                steps.extend(self.order(&outside, done, stack, mips)?);
                let mut within = done.clone();
                within.insert(previous.clone());
                within.insert(result.clone());
                let mut inner = self.order(&inside, &mut within, stack, mips)?;
                // Ce qui ne dépend pas de la boucle est calculé une seule fois, avant elle.
                let fixed = |s: &Step| {
                    let (Step::Fill { texture, .. } | Step::Loop { texture, .. }) = s;
                    !self.depends(texture, &previous, &mut HashSet::new())
                };
                let before: Vec<Step> = inner.extract_if(.., |s| fixed(s)).collect();
                for step in &before {
                    let (Step::Fill { texture, .. } | Step::Loop { texture, .. }) = step;
                    done.insert(texture.clone());
                }
                steps.extend(before);
                let (start, turn) = (make(&result), make(&previous));
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let turns = self.graph.number(id, "iterations", 5.0).clamp(0.0, 200.0) as u32;
                let mips = start.mips || turn.mips || mips.contains(&previous);
                steps.push(Step::Loop {
                    counter: format!("o{id}_iteration"),
                    start: Buffer { mips, ..start },
                    turn: Buffer { mips, ..turn },
                    inner,
                    turns,
                    shrink: self.graph.flag(id, "shrink", false),
                    texture: result.clone(),
                    previous: previous.clone(),
                });
                done.insert(result);
                done.insert(previous);
            } else {
                steps.extend(self.order(&self.dependencies(texture), done, stack, mips)?);
                steps.push(Step::Fill {
                    texture: texture.clone(),
                    buffer: make(texture),
                });
                done.insert(texture.clone());
            }
            stack.pop();
        }
        Ok(steps)
    }
}

fn textures(code: &ShaderCode) -> impl Iterator<Item = &str> {
    code.uniforms
        .iter()
        .filter(|u| u.kind == UniformKind::Texture)
        .map(|u| u.name.as_str())
}

/// Nœud qui remplit une texture (`o12_tex`).
fn node_of(texture: &str) -> Option<usize> {
    let rest = texture.strip_prefix('o')?;
    let end = rest.find('_')?;
    let id = rest[..end].parse().ok()?;
    let known = [buffer_texture(id), loop_textures(id).0, loop_textures(id).1];
    known.iter().any(|t| t == texture).then_some(id)
}

/// Shader complet : réglages, textures, fonctions, puis la couleur du pixel.
///
/// `sharp` : textures lues pixel par pixel, sans mélange.
fn assemble(code: &ShaderCode, value: &str, sharp: &dyn Fn(&str) -> bool) -> Pass {
    let main = format!(
        "void main() {{\n  float _seed_variation_ = 0.0;\n  vec4 _controlled_variation_ = vec4(0.0);\n  vec2 uv = gl_FragCoord.xy / mm_size;\n{}\n  mm_out = {value};\n}}\n",
        code.code
    );
    let body = format!("{}\n{main}", code.defs);
    let globals = code.used_globals(&body);
    let mut uniforms: Vec<Uniform> = code
        .uniforms
        .iter()
        .filter(|u| u.kind != UniformKind::Texture)
        .cloned()
        .collect();
    uniforms.push(Uniform::float("mm_size", 1.0));
    // Les plus gros d'abord : aucun trou dans le tampon.
    uniforms.sort_by_key(|u| u.kind);
    let textures: Vec<String> = textures(code).map(str::to_owned).collect();
    let mut glsl = String::from(
        "#version 450\nlayout(location = 0) out vec4 mm_out;\nlayout(std430, set = 0, binding = 0) readonly buffer MmParams {\n",
    );
    for uniform in &uniforms {
        let _ = match uniform.count {
            Some(n) => writeln!(glsl, "  {} {}[{n}];", uniform.kind.glsl(), uniform.name),
            None => writeln!(glsl, "  {} {};", uniform.kind.glsl(), uniform.name),
        };
    }
    glsl.push_str("};\nlayout(set = 0, binding = 1) uniform sampler mm_smooth;\nlayout(set = 0, binding = 2) uniform sampler mm_sharp;\n");
    for (i, texture) in textures.iter().enumerate() {
        let reader = if sharp(texture) {
            "mm_sharp"
        } else {
            "mm_smooth"
        };
        let _ = writeln!(
            glsl,
            "layout(set = 0, binding = {}) uniform texture2D {texture}_image;\n#define {texture} sampler2D({texture}_image, {reader})",
            i + FIRST_TEXTURE
        );
    }
    let _ = write!(
        glsl,
        "const float PI = 3.14159265359;\nconst float TAU = 6.28318530718;\nconst float elapsed_time = 0.0;\n{COMMON}\n{}",
        sized_arrays(&format!("{globals}\n{body}"), |name| uniforms
            .iter()
            .find(|u| u.name == name)
            .and_then(|u| u.count))
    );
    Pass {
        glsl,
        uniforms,
        textures,
    }
}
