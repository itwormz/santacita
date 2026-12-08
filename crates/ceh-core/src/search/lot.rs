//! Parsing of the "último lote recibido" announcement shown on the office page.

/// Lowercase `text` and strip Spanish accents so comparisons ignore case and
/// diacritics (á é í ó ú ü ñ → a e i o u u n).
fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'Á' | 'á' => 'a',
            'É' | 'é' => 'e',
            'Í' | 'í' => 'i',
            'Ó' | 'ó' => 'o',
            'Ú' | 'ú' | 'Ü' | 'ü' => 'u',
            'Ñ' | 'ñ' => 'n',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

const PHRASE: &str = "ultimo lote recibido en la oficina seleccionada es el ";

/// Extract the lot (`<year>/<number>`, or a bare `<number>` where the office writes no year) from the phrase
/// "último lote recibido en la oficina seleccionada es el 2026/209".
///
/// Matching is case- and accent-insensitive and tolerates any amount of
/// whitespace between words. Returns the first match; trailing junk after the
/// number ("2026/209.") is ignored.
pub fn last_lot(text: &str) -> Option<String> {
    // One space between words, so the phrase is found with a plain `find` on char boundaries.
    let words = fold(text).split_whitespace().collect::<Vec<_>>().join(" ");
    words.match_indices(PHRASE).find_map(|(at, _)| lot_at(&words[at + PHRASE.len()..]))
}

/// The lot at the start of `rest`, without what follows: `<year>/<number>` (most offices) or a bare
/// `<number>` (some offices, such as Alcobendas, write no year).
fn lot_at(rest: &str) -> Option<String> {
    let first: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if first.is_empty() {
        return None;
    }
    let tail = &rest[first.len()..];
    let second: String = tail.strip_prefix('/').map(|t| t.chars().take_while(char::is_ascii_digit).collect()).unwrap_or_default();
    Some(if second.is_empty() { first } else { format!("{first}/{second}") })
}

#[cfg(test)]
mod tests {
    use super::last_lot;

    #[test]
    fn finds_lot_in_plain_text() {
        let text = "El último lote recibido en la oficina seleccionada es el 2026/209.";
        assert_eq!(last_lot(text).as_deref(), Some("2026/209"));
    }

    #[test]
    fn finds_lot_in_uppercase_like_the_site() {
        let text = "EL ÚLTIMO LOTE RECIBIDO EN LA OFICINA SELECCIONADA ES EL 2026/209";
        assert_eq!(last_lot(text).as_deref(), Some("2026/209"));
    }

    #[test]
    fn finds_lot_without_accents() {
        let text = "El ultimo lote recibido en la oficina seleccionada es el 2026/209";
        assert_eq!(last_lot(text).as_deref(), Some("2026/209"));
    }

    #[test]
    fn returns_value_when_phrase_appears_twice() {
        let text = "ultimo lote recibido en la oficina seleccionada es el 2026/209 \
                    Ultimo Lote Recibido En La Oficina Seleccionada Es El 2026/210";
        assert_eq!(last_lot(text).as_deref(), Some("2026/209"));
    }

    #[test]
    fn returns_none_when_phrase_absent() {
        assert_eq!(last_lot("no hay citas disponibles"), None);
        assert_eq!(last_lot(""), None);
    }

    #[test]
    fn ignores_junk_after_number() {
        let text = "último lote recibido en la oficina seleccionada es el 2026/209.";
        assert_eq!(last_lot(text).as_deref(), Some("2026/209"));
    }

    #[test]
    fn text_with_other_non_ascii_characters_does_not_break_the_search() {
        let text = "«Atención» — façade €; EL ÚLTIMO LOTE RECIBIDO EN LA OFICINA SELECCIONADA ES EL 2026/7 «fin»";
        assert_eq!(last_lot(text).as_deref(), Some("2026/7"));
        assert_eq!(last_lot("ç«»€ ultimo lote recibido en la oficina seleccionada es el x/1"), None);
    }

    #[test]
    fn a_lot_without_a_year_is_read_as_written() {
        // Alcobendas (Madrid), 2026-12-09.
        assert_eq!(last_lot("EL ÚLTIMO LOTE RECIBIDO EN LA OFICINA SELECCIONADA ES EL 451").as_deref(), Some("451"));
        assert_eq!(last_lot("... es el 451. IMPORTANTE").as_deref(), None, "the phrase is required");
        assert_eq!(last_lot("ultimo lote recibido en la oficina seleccionada es el 2026/").as_deref(), Some("2026"));
    }

    #[test]
    fn tolerates_extra_whitespace() {
        let text = "El   último  lote recibido  en la oficina   seleccionada es el   2026/209";
        assert_eq!(last_lot(text).as_deref(), Some("2026/209"));
    }
}
