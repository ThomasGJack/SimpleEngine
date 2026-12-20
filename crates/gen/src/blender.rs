//! Fournisseur Blender : génération de modèles 3D par un script Python Blender (`bpy`)
//! exécuté sans fenêtre, puis export `.glb` relu par [`read_glb`].
//!
//! Deux modes :
//! - **script** ([`BlenderProvider::with_script`]) : l'IA écrit le script `bpy` (primitives,
//!   modificateurs, nœuds de géométrie…) ; un préambule vide la scène et fournit
//!   `se_material(rôle)` aux couleurs du guide de style ;
//! - **finition** (sans script) : le modèle du générateur intégré passe dans Blender
//!   (biseau léger, ombrage lissé par angle) avant de revenir dans la chaîne.
//!
//! Blender est cherché dans `SE_BLENDER` (exécutable), le `PATH`, les dossiers d'installation
//! Windows (`C:\Program Files\Blender Foundation\…`), puis un Python avec le module `bpy`
//! (`SE_BLENDER_PYTHON`, `python3`, `python`).
//!
//! Attention : le script n'est pas en bac à sable (Python complet sur la machine). Côté MCP
//! il demande la permission `scripts`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::generate::{image_to_model, text_to_model};
use crate::glb::{read_glb, write_glb};
use crate::{GenError, ModelProvider, ProvidedModel, StyleGuide, parse_hex};

/// Nom du fournisseur dans `generated.json`.
pub const BLENDER_PROVIDER: &str = "blender";

/// Durée maximale d'un passage dans Blender, par défaut.
pub const BLENDER_TIMEOUT: Duration = Duration::from_secs(180);

/// Conseil d'installation affiché quand Blender manque.
pub const BLENDER_INSTALL_HINT: &str = "installer Blender (gratuit, blender.org) puis le laisser à son emplacement par défaut ou l'ajouter au PATH, ou définir SE_BLENDER=chemin/vers/blender ; sans fenêtre, « pip install bpy » (Python 3.11) avec SE_BLENDER_PYTHON=chemin/vers/python";

/// Comment lancer Blender.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlenderRunner {
    /// Exécutable Blender (`blender --background`).
    Executable(PathBuf),
    /// Python qui importe le module `bpy`.
    PythonModule(PathBuf),
}

impl BlenderRunner {
    /// Description courte (pour les messages et `blender_status`).
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Executable(p) => format!("exécutable {}", p.display()),
            Self::PythonModule(p) => format!("module bpy via {}", p.display()),
        }
    }

    fn command(&self, script: &Path) -> Command {
        match self {
            Self::Executable(exe) => {
                let mut c = Command::new(exe);
                c.args([
                    "--background",
                    "--factory-startup",
                    "--python-exit-code",
                    "1",
                ])
                .arg("--python")
                .arg(script);
                c
            }
            Self::PythonModule(py) => {
                let mut c = Command::new(py);
                c.arg(script);
                c
            }
        }
    }

    /// Version de Blender (`"5.0.1"`…).
    ///
    /// # Errors
    /// [`GenError::Provider`] si Blender ne répond pas.
    pub fn version(&self) -> Result<String, GenError> {
        let out = match self {
            Self::Executable(exe) => Command::new(exe).arg("--version").output(),
            Self::PythonModule(py) => Command::new(py)
                .args(["-c", "import bpy; print('Blender', bpy.app.version_string)"])
                .output(),
        }
        .map_err(|e| provider_err(format!("{} ne démarre pas : {e}", self.describe())))?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines()
            .find_map(|l| l.trim().strip_prefix("Blender "))
            .map(|v| v.split_whitespace().next().unwrap_or(v).to_owned())
            .ok_or_else(|| provider_err(format!("{} : version illisible", self.describe())))
    }
}

fn provider_err(message: String) -> GenError {
    GenError::Provider {
        provider: BLENDER_PROVIDER.to_owned(),
        message,
    }
}

fn runs(cmd: &Path, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Installations Windows : `C:\Program Files\Blender Foundation\Blender X.Y\blender.exe`,
/// la plus récente d'abord.
fn windows_installs() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        let Some(base) = std::env::var_os(var) else {
            continue;
        };
        let dir = PathBuf::from(base).join("Blender Foundation");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let exe = e.path().join("blender.exe");
            if exe.is_file() {
                found.push(exe);
            }
        }
    }
    found.sort();
    found.reverse();
    found
}

