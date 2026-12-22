//! Générateur : transforme un graphe en GLSL.
//!
//! Même principe que Material Maker (licence MIT) : on part d'une sortie et on remonte les liens.
//! Chaque nœud ajoute ses fonctions, puis son code en ligne, une fois par position lue.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::graph::{Graph, Kind, Socket};
use crate::library::library;
use crate::model::Model;
use crate::shader::{IoType, ShaderCode, TYPES, Uniform, UniformKind};
use crate::text::{matching, split_arguments, word_length};
use crate::values::{Curve, Gradient, Pixels, color, points, splines};

/// Profondeur de liens au-delà de laquelle on suppose une boucle.
const MAX_DEPTH: usize = 160;

/// Une variable du code d'un nœud.
#[derive(Debug, Clone)]
enum Variable {
    /// Remplacée par ce texte.
    Text(String),
    /// Entrée numéro N, lue à la position donnée entre parenthèses.
    Input(usize),
}

type Variables = HashMap<String, Variable>;

/// Positions déjà calculées pour chaque nœud, par niveau de fonction.
#[derive(Debug, Clone)]
struct Context(Vec<HashMap<usize, Vec<String>>>);

impl Context {
    fn known(&self, id: usize) -> bool {
        self.0.iter().any(|level| level.contains_key(&id))
    }

    /// Numéro d'une position déjà calculée à ce niveau, ou `None` (et on la note).
    fn variant(&mut self, id: usize, at: &str) -> Option<usize> {
        for level in &mut self.0 {
            level.entry(id).or_default();
        }
        let known = self.0.last_mut()?.entry(id).or_default();
        let found = known.iter().position(|v| v == at);
        if found.is_none() {
            known.push(at.to_owned());
        }
        found
    }

    /// Numéro de la position, et si elle est nouvelle.
    fn number(&mut self, id: usize, at: &str) -> (usize, bool) {
        match self.variant(id, at) {
            Some(n) => (n, false),
            None => (
                self.0
                    .last()
                    .and_then(|l| l.get(&id))
                    .map_or(0, |v| v.len().saturating_sub(1)),
                true,
            ),
        }
    }
}

/// Générateur de code pour un graphe.
pub struct Generator<'g> {
    graph: &'g Graph,
    context: Context,
    depth: usize,
    /// Images du projet lues par le graphe : texture et chemin.
    pub images: BTreeMap<String, String>,
    /// Ce qui n'a pas pu être calculé, en clair.
    pub warnings: Vec<String>,
}

/// Nom de la texture d'une image intermédiaire.
#[must_use]
pub fn buffer_texture(id: usize) -> String {
    format!("o{id}_tex")
}

/// Noms des textures d'une boucle : résultat, et étape précédente.
#[must_use]
pub fn loop_textures(id: usize) -> (String, String) {
    (format!("o{id}_it_tex"), format!("o{id}_loop_tex"))
}

fn text(value: impl Into<String>) -> Variable {
    Variable::Text(value.into())
}

