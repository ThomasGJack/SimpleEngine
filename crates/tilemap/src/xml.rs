//! Petit parseur XML, juste assez pour les fichiers Tiled (`.tmx`, `.tsx`) : éléments,
//! attributs, texte, entités standard, commentaires, CDATA. Pas de namespaces ni de DTD.

use crate::TilemapError;

/// Élément XML.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    file: &'a str,
}

impl<'a> Parser<'a> {
    fn err(&self, reason: impl Into<String>) -> TilemapError {
        let line = self.src[..self.pos.min(self.src.len())]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1;
        TilemapError::Xml {
            file: self.file.to_owned(),
            line,
            reason: reason.into(),
        }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn skip_ws(&mut self) {
        let trimmed = self.rest().trim_start();
        self.pos = self.src.len() - trimmed.len();
    }

    fn skip_past(&mut self, end: &str, what: &str) -> Result<&'a str, TilemapError> {
        match self.rest().find(end) {
            Some(i) => {
                let s = &self.rest()[..i];
                self.pos += i + end.len();
                Ok(s)
            }
            None => Err(self.err(format!("{what} non fermé (« {end} » manquant)"))),
        }
    }

    /// Saute prologue, commentaires, DOCTYPE et instructions de traitement.
    fn skip_misc(&mut self) -> Result<(), TilemapError> {
        loop {
            self.skip_ws();
            let r = self.rest();
            if r.starts_with("<?") {
                self.skip_past("?>", "instruction « <? »")?;
            } else if r.starts_with("<!--") {
                self.skip_past("-->", "commentaire")?;
            } else if r.starts_with("<!") && !r.starts_with("<![CDATA[") {
                self.skip_past(">", "déclaration « <! »")?;
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<String, TilemapError> {
        let r = self.rest();
        let end = r
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '>' | '=' | '<'))
            .unwrap_or(r.len());
        if end == 0 {
            return Err(self.err("nom d'élément ou d'attribut attendu"));
        }
        self.pos += end;
        Ok(r[..end].to_owned())
    }

    fn element(&mut self, depth: usize) -> Result<Element, TilemapError> {
        if depth > 64 {
            return Err(self.err("imbrication trop profonde (plus de 64 niveaux)"));
        }
        if !self.rest().starts_with('<') {
            return Err(self.err("« < » attendu"));
        }
        self.pos += 1;
        let mut el = Element {
            name: self.name()?,
            ..Element::default()
        };
        loop {
            self.skip_ws();
            let r = self.rest();
            if r.starts_with("/>") {
                self.pos += 2;
                return Ok(el);
            }
            if r.starts_with('>') {
                self.pos += 1;
                break;
            }
            if r.is_empty() {
                return Err(self.err(format!("balise <{}> non fermée", el.name)));
            }
            let key = self.name()?;
            self.skip_ws();
            if !self.rest().starts_with('=') {
                return Err(self.err(format!("« = » attendu après l'attribut « {key} »")));
            }
            self.pos += 1;
            self.skip_ws();
            let quote = match self.rest().chars().next() {
                Some(q @ ('"' | '\'')) => q,
                _ => {
                    return Err(
                        self.err(format!("valeur entre guillemets attendue pour « {key} »"))
                    );
                }
            };
            self.pos += 1;
            let raw = self.skip_past(&quote.to_string(), "valeur d'attribut")?;
            let value = self.decode(raw)?;
            el.attrs.push((key, value));
        }
        // Contenu.
        loop {
            let r = self.rest();
            if r.is_empty() {
                return Err(self.err(format!("élément <{}> non fermé", el.name)));
            }
            if r.starts_with("</") {
                self.pos += 2;
                let close = self.name()?;
                self.skip_ws();
                if !self.rest().starts_with('>') {
                    return Err(self.err(format!("« > » attendu après </{close}")));
                }
                self.pos += 1;
                if close != el.name {
                    return Err(self.err(format!(
                        "fermeture </{close}> mais l'élément ouvert est <{}>",
                        el.name
                    )));
                }
                return Ok(el);
            }
            if r.starts_with("<!--") {
                self.skip_past("-->", "commentaire")?;
            } else if r.starts_with("<![CDATA[") {
                self.pos += 9;
                let text = self.skip_past("]]>", "CDATA")?;
                el.text.push_str(text);
            } else if r.starts_with("<?") {
                self.skip_past("?>", "instruction « <? »")?;
            } else if r.starts_with('<') {
                let child = self.element(depth + 1)?;
                el.children.push(child);
            } else {
                let end = r.find('<').unwrap_or(r.len());
                let raw = &r[..end];
                self.pos += end;
                let text = self.decode(raw)?;
                el.text.push_str(&text);
            }
        }
    }

    fn decode(&self, raw: &str) -> Result<String, TilemapError> {
        if !raw.contains('&') {
            return Ok(raw.to_owned());
        }
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(i) = rest.find('&') {
            out.push_str(&rest[..i]);
            rest = &rest[i + 1..];
            let Some(end) = rest.find(';') else {
                return Err(self.err("entité « & » sans « ; »"));
            };
            let ent = &rest[..end];
            rest = &rest[end + 1..];
            let c = match ent {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = if let Some(hex) = ent.strip_prefix("#x") {
                        u32::from_str_radix(hex, 16).ok()
                    } else if let Some(dec) = ent.strip_prefix('#') {
                        dec.parse().ok()
                    } else {
                        None
                    };
                    match code.and_then(char::from_u32) {
                        Some(c) => c,
                        None => {
                            return Err(self.err(format!(
                                "entité « &{ent}; » inconnue ; connues : &amp; &lt; &gt; \
                                 &quot; &apos; &#n; &#xn;"
                            )));
                        }
                    }
                }
            };
            out.push(c);
        }
        out.push_str(rest);
        Ok(out)
    }
}

/// Lit un document XML et renvoie son élément racine.
pub(crate) fn parse(src: &str, file: &str) -> Result<Element, TilemapError> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut p = Parser { src, pos: 0, file };
    p.skip_misc()?;
    if p.rest().is_empty() {
        return Err(p.err("document vide : aucun élément racine"));
    }
    let root = p.element(0)?;
    p.skip_misc()?;
    if !p.rest().is_empty() {
        return Err(p.err("contenu après l'élément racine"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_elements_attributes_and_text() {
        let doc = r#"<?xml version="1.0"?>
<!-- c -->
<map a="1" b='x &amp; y'>
  <tile id="3"/>
  <data encoding="csv">1,2,
3</data>
</map>
"#;
        let root = parse(doc, "t").unwrap();
        assert_eq!(root.name, "map");
        assert_eq!(root.attr("b"), Some("x & y"));
        assert_eq!(root.children.len(), 2);
        assert_eq!(root.child("data").unwrap().text.trim(), "1,2,\n3");
    }

    #[test]
    fn errors_have_lines() {
        let err = parse("<a>\n<b></c></a>", "f.tmx").unwrap_err().to_string();
        assert!(err.contains("ligne 2") && err.contains("</c>"), "{err}");
        assert!(parse("<a>", "f").is_err());
        assert!(parse("", "f").is_err());
    }
}
