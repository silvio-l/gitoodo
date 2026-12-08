//! Screenshots attached to feedback (#207): which images are taken, the limits, and the removal
//! of metadata before anything leaves the app.
//!
//! Only PNG and JPEG are taken. Both are rewritten at the container level: the pixels stay
//! byte for byte as they were (the preview shows exactly what is sent), while every block that
//! can carry metadata goes: EXIF, XMP, IPTC, text and time chunks, comments, maker data and
//! anything after the end of the image. Colour information (ICC profile, gamma, sRGB) stays, so
//! the screenshot keeps its colours. The relay strips again on its side.
//!
//! The file name never travels: the app names the attachments `screenshot-<n>.<ext>` itself, so
//! a name such as `Screenshot of Jane's invoice.png` or a path cannot leak.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

/// At most this many screenshots per message.
pub const MAX_ATTACHMENTS: usize = 4;
/// All screenshots of one message together, in bytes after the metadata is gone: 4 MB in
/// decimal units, as the dialog shows sizes.
pub const MAX_ATTACHMENT_BYTES: usize = 4_000_000;

/// Why an image was not taken; the dialog names it to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum InvalidAttachment {
    /// Neither PNG nor JPEG.
    #[error("only PNG and JPEG images can be attached")]
    Format,
    /// Damaged or cut off, so it could not be cleaned safely.
    #[error("the image could not be read")]
    Damaged,
    /// Larger than everything that may be attached together.
    #[error("the image is too large")]
    TooLarge,
    /// More than [`MAX_ATTACHMENTS`] images.
    #[error("too many images")]
    TooMany,
}

/// The image formats the app and the relay take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Png,
    Jpeg,
}

impl ImageKind {
    /// Recognises the format by its first bytes, never by a name or a claimed type.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(PNG_SIGNATURE) {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    fn from_mime(mime: &str) -> Option<Self> {
        match mime {
            "image/png" => Some(Self::Png),
            "image/jpeg" => Some(Self::Jpeg),
            _ => None,
        }
    }
}

/// One screenshot as it waits in the outbox and as the relay receives it: an app-made name, the
/// type, and the cleaned image in standard Base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    #[serde(rename = "type")]
    pub mime: String,
    pub data: String,
}

impl Attachment {
    /// Cleans an image and names it for position `index` (0-based) in the message.
    ///
    /// # Errors
    /// [`InvalidAttachment`] when the image is no PNG or JPEG, is damaged or alone exceeds the
    /// limit for all attachments.
    pub fn from_image(bytes: &[u8], index: usize) -> Result<Self, InvalidAttachment> {
        let (kind, clean) = strip_metadata(bytes)?;
        if clean.len() > MAX_ATTACHMENT_BYTES {
            return Err(InvalidAttachment::TooLarge);
        }
        Ok(Self {
            name: format!("screenshot-{}.{}", index + 1, kind.extension()),
            mime: kind.mime().to_owned(),
            data: STANDARD.encode(clean),
        })
    }

    /// Size of the image in bytes (the decoded Base64).
    #[must_use]
    pub fn size(&self) -> usize {
        STANDARD
            .decode(self.data.as_bytes())
            .map_or(usize::MAX, |b| b.len())
    }

    /// Cleans the image again and renames it for position `index`, so whatever the frontend
    /// handed over leaves the app without metadata and with a name of the app's own.
    ///
    /// # Errors
    /// [`InvalidAttachment`] when the data is no Base64 image the app takes, or its declared
    /// type does not match its content.
    pub fn cleaned(&self, index: usize) -> Result<Self, InvalidAttachment> {
        let bytes = STANDARD
            .decode(self.data.as_bytes())
            .map_err(|_| InvalidAttachment::Damaged)?;
        let declared = ImageKind::from_mime(&self.mime).ok_or(InvalidAttachment::Format)?;
        if ImageKind::sniff(&bytes) != Some(declared) {
            return Err(InvalidAttachment::Format);
        }
        Self::from_image(&bytes, index)
    }
}

/// Checks count and total size of a message's attachments and cleans every one of them.
///
/// # Errors
/// The first [`InvalidAttachment`] found.
pub fn clean_all(attachments: &[Attachment]) -> Result<Vec<Attachment>, InvalidAttachment> {
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(InvalidAttachment::TooMany);
    }
    let cleaned = attachments
        .iter()
        .enumerate()
        .map(|(index, a)| a.cleaned(index))
        .collect::<Result<Vec<_>, _>>()?;
    let total = cleaned
        .iter()
        .map(Attachment::size)
        .fold(0usize, usize::saturating_add);
    if total > MAX_ATTACHMENT_BYTES {
        return Err(InvalidAttachment::TooLarge);
    }
    Ok(cleaned)
}