impl<'g> Generator<'g> {
    /// Prépare le générateur.
    #[must_use]
    pub fn new(graph: &'g Graph) -> Self {
        Self {
            graph,
            context: Context(vec![HashMap::new()]),
            depth: 0,
            images: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    /// Code d'une sortie, lue à la position `at`, avec toutes les conversions de type.
    pub fn socket(&mut self, socket: Socket, at: &str) -> ShaderCode {
        let mut code = self.raw(socket, at);
        if code.output_type.is_empty() {
            code = ShaderCode::black();
        }
        code.convert();
        code
    }

    fn raw(&mut self, (id, output): Socket, at: &str) -> ShaderCode {
        if self.depth > MAX_DEPTH {
            self.warn(format!(
                "les liens de « {} » forment une boucle ; passer par un nœud iterate_buffer",
                self.graph.nodes[id].name
            ));
            return ShaderCode::black();
        }
        self.depth += 1;
        let forward = match &self.graph.nodes[id].kind {
            Kind::Shader(model) => {
                let model = std::rc::Rc::clone(model);
                let code = self.shader(id, &model, output, at);
                self.depth -= 1;
                return code;
            }
            Kind::Buffer(_) | Kind::Iterate | Kind::Image => {
                let code = self.texture(id, output, at);
                self.depth -= 1;
                return code;
            }
            Kind::Unsupported(kind) => {
                self.warn(format!(
                    "nœud « {} » ({kind}) pas encore calculé par SE, remplacé par du noir",
                    self.graph.nodes[id].name
                ));
                None
            }
            Kind::Graph(_) | Kind::Material(_) | Kind::Remote(_) | Kind::Comment => None,
            Kind::Ports(_) => self.graph.source(id, output),
            Kind::Switch => self.graph.source(id, self.graph.switch_input(id, output)),
            Kind::Reroute => self.graph.source(id, 0),
            Kind::Portal(_) => self.graph.portal_source(id),
        };
        let code = forward.map_or_else(ShaderCode::black, |source| self.raw(source, at));
        self.depth -= 1;
        code
    }

    /// Lecture d'une image intermédiaire ou d'une image du projet.
    fn texture(&mut self, id: usize, output: usize, at: &str) -> ShaderCode {
        let node = &self.graph.nodes[id];
        let mut out = ShaderCode {
            output_type: "rgba".to_owned(),
            ..ShaderCode::default()
        };
        let (texture, at_texel) = match &node.kind {
            Kind::Image => {
                let texture = buffer_texture(id);
                let path = self.graph.value(id, "image");
                self.images
                    .insert(texture.clone(), path.as_str().unwrap_or("").to_owned());
                let mut uv = at.to_owned();
                if self.graph.flag(id, "fix_ar", false) {
                    out.add_uniform(Uniform::list(
                        format!("{texture}_ratio"),
                        UniformKind::Float,
                        None,
                        &[1.0],
                    ));
                    uv = format!(
                        "((({uv}) - vec2(0.0, (1.0-{texture}_ratio)/2.0)) * vec2(1.0, 1.0/{texture}_ratio))"
                    );
                }
                uv = if self.graph.flag(id, "clamp", false) {
                    format!("clamp({uv}, vec2(0.0), vec2(1.0))")
                } else {
                    format!("fract({uv})")
                };
                (texture, uv)
            }
            Kind::Iterate => {
                let (result, step) = loop_textures(id);
                (
                    if output == 0 { result } else { step },
                    format!("fract({at})"),
                )
            }
            _ => (buffer_texture(id), format!("fract({at})")),
        };
        let size = format!("{texture}_size");
        let sharp = !self.graph.flag(id, "filter", true);
        if !matches!(node.kind, Kind::Image) {
            out.add_uniform(Uniform::float(&size, f64::from(self.size(id))));
        }
        if matches!(node.kind, Kind::Iterate) {
            out.add_uniform(Uniform {
                name: format!("o{id}_iteration"),
                kind: UniformKind::Int,
                count: None,
                data: vec![0],
            });
        }
        let at_texel = if sharp && !matches!(node.kind, Kind::Image) {
            format!("((floor({at_texel} * {size})+vec2(0.5))/{size})")
        } else {
            at_texel
        };
        let lod = match node.kind {
            Kind::Buffer(0) if output == 1 => {
                let name = format!("p_o{id}_lod");
                out.add_uniform(Uniform::float(&name, self.graph.number(id, "lod", 0.0)));
                name
            }
            _ => "0.0".to_owned(),
        };
        out.add_uniform(Uniform::texture(&texture));
        let (variant, new) = self.context.number(id, &format!("{output},{at}"));
        let name = format!("o{id}_{output}_{variant}");
        if new {
            out.code = format!("vec4 {name} = textureLod({texture}, {at_texel}, {lod});\n");
        }
        out.output_values.insert("rgba".to_owned(), name);
        out
    }

    /// Côté d'une image intermédiaire, en pixels.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn size(&self, id: usize) -> u32 {
        1 << self.graph.number(id, "size", 9.0).clamp(0.0, 12.0) as u32
    }

    fn shader(&mut self, id: usize, model: &Model, output: usize, at: &str) -> ShaderCode {
        let mut out = ShaderCode::default();
        let Some(port) = model.outputs.get(output) else {
            let name = &self.graph.nodes[id].name;
            self.warn(format!(
                "« {name} » n'a pas de sortie {output} ; sorties : 0 à {}",
                model.outputs.len().saturating_sub(1)
            ));
            return out;
        };
        let declare = !self.context.known(id);
        let mut variables = self.common(id, model, at, &mut out);
        self.params(id, model, &mut variables, &mut out, declare);
        for (i, input) in model.inputs.iter().enumerate() {
            if declare && input.function {
                self.input_function(id, i, &input.name, &input.kind, &mut out);
            }
            variables.insert(input.name.clone(), Variable::Input(i));
        }
        if declare {
            for include in &model.includes {
                out.add_global(library().global(include));
            }
            out.add_global(&model.global);
            // Marque le nœud comme déclaré même s'il n'a pas de code en ligne.
            for level in &mut self.context.0 {
                level.entry(id).or_default();
            }
            if !model.instance.trim().is_empty() {
                let instance = self.replace(id, model, &model.instance, &mut variables, &mut out);
                out.defs.push_str(&instance);
                out.defs.push('\n');
            }
        }
        if !model.code.is_empty() && !port.code.iter().any(|(_, c)| c.contains("@NOCODE")) {
            let (variant, new) = self.context.number(id, at);
            variables.insert("name_uv".to_owned(), text(format!("o{id}_{variant}")));
            if new {
                let code = self.replace(id, model, &model.code, &mut variables, &mut out);
                out.code.push_str(&code);
                out.code.push('\n');
            }
        }
        let (variant, new) = self.context.number(id, &format!("{at},{output}"));
        for (kind, code) in &port.code {
            let keep = code.contains("@KEEPTYPE");
            let code = code.replace("@NOCODE", "").replace("@KEEPTYPE", "");
            let expression = self.replace(id, model, code.trim(), &mut variables, &mut out);
            if keep && let Some((kind, values)) = out.alias.take() {
                out.output_type = kind;
                out.output_values = values;
                return out;
            }
            let name = format!("o{id}_{output}_{variant}_{kind}");
            if new {
                let glsl = IoType::find(kind).map_or("float", |t| t.glsl);
                out.code
                    .push_str(&format!("{glsl} {name} = {expression};\n"));
            }
            out.output_values.insert(kind.clone(), name);
        }
        out.output_type.clone_from(&port.kind);
        out
    }

    fn common(&self, id: usize, model: &Model, at: &str, out: &mut ShaderCode) -> Variables {
        let mut variables = Variables::new();
        let seed = format!("seed_o{id}");
        variables.insert("uv".to_owned(), text(at));
        variables.insert("time".to_owned(), text("elapsed_time"));
        for (name, uniform) in self.graph.named(id) {
            variables.insert(name, text(uniform.name.clone()));
            out.add_uniform(uniform);
        }
        variables.insert("name".to_owned(), text(format!("o{id}")));
        let random = model.uses_seed
            || model.params.iter().any(|p| {
                self.graph
                    .value(id, &p.name)
                    .as_str()
                    .is_some_and(|v| v.contains("$rnd"))
            });
        if random {
            out.add_uniform(Uniform::float(&seed, self.graph.seed(id)));
        }
        variables.insert(
            "seed".to_owned(),
            text(format!("({seed}+fract(_seed_variation_))")),
        );
        for (i, axis) in ["x", "y", "z", "w"].iter().enumerate() {
            variables.insert(
                format!("?{}", i + 1),
                text(format!("_controlled_variation_.{axis}")),
            );
        }
        variables.insert("node_id".to_owned(), text(id.to_string()));
        variables
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn params(
        &mut self,
        id: usize,
        model: &Model,
        variables: &mut Variables,
        out: &mut ShaderCode,
        declare: bool,
    ) {
        let mut offset = 0;
        for param in &model.params {
            let value = self.graph.value(id, &param.name);
            let name = format!("o{id}_{}", param.name);
            let uniform = format!("p_{name}");
            let replaced = match param.kind.as_str() {
                "float" => {
                    let replaced = if let Some(number) = value.as_f64() {
                        out.add_uniform(Uniform::float(&uniform, number));
                        uniform
                    } else if let Some(formula) = value.as_str() {
                        format!("({})", random_calls(formula, offset))
                    } else {
                        "0.0".to_owned()
                    };
                    offset += 17;
                    replaced
                }
                "color" => {
                    let value = color(&value).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    out.add_uniform(Uniform::list(&uniform, UniformKind::Vec4, None, &value));
                    uniform
                }
                "enum" => {
                    let chosen = value.as_f64().unwrap_or(0.0).max(0.0) as usize;
                    param
                        .values
                        .get(chosen)
                        .or_else(|| param.values.first())
                        .map(|c| c.value.clone())
                        .unwrap_or_default()
                }
                "boolean" => {
                    let on = value
                        .as_bool()
                        .unwrap_or_else(|| value.as_f64().unwrap_or(0.0) != 0.0);
                    on.to_string()
                }
                "size" => {
                    let power = value.as_f64().unwrap_or(9.0).clamp(0.0, 14.0);
                    out.add_uniform(Uniform::float(&uniform, power.exp2()));
                    uniform
                }
                "gradient" => {
                    let gradient = Gradient::read(&value).unwrap_or_else(|| {
                        Gradient::linear(vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0; 4])])
                    });
                    if declare {
                        out.defs.push_str(&gradient.glsl(&name));
                    }
                    for uniform in gradient.uniforms(&name) {
                        out.add_uniform(uniform);
                    }
                    format!("{name}_gradient_fct")
                }
                "curve" => {
                    let curve = Curve::read(&value);
                    if declare {
                        out.defs.push_str(&curve.glsl(&name));
                    }
                    out.add_uniform(curve.uniforms(&name));
                    format!("{name}_curve_fct")
                }
                "polygon" | "polyline" | "lattice" => {
                    let list = points(&value);
                    let uniform = format!("{uniform}_pos");
                    out.add_uniform(Uniform::list(
                        &uniform,
                        UniformKind::Vec2,
                        Some(list.len() / 2),
                        &list,
                    ));
                    if param.kind == "lattice" {
                        let side = |axis: &str| {
                            value
                                .get("size")
                                .and_then(|s| s.get(axis))
                                .and_then(Value::as_f64)
                                .unwrap_or(1.0) as u32
                        };
                        variables.insert(
                            format!("{}_size", param.name),
                            text(format!("ivec2({}, {})", side("x"), side("y"))),
                        );
                    }
                    uniform
                }
                "splines" => {
                    let list = splines(&value);
                    let uniform = format!("{uniform}_points");
                    out.add_uniform(Uniform::list(
                        &uniform,
                        UniformKind::Vec4,
                        Some(list.len() / 4),
                        &list,
                    ));
                    uniform
                }
                "pixels" => {
                    let pixels = Pixels::read(&value);
                    if declare {
                        out.defs.push_str(&pixels.glsl(&name));
                    }
                    for uniform in pixels.uniforms(&name) {
                        out.add_uniform(uniform);
                    }
                    variables.insert(format!("{}_size", param.name), text(format!("{name}_size")));
                    format!("{name}_pixels_fct")
                }
                other => {
                    let node = &self.graph.nodes[id].name;
                    self.warn(format!(
                        "réglage « {} » de « {node} » : type « {other} » inconnu",
                        param.name
                    ));
                    "0.0".to_owned()
                }
            };
            variables.insert(param.name.clone(), Variable::Text(replaced));
        }
    }

    /// Fonction qui lit une entrée à une position quelconque.
    fn input_function(
        &mut self,
        id: usize,
        index: usize,
        name: &str,
        kind: &str,
        out: &mut ShaderCode,
    ) {
        let (Some(source), Some(ty)) = (self.graph.source(id, index), IoType::find(kind)) else {
            return;
        };
        self.context.0.push(HashMap::new());
        let code = self.socket(source, ty.argument);
        self.context.0.pop();
        out.absorb(&code);
        let value = self.value(id, name, &code, ty.name);
        out.defs.push_str(&format!(
            "{} o{id}_input_{name}({}, float _seed_variation_, vec4 _controlled_variation_) {{\n{}return {value};\n}}\n",
            ty.glsl, ty.arguments, code.code
        ));
    }

    fn value(&mut self, id: usize, input: &str, code: &ShaderCode, kind: &str) -> String {
        if let Some(value) = code.output_values.get(kind) {
            return value.clone();
        }
        let node = &self.graph.nodes[id].name;
        self.warn(format!(
            "entrée « {input} » de « {node} » : attend {}, reçoit {}",
            label(kind),
            label(&code.output_type)
        ));
        match IoType::find(kind).map_or("float", |t| t.glsl) {
            "float" => "0.0".to_owned(),
            glsl => format!("{glsl}(0.0)"),
        }
    }

    /// Valeur d'une entrée lue par `$entrée.suffixe(position)`.
    #[allow(clippy::too_many_arguments)]
    fn input(
        &mut self,
        id: usize,
        model: &Model,
        index: usize,
        suffix: &str,
        at: &str,
        variables: &mut Variables,
        out: &mut ShaderCode,
    ) -> String {
        let input = &model.inputs[index];
        let Some(source) = self.graph.source(id, index) else {
            if let Some(nothing) = no_texture(suffix) {
                self.warn(format!(
                    "entrée « {} » de « {} » : relier un nœud buffer",
                    input.name, self.graph.nodes[id].name
                ));
                out.add_uniform(Uniform::texture(NO_TEXTURE));
                return nothing.to_owned();
            }
            let at = if suffix == "variation" {
                split_arguments(at).swap_remove(0)
            } else {
                at.to_owned()
            };
            let before = variables.insert("uv".to_owned(), text(at));
            let default = fit(&input.default, &input.kind);
            let value = self.replace(id, model, &default, variables, out);
            if let Some(before) = before {
                variables.insert("uv".to_owned(), before);
            }
            return value;
        };
        if let Some(attribute) = self.attribute(source, suffix) {
            // La texture doit être déclarée même si l'entrée n'est lue que par son nom.
            let code = self.texture_declaration(source);
            out.absorb(&code);
            return attribute;
        }
        if let Some(nothing) = no_texture(suffix) {
            self.warn(format!(
                "entrée « {} » de « {} » : relier un nœud buffer",
                input.name, self.graph.nodes[id].name
            ));
            out.add_uniform(Uniform::texture(NO_TEXTURE));
            return nothing.to_owned();
        }
        if input.function {
            let mut arguments = split_arguments(at);
            if suffix == "variation" {
                match arguments.len() {
                    1 => arguments.extend([
                        "_seed_variation_".to_owned(),
                        "_controlled_variation_".to_owned(),
                    ]),
                    2 => arguments.push("_controlled_variation_".to_owned()),
                    _ => {}
                }
                return format!("o{id}_input_{}({})", input.name, arguments.join(", "));
            }
            return format!(
                "o{id}_input_{}({at}, _seed_variation_, _controlled_variation_)",
                input.name
            );
        }
        let code = self.socket(source, at);
        out.absorb(&code);
        out.code.push_str(&code.code);
        let value = self.value(id, &input.name, &code, &input.kind);
        out.alias = Some((code.output_type.clone(), code.output_values));
        value
    }

    fn attribute(&self, (id, output): Socket, name: &str) -> Option<String> {
        let texture = match self.graph.nodes[id].kind {
            Kind::Buffer(_) => buffer_texture(id),
            Kind::Iterate => {
                let (result, step) = loop_textures(id);
                if output == 0 { result } else { step }
            }
            _ => return None,
        };
        match name {
            "texture" => Some(texture),
            "size" | "texture_size" => Some(format!("{texture}_size")),
            "iteration" if output == 1 => Some(format!("o{id}_iteration")),
            _ => None,
        }
    }

    fn texture_declaration(&mut self, socket: Socket) -> ShaderCode {
        let kept = self.context.clone();
        let mut code = self.texture(socket.0, socket.1, "vec2(0.0)");
        self.context = kept;
        code.code.clear();
        code
    }

    /// Remplace les `$variables` d'un morceau de code, de droite à gauche.
    fn replace(
        &mut self,
        id: usize,
        model: &Model,
        source: &str,
        variables: &mut Variables,
        out: &mut ShaderCode,
    ) -> String {
        let mut head = source.to_owned();
        let mut tail = String::new();
        while let Some(at) = head.rfind('$') {
            let after = &head[at + 1..];
            let (name, end) = if after.starts_with('(') {
                match matching(after, 0, b'(', b')') {
                    Some(close) => (after[1..close].to_owned(), at + 1 + close + 1),
                    None => (String::new(), at + 1),
                }
            } else {
                let length = word_length(after);
                (after[..length].to_owned(), at + 1 + length)
            };
            tail.insert_str(0, &head[end..]);
            head.truncate(at);
            match variables.get(&name).cloned() {
                Some(Variable::Text(value)) => head.push_str(&value),
                Some(Variable::Input(index)) => {
                    let mut whole = at == 0;
                    let mut rest = tail.trim();
                    let mut suffix = "";
                    if let Some(after) = rest.strip_prefix('.') {
                        let after = after.trim_start();
                        let length = word_length(after);
                        suffix = &after[..length];
                        rest = after[length..].trim_start();
                    }
                    let mut arguments = "";
                    match rest
                        .starts_with('(')
                        .then(|| matching(rest, 0, b'(', b')'))
                        .flatten()
                    {
                        Some(close) => {
                            whole &= close + 1 == rest.len();
                            arguments = &rest[..=close];
                            rest = &rest[close + 1..];
                            if arguments[1..].starts_with('(')
                                && matching(arguments, 1, b'(', b')') == Some(arguments.len() - 2)
                            {
                                arguments = &arguments[1..arguments.len() - 1];
                            }
                        }
                        None => whole = false,
                    }
                    let (suffix, arguments, rest) =
                        (suffix.to_owned(), arguments.to_owned(), rest.to_owned());
                    let value = self.input(id, model, index, &suffix, &arguments, variables, out);
                    // Un suffixe inconnu (`.x`, `.rgb`) s'applique à la valeur lue.
                    head.push_str(&value);
                    if !matches!(
                        suffix.as_str(),
                        "" | "variation" | "texture" | "size" | "texture_size" | "iteration"
                    ) {
                        head.push('.');
                        head.push_str(&suffix);
                    }
                    tail = rest;
                    if !whole {
                        out.alias = None;
                    }
                }
                None => {
                    let node = &self.graph.nodes[id].name;
                    let message = format!("« {node} » : variable « ${name} » inconnue");
                    self.warn(message);
                    head.push_str("0.0");
                }
            }
        }
        head + &tail
    }
}

