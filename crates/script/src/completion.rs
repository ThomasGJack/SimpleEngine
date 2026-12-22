//! Phase 58 : auto-complétion Luau (éditeur de code, outil MCP `complete_script`).
//!
//! [`API_DOCS`] est la table unique de l'API exposée aux scripts (signature + doc en
//! français) : l'éditeur, le MCP et la documentation la réutilisent.

use serde::Serialize;

/// Nature d'une proposition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionKind {
    /// Mot-clé Luau (`local`, `function`…).
    Keyword,
    /// Fonction de l'API ou de la bibliothèque standard.
    Function,
    /// Champ d'un module (`entity.get`) ou nom de composant.
    Field,
    /// Variable ou fonction locale du fichier.
    Local,
    /// Module global (`entity`, `math`…).
    Global,
}

/// Une proposition d'auto-complétion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Completion {
    /// Texte affiché.
    pub label: String,
    /// Nature.
    pub kind: CompletionKind,
    /// Signature ou description courte.
    pub detail: String,
    /// Texte qui remplace le mot en cours.
    pub insert: String,
}

/// Une fonction de l'API : `(module, nom, signature, doc)`.
pub type ApiDoc = (&'static str, &'static str, &'static str, &'static str);

/// API exposée aux scripts : module, fonction, signature, documentation.
pub const API_DOCS: &[ApiDoc] = &[
    (
        "material",
        "apply",
        "material.apply({entity: number, material: string, finish: string?, wet: boolean?}): table",
        "Donne une matière réelle à une entité : poids, frottement, rebond, son et aspect.",
    ),
    (
        "material",
        "info",
        "material.info({material: string}): table",
        "Fiche d'un matériau : grandeurs avec unité, marge et source, et propriétés inconnues.",
    ),
    (
        "material",
        "contact",
        "material.contact({a: string, b: string, surface: string?}): table",
        "Frottement et rebond entre deux matériaux (surface : dry, wet ou lubricated).",
    ),
    (
        "material",
        "element",
        "material.element({element: string}): table",
        "Fiche d'un élément du tableau périodique, par symbole, nom ou numéro.",
    ),
    (
        "material",
        "list",
        "material.list({query: string?, family: string?}): {string}",
        "Identifiants des matériaux dont le nom contient `query`.",
    ),
    (
        "entity",
        "get",
        "entity.get(id: number, composant: string): table?",
        "Valeur JSON d'un composant, ou nil s'il est absent.",
    ),
    (
        "entity",
        "set",
        "entity.set(id: number, composant: string, valeur: table)",
        "Ajoute ou remplace un composant (passe par une Command).",
    ),
    (
        "entity",
        "remove",
        "entity.remove(id: number, composant: string)",
        "Retire un composant.",
    ),
    (
        "entity",
        "create",
        "entity.create(composants: table?): number",
        "Crée une entité et renvoie son ID.",
    ),
    (
        "entity",
        "delete",
        "entity.delete(id: number)",
        "Supprime une entité et celles qui lui sont attachées.",
    ),
    (
        "entity",
        "attach",
        "entity.attach(id: number, parent: number, place: table?)",
        "Attache une entité à une autre, qu'elle suit alors. `place` : position dans le repère du parent ({translation = {x, y, z}}) ; sans elle, l'entité reste où elle est.",
    ),
    (
        "entity",
        "detach",
        "entity.detach(id: number): boolean",
        "Détache une entité, laissée en place ; faux si elle n'était pas attachée.",
    ),
    (
        "entity",
        "parent",
        "entity.parent(id: number): number?",
        "ID de l'entité suivie, ou nil.",
    ),
    (
        "entity",
        "children",
        "entity.children(id: number): {number}",
        "IDs des entités attachées directement à celle-ci.",
    ),
    (
        "entity",
        "exists",
        "entity.exists(id: number): boolean",
        "Vrai si l'entité existe.",
    ),
    (
        "world",
        "query",
        "world.query(composant: string, ...): {number}",
        "IDs des entités qui ont tous ces composants, triés.",
    ),
    (
        "world",
        "tick",
        "world.tick(): number",
        "Numéro du tick courant.",
    ),
    (
        "input",
        "key_down",
        "input.key_down(touche: string): boolean",
        "Touche physique enfoncée (ex. \"w\", \"space\").",
    ),
    (
        "input",
        "pressed",
        "input.pressed(action: string, joueur: number?): boolean",
        "Action de input.toml enfoncée (joueur : 1 par défaut).",
    ),
    (
        "input",
        "just_pressed",
        "input.just_pressed(action: string, joueur: number?): boolean",
        "Action enfoncée pendant ce tick.",
    ),
    (
        "input",
        "just_released",
        "input.just_released(action: string, joueur: number?): boolean",
        "Action relâchée pendant ce tick.",
    ),
    (
        "input",
        "value",
        "input.value(action: string, joueur: number?): number",
        "Valeur analogique d'une action (0 à 1).",
    ),
    (
        "input",
        "axis",
        "input.axis(negatif: string, positif: string, joueur: number?): number",
        "Axe de -1 à 1 à partir de deux actions.",
    ),
    (
        "input",
        "motion",
        "input.motion(negatif: string, positif: string, joueur: number?): number",
        "Visée depuis le tick précédent, en degrés (souris, stick) ; crans pour la molette.",
    ),
    (
        "input",
        "context",
        "input.context(joueur: number?): string?",
        "Contexte d'entrées du joueur (à pied, menu…).",
    ),
    (
        "input",
        "set_context",
        "input.set_context(nom: string, joueur: number?)",
        "Change le contexte d'entrées du joueur.",
    ),
    (
        "input",
        "players",
        "input.players(): number",
        "Nombre de joueurs sur cet écran.",
    ),
    (
        "input",
        "set_players",
        "input.set_players(nombre: number)",
        "Change le nombre de joueurs sur cet écran (1 à 8).",
    ),
    (
        "input",
        "device",
        "input.device(joueur: number?): string",
        "\"keyboard\", \"gamepad\" ou \"none\".",
    ),
    (
        "input",
        "rumble",
        "input.rumble(fort: number, leger: number, secondes: number, joueur: number?)",
        "Fait vibrer la manette du joueur (forces de 0 à 1).",
    ),
    (
        "input",
        "capture_mouse",
        "input.capture_mouse(oui: boolean?)",
        "Cache et garde la souris dans la fenêtre ; sans argument : le contexte décide.",
    ),
    (
        "input",
        "bindings",
        "input.bindings(action: string): {string}",
        "Touches actuelles d'une action, à afficher.",
    ),
    (
        "input",
        "rebind",
        "input.rebind(action: string, joueur: number?)",
        "Attend la prochaine touche du joueur pour cette action (Échap annule).",
    ),
    (
        "input",
        "rebinding",
        "input.rebinding(): string?",
        "Action dont on attend la nouvelle touche.",
    ),
    (
        "input",
        "cancel_rebind",
        "input.cancel_rebind()",
        "Abandonne le choix de touche en cours.",
    ),
    (
        "input",
        "reset_bindings",
        "input.reset_bindings()",
        "Revient aux touches du jeu.",
    ),
    (
        "input",
        "mouse_sensitivity",
        "input.mouse_sensitivity(): number",
        "Sensibilité de la souris (degrés par unité).",
    ),
    (
        "input",
        "set_mouse_sensitivity",
        "input.set_mouse_sensitivity(valeur: number)",
        "Règle la sensibilité de la souris (0 à 10).",
    ),
    (
        "input",
        "actions",
        "input.actions(): {string}",
        "Noms des actions connues.",
    ),
    (
        "audio",
        "play",
        "audio.play(bus: string, son: string)",
        "Joue un son sur un bus (music, effects, ui, voice, ambience, radio ou un bus du projet).",
    ),
    (
        "audio",
        "music",
        "audio.music(son: string)",
        "Lance une musique en boucle.",
    ),
    (
        "audio",
        "music_state",
        "audio.music_state(etat: string, maintien: number?)",
        "Demande un état de musique (ex. \"combat\").",
    ),
    (
        "audio",
        "release_music_state",
        "audio.release_music_state(etat: string)",
        "Relâche un état de musique.",
    ),
    (
        "audio",
        "stop_music",
        "audio.stop_music()",
        "Arrête la musique.",
    ),
    (
        "audio",
        "set_volume",
        "audio.set_volume(bus: string, volume: number)",
        "Volume d'un bus (0 à 1).",
    ),
    (
        "audio",
        "volume",
        "audio.volume(bus: string): number",
        "Volume actuel d'un bus.",
    ),
    (
        "audio",
        "buses",
        "audio.buses(): {string}",
        "Noms des bus du jeu.",
    ),
    (
        "audio",
        "set_mix",
        "audio.set_mix(mixage: string?, fondu: number?)",
        "Passe à un mixage (game, menu, pause, cinematic…) ; nil = celui par défaut.",
    ),
    (
        "audio",
        "mix",
        "audio.mix(): string?",
        "Mixage demandé, ou nil.",
    ),
    (
        "i18n",
        "t",
        "i18n.t(cle: string, args: table?): string",
        "Texte traduit, avec {arguments}.",
    ),
    (
        "i18n",
        "language",
        "i18n.language(): string",
        "Langue courante.",
    ),
    (
        "i18n",
        "languages",
        "i18n.languages(): {string}",
        "Langues chargées.",
    ),
    (
        "i18n",
        "set_language",
        "i18n.set_language(langue: string)",
        "Change de langue.",
    ),
    (
        "log",
        "info",
        "log.info(...)",
        "Message dans la console (fichier + ligne).",
    ),
    (
        "log",
        "warn",
        "log.warn(...)",
        "Avertissement dans la console.",
    ),
    ("log", "error", "log.error(...)", "Erreur dans la console."),
    (
        "math",
        "abs",
        "math.abs(x: number): number",
        "Valeur absolue.",
    ),
    (
        "math",
        "floor",
        "math.floor(x: number): number",
        "Arrondi inférieur.",
    ),
    (
        "math",
        "ceil",
        "math.ceil(x: number): number",
        "Arrondi supérieur.",
    ),
    (
        "math",
        "round",
        "math.round(x: number): number",
        "Arrondi au plus proche.",
    ),
    (
        "math",
        "sqrt",
        "math.sqrt(x: number): number",
        "Racine carrée.",
    ),
    (
        "math",
        "sin",
        "math.sin(x: number): number",
        "Sinus (radians).",
    ),
    (
        "math",
        "cos",
        "math.cos(x: number): number",
        "Cosinus (radians).",
    ),
    (
        "math",
        "atan2",
        "math.atan2(y: number, x: number): number",
        "Angle du vecteur (y, x).",
    ),
    (
        "math",
        "min",
        "math.min(a: number, ...): number",
        "Minimum.",
    ),
    (
        "math",
        "max",
        "math.max(a: number, ...): number",
        "Maximum.",
    ),
    (
        "math",
        "clamp",
        "math.clamp(x: number, min: number, max: number): number",
        "Borne x entre min et max.",
    ),
    (
        "math",
        "lerp",
        "math.lerp(a: number, b: number, t: number): number",
        "Interpolation linéaire.",
    ),
    (
        "math",
        "random",
        "math.random(m: number?, n: number?): number",
        "Nombre pseudo-aléatoire.",
    ),
    (
        "math",
        "noise",
        "math.noise(x: number, y: number?, z: number?): number",
        "Bruit de Perlin.",
    ),
    (
        "math",
        "sign",
        "math.sign(x: number): number",
        "Signe : -1, 0 ou 1.",
    ),
    ("math", "pi", "math.pi: number", "π."),
    ("math", "huge", "math.huge: number", "Infini."),
    (
        "string",
        "format",
        "string.format(fmt: string, ...): string",
        "Mise en forme (%d, %s, %.2f…).",
    ),
    (
        "string",
        "len",
        "string.len(s: string): number",
        "Longueur en octets.",
    ),
    (
        "string",
        "sub",
        "string.sub(s: string, i: number, j: number?): string",
        "Sous-chaîne.",
    ),
    (
        "string",
        "upper",
        "string.upper(s: string): string",
        "Majuscules.",
    ),
    (
        "string",
        "lower",
        "string.lower(s: string): string",
        "Minuscules.",
    ),
    (
        "string",
        "find",
        "string.find(s: string, motif: string): number?",
        "Position d'un motif.",
    ),
    (
        "string",
        "gsub",
        "string.gsub(s: string, motif: string, rempl: string): string",
        "Remplacement.",
    ),
    (
        "string",
        "split",
        "string.split(s: string, sep: string?): {string}",
        "Découpe une chaîne.",
    ),
    (
        "string",
        "rep",
        "string.rep(s: string, n: number): string",
        "Répète une chaîne.",
    ),
    (
        "table",
        "insert",
        "table.insert(t: table, valeur: any)",
        "Ajoute à la fin.",
    ),
    (
        "table",
        "remove",
        "table.remove(t: table, i: number?): any",
        "Retire un élément.",
    ),
    (
        "table",
        "sort",
        "table.sort(t: table, cmp: ((a, b) -> boolean)?)",
        "Trie sur place.",
    ),
    (
        "table",
        "concat",
        "table.concat(t: table, sep: string?): string",
        "Concatène des chaînes.",
    ),
    (
        "table",
        "find",
        "table.find(t: table, valeur: any): number?",
        "Index d'une valeur.",
    ),
    ("table", "clear", "table.clear(t: table)", "Vide la table."),
    (
        "table",
        "clone",
        "table.clone(t: table): table",
        "Copie superficielle.",
    ),
    (
        "utf8",
        "char",
        "utf8.char(...: number): string",
        "Caractères depuis des codes.",
    ),
    (
        "utf8",
        "len",
        "utf8.len(s: string): number?",
        "Nombre de caractères.",
    ),
    (
        "bit32",
        "band",
        "bit32.band(...: number): number",
        "ET binaire.",
    ),
    (
        "bit32",
        "bor",
        "bit32.bor(...: number): number",
        "OU binaire.",
    ),
    (
        "bit32",
        "bxor",
        "bit32.bxor(...: number): number",
        "OU exclusif.",
    ),
    (
        "bit32",
        "lshift",
        "bit32.lshift(x: number, n: number): number",
        "Décalage à gauche.",
    ),
    (
        "bit32",
        "rshift",
        "bit32.rshift(x: number, n: number): number",
        "Décalage à droite.",
    ),
];

