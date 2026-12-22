//! Texte enrichi (phase 143) : gras, couleurs, soulignement et icônes dans une phrase.
//!
//! Balises : `[b]gras[/b]`, `[u]souligné[/u]`, `[color=#f2782a]orange[/color]` et
//! `[icon=ui/icones/piece.png]`. Un crochet s'écrit `[[`. Une balise inconnue ou mal formée est
//! affichée telle quelle : on voit la faute à l'écran, rien n'est perdu.

/// Morceau de texte d'un seul style, ou icône.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Span {
    /// Texte (vide pour une icône).
    pub text: String,
    /// Gras.
    pub bold: bool,
    /// Souligné.
    pub underline: bool,
    /// Couleur sRGB (rouge, vert, bleu) ; `None` = couleur du texte.
    pub color: Option<[u8; 3]>,
    /// Icône : chemin d'un PNG, relatif aux assets.
    pub icon: Option<String>,
}

/// Phrase en plusieurs styles.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct RichText {
    /// Morceaux, dans l'ordre de lecture.
    pub spans: Vec<Span>,
}

impl RichText {
    /// Texte d'un seul style, sans lire de balise.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            spans: vec![Span {
                text: text.into(),
                ..Span::default()
            }],
        }
    }

    /// Lit un texte avec balises.
    #[must_use]
    pub fn parse(markup: &str) -> Self {
        let mut out = Self::default();
        let mut open: Vec<Tag> = Vec::new();
        let mut rest = markup;
        while let Some(at) = rest.find('[') {
            let (before, from) = rest.split_at(at);
            out.push_text(before, &open);
            if let Some(after) = from.strip_prefix("[[") {
                out.push_text("[", &open);
                rest = after;
                continue;
            }
            let Some((_, after)) = from
                .get(1..)
                .and_then(|t| t.split_once(']'))
                .filter(|(tag, _)| out.apply(tag, &mut open))
            else {
                out.push_text("[", &open);
                rest = from.get(1..).unwrap_or_default();
                continue;
            };
            rest = after;
        }
        out.push_text(rest, &open);
        out
    }

    /// Protège un texte écrit par un joueur : ses crochets ne deviennent pas des balises.
    #[must_use]
    pub fn escape(text: &str) -> String {
        text.replace('[', "[[")
    }

    /// Texte sans balise ni icône.
    #[must_use]
    pub fn to_plain(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }

    /// Applique une balise ; `false` si elle est inconnue ou mal placée.
    fn apply(&mut self, tag: &str, open: &mut Vec<Tag>) -> bool {
        match tag {
            "b" => open.push(Tag::Bold),
            "u" => open.push(Tag::Underline),
            "/b" => return close(open, |t| matches!(t, Tag::Bold)),
            "/u" => return close(open, |t| matches!(t, Tag::Underline)),
            "/color" => return close(open, |t| matches!(t, Tag::Color(_))),
            _ => match tag.split_once('=') {
                Some(("color", value)) => match parse_hex(value) {
                    Some(c) => open.push(Tag::Color(c)),
                    None => return false,
                },
                Some(("icon", path)) if !path.trim().is_empty() => self.spans.push(Span {
                    icon: Some(path.trim().to_owned()),
                    ..Span::default()
                }),
                _ => return false,
            },
        }
        true
    }

    fn push_text(&mut self, text: &str, open: &[Tag]) {
        if text.is_empty() {
            return;
        }
        let span = Span {
            text: text.to_owned(),
            bold: open.contains(&Tag::Bold),
            underline: open.contains(&Tag::Underline),
            color: open.iter().rev().find_map(|t| match t {
                Tag::Color(c) => Some(*c),
                _ => None,
            }),
            icon: None,
        };
        match self.spans.last_mut() {
            Some(last)
                if last.icon.is_none()
                    && (last.bold, last.underline, last.color)
                        == (span.bold, span.underline, span.color) =>
            {
                last.text.push_str(text);
            }
            _ => self.spans.push(span),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tag {
    Bold,
    Underline,
    Color([u8; 3]),
}

/// Ferme la dernière balise ouverte de ce type.
fn close(open: &mut Vec<Tag>, same: impl Fn(&Tag) -> bool) -> bool {
    match open.iter().rposition(same) {
        Some(i) => {
            open.remove(i);
            true
        }
        None => false,
    }
}

fn parse_hex(value: &str) -> Option<[u8; 3]> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_becomes_spans() {
        let t = RichText::parse(
            "Appuie sur [icon=ui/e.png] pour [b]ouvrir [color=#ff8000]la porte[/color][/b].",
        );
        assert_eq!(t.to_plain(), "Appuie sur  pour ouvrir la porte.");
        assert_eq!(t.spans.len(), 6);
        assert_eq!(t.spans[1].icon.as_deref(), Some("ui/e.png"));
        assert!(t.spans[3].bold && t.spans[3].color.is_none());
        assert_eq!(t.spans[4].color, Some([255, 128, 0]));
        assert!(t.spans[4].bold);
        assert_eq!(t.spans[5], RichText::plain(".").spans[0]);
    }

    #[test]
    fn unknown_or_escaped_brackets_stay_visible() {
        for text in ["[/b]", "[gras]x", "[color=rouge]x", "a [", "[icon=]", "[b"] {
            assert_eq!(RichText::parse(text).to_plain(), text);
        }
        let typed = "[b]triche[/b] [[x";
        assert_eq!(RichText::parse(&RichText::escape(typed)).to_plain(), typed);
        assert_eq!(RichText::parse(&RichText::escape(typed)).spans.len(), 1);
    }
}
