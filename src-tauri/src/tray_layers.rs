//! Layers of the macOS attention tray icon (`scripts/brand.py --tray`), drawn by
//! `tray_macos` for the menu bar's appearance. Kept apart from the AppKit code so the contrast of
//! the "new" marker is checked on every platform (#1383).

/// Glyph without check in black, for a light menu bar.
pub const BODY_LIGHT: &[u8] = include_bytes!("../icons/tray/tray-attention-body-light@2x.png");
/// Glyph without check in white, for a dark menu bar.
#[cfg_attr(
    not(target_os = "macos"),
    expect(dead_code, reason = "only the macOS menu bar draws it")
)]
pub const BODY_DARK: &[u8] = include_bytes!("../icons/tray/tray-attention-body-dark@2x.png");
/// Red check with a 1 pt black outline, for a light menu bar.
pub const CHECK_LIGHT: &[u8] = include_bytes!("../icons/tray/tray-attention-check-light@2x.png");
/// Red check with a 1 pt white outline, for a dark menu bar.
pub const CHECK_DARK: &[u8] = include_bytes!("../icons/tray/tray-attention-check-dark@2x.png");

#[cfg(test)]
mod tests {
    use super::*;

    struct Layer {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    }

    impl Layer {
        fn decode(png_bytes: &[u8]) -> Self {
            let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
            decoder.set_transformations(png::Transformations::EXPAND);
            let mut reader = decoder.read_info().unwrap();
            let mut buf = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut buf).unwrap();
            assert_eq!(
                (info.color_type, info.bit_depth),
                (png::ColorType::Rgba, png::BitDepth::Eight)
            );
            buf.truncate(info.buffer_size());
            Self {
                width: info.width as usize,
                height: info.height as usize,
                rgba: buf,
            }
        }

        fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
            let i = (y * self.width + x) * 4;
            [
                self.rgba[i],
                self.rgba[i + 1],
                self.rgba[i + 2],
                self.rgba[i + 3],
            ]
        }

        /// The outermost fully opaque pixels: those next to a pixel that is reachable from the
        /// image border without crossing an opaque one. This is the edge the eye sees against the
        /// menu bar; the knocked-out check inside is not part of it.
        fn outer_edge(&self) -> Vec<[u8; 4]> {
            let (w, h) = (self.width, self.height);
            let mut outside = vec![false; w * h];
            let mut todo: Vec<(usize, usize)> = (0..w)
                .flat_map(|x| [(x, 0), (x, h - 1)])
                .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]))
                .collect();
            while let Some((x, y)) = todo.pop() {
                if outside[y * w + x] || self.pixel(x, y)[3] == 255 {
                    continue;
                }
                outside[y * w + x] = true;
                todo.extend(neighbours(x, y, w, h));
            }
            let mut edge = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let px = self.pixel(x, y);
                    if px[3] == 255 && neighbours(x, y, w, h).any(|(nx, ny)| outside[ny * w + nx]) {
                        edge.push(px);
                    }
                }
            }
            edge
        }
    }

    fn neighbours(x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
        [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().filter_map(
            move |(dx, dy): (isize, isize)| {
                let nx = x.checked_add_signed(dx)?;
                let ny = y.checked_add_signed(dy)?;
                (nx < w && ny < h).then_some((nx, ny))
            },
        )
    }

    fn luminance([r, g, b, _]: [u8; 4]) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: [u8; 4], b: [u8; 4]) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// WCAG 1.4.11: the edge of the red "new" marker keeps 3:1 against light, dark and
    /// wallpaper-tinted menu bars (#1383; red alone had 1.24:1 against the tinted bar).
    #[test]
    fn attention_marker_edge_contrasts_with_every_menu_bar() {
        const TINTED: [u8; 4] = [0x57, 0x71, 0x96, 255];
        const LIGHT: [u8; 4] = [0xf6, 0xf6, 0xf6, 255];
        const DARK: [u8; 4] = [0x1e, 0x1e, 0x1e, 255];
        let body = Layer::decode(BODY_LIGHT);
        for (name, check, bars) in [
            ("light", CHECK_LIGHT, [LIGHT, TINTED]),
            ("dark", CHECK_DARK, [DARK, TINTED]),
        ] {
            let check = Layer::decode(check);
            assert_eq!(
                (check.width, check.height),
                (body.width, body.height),
                "{name}: layers share the template frame"
            );
            let edge = check.outer_edge();
            assert!(!edge.is_empty(), "{name}: marker has an opaque edge");
            for bar in bars {
                for px in &edge {
                    let ratio = contrast(*px, bar);
                    assert!(
                        ratio >= 3.0,
                        "{name} check edge {px:?} has {ratio:.2}:1 against bar {bar:?}"
                    );
                }
            }
        }
    }
}
