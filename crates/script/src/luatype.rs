//! Phase 136 : types Luau de l'API (sous-ensemble) : lecture d'une annotation et contrôle
//! d'une valeur.
//!
//! Les mêmes annotations servent à la documentation, au fichier de définitions `.d.luau`, à
//! l'auto-complétion, aux messages d'erreur à l'exécution et aux tests de l'API.

use mlua::Value as LuaValue;

use crate::spec::{API_TYPES, ApiParam};

/// Type Luau, tel qu'écrit dans une annotation de l'API.
#[derive(Debug, Clone, PartialEq)]
pub enum LuaType {
    /// `any`.
    Any,
    /// `nil`, `boolean`, `number`, `string`, `buffer`, `vector`, `thread`.
    Primitive(&'static str),
    /// Texte précis : `"left"`.
    Literal(String),
    /// Fonction (`(number) -> boolean`) : seule sa nature est contrôlée.
    Function,
    /// `T?`.
    Optional(Box<LuaType>),
    /// `A | B`.
    Union(Vec<LuaType>),
    /// `{T}`.
    Array(Box<LuaType>),
    /// `{[string]: T}`.
    Map(Box<LuaType>, Box<LuaType>),
    /// `{a: number, b: string?}`.
    Record(Vec<(String, LuaType)>),
    /// Type nommé de [`API_TYPES`] (`Vec3`, `RayHit`…).
    Named(&'static str),
}

const PRIMITIVES: [&str; 7] = [
    "nil", "boolean", "number", "string", "buffer", "vector", "thread",
];

struct Parser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn skip(&mut self) {
        self.pos += self.rest().len() - self.rest().trim_start().len();
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        let found = self.rest().starts_with(token);
        if found {
            self.pos += token.len();
        }
        found
    }

    fn expect(&mut self, token: &str) -> Result<(), String> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(format!(
                "type « {} » : « {token} » attendu en position {}",
                self.text,
                self.pos + 1
            ))
        }
    }

    fn word(&mut self) -> &'a str {
        self.skip();
        let rest = self.rest();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        self.pos += end;
        &rest[..end]
    }

    fn union(&mut self) -> Result<LuaType, String> {
        let mut parts = vec![self.postfix()?];
        while self.eat("|") {
            parts.push(self.postfix()?);
        }
        Ok(match parts.len() {
            1 => parts.remove(0),
            _ => LuaType::Union(parts),
        })
    }

    fn postfix(&mut self) -> Result<LuaType, String> {
        let mut ty = self.atom()?;
        while self.eat("?") {
            ty = LuaType::Optional(Box::new(ty));
        }
        Ok(ty)
    }

    /// Saute jusqu'à la parenthèse fermante (l'ouvrante est déjà lue).
    fn skip_parens(&mut self) -> Result<(), String> {
        let mut depth = 1;
        for (i, c) in self.rest().char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                self.pos += i + 1;
                return Ok(());
            }
        }
        Err(format!("type « {} » : parenthèse non fermée", self.text))
    }

    fn atom(&mut self) -> Result<LuaType, String> {
        if self.eat("\"") {
            let rest = self.rest();
            let end = rest
                .find('"')
                .ok_or_else(|| format!("type « {} » : guillemet non fermé", self.text))?;
            self.pos += end + 1;
            return Ok(LuaType::Literal(rest[..end].to_owned()));
        }
        if self.eat("(") {
            let start = self.pos;
            self.skip_parens()?;
            if self.eat("->") {
                if self.eat("(") {
                    self.skip_parens()?;
                } else {
                    self.eat("...");
                    self.union()?;
                }
                return Ok(LuaType::Function);
            }
            self.pos = start;
            let inner = self.union()?;
            self.expect(")")?;
            return Ok(inner);
        }
        if self.eat("{") {
            return self.table();
        }
        let word = self.word();
        if word == "any" {
            return Ok(LuaType::Any);
        }
        if let Some(p) = PRIMITIVES.iter().find(|p| **p == word) {
            return Ok(LuaType::Primitive(p));
        }
        API_TYPES
            .iter()
            .find(|t| t.name == word)
            .map(|t| LuaType::Named(t.name))
            .ok_or_else(|| {
                format!(
                    "type « {} » : « {word} » inconnu en position {} ; types : any, {}, {}",
                    self.text,
                    self.pos + 1,
                    PRIMITIVES.join(", "),
                    API_TYPES
                        .iter()
                        .map(|t| t.name)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }

    fn table(&mut self) -> Result<LuaType, String> {
        if self.eat("}") {
            return Ok(LuaType::Record(Vec::new()));
        }
        if self.eat("[") {
            let key = self.union()?;
            self.expect("]")?;
            self.expect(":")?;
            let value = self.union()?;
            self.expect("}")?;
            return Ok(LuaType::Map(Box::new(key), Box::new(value)));
        }
        let start = self.pos;
        let name = self.word();
        if name.is_empty() || !self.eat(":") {
            self.pos = start;
            let item = self.union()?;
            self.expect("}")?;
            return Ok(LuaType::Array(Box::new(item)));
        }
        let mut fields = vec![(name.to_owned(), self.union()?)];
        while self.eat(",") {
            if self.eat("}") {
                return Ok(LuaType::Record(fields));
            }
            let name = self.word().to_owned();
            self.expect(":")?;
            fields.push((name, self.union()?));
        }
        self.expect("}")?;
        Ok(LuaType::Record(fields))
    }
}

/// Suite de types : paramètres d'une fonction, ou ses valeurs de retour.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypeList {
    /// Types fixes, avec leur nom pour des paramètres.
    pub items: Vec<(String, LuaType)>,
    /// Type des valeurs supplémentaires (`...any`).
    pub rest: Option<LuaType>,
}

impl TypeList {
    /// Paramètres d'une fonction de l'API.
    ///
    /// # Errors
    /// Type illisible.
    pub fn params(params: &[ApiParam]) -> Result<Self, String> {
        let mut out = Self::default();
        for p in params {
            let ty = LuaType::parse(&p.ty)?;
            if p.name == "..." {
                out.rest = Some(ty);
            } else {
                out.items.push((p.name.clone(), ty));
            }
        }
        Ok(out)
    }

    /// Type de retour : rien, un type, ou une liste `(number, ...any)`.
    ///
    /// # Errors
    /// Type illisible.
    pub fn returns(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        if text.is_empty() {
            return Ok(out);
        }
        if let Ok(ty) = LuaType::parse(text) {
            out.items.push((String::new(), ty));
            return Ok(out);
        }
        let inner = text
            .strip_prefix('(')
            .and_then(|t| t.strip_suffix(')'))
            .ok_or_else(|| format!("type de retour « {text} » illisible"))?;
        for part in inner.split(", ") {
            if let Some(rest) = part.strip_prefix("...") {
                out.rest = Some(LuaType::parse(rest)?);
            } else {
                out.items.push((String::new(), LuaType::parse(part)?));
            }
        }
        Ok(out)
    }

    /// Contrôle des valeurs, dans l'ordre.
    ///
    /// # Errors
    /// Première valeur fautive, avec son rang et son nom.
    pub fn check(&self, values: &[LuaValue]) -> Result<(), String> {
        for (i, (name, ty)) in self.items.iter().enumerate() {
            ty.check(values.get(i).unwrap_or(&LuaValue::Nil))
                .map_err(|e| {
                    if name.is_empty() {
                        format!("valeur {} : {e}", i + 1)
                    } else {
                        format!("argument {} « {name} » : {e}", i + 1)
                    }
                })?;
        }
        let extra = values.get(self.items.len()..).unwrap_or_default();
        match &self.rest {
            Some(ty) => extra.iter().enumerate().try_for_each(|(i, v)| {
                ty.check(v)
                    .map_err(|e| format!("valeur {} : {e}", self.items.len() + i + 1))
            }),
            None if extra.iter().all(LuaValue::is_nil) => Ok(()),
            None => Err(format!(
                "{} valeur(s) de trop ({} attendue(s))",
                extra.len(),
                self.items.len()
            )),
        }
    }
}

/// Description courte d'une valeur reçue.
fn received(value: &LuaValue) -> String {
    match value {
        LuaValue::String(s) => format!("le texte \"{}\"", s.to_string_lossy()),
        LuaValue::Boolean(b) => format!("le booléen {b}"),
        LuaValue::Integer(i) => format!("le nombre {i}"),
        LuaValue::Number(n) => format!("le nombre {n}"),
        LuaValue::Nil => "nil".to_owned(),
        LuaValue::Table(t) => format!("une table de {} élément(s)", t.raw_len()),
        other => format!("une valeur de type {}", other.type_name()),
    }
}

impl LuaType {
    /// Lit une annotation (`number`, `{Vec3}?`, `{a: string, b: number?}`…).
    ///
    /// # Errors
    /// Syntaxe non reconnue ou type inconnu, avec la position.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser { text, pos: 0 };
        let ty = parser.union()?;
        parser.skip();
        if parser.rest().is_empty() {
            Ok(ty)
        } else {
            Err(format!(
                "type « {text} » : fin inattendue « {} »",
                parser.rest()
            ))
        }
    }

    /// `true` si `nil` convient (argument facultatif).
    #[must_use]
    pub fn accepts_nil(&self) -> bool {
        match self {
            Self::Any | Self::Optional(_) | Self::Primitive("nil") => true,
            Self::Union(parts) => parts.iter().any(Self::accepts_nil),
            Self::Named(name) => named(name).is_some_and(|t| t.accepts_nil()),
            _ => false,
        }
    }

    /// Contrôle une valeur.
    ///
    /// # Errors
    /// Ce qui était attendu et ce qui a été reçu, avec le champ fautif d'une table.
    pub fn check(&self, value: &LuaValue) -> Result<(), String> {
        let wrong = |expected: &str| Err(format!("{expected} attendu, reçu {}", received(value)));
        match self {
            Self::Any => Ok(()),
            Self::Function => match value {
                LuaValue::Function(_) => Ok(()),
                _ => wrong("fonction"),
            },
            Self::Literal(text) => match value {
                LuaValue::String(s) if s.to_string_lossy() == *text => Ok(()),
                _ => wrong(&format!("\"{text}\"")),
            },
            Self::Primitive(name) => {
                let ok = match value {
                    LuaValue::Integer(_) | LuaValue::Number(_) => *name == "number",
                    other => other.type_name() == *name,
                };
                if ok { Ok(()) } else { wrong(name) }
            }
            Self::Optional(inner) => {
                if value.is_nil() {
                    Ok(())
                } else {
                    inner.check(value)
                }
            }
            Self::Union(parts) => {
                if parts.iter().any(|p| p.check(value).is_ok()) {
                    return Ok(());
                }
                let names: Vec<String> = parts.iter().map(ToString::to_string).collect();
                wrong(&names.join(" ou "))
            }
            Self::Named(name) => check_named(name, value),
            Self::Array(item) => {
                let LuaValue::Table(t) = value else {
                    return wrong(&format!("liste {self}"));
                };
                let count = t.pairs::<LuaValue, LuaValue>().count();
                if count != t.raw_len() {
                    return wrong(&format!("liste {self}"));
                }
                for i in 1..=t.raw_len() {
                    let v = t.raw_get::<LuaValue>(i).map_err(|e| e.to_string())?;
                    item.check(&v).map_err(|e| format!("élément {i} : {e}"))?;
                }
                Ok(())
            }
            Self::Map(key, item) => {
                let LuaValue::Table(t) = value else {
                    return wrong(&format!("table {self}"));
                };
                for pair in t.pairs::<LuaValue, LuaValue>() {
                    let (k, v) = pair.map_err(|e| e.to_string())?;
                    key.check(&k).map_err(|e| format!("clé : {e}"))?;
                    item.check(&v)
                        .map_err(|e| format!("« {} » : {e}", received(&k)))?;
                }
                Ok(())
            }
            Self::Record(fields) => {
                let LuaValue::Table(t) = value else {
                    return wrong(&format!("table {self}"));
                };
                for (name, ty) in fields {
                    let v = t
                        .raw_get::<LuaValue>(name.as_str())
                        .map_err(|e| e.to_string())?;
                    ty.check(&v)
                        .map_err(|e| format!("champ « {name} » : {e}"))?;
                }
                // Un champ inconnu est presque toujours une faute de frappe.
                for pair in t.pairs::<LuaValue, LuaValue>() {
                    let (k, _) = pair.map_err(|e| e.to_string())?;
                    let known = matches!(&k, LuaValue::String(s)
                        if fields.iter().any(|(n, _)| *n == s.to_string_lossy()));
                    if !known {
                        let names: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
                        return Err(format!(
                            "champ inconnu ({}) ; champs : {}",
                            received(&k),
                            if names.is_empty() {
                                "aucun".to_owned()
                            } else {
                                names.join(", ")
                            }
                        ));
                    }
                }
                Ok(())
            }
        }
    }
}