/// Cherche Blender (voir la doc du module pour l'ordre).
#[must_use]
pub fn find_blender() -> Option<BlenderRunner> {
    if let Some(path) = std::env::var_os("SE_BLENDER") {
        return Some(BlenderRunner::Executable(PathBuf::from(path)));
    }
    if runs(Path::new("blender"), &["--version"]) {
        return Some(BlenderRunner::Executable(PathBuf::from("blender")));
    }
    if let Some(exe) = windows_installs().into_iter().next() {
        return Some(BlenderRunner::Executable(exe));
    }
    if let Some(py) = std::env::var_os("SE_BLENDER_PYTHON") {
        return Some(BlenderRunner::PythonModule(PathBuf::from(py)));
    }
    ["python3", "python"]
        .into_iter()
        .map(PathBuf::from)
        .find(|py| runs(py, &["-c", "import bpy"]))
        .map(BlenderRunner::PythonModule)
}

/// Fournisseur de modèles par Blender.
#[derive(Debug, Clone)]
pub struct BlenderProvider {
    runner: BlenderRunner,
    script: Option<String>,
    timeout: Duration,
    /// Sortie (stdout) du dernier passage : les `print` du script.
    pub last_log: String,
}

impl BlenderProvider {
    /// Fournisseur avec un Blender donné, en mode finition.
    #[must_use]
    pub fn new(runner: BlenderRunner) -> Self {
        Self {
            runner,
            script: None,
            timeout: BLENDER_TIMEOUT,
            last_log: String::new(),
        }
    }

    /// Cherche Blender sur la machine ([`find_blender`]).
    ///
    /// # Errors
    /// [`GenError::Provider`] avec le conseil d'installation si Blender est introuvable.
    pub fn detect() -> Result<Self, GenError> {
        find_blender()
            .map(Self::new)
            .ok_or_else(|| provider_err(format!("Blender introuvable ; {BLENDER_INSTALL_HINT}")))
    }

    /// Mode script : `script` (Python `bpy`) construit le modèle.
    #[must_use]
    pub fn with_script(mut self, script: impl Into<String>) -> Self {
        self.script = Some(script.into());
        self
    }

    /// Change la durée maximale d'un passage.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Blender utilisé.
    #[must_use]
    pub fn runner(&self) -> &BlenderRunner {
        &self.runner
    }

    /// Exécute `body` (Python, après le préambule) et relit le `.glb` exporté.
    fn run(
        &mut self,
        body: &str,
        name: &str,
        style: &StyleGuide,
        seed: u64,
        input: Option<&[u8]>,
    ) -> Result<crate::Model, GenError> {
        let dir = std::env::temp_dir().join(format!(
            "se_blender_{}_{}_{}",
            std::process::id(),
            name,
            seed
        ));
        std::fs::create_dir_all(&dir).map_err(|e| GenError::io(&dir, &e))?;
        let result = self.run_in(&dir, body, name, style, seed, input);
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    fn run_in(
        &mut self,
        dir: &Path,
        body: &str,
        name: &str,
        style: &StyleGuide,
        seed: u64,
        input: Option<&[u8]>,
    ) -> Result<crate::Model, GenError> {
        let out = dir.join("sortie.glb");
        let input_path = dir.join("entree.glb");
        if let Some(bytes) = input {
            std::fs::write(&input_path, bytes).map_err(|e| GenError::io(&input_path, &e))?;
        }
        let script = build_script(body, name, style, seed, &out, &input_path);
        let script_path = dir.join("script.py");
        std::fs::write(&script_path, script).map_err(|e| GenError::io(&script_path, &e))?;
        let mut child = self
            .runner
            .command(&script_path)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(
                std::fs::File::create(dir.join("stdout.txt")).map_err(|e| GenError::io(dir, &e))?,
            ))
            .stderr(Stdio::from(
                std::fs::File::create(dir.join("stderr.txt")).map_err(|e| GenError::io(dir, &e))?,
            ))
            .spawn()
            .map_err(|e| {
                provider_err(format!(
                    "{} ne démarre pas : {e} ; {BLENDER_INSTALL_HINT}",
                    self.runner.describe()
                ))
            })?;
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(provider_err(format!(
                        "Blender a dépassé {} s ; simplifier le script (moins de subdivisions)",
                        self.timeout.as_secs()
                    )));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(provider_err(format!("attente de Blender : {e}"))),
            }
        };
        let stdout = std::fs::read_to_string(dir.join("stdout.txt")).unwrap_or_default();
        let stderr = std::fs::read_to_string(dir.join("stderr.txt")).unwrap_or_default();
        self.last_log = script_prints(&stdout);
        if let Some(err) = script_error(&stdout) {
            return Err(provider_err(err));
        }
        if !status.success() || !out.is_file() {
            return Err(provider_err(format!(
                "Blender s'est arrêté sans exporter le modèle (code {:?}) :\n{}",
                status.code(),
                tail(&stderr, 10)
            )));
        }
        let bytes = std::fs::read(&out).map_err(|e| GenError::io(&out, &e))?;
        let mut model = read_glb(&bytes).map_err(|e| GenError::format(&out, e))?;
        name.clone_into(&mut model.name);
        Ok(model)
    }
}