/// Texture noire lue quand une entrée attend une image et n'en a pas.
pub const NO_TEXTURE: &str = "mm_black";

/// Ce que vaut un renseignement sur une image absente.
fn no_texture(suffix: &str) -> Option<&'static str> {
    match suffix {
        "texture" => Some(NO_TEXTURE),
        "size" | "texture_size" => Some("1.0"),
        "iteration" => Some("0"),
        _ => None,
    }
}

/// Valeur de départ d'une entrée, mise au bon type (`0.0` devient `vec4(0.0)`).
fn fit(default: &str, kind: &str) -> String {
    let default = default.trim();
    let glsl = IoType::find(kind).map_or("float", |t| t.glsl);
    let constant = default
        .strip_prefix("vec")
        .and_then(|d| d.get(1..)?.strip_prefix('(')?.strip_suffix(')'))
        .unwrap_or(default);
    if default.is_empty() {
        format!("{glsl}(0.0)")
    } else if constant.trim().parse::<f64>().is_ok() {
        format!("{glsl}({constant})")
    } else {
        default.to_owned()
    }
}

fn label(kind: &str) -> &'static str {
    TYPES
        .iter()
        .find(|t| t.name == kind)
        .map_or("autre chose", |t| t.label)
}

/// Écrit `$rnd(a, b)` et `$rndi(a, b)` avec la graine du nœud et leur place dans la formule.
fn random_calls(formula: &str, offset: usize) -> String {
    let mut out = formula.to_owned();
    for (call, function) in [("$rnd(", "param_rnd("), ("$rndi(", "param_rndi(")] {
        while let Some(at) = out.find(call) {
            let open = at + call.len() - 1;
            let Some(close) = matching(&out, open, b'(', b')') else {
                break;
            };
            let arguments = out[open + 1..close].to_owned();
            #[allow(clippy::cast_precision_loss)]
            let shift = if function == "param_rnd(" {
                ((at + offset) as f64).sin() * 0.5 + 0.5
            } else {
                (at as f64).sin() + offset as f64
            };
            out.replace_range(
                at..=close,
                &format!("{function}{arguments}, $seed+{shift:.6})"),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_formulas_use_the_seed() {
        let text = random_calls("$rnd(0, 1)*2+$rndi(1, 3)", 0);
        assert!(text.starts_with("param_rnd(0, 1, $seed+0.500000)*2+param_rndi(1, 3, $seed+"));
    }
}
