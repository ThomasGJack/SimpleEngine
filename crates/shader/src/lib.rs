//! `se_shader` — shaders de matériaux personnalisés (phase 23).
//!
//! Un shader de matériau est un fichier `.wgsl` qui définit
//! `fn surface(s: Surface) -> Surface` : il reçoit la surface calculée par le moteur
//! (couleur, rugosité, normale, position, temps…) et la modifie avant l'éclairage.
//! Le moteur l'insère dans son shader PBR ([`compose`]) et le recharge à chaud.
//!
//! [`check`] valide un shader **sans GPU** (naga) : l'IA et l'éditeur obtiennent les erreurs
//! avec leur ligne, dans le fichier de l'utilisateur.

use std::fmt;

/// Définitions visibles par un shader de matériau : la structure `Surface` et des aides
/// (bruit, fbm). Le moteur inclut le même texte dans son shader PBR.
pub const PRELUDE: &str = include_str!("prelude.wgsl");

/// Shader par défaut : ne change rien.
pub const DEFAULT_SURFACE: &str = "fn surface(s: Surface) -> Surface {\n    return s;\n}\n";

/// Exemple affiché à l'IA et dans l'éditeur.
pub const EXAMPLE: &str = "// Lave : fissures lumineuses qui pulsent.\n\
fn surface(s: Surface) -> Surface {\n    var o = s;\n    let n = se_fbm(s.world_pos * 2.0);\n    let crack = smoothstep(0.55, 0.6, n);\n    o.base_color = vec4<f32>(mix(vec3<f32>(0.05, 0.04, 0.04), vec3<f32>(1.0, 0.3, 0.05), crack), 1.0);\n    o.emissive = vec3<f32>(4.0, 1.2, 0.2) * crack * (0.8 + 0.2 * sin(s.time * 3.0));\n    o.roughness = mix(0.9, 0.4, crack);\n    return o;\n}\n";

/// Erreur d'un shader de matériau, avec la ligne dans le fichier de l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderError {
    /// Ligne (à partir de 1) dans le fichier de l'utilisateur, si l'erreur y est.
    pub line: Option<u32>,
    /// Colonne (à partir de 1).
    pub column: Option<u32>,
    /// Message de naga.
    pub message: String,
}

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, self.column) {
            (Some(l), Some(c)) => write!(f, "ligne {l}, colonne {c} : {}", self.message),
            (Some(l), None) => write!(f, "ligne {l} : {}", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ShaderError {}

/// Code complet vérifié par [`check`] : le shader de l'utilisateur **en premier** (ses
/// numéros de ligne restent justes), puis le prélude et un point d'entrée qui appelle
/// `surface`.
fn checked_source(user: &str) -> String {
    format!(
        "{user}\n{PRELUDE}\n@fragment\nfn se_check_entry() -> @location(0) vec4<f32> {{\n    var s: Surface;\n    let o: Surface = surface(s);\n    return o.base_color + vec4<f32>(o.emissive + o.normal + o.world_pos, o.metallic + o.roughness + o.opacity);\n}}\n"
    )
}

fn user_lines(user: &str) -> u32 {
    user.lines().count().max(1) as u32
}

fn located(user: &str, loc: Option<naga::SourceLocation>, message: String) -> ShaderError {
    let max = user_lines(user);
    match loc {
        Some(l) if l.line_number <= max => ShaderError {
            line: Some(l.line_number),
            column: Some(l.line_position),
            message,
        },
        _ => ShaderError {
            line: None,
            column: None,
            message,
        },
    }
}

/// Vérifie un shader de matériau sans GPU.
///
/// # Errors
/// Erreur de syntaxe, de type, ou `surface` absente / de mauvaise signature (ligne et
/// colonne dans le fichier de l'utilisateur quand c'est possible).
pub fn check(user: &str) -> Result<(), ShaderError> {
    if !user.contains("fn surface") {
        return Err(ShaderError {
            line: None,
            column: None,
            message: "fonction « fn surface(s: Surface) -> Surface » absente. Champs de Surface : base_color (vec4), emissive (vec3), metallic, roughness, opacity (f32), normal, world_pos (vec3), uv (vec2), time (f32). Aides : se_noise(p), se_fbm(p), se_hash(p)".into(),
        });
    }
    let source = checked_source(user);
    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|e| located(user, e.location(&source), e.message().to_owned()))?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    validator.validate(&module).map_err(|e| {
        // Le dernier repère est le plus précis (l'expression fautive, pas la fonction).
        let loc = e
            .spans()
            .filter(|(span, _)| span.is_defined())
            .last()
            .map(|(span, _)| span.location(&source));
        let mut message = e.as_inner().to_string();
        let mut cause = std::error::Error::source(e.as_inner());
        while let Some(c) = cause {
            message.push_str(" : ");
            message.push_str(&c.to_string());
            cause = c.source();
        }
        located(user, loc, message)
    })?;
    Ok(())
}

/// Insère `surface` (le shader de l'utilisateur, ou [`DEFAULT_SURFACE`]) dans `engine`, le
/// shader du moteur qui contient le marqueur `//#surface` et appelle `surface()`.
#[must_use]
pub fn compose(engine: &str, surface: Option<&str>) -> String {
    let hook = format!("{PRELUDE}\n{}", surface.unwrap_or(DEFAULT_SURFACE));
    engine.replacen("//#surface", &hook, 1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn default_and_example_are_valid() {
        check(DEFAULT_SURFACE).unwrap();
        check(EXAMPLE).unwrap();
    }

    #[test]
    fn errors_point_at_user_line() {
        let bad = "fn surface(s: Surface) -> Surface {\n    var o = s;\n    o.roughness = vec3<f32>(1.0);\n    return o;\n}\n";
        let err = check(bad).unwrap_err();
        assert_eq!(err.line, Some(3), "{err}");
        let syntax = "fn surface(s: Surface) -> Surface {\n    return s\n}\n";
        let err = check(syntax).unwrap_err();
        assert!(err.line.is_some(), "{err}");
        let missing = check("fn other() {}").unwrap_err();
        assert!(missing.message.contains("Surface"), "{missing}");
    }

    #[test]
    fn compose_replaces_marker() {
        let out = compose("a\n//#surface\nb", None);
        assert!(out.contains("struct Surface") && out.contains("return s;"));
        assert!(!out.contains("//#surface"));
    }
}