fn named(name: &str) -> Option<LuaType> {
    API_TYPES
        .iter()
        .find(|t| t.name == name)
        .and_then(|t| LuaType::parse(t.definition).ok())
}

fn check_named(name: &str, value: &LuaValue) -> Result<(), String> {
    let context = |e: String| format!("{name} : {e}");
    named(name)
        .ok_or_else(|| format!("type « {name} » inconnu"))?
        .check(value)
        .map_err(context)?;
    // Les vecteurs ont un nombre d'éléments précis, que Luau ne sait pas écrire.
    let len = match name {
        "Vec2" => 2,
        "Vec3" => 3,
        _ => return Ok(()),
    };
    match value {
        LuaValue::Table(t) if t.raw_len() == len => Ok(()),
        _ => Err(format!(
            "{name} attendu ({len} nombres, ex. {}), reçu {}",
            if len == 2 { "{0, 5}" } else { "{0, 5, 0}" },
            received(value)
        )),
    }
}

impl std::fmt::Display for LuaType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Any => f.write_str("any"),
            Self::Primitive(p) => f.write_str(p),
            Self::Named(p) => f.write_str(p),
            Self::Literal(t) => write!(f, "\"{t}\""),
            Self::Function => f.write_str("fonction"),
            Self::Optional(t) => write!(f, "{t}?"),
            Self::Union(parts) => {
                let names: Vec<String> = parts.iter().map(ToString::to_string).collect();
                f.write_str(&names.join(" | "))
            }
            Self::Array(t) => write!(f, "{{{t}}}"),
            Self::Map(k, v) => write!(f, "{{[{k}]: {v}}}"),
            Self::Record(fields) => {
                let names: Vec<String> = fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                write!(f, "{{{}}}", names.join(", "))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn check(ty: &str, value: &str) -> Result<(), String> {
        let lua = mlua::Lua::new();
        let v: LuaValue = lua.load(format!("return {value}")).eval().unwrap();
        LuaType::parse(ty).unwrap().check(&v)
    }

    #[test]
    fn values_are_checked_against_annotations() {
        for (ty, ok, bad) in [
            ("number", "2", "\"2\""),
            ("string?", "nil", "2"),
            ("{number}", "{1, 2}", "{1, \"a\"}"),
            ("{[string]: number}", "{a = 1}", "{a = true}"),
            ("{a: number, b: string?}", "{a = 1}", "{b = \"x\"}"),
            ("{a: number?}", "{}", "{aa = 1}"),
            ("\"left\" | \"right\"", "\"left\"", "\"haut\""),
            ("(number, string) -> boolean", "print", "1"),
            ("(string | number)?", "nil", "true"),
            ("Vec3", "{1, 2, 3}", "{1, 2}"),
            ("Vec2 | Vec3", "{1, 2}", "{1}"),
        ] {
            assert_eq!(check(ty, ok), Ok(()), "{ty} / {ok}");
            assert!(check(ty, bad).is_err(), "{ty} / {bad}");
        }
    }

    #[test]
    fn lists_of_types() {
        let list = TypeList::returns("(number, ...string)").unwrap();
        let lua = mlua::Lua::new();
        let s = LuaValue::String(lua.create_string("a").unwrap());
        assert!(
            list.check(&[LuaValue::Integer(1), s.clone(), s.clone()])
                .is_ok()
        );
        assert!(list.check(std::slice::from_ref(&s)).is_err());
        assert!(TypeList::returns("").unwrap().check(&[s]).is_err());
        assert!(TypeList::returns("(...any) -> ...any").unwrap().items.len() == 1);
    }

    #[test]
    fn errors_say_what_is_missing() {
        let e = check("{a: Vec3}", "{a = {1, 2}}").unwrap_err();
        assert!(e.contains("champ « a »") && e.contains("3 nombres"), "{e}");
        let e = LuaType::parse("nombre").unwrap_err();
        assert!(e.contains("inconnu") && e.contains("RayHit"), "{e}");
        assert!(LuaType::parse("{number").is_err());
        assert!(LuaType::parse("number number").is_err());
        let text = "{a: number, b: {string}?, c: {[string]: any}}";
        assert_eq!(LuaType::parse(text).unwrap().to_string(), text);
    }
}
