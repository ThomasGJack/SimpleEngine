//! Mise en forme du texte (phase 143) : Parley choisit les polices, lie et réordonne les
//! lettres, gère le sens de lecture et coupe les lignes. Les glyphes placés sont gardés en
//! mémoire, car un menu redemande les mêmes textes à chaque image.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, SourceCache};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontWeight, InlineBox,
    InlineBoxKind, Layout, LayoutContext, OverflowWrap, PositionedLayoutItem, StyleProperty,
    VerticalAlign,
};

use crate::RichText;
use crate::font::Face;

/// Textes mis en forme gardés en mémoire ; au-delà, on repart de zéro.
const MAX_CACHED: usize = 4096;
/// Écart entre deux lignes, en hauteurs de ligne.
pub(crate) const LINE_SPACING: f32 = 1.3;
/// Caractère qui réserve la place d'une icône.
const OBJECT: char = '\u{fffc}';

/// Plus grande taille de texte (unités) : des lettres bien plus hautes que l'écran, mais une mise en
/// page qui se calcule encore.
const LARGEST_TEXT: f32 = 10_000.0;

/// Texte à mettre en forme.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TextRequest {
    pub(crate) text: RichText,
    /// Taille (bits d'un `f32` : la clé du cache doit être comparable).
    pub(crate) size: u32,
    /// Largeur maximale, pour un texte à retour à la ligne automatique.
    max_width: Option<u32>,
    /// Paragraphe : les lignes sont espacées de [`LINE_SPACING`], même s'il n'y en a qu'une.
    paragraph: bool,
    /// Lignes collées à droite quel que soit le texte (interface en miroir).
    right: bool,
}

impl TextRequest {
    /// Texte sans retour à la ligne automatique.
    pub(crate) fn line(text: RichText, size: f32) -> Self {
        Self {
            text,
            size: size.min(LARGEST_TEXT).to_bits(),
            max_width: None,
            paragraph: false,
            right: false,
        }
    }

    /// Texte coupé à `max_width`.
    pub(crate) fn paragraph(text: RichText, size: f32, max_width: Option<f32>) -> Self {
        Self {
            max_width: max_width.map(|w| w.max(0.0).to_bits()),
            paragraph: true,
            ..Self::line(text, size)
        }
    }

    /// Colle les lignes à droite.
    pub(crate) fn right(mut self, right: bool) -> Self {
        self.right = right;
        self
    }
}

/// Glyphe placé ; `x`, `y` = origine sur la ligne de base.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacedGlyph {
    pub(crate) face: usize,
    pub(crate) id: u16,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) bold: bool,
    pub(crate) color: Option<[u8; 3]>,
}

/// Trait sous un morceau de texte.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Underline {
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) y: f32,
    pub(crate) color: Option<[u8; 3]>,
}

/// Texte mis en forme, dans les unités de la taille demandée.
#[derive(Debug, Default)]
pub(crate) struct TextLayout {
    /// Largeur de la plus longue ligne.
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Cadratin.
    pub(crate) em: f32,
    pub(crate) glyphs: Vec<PlacedGlyph>,
    pub(crate) underlines: Vec<Underline>,
    /// Icônes : chemin, coin haut gauche, côté.
    pub(crate) icons: Vec<(String, f32, f32, f32)>,
}

/// Contextes de Parley et textes déjà mis en forme.
pub(crate) struct Shaper {
    fonts: FontContext,
    scratch: LayoutContext<u16>,
    /// Noms des familles, dans l'ordre des polices.
    families: Vec<FontFamilyName<'static>>,
    /// Identifiant des données de chaque police.
    blobs: Vec<u64>,
    weights: (f32, f32),
    cache: HashMap<TextRequest, Arc<TextLayout>>,
}

