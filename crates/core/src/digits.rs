//! Numbers in the digits of the UI language (Arabic-Indic, Devanagari, ...), for texts the
//! Rust side fills in. The UI pushes its ten digits; anything malformed keeps ASCII.

/// Replaces the ASCII digits in `text` with the ten characters of `digits` (0 to 9).
#[must_use]
pub fn localize_digits(text: &str, digits: &str) -> String {
    let table: Vec<char> = digits.chars().collect();
    if table.len() != 10 {
        return text.to_owned();
    }
    text.chars()
        .map(|c| c.to_digit(10).map_or(c, |d| table[d as usize]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_ascii_digits_and_keeps_the_rest() {
        assert_eq!(localize_digits("Neu: 12", "0123456789"), "Neu: 12");
        assert_eq!(localize_digits("جديد: 305", "٠١٢٣٤٥٦٧٨٩"), "جديد: ٣٠٥");
        assert_eq!(localize_digits("7", "०१२३४५६७८९"), "७");
    }

    #[test]
    fn malformed_tables_keep_ascii() {
        assert_eq!(localize_digits("42", ""), "42");
        assert_eq!(localize_digits("42", "abc"), "42");
    }
}