/// Fonctions globales de base.
pub const GLOBAL_FUNCTIONS: &[(&str, &str)] = &[
    ("print", "print(...) — écrit dans la console"),
    ("tostring", "tostring(v: any): string"),
    ("tonumber", "tonumber(v: any): number?"),
    ("type", "type(v: any): string"),
    ("typeof", "typeof(v: any): string"),
    ("pairs", "pairs(t: table)"),
    ("ipairs", "ipairs(t: {any})"),
    ("pcall", "pcall(f, ...): (boolean, ...)"),
    ("error", "error(message: any)"),
    ("assert", "assert(v: any, message: string?)"),
    ("select", "select(i: number | \"#\", ...)"),
    ("setmetatable", "setmetatable(t: table, mt: table?)"),
    ("getmetatable", "getmetatable(t: table)"),
];

/// Mots-clés Luau.
pub const KEYWORDS: &[&str] = &[
    "and", "break", "continue", "do", "else", "elseif", "end", "false", "for", "function", "if",
    "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "type", "until",
    "while", "export",
];

/// Modules globaux connus.
#[must_use]
pub fn modules() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = API_DOCS.iter().map(|d| d.0).collect();
    out.dedup();
    out
}

fn module_doc(module: &str) -> &'static str {
    match module {
        "entity" => "Entités et composants de l'ECS",
        "world" => "Requêtes sur le monde",
        "input" => "Actions du joueur (input.toml)",
        "audio" => "Sons et musique",
        "i18n" => "Traductions",
        "log" => "Console",
        _ => "Bibliothèque standard Luau",
    }
}

