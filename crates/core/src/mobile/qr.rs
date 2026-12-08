//! The pairing QR code as an SVG image for the settings (`data:` URL in the web view).

use qrcodegen::{QrCode, QrCodeEcc};

/// Quiet zone around the code, in modules (the standard asks for four).
const BORDER: i32 = 4;

/// `text` as an SVG QR code (black on white, so every camera reads it in a dark theme too);
/// `None` when the text is too long for a QR code.
#[must_use]
pub fn svg(text: &str) -> Option<String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = code.size();
    let full = size + 2 * BORDER;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if code.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + BORDER, y + BORDER));
            }
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {full} {full}\" \
         shape-rendering=\"crispEdges\"><rect width=\"100%\" height=\"100%\" fill=\"#fff\"/>\
         <path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_a_pairing_url() {
        let url = format!("http://192.168.178.20:47823/#pair={}", "A".repeat(160));
        let svg = svg(&url).unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("fill=\"#000\""));
    }

    #[test]
    fn refuses_text_beyond_the_capacity() {
        assert!(svg(&"x".repeat(5000)).is_none());
    }
}
