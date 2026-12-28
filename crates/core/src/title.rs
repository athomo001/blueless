//! Un nombre para lo que se encontró sin nombre, sacado de dentro del archivo:
//! el título del documento o de la canción, o la fecha de la foto.

use crate::session::member;

const LONGEST: usize = 80;

pub fn title(ext: &str, data: &[u8]) -> Option<String> {
    let found = match ext {
        "docx" | "xlsx" | "pptx" => dublin_core(&member(data, "docProps/core.xml")?),
        "odt" | "ods" | "odp" => dublin_core(&member(data, "meta.xml")?),
        "pdf" => dublin_core(data).or_else(|| pdf_info(data)),
        "jpg" => taken(&data[..data.len().min(1 << 16)]),
        "mp3" => id3(data),
        _ => None,
    }?;
    let found = found.strip_prefix("Microsoft Word - ").unwrap_or(&found);
    let clean: String = found
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(LONGEST)
        .collect();
    // Restos ilegibles o un título vacío no sirven de nombre.
    let readable = clean.chars().filter(|c| c.is_alphanumeric()).count() >= 2;
    (readable && !clean.contains('\u{FFFD}')).then_some(clean)
}

fn find(d: &[u8], what: &[u8]) -> Option<usize> {
    d.windows(what.len()).position(|w| w == what)
}

/// `<dc:title>`, el de Office, OpenDocument y los metadatos XMP de un PDF.
fn dublin_core(xml: &[u8]) -> Option<String> {
    let from = find(xml, b"<dc:title")?;
    let rest = &xml[from..xml.len().min(from + 1024)];
    let inside = &rest[..find(rest, b"</dc:title>")?];
    // En XMP el texto va envuelto en más etiquetas.
    let text = String::from_utf8_lossy(inside)
        .split('<')
        .filter_map(|piece| piece.split_once('>').map(|(_, t)| t.trim()))
        .collect::<String>();
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    (!text.is_empty()).then_some(text)
}

/// `/Title` del diccionario de datos del PDF. Los marcadores también llevan
/// `/Title`: solo vale el que tiene al lado el programa que lo creó.
fn pdf_info(d: &[u8]) -> Option<String> {
    let mut from = 0;
    while let Some(at) = find(&d[from..], b"/Title").map(|i| from + i) {
        from = at + 6;
        let near = &d[at.saturating_sub(400)..d.len().min(at + 600)];
        if find(near, b"/Producer").is_none() && find(near, b"/Creator").is_none() {
            continue;
        }
        let rest = d[from..d.len().min(from + 600)].trim_ascii_start();
        let bytes = match rest.first() {
            Some(b'(') => literal(&rest[1..]),
            Some(b'<') => hexadecimal(&rest[1..]),
            _ => continue,
        };
        if let Some(bytes) = bytes {
            return Some(match bytes.strip_prefix(b"\xFE\xFF") {
                Some(wide) => utf16(wide, true),
                None => bytes.iter().map(|&b| char::from(b)).collect(),
            });
        }
    }
    None
}

/// Cadena entre paréntesis, con sus escapes.
fn literal(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut depth, mut i) = (0, 0);
    while let Some(&b) = d.get(i) {
        i += 1;
        match b {
            b'\\' => {
                let next = *d.get(i)?;
                i += 1;
                match next {
                    b'0'..=b'7' => {
                        let mut value = u32::from(next - b'0');
                        for _ in 0..2 {
                            let Some(&digit @ b'0'..=b'7') = d.get(i) else {
                                break;
                            };
                            value = value * 8 + u32::from(digit - b'0');
                            i += 1;
                        }
                        out.push(value as u8);
                    }
                    b'n' | b'r' | b't' => out.push(b' '),
                    other => out.push(other),
                }
                continue;
            }
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(out),
            b')' => depth -= 1,
            _ => {}
        }
        out.push(b);
    }
    None
}

fn hexadecimal(d: &[u8]) -> Option<Vec<u8>> {
    let text = &d[..d.iter().position(|&b| b == b'>')?];
    text.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

fn utf16(d: &[u8], big: bool) -> String {
    let units = d.as_chunks::<2>().0.iter().map(|&pair| {
        if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .take_while(|&c| c != '\0')
        .collect()
}

/// La fecha de la cámara (`2023:05:12 14:30:22`), válida como nombre.
fn taken(d: &[u8]) -> Option<String> {
    let shape = b"0000:00:00 00:00:00";
    let found = d.windows(shape.len()).find(|w| {
        w.iter().zip(shape).all(|(&c, &s)| match s {
            b'0' => c.is_ascii_digit(),
            _ => c == s,
        }) && (w.starts_with(b"19") || w.starts_with(b"20"))
    })?;
    let text = std::str::from_utf8(found).ok()?;
    let (date, time) = text.split_once(' ')?;
    Some(format!(
        "{} {}",
        date.replace(':', "-"),
        time.replace(':', ".")
    ))
}

/// El marco `TIT2` de la etiqueta ID3 de una canción.
fn id3(d: &[u8]) -> Option<String> {
    let head = &d[..d.len().min(1 << 16)];
    if !head.starts_with(b"ID3") {
        return None;
    }
    let at = find(head, b"TIT2")?;
    let len = u32::from_be_bytes(head.get(at + 4..at + 8)?.try_into().ok()?) as usize;
    let body = head.get(at + 10..(at + 10).checked_add(len)?)?;
    let (&encoding, text) = body.split_first()?;
    Some(match encoding {
        1 => match text {
            [0xFF, 0xFE, rest @ ..] => utf16(rest, false),
            [0xFE, 0xFF, rest @ ..] => utf16(rest, true),
            _ => return None,
        },
        2 => utf16(text, true),
        3 => String::from_utf8_lossy(text).trim_end_matches('\0').into(),
        _ => text
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_inside_the_file() {
        let pdf = b"<< /Title (Informe \\(final\\) 2024) /Producer (x) >>";
        assert_eq!(title("pdf", pdf).unwrap(), "Informe (final) 2024");
        let wide = b"<< /Creator (x) /Title <FEFF00410062> >>";
        assert_eq!(title("pdf", wide).unwrap(), "Ab");
        // Un marcador no es el título del documento.
        assert_eq!(title("pdf", b"<< /Title (Cap 1) /Parent 2 0 R >>"), None);
        let xmp =
            b"<dc:title><rdf:Alt><rdf:li x=\"y\">Plan &amp; obra</rdf:li></rdf:Alt></dc:title>";
        assert_eq!(title("pdf", xmp).unwrap(), "Plan & obra");
        assert_eq!(
            title("jpg", b"\xFF\xD8..2023:05:12 14:30:22\0").unwrap(),
            "2023-05-12 14.30.22"
        );
        let mp3 = b"ID3\x03\0\0\0\0\0\x20TIT2\0\0\0\x05\0\0\0Hola";
        assert_eq!(title("mp3", mp3).unwrap(), "Hola");
        // Datos cortados o hostiles: sin nombre, sin caerse.
        for data in [
            &b"/Title (sin cerrar /Producer"[..],
            b"ID3 TIT2\xFF\xFF\xFF\xFF",
            b"",
        ] {
            for ext in ["pdf", "mp3", "jpg", "docx"] {
                let _ = title(ext, data);
            }
        }
    }
}