/// Décalage (en octets) du curseur `line`/`column` (base 1, colonne en caractères).
fn offset_of(source: &str, line: u32, column: u32) -> usize {
    let mut offset = 0;
    for (i, l) in source.split_inclusive('\n').enumerate() {
        if i + 1 == line as usize {
            let col = column.saturating_sub(1) as usize;
            let within: usize = l
                .trim_end_matches('\n')
                .chars()
                .take(col)
                .map(char::len_utf8)
                .sum();
            return offset + within;
        }
        offset += l.len();
    }
    source.len()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Noms déclarés dans le fichier : `local x`, `local function f`, `function f`, paramètres.
#[must_use]
pub fn declared_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let tokens: Vec<&str> = source
        .split(|c: char| !is_ident(c) && c != ',')
        .flat_map(|t| t.split(','))
        .filter(|t| !t.is_empty())
        .collect();
    for (i, t) in tokens.iter().enumerate() {
        if (*t == "local" || *t == "function" || *t == "for")
            && let Some(next) = tokens.get(i + 1)
        {
            let next = if *next == "function" {
                tokens.get(i + 2).copied().unwrap_or("")
            } else {
                next
            };
            if !next.is_empty()
                && !KEYWORDS.contains(&next)
                && next.chars().next().is_some_and(|c| !c.is_ascii_digit())
            {
                names.push(next.to_owned());
            }
        }
    }
    // Paramètres : function f(a, b: number)
    for part in source.split("function").skip(1) {
        if let (Some(open), Some(close)) = (part.find('('), part.find(')'))
            && open < close
        {
            for p in part[open + 1..close].split(',') {
                let name = p.split(':').next().unwrap_or("").trim();
                if !name.is_empty() && name.chars().all(is_ident) && name != "..." {
                    names.push(name.to_owned());
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Propositions pour le curseur `line`/`column` (base 1). `components` : noms du registre,
/// proposés dans la chaîne d'un `entity.get/set/remove` ou `world.query`.
#[must_use]
pub fn complete(source: &str, line: u32, column: u32, components: &[String]) -> Vec<Completion> {
    let cursor = offset_of(source, line, column);
    let before = &source[..cursor];
    let line_before = before.rsplit('\n').next().unwrap_or("");

    // Dans une chaîne d'un appel qui attend un composant ?
    let quotes = line_before.matches('"').count();
    if quotes % 2 == 1 {
        let open = line_before.rfind('"').unwrap_or(0);
        let prefix = &line_before[open + 1..];
        let call = &line_before[..open];
        let wants_component = [
            "entity.get(",
            "entity.set(",
            "entity.remove(",
            "world.query(",
        ]
        .iter()
        .any(|c| call.contains(c));
        if !wants_component {
            return Vec::new();
        }
        return components
            .iter()
            .filter(|c| c.starts_with(prefix))
            .map(|c| Completion {
                label: c.clone(),
                kind: CompletionKind::Field,
                detail: "composant du registre".to_owned(),
                insert: c.clone(),
            })
            .collect();
    }

    let word_start = line_before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_ident(*c))
        .last()
        .map_or(line_before.len(), |(i, _)| i);
    let prefix = &line_before[word_start..];
    let head = &line_before[..word_start];

    // Après `module.` ou `module:`
    if let Some(rest) = head.strip_suffix('.').or_else(|| head.strip_suffix(':')) {
        let module: String = rest
            .chars()
            .rev()
            .take_while(|c| is_ident(*c))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let module = if head.ends_with(':') {
            "string"
        } else {
            module.as_str()
        };
        return API_DOCS
            .iter()
            .filter(|d| d.0 == module && d.1.starts_with(prefix))
            .map(|d| Completion {
                label: d.1.to_owned(),
                kind: if d.2.contains('(') {
                    CompletionKind::Function
                } else {
                    CompletionKind::Field
                },
                detail: format!("{} — {}", d.2, d.3),
                insert: d.1.to_owned(),
            })
            .collect();
    }

    let mut out: Vec<Completion> = Vec::new();
    let mut push = |label: &str, kind, detail: String| {
        if label.starts_with(prefix)
            && label != prefix
            && !out.iter().any(|c: &Completion| c.label == label)
        {
            out.push(Completion {
                label: label.to_owned(),
                kind,
                detail,
                insert: label.to_owned(),
            });
        }
    };
    for name in declared_names(source) {
        push(
            &name,
            CompletionKind::Local,
            "déclaré dans ce fichier".to_owned(),
        );
    }
    for m in modules() {
        push(m, CompletionKind::Global, module_doc(m).to_owned());
    }
    for (f, sig) in GLOBAL_FUNCTIONS {
        push(f, CompletionKind::Function, (*sig).to_owned());
    }
    for k in KEYWORDS {
        push(k, CompletionKind::Keyword, "mot-clé".to_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(c: &[Completion]) -> Vec<&str> {
        c.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn module_fields() {
        let src = "local t = entity.g";
        let c = complete(src, 1, 19, &[]);
        assert_eq!(labels(&c), vec!["get"]);
        assert!(c[0].detail.contains("composant"));
        let all = complete("entity.", 1, 8, &[]);
        assert_eq!(all.len(), 10);
    }

    #[test]
    fn components_in_strings() {
        let comps = vec![
            "Transform".to_owned(),
            "Sprite".to_owned(),
            "Name".to_owned(),
        ];
        let c = complete("entity.get(self, \"Tr", 1, 21, &comps);
        assert_eq!(labels(&c), vec!["Transform"]);
        assert!(complete("log.info(\"Tr", 1, 13, &comps).is_empty());
    }

    #[test]
    fn locals_keywords_and_globals() {
        let src =
            "local SPEED = 2\nfunction on_tick(self, dt)\n  sp\nend\nlocal function helper() end\n";
        let c = complete(src, 3, 5, &[]);
        assert!(labels(&c).is_empty(), "sensible à la casse : {c:?}");
        let c = complete("local SPEED = 2\nSP", 2, 3, &[]);
        assert_eq!(labels(&c), vec!["SPEED"]);
        let c = complete("function on_tick(self, dt)\n  d\nend", 2, 4, &[]);
        assert!(labels(&c).contains(&"dt"));
        assert!(labels(&c).contains(&"do"));
        let c = complete("en", 1, 3, &[]);
        assert!(labels(&c).contains(&"entity"));
        assert!(labels(&c).contains(&"end"));
        assert!(declared_names(src).contains(&"helper".to_owned()));
    }

    #[test]
    fn method_call_on_string() {
        let c = complete("local s = name:up", 1, 18, &[]);
        assert_eq!(labels(&c), vec!["upper"]);
    }
}