impl ModelProvider for BlenderProvider {
    fn name(&self) -> &'static str {
        BLENDER_PROVIDER
    }

    fn text_to_model(
        &mut self,
        prompt: &str,
        name: &str,
        style: &StyleGuide,
        seed: u64,
    ) -> Result<ProvidedModel, GenError> {
        if let Some(script) = self.script.clone() {
            let model = self.run(&user_body(&script), name, style, seed, None)?;
            let lower = prompt.to_lowercase();
            let character = ["personnage", "humain", "villageois", "pnj", "character"]
                .iter()
                .any(|w| lower.contains(w));
            return Ok(ProvidedModel {
                model,
                object: "script blender".to_owned(),
                character,
            });
        }
        let g = text_to_model(prompt, name, style, seed)?;
        let model = self.run(FINISH_BODY, name, style, seed, Some(&write_glb(&g.model)))?;
        Ok(ProvidedModel {
            model,
            object: g.object.to_owned(),
            character: g.character,
        })
    }

    fn image_to_model(
        &mut self,
        png: &[u8],
        name: &str,
        style: &StyleGuide,
    ) -> Result<ProvidedModel, GenError> {
        let base = image_to_model(png, name, 1.0, 0.15, style)?;
        let model = self.run(FINISH_BODY, name, style, 0, Some(&write_glb(&base)))?;
        Ok(ProvidedModel {
            model,
            object: "image".to_owned(),
            character: false,
        })
    }
}

/// Finition d'un modèle importé : biseau léger, ombrage lissé par angle.
const FINISH_BODY: &str = r#"
bpy.ops.import_scene.gltf(filepath=SE_INPUT)
for obj in [o for o in bpy.data.objects if o.type == "MESH"]:
    bev = obj.modifiers.new("biseau", "BEVEL")
    bev.width = 0.015
    bev.segments = 2
    bev.limit_method = "ANGLE"
    for poly in obj.data.polygons:
        poly.use_smooth = True
    se_smooth(obj)
"#;

fn user_body(script: &str) -> String {
    format!(
        "SE_USER = {}\ntry:\n    exec(compile(SE_USER, 'script', 'exec'), globals())\nexcept SystemExit:\n    raise\nexcept BaseException:\n    import traceback\n    print('SE_ERREUR_DEBUT')\n    traceback.print_exc(file=sys.stdout)\n    print('SE_ERREUR_FIN')\n    sys.stdout.flush()\n    sys.exit(1)\n",
        py_str(script)
    )
}