/// Removes every metadata block from a PNG or JPEG; the image data stays untouched.
///
/// # Errors
/// [`InvalidAttachment::Format`] for other formats, [`InvalidAttachment::Damaged`] for a file
/// whose structure is broken.
pub fn strip_metadata(bytes: &[u8]) -> Result<(ImageKind, Vec<u8>), InvalidAttachment> {
    match ImageKind::sniff(bytes) {
        Some(ImageKind::Png) => strip_png(bytes).map(|b| (ImageKind::Png, b)),
        Some(ImageKind::Jpeg) => strip_jpeg(bytes).map(|b| (ImageKind::Jpeg, b)),
        None => Err(InvalidAttachment::Format),
    }
}

const PNG_SIGNATURE: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// PNG chunks that make up the picture and its colours; every other chunk (text, EXIF, time,
/// vendor chunks, animation) is dropped.
const PNG_KEEP: [&[u8; 4]; 11] = [
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT",
    b"pHYs",
];

fn strip_png(bytes: &[u8]) -> Result<Vec<u8>, InvalidAttachment> {
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(PNG_SIGNATURE);
    let mut pos = PNG_SIGNATURE.len();
    let mut first = true;
    let mut has_data = false;
    loop {
        let header = bytes.get(pos..pos + 8).ok_or(InvalidAttachment::Damaged)?;
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let kind: &[u8; 4] = header[4..8]
            .try_into()
            .map_err(|_| InvalidAttachment::Damaged)?;
        let end = pos
            .checked_add(12)
            .and_then(|p| p.checked_add(len))
            .ok_or(InvalidAttachment::Damaged)?;
        let chunk = bytes.get(pos..end).ok_or(InvalidAttachment::Damaged)?;
        if first && kind != b"IHDR" {
            return Err(InvalidAttachment::Damaged);
        }
        first = false;
        if PNG_KEEP.contains(&kind) {
            out.extend_from_slice(chunk);
        }
        has_data |= kind == b"IDAT";
        pos = end;
        if kind == b"IEND" {
            // Anything after the end of the image is dropped.
            return if has_data {
                Ok(out)
            } else {
                Err(InvalidAttachment::Damaged)
            };
        }
    }
}

/// JPEG marker segments kept: everything that is not an application segment or a comment, plus
/// the application segments needed to show the colours right (JFIF, ICC profile, Adobe).
fn keep_jpeg_segment(marker: u8, payload: &[u8]) -> bool {
    match marker {
        0xE0 => payload.starts_with(b"JFIF\0"),
        0xE2 => payload.starts_with(b"ICC_PROFILE\0"),
        0xEE => payload.starts_with(b"Adobe"),
        0xE1 | 0xE3..=0xED | 0xEF | 0xFE => false,
        _ => true,
    }
}

fn strip_jpeg(bytes: &[u8]) -> Result<Vec<u8>, InvalidAttachment> {
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&[0xFF, 0xD8]);
    let mut pos = 2;
    let mut has_scan = false;
    loop {
        // Fill bytes (0xFF) may precede a marker.
        if bytes.get(pos) != Some(&0xFF) {
            return Err(InvalidAttachment::Damaged);
        }
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let marker = *bytes.get(pos).ok_or(InvalidAttachment::Damaged)?;
        pos += 1;
        match marker {
            0xD9 => {
                // End of image: trailing data (thumbnails, maker data) is dropped.
                out.extend_from_slice(&[0xFF, 0xD9]);
                return if has_scan {
                    Ok(out)
                } else {
                    Err(InvalidAttachment::Damaged)
                };
            }
            0x00 | 0xD8 => return Err(InvalidAttachment::Damaged),
            0x01 | 0xD0..=0xD7 => out.extend_from_slice(&[0xFF, marker]),
            _ => {
                let len_bytes = bytes.get(pos..pos + 2).ok_or(InvalidAttachment::Damaged)?;
                let len = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
                if len < 2 {
                    return Err(InvalidAttachment::Damaged);
                }
                let segment = bytes
                    .get(pos..pos + len)
                    .ok_or(InvalidAttachment::Damaged)?;
                if keep_jpeg_segment(marker, &segment[2..]) {
                    out.extend_from_slice(&[0xFF, marker]);
                    out.extend_from_slice(segment);
                }
                pos += len;
                if marker == 0xDA {
                    // Entropy-coded scan data runs to the next marker that is neither a stuffed
                    // 0xFF00 nor a restart marker.
                    has_scan = true;
                    let start = pos;
                    loop {
                        let byte = *bytes.get(pos).ok_or(InvalidAttachment::Damaged)?;
                        if byte == 0xFF {
                            let next = *bytes.get(pos + 1).ok_or(InvalidAttachment::Damaged)?;
                            if next != 0x00 && !(0xD0..=0xD7).contains(&next) {
                                break;
                            }
                            pos += 2;
                        } else {
                            pos += 1;
                        }
                    }
                    out.extend_from_slice(&bytes[start..pos]);
                }
            }
        }
    }
}