impl Shaper {
    pub(crate) fn new(faces: &[Arc<Face>], weights: (f32, f32)) -> Self {
        let mut fonts = FontContext {
            // Seulement les polices du jeu : le même texte partout, quel que soit l'ordinateur.
            collection: Collection::new(CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: SourceCache::default(),
        };
        let mut families = Vec::with_capacity(faces.len());
        let mut blobs = Vec::with_capacity(faces.len());
        for (i, face) in faces.iter().enumerate() {
            let name = format!("se-{i}");
            let blob = Blob::new(face.bytes());
            blobs.push(blob.id());
            fonts.collection.register_fonts(
                blob,
                Some(FontInfoOverride {
                    family_name: Some(&name),
                    ..FontInfoOverride::default()
                }),
            );
            families.push(FontFamilyName::Named(Cow::Owned(name)));
        }
        Self {
            fonts,
            scratch: LayoutContext::new(),
            families,
            blobs,
            weights,
            cache: HashMap::new(),
        }
    }

    pub(crate) fn layout(
        &mut self,
        request: &TextRequest,
        em: f32,
        vertical: (f32, f32),
    ) -> Arc<TextLayout> {
        if let Some(found) = self.cache.get(request) {
            return Arc::clone(found);
        }
        let layout = Arc::new(self.compute(request, em, vertical));
        if self.cache.len() >= MAX_CACHED {
            self.cache.clear();
        }
        self.cache.insert(request.clone(), Arc::clone(&layout));
        layout
    }

    /// Curseur avant l'octet `byte` d'un texte d'une ligne.
    pub(crate) fn caret_x(&mut self, text: &str, em: f32, byte: usize) -> f32 {
        let mut layout = self.build(&RichText::plain(text), em);
        layout.break_all_lines(None);
        layout.primary_caret(byte).map_or(0.0, |(_, x)| x)
    }

    fn build(&mut self, text: &RichText, em: f32) -> Layout<u16> {
        let mut whole = String::new();
        let mut ranges = Vec::with_capacity(text.spans.len());
        for span in &text.spans {
            let start = whole.len();
            if span.icon.is_some() {
                whole.push(OBJECT);
            } else {
                whole.push_str(&span.text);
            }
            ranges.push(start..whole.len());
        }
        let mut builder = self
            .scratch
            .ranged_builder(&mut self.fonts, whole.as_str(), 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::List(Cow::Borrowed(
            &self.families,
        ))));
        builder.push_default(StyleProperty::FontSize(em));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(self.weights.0)));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        for (i, (span, range)) in text.spans.iter().zip(ranges).enumerate() {
            if span.icon.is_some() {
                builder.push_inline_box(InlineBox {
                    id: i as u64,
                    kind: InlineBoxKind::InFlow,
                    index: range.start,
                    width: em * ICON_EM,
                    height: em * ICON_EM,
                    baseline: None,
                    vertical_align: VerticalAlign::BASELINE,
                });
                continue;
            }
            if range.is_empty() {
                continue;
            }
            builder.push(
                StyleProperty::Brush(u16::try_from(i).unwrap_or(u16::MAX)),
                range.clone(),
            );
            if span.bold {
                builder.push(
                    StyleProperty::FontWeight(FontWeight::new(self.weights.1)),
                    range,
                );
            }
        }
        builder.build(whole.as_str())
    }

    fn compute(
        &mut self,
        request: &TextRequest,
        em: f32,
        (ascent, descent): (f32, f32),
    ) -> TextLayout {
        let mut layout = self.build(&request.text, em);
        if request.right {
            layout.set_alignment(Alignment::Right, AlignmentOptions::default());
        }
        layout.break_all_lines(request.max_width.map(f32::from_bits));
        let line_height = ascent - descent;
        let lines = layout.len().max(1) as f32;
        let mut out = TextLayout {
            em,
            // Sans coupure, une espace en fin de texte compte (saisie au clavier).
            width: if request.max_width.is_some() {
                layout.width()
            } else {
                layout.full_width()
            },
            height: if request.paragraph {
                line_height * LINE_SPACING * lines
            } else {
                line_height * (1.0 + LINE_SPACING * (lines - 1.0))
            },
            ..TextLayout::default()
        };
        for (n, line) in layout.lines().enumerate() {
            let baseline = ascent + n as f32 * line_height * LINE_SPACING;
            // Parley place les lignes avec ses propres hauteurs : on garde les nôtres.
            let shift = baseline - line.metrics().baseline;
            for item in line.items() {
                match item {
                    PositionedLayoutItem::GlyphRun(run) => {
                        let span = request.text.spans.get(usize::from(run.style().brush));
                        let color = span.and_then(|s| s.color);
                        let id = run.run().font().data.id();
                        let face = self.blobs.iter().position(|b| *b == id).unwrap_or(0);
                        out.glyphs
                            .extend(run.positioned_glyphs().map(|g| PlacedGlyph {
                                face,
                                id: u16::try_from(g.id).unwrap_or(0),
                                x: g.x,
                                y: g.y + shift,
                                bold: span.is_some_and(|s| s.bold),
                                color,
                            }));
                        if span.is_some_and(|s| s.underline) {
                            out.underlines.push(Underline {
                                x0: run.offset(),
                                x1: run.offset() + run.advance(),
                                y: baseline + em * 0.12,
                                color,
                            });
                        }
                    }
                    PositionedLayoutItem::InlineBox(b) => {
                        let path = usize::try_from(b.id)
                            .ok()
                            .and_then(|i| request.text.spans.get(i))
                            .and_then(|s| s.icon.clone());
                        if let Some(path) = path {
                            // Centrée sur la hauteur des majuscules.
                            let y = baseline - em * (CAP_EM + ICON_EM) * 0.5;
                            out.icons.push((path, b.x, y, b.width));
                        }
                    }
                }
            }
        }
        out
    }
}

/// Côté d'une icône, en cadratins.
const ICON_EM: f32 = 1.2;
/// Hauteur des majuscules, en cadratins.
const CAP_EM: f32 = 0.72;