/// Chaîne Python littérale (entre guillemets, échappée).
fn py_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn build_script(
    body: &str,
    name: &str,
    style: &StyleGuide,
    seed: u64,
    out: &Path,
    input: &Path,
) -> String {
    let palette: Vec<String> = style
        .palette
        .iter()
        .filter_map(|(role, hex)| {
            let c = parse_hex(hex).ok()?;
            let lin = c.map(crate::srgb_to_linear);
            Some(format!(
                "{}: ({:.4}, {:.4}, {:.4})",
                py_str(role),
                lin[0],
                lin[1],
                lin[2]
            ))
        })
        .collect();
    format!(
        r#"import bpy, sys, math, random
SE_NAME = {name}
SE_SEED = {seed}
SE_OUT = {out}
SE_INPUT = {input}
SE_ROUGHNESS = {rough:.3}
SE_PALETTE = {{{palette}}}
random.seed(SE_SEED)
bpy.ops.wm.read_factory_settings(use_empty=True)

def se_material(role, color=None, roughness=None, metallic=None):
    """Matériau Principled BSDF nommé `role`, couleur du guide de style par défaut."""
    mat = bpy.data.materials.get(role) or bpy.data.materials.new(role)
    try:
        mat.use_nodes = True
    except Exception:
        pass
    bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if bsdf is None:
        bsdf = mat.node_tree.nodes.new("ShaderNodeBsdfPrincipled")
    rgb = color if color is not None else SE_PALETTE.get(role, (0.6, 0.6, 0.6))
    metal = metallic if metallic is not None else (1.0 if role == "metal" else 0.0)
    bsdf.inputs["Base Color"].default_value = (rgb[0], rgb[1], rgb[2], 1.0)
    bsdf.inputs["Roughness"].default_value = roughness if roughness is not None else (0.45 if metal > 0.5 else SE_ROUGHNESS)
    bsdf.inputs["Metallic"].default_value = metal
    mat.diffuse_color = (rgb[0], rgb[1], rgb[2], 1.0)
    return mat

def se_assign(obj, role, **kw):
    """Donne à `obj` le seul matériau `role`."""
    obj.data.materials.clear()
    obj.data.materials.append(se_material(role, **kw))
    return obj

def se_smooth(obj, angle=30.0):
    """Ombrage lisse limité par angle (arêtes vives conservées)."""
    for poly in obj.data.polygons:
        poly.use_smooth = True
    try:
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.shade_smooth_by_angle(angle=math.radians(angle))
    except Exception:
        pass
    return obj

# ---- script ----
{body}
# ---- export ----
meshes = [o for o in bpy.data.objects if o.type == "MESH"]
if not meshes:
    print("SE_ERREUR_DEBUT")
    print("le script n'a créé aucun objet maillé (bpy.ops.mesh.primitive_*_add, bpy.data.meshes.new…)")
    print("SE_ERREUR_FIN")
    sys.stdout.flush()
    sys.exit(1)
for o in list(bpy.data.objects):
    if o.type not in ("MESH", "EMPTY"):
        bpy.data.objects.remove(o, do_unlink=True)
bpy.ops.export_scene.gltf(filepath=SE_OUT, export_format="GLB", export_yup=True, export_apply=True, export_animations=False, export_materials="EXPORT")
print("SE_EXPORT_OK", len(meshes))
"#,
        name = py_str(name),
        out = py_str(&out.display().to_string()),
        input = py_str(&input.display().to_string()),
        rough = style.roughness,
        palette = palette.join(", "),
    )
}

/// Erreur du script (trace Python, ligne du script comprise), s'il y en a une.
fn script_error(stdout: &str) -> Option<String> {
    let start = stdout.find("SE_ERREUR_DEBUT")?;
    let rest = &stdout[start + "SE_ERREUR_DEBUT".len()..];
    let text = rest.split("SE_ERREUR_FIN").next().unwrap_or(rest).trim();
    // Seules les lignes qui parlent du script utilisateur sont utiles à l'IA.
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.contains("script.py") && !l.trim_start().starts_with("exec(compile"))
        .collect();
    Some(format!(
        "erreur dans le script Blender :\n{}",
        lines.join("\n")
    ))
}

/// Lignes imprimées par le script (sans le bruit de Blender).
fn script_prints(stdout: &str) -> String {
    let keep: Vec<&str> = stdout
        .lines()
        .filter(|l| {
            !l.starts_with("Blender ")
                && !l.starts_with("Read ")
                && !l.starts_with("SE_EXPORT_OK")
                && !l.contains("| INFO:")
                && !l.starts_with("INFO ")
                && !l.starts_with("Info:")
        })
        .collect();
    tail(&keep.join("\n"), 40)
}

fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_strings_are_escaped() {
        assert_eq!(py_str("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    }

    #[test]
    fn script_contains_palette_and_body() {
        let style = StyleGuide::default();
        let s = build_script(
            "print('x')",
            "puits",
            &style,
            7,
            Path::new("/tmp/o.glb"),
            Path::new("/tmp/i.glb"),
        );
        assert!(s.contains("SE_NAME = \"puits\""));
        assert!(s.contains("SE_SEED = 7"));
        assert!(s.contains("\"bois\": ("));
        assert!(s.contains("print('x')"));
    }

    #[test]
    fn script_error_keeps_user_lines() {
        let out = "bla\nSE_ERREUR_DEBUT\nTraceback (most recent call last):\n  File \"/tmp/x/script.py\", line 80, in <module>\n  File \"script\", line 3, in <module>\nNameError: name 'cube' is not defined\nSE_ERREUR_FIN\n";
        let e = script_error(out).unwrap_or_default();
        assert!(e.contains("line 3"), "{e}");
        assert!(e.contains("NameError"), "{e}");
        assert!(!e.contains("script.py"), "{e}");
    }
}
