//! Formats de nombres, pourcentages et dates selon la langue (sans dépendance externe).

/// Séparateurs d'une langue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NumberStyle {
    group: char,
    decimal: char,
    /// Nombre minimal de chiffres avant de grouper (CLDR « minimumGroupingDigits » + 3).
    min_digits_to_group: usize,
    /// Espace avant « % ».
    space_before_percent: bool,
}

const NBSP: char = '\u{a0}';

fn style(language: &str) -> NumberStyle {
    let base = language.split(['-', '_']).next().unwrap_or(language);
    let (group, decimal, min, space) = match base {
        "fr" => (NBSP, ',', 4, true),
        "de" => ('.', ',', 4, true),
        "es" => ('.', ',', 5, false),
        "it" | "pt" => ('.', ',', 4, false),
        "ru" => (NBSP, ',', 4, true),
        "pl" => (NBSP, ',', 5, false),
        // en, ja, zh, ar, he, hi…
        _ => (',', '.', 4, false),
    };
    NumberStyle {
        group,
        decimal,
        min_digits_to_group: min,
        space_before_percent: space,
    }
}

fn group_digits(language: &str, digits: &str, s: NumberStyle) -> String {
    // Inde : trois chiffres, puis deux par deux (12,34,567).
    let indian = language.starts_with("hi");
    if digits.len() < s.min_digits_to_group {
        return digits.to_owned();
    }
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        let left = digits.len() - i;
        let boundary = if indian {
            left == 3 || (left > 3 && left % 2 == 1)
        } else {
            left.is_multiple_of(3)
        };
        if i > 0 && boundary {
            out.push(s.group);
        }
        out.push(c);
    }
    out
}

/// Nombre avec `decimals` décimales, séparateurs de la langue (« 1 234,5 » en français,
/// « 1,234.5 » en anglais, « 1.234,5 » en allemand).
#[must_use]
pub fn format_number(language: &str, value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let s = style(language);
    let text = format!("{:.*}", decimals, value.abs());
    let (int, frac) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let mut out = String::new();
    if value < 0.0 && text.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.push('-');
    }
    out.push_str(&group_digits(language, int, s));
    if !frac.is_empty() {
        out.push(s.decimal);
        out.push_str(frac);
    }
    out
}

/// Nombre entier avec séparateurs de milliers.
#[must_use]
pub fn format_integer(language: &str, value: i64) -> String {
    let s = style(language);
    let digits = value.unsigned_abs().to_string();
    let sign = if value < 0 { "-" } else { "" };
    format!("{sign}{}", group_digits(language, &digits, s))
}

/// Pourcentage d'une fraction (0.5 → « 50 % » en français, « 50% » en anglais).
#[must_use]
pub fn format_percent(language: &str, fraction: f64) -> String {
    let s = style(language);
    let n = format_number(language, fraction * 100.0, 0);
    if s.space_before_percent {
        format!("{n}{NBSP}%")
    } else {
        format!("{n}%")
    }
}

/// Date courte numérique (19/12/2026, 12/19/2026, 19.12.2026, 2026/12/19…).
#[must_use]
pub fn format_date(language: &str, year: i32, month: u32, day: u32) -> String {
    let base = language.split(['-', '_']).next().unwrap_or(language);
    match base {
        "en" => format!("{month:02}/{day:02}/{year}"),
        "de" | "ru" | "pl" | "he" => format!("{day:02}.{month:02}.{year}"),
        "ja" | "zh" | "ko" => format!("{year}/{month:02}/{day:02}"),
        _ => format!("{day:02}/{month:02}/{year}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_by_language() {
        assert_eq!(format_number("fr", 1234.5, 1), "1\u{a0}234,5");
        assert_eq!(format_number("en", 1234.5, 1), "1,234.5");
        assert_eq!(format_number("de", 1_234_567.0, 0), "1.234.567");
        assert_eq!(
            format_number("es", 1234.0, 0),
            "1234",
            "pas de groupe à 4 chiffres"
        );
        assert_eq!(format_number("es", 12345.0, 0), "12.345");
        assert_eq!(format_number("pt-BR", -0.004, 2), "0,00");
        assert_eq!(format_number("ja", -1500.25, 2), "-1,500.25");
        assert_eq!(format_integer("ru", -1_000_000), "-1\u{a0}000\u{a0}000");
        assert_eq!(format_integer("pl", 1000), "1000");
        assert_eq!(format_integer("hi", 1_234_567), "12,34,567");
        assert_eq!(format_percent("fr", 0.5), "50\u{a0}%");
        assert_eq!(format_percent("en", 1.0), "100%");
    }

    #[test]
    fn dates_by_language() {
        assert_eq!(format_date("fr", 2026, 12, 9), "09/12/2026");
        assert_eq!(format_date("en", 2026, 12, 9), "12/09/2026");
        assert_eq!(format_date("de", 2026, 12, 9), "09.12.2026");
        assert_eq!(format_date("zh-CN", 2026, 12, 9), "2026/12/09");
    }
}
