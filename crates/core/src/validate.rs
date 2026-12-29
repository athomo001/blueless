//! Comprueba que el contenido recuperado es un solo archivo y del tipo que dice:
//! los trozos de dos archivos pegados rompen sus sumas de control o su estructura.

use crate::tr;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Las sumas de control del propio formato cuadran.
    Verified,
    /// La estructura cuadra, pero el formato no tiene sumas: no prueba que esté intacto.
    Consistent,
    /// Mezclado, cortado o de otro tipo.
    Broken(&'static str),
    /// Formato que todavía no se sabe comprobar.
    Unknown,
}
use Verdict::{Broken, Consistent, Unknown, Verified};

fn not_this_type() -> Verdict {
    Broken(tr!(
        "el contenido no es de este tipo",
        "the content is not of this type"
    ))
}

/// ¿El principio corresponde a la extensión? `None` si no se conoce la firma.
pub fn signature(name: &str, head: &[u8]) -> Option<bool> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let starts = |s: &[u8]| head.starts_with(s);
    Some(match ext.as_str() {
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "jar" | "apk" | "epub" => {
            starts(b"PK\x03\x04") || starts(b"PK\x05\x06")
        }
        // Un Office con contraseña es un contenedor OLE, igual que los antiguos.
        "doc" | "xls" | "ppt" | "msg" => starts(b"\xD0\xCF\x11\xE0"),
        "png" => starts(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => starts(b"\xFF\xD8\xFF"),
        "gif" => starts(b"GIF8"),
        "pdf" => starts(b"%PDF"),
        "mp3" => starts(b"ID3") || (head.len() > 1 && head[0] == 0xFF && head[1] >= 0xE0),
        "bmp" => starts(b"BM"),
        "ogg" | "opus" => starts(b"OggS"),
        "tif" | "tiff" | "cr2" | "nef" => starts(b"II*\0") || starts(b"MM\0*"),
        "wmv" | "wma" => starts(&ASF),
        "mkv" | "webm" => starts(b"\x1A\x45\xDF\xA3"),
        "7z" => starts(b"7z\xBC\xAF\x27\x1C"),
        "sqlite" => starts(b"SQLite format 3\0"),
        "mp4" | "m4a" | "mov" | "heic" | "3gp" | "cr3" => head.get(4..8).is_some_and(|t| {
            [b"ftyp", b"moov", b"mdat", b"wide", b"free"]
                .iter()
                .any(|k| t == *k)
        }),
        "wav" | "avi" => starts(b"RIFF"),
        "flac" => starts(b"fLaC"),
        _ => return None,
    })
}

// shortcut: recibe el archivo entero; validador incremental cuando se reensamblen fragmentos.
pub fn check(name: &str, data: &[u8]) -> Verdict {
    let ext = name
        .rsplit_once('.')
        .map_or(String::new(), |e| e.1.to_ascii_lowercase());
    match signature(name, data) {
        // Office protegido con contraseña: no se puede mirar dentro.
        Some(false) if data.starts_with(b"\xD0\xCF\x11\xE0") && ext.ends_with('x') => {
            return Unknown;
        }
        Some(false) => return not_this_type(),
        _ => {}
    }
    match ext.as_str() {
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "jar" | "apk" | "epub" => {
            zip(data).unwrap_or(Broken(tr!(
                "ZIP/Office dañado o cortado",
                "damaged or truncated ZIP/Office file"
            )))
        }
        "png" => png(data).unwrap_or(Broken(tr!("PNG cortado", "truncated PNG"))),
        "jpg" | "jpeg" => jpeg(data),
        "mp3" => mp3(data),
        "pdf" => pdf(data),
        "mp4" | "m4a" | "mov" | "heic" | "3gp" | "cr3" => boxes(data),
        "gif" => length("gif", data).map_or(Broken(tr!("GIF cortado", "truncated GIF")), |n| {
            trailing(&data[n..], Consistent)
        }),
        "ogg" | "opus" => ogg(data),
        "wav" | "avi" => riff(data),
        _ => Unknown,
    }
}

fn le16(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?).into())
}
fn le32(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}
fn be32(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// `None` si la estructura no se puede seguir.
fn zip(d: &[u8]) -> Option<Verdict> {
    // El fin de directorio debe cerrar el archivo exactamente.
    let low = d.len().saturating_sub(22 + 0xFFFF);
    let end = (low..=d.len().checked_sub(22)?).rev().find(|&i| {
        d[i..].starts_with(b"PK\x05\x06") && le16(d, i + 20) == Some(d.len() - i - 22)
    })?;
    let (count, size, mut at) = (le16(d, end + 10)?, le32(d, end + 12)?, le32(d, end + 16)?);
    if count == 0xFFFF || at == 0xFFFF_FFFF {
        return Some(Unknown); // shortcut: ZIP64 sin comprobar
    }
    if at.checked_add(size)? != end {
        return None;
    }
    let mut all = true;
    let mut budget: usize = 1 << 30; // contra bombas de compresión
    for _ in 0..count {
        if !d.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (flags, method) = (le16(d, at + 8)?, le16(d, at + 10)?);
        let (crc, packed, unpacked) = (le32(d, at + 16)?, le32(d, at + 20)?, le32(d, at + 24)?);
        let local = le32(d, at + 42)?;
        if !d.get(local..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let start = local + 30 + le16(d, local + 26)? + le16(d, local + 28)?;
        let body = d.get(start..start.checked_add(packed)?)?;
        let plain = match method {
            _ if flags & 1 != 0 || unpacked > budget => None,
            0 => Some(body.into()),
            8 => Some(std::borrow::Cow::Owned(
                decompress_to_vec_with_limit(body, unpacked).ok()?,
            )),
            _ => None,
        };
        match plain {
            Some(p) if p.len() == unpacked && crc32fast::hash(&p) as usize == crc => {
                budget -= unpacked;
            }
            Some(_) => {
                return Some(Broken(tr!(
                    "la suma de control no cuadra: contenido mezclado",
                    "checksum mismatch: mixed content"
                )));
            }
            None => all = false,
        }
        at += 46 + le16(d, at + 28)? + le16(d, at + 30)? + le16(d, at + 32)?;
    }
    Some(if all { Verified } else { Consistent })
}

fn png(d: &[u8]) -> Option<Verdict> {
    let mut at = 8;
    loop {
        let len = be32(d, at)?;
        let body = d.get(at + 4..at.checked_add(8)?.checked_add(len)?)?;
        if crc32fast::hash(body) as usize != be32(d, at + 8 + len)? {
            return Some(Broken(tr!(
                "la suma de control no cuadra: contenido mezclado",
                "checksum mismatch: mixed content"
            )));
        }
        at += 12 + len;
        if body.starts_with(b"IEND") {
            return Some(trailing(&d[at..], Verified));
        }
    }
}

/// Algo detrás del final natural: relleno vale; otro archivo, no.
fn trailing(rest: &[u8], good: Verdict) -> Verdict {
    let another = [
        &b"PK\x03\x04"[..],
        b"ID3",
        b"%PDF",
        b"\x89PNG",
        b"\xD0\xCF\x11\xE0",
    ]
    .iter()
    .any(|s| rest.starts_with(s));
    if another {
        Broken(tr!(
            "trae otro archivo pegado detrás",
            "another file is stuck at the end"
        ))
    } else {
        good
    }
}

fn jpeg(d: &[u8]) -> Verdict {
    let bad: Verdict = Broken(tr!(
        "la imagen se rompe a mitad: otro contenido metido",
        "the image breaks halfway: other content got in"
    ));
    let mut at = 2;
    let mut scanning = false;
    // Los marcadores de reinicio van numerados de 0 a 7: un salto delata un hueco.
    let mut restart = 0xD0;
    while at + 1 < d.len() {
        if scanning && d[at] != 0xFF {
            at += 1;
            continue;
        }
        if d[at] != 0xFF {
            return bad;
        }
        match d[at + 1] {
            0xFF => at += 1,
            0x00 if scanning => at += 2,
            m @ 0xD0..=0xD7 if scanning => {
                if m != restart {
                    return bad;
                }
                restart = 0xD0 + (m - 0xD0 + 1) % 8;
                at += 2;
            }
            0xD9 => return trailing(&d[at + 2..], Consistent),
            m @ (0xC0..=0xCF | 0xDA..=0xEF | 0xFE) => {
                let Some(len) = d.get(at + 2..at + 4) else {
                    break;
                };
                let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
                if len < 2 {
                    return bad;
                }
                at += 2 + len;
                scanning = m == 0xDA;
                restart = 0xD0;
            }
            _ => return bad,
        }
    }
    Broken(tr!(
        "imagen cortada: no tiene final",
        "truncated image: it has no end"
    ))
}

/// Largo de una trama MPEG audio y los bits que no cambian dentro de una canción.
pub(crate) fn frame(d: &[u8], at: usize) -> Option<(usize, u32)> {
    let h = be32(d, at)? as u32;
    let (version, layer) = (h >> 19 & 3, h >> 17 & 3);
    let (rate, sample) = (h >> 12 & 15, h >> 10 & 3);
    if h >> 21 != 0x7FF || version == 1 || layer != 1 || rate == 0 || rate == 15 || sample == 3 {
        return None;
    }
    let mpeg1 = version == 3;
    let kbps: [usize; 15] = if mpeg1 {
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ]
    } else {
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
    };
    let hz = [44100, 48000, 32000][sample as usize] >> [2, 0, 1, 0][version as usize];
    let slot = if mpeg1 { 144_000 } else { 72_000 };
    let len = slot * kbps[rate as usize] / hz + (h >> 9 & 1) as usize;
    Some((len, h & 0xFFFE_0C00))
}

/// ¿Este trozo es audio MP3? Tres tramas encadenadas no salen por casualidad.
pub(crate) fn audio(d: &[u8]) -> bool {
    (0..d.len().min(1500)).any(|i| {
        frame(d, i).is_some_and(|(n, kind)| {
            frame(d, i + n).is_some_and(|(m, k)| {
                k == kind && (i + n + m + 4 > d.len() || frame(d, i + n + m).is_some())
            })
        })
    })
}

/// Identificador con el que empiezan WMV y WMA.
pub(crate) const ASF: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];

/// Los bloques de GIF van precedidos de su largo y acaban en uno vacío.
fn gif_blocks(d: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let n = usize::from(*d.get(at)?);
        at += 1 + n;
        if n == 0 {
            return Some(at);
        }
    }
}

fn gif(d: &[u8]) -> Option<usize> {
    let palette = |flags: u8| match flags & 0x80 {
        0 => 0,
        _ => 3usize << ((flags & 7) + 1),
    };
    let mut at = 13 + palette(*d.get(10)?);
    loop {
        match *d.get(at)? {
            0x3B => return Some(at + 1),
            0x21 => at = gif_blocks(d, at + 2)?,
            // Imagen: descriptor, paleta propia, tamaño de código y datos.
            0x2C => at = gif_blocks(d, at + 11 + palette(*d.get(at + 9)?))?,
            _ => return None,
        }
    }
}

/// Largo de la página Ogg que empieza en `at`.
fn ogg_page(d: &[u8], at: usize) -> Option<usize> {
    if d.get(at..at + 5)? != b"OggS\0" {
        return None;
    }
    let segments = usize::from(*d.get(at + 26)?);
    let table = d.get(at + 27..at + 27 + segments)?;
    let len = 27 + segments + table.iter().map(|&b| usize::from(b)).sum::<usize>();
    d.get(at..at + len).map(|_| len)
}

/// CRC de Ogg, calculado con su propio campo a cero.
pub(crate) fn ogg_crc(page: &[u8]) -> u32 {
    page.iter().enumerate().fold(0u32, |mut c, (i, &b)| {
        let b = if (22..26).contains(&i) { 0 } else { b };
        c ^= u32::from(b) << 24;
        for _ in 0..8 {
            c = (c << 1) ^ if c & 0x8000_0000 != 0 { 0x04C1_1DB7 } else { 0 };
        }
        c
    })
}

fn ogg(d: &[u8]) -> Verdict {
    let mut at = 0;
    while let Some(n) = ogg_page(d, at) {
        let page = &d[at..at + n];
        if le32(page, 22) != Some(ogg_crc(page) as usize) {
            return Broken(tr!(
                "la suma de control no cuadra: contenido mezclado",
                "checksum mismatch: mixed content"
            ));
        }
        at += n;
    }
    match at {
        0 => not_this_type(),
        _ => trailing(&d[at..], Verified),
    }
}

/// TIFF y los RAW que lo usan (CR2, NEF): hasta donde llega lo que sus tablas señalan.
fn tiff(d: &[u8]) -> Option<usize> {
    let little = d.starts_with(b"II");
    let short = |at: usize| {
        let b: [u8; 2] = d.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(usize::from(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }))
    };
    let long = |at: usize| if little { le32(d, at) } else { be32(d, at) };
    let mut tables = vec![long(4)?];
    let mut end = 8;
    let mut next = 0;
    // Tope de tablas: una que se apunte a sí misma no puede dar vueltas sin fin.
    while next < tables.len() && next < 64 {
        let ifd = tables[next];
        next += 1;
        let count = short(ifd)?;
        if count == 0 || count > 512 {
            return None;
        }
        end = end.max(ifd.checked_add(6 + 12 * count)?);
        let (mut offsets, mut sizes) = (Vec::new(), Vec::new());
        for entry in (0..count).map(|i| ifd + 2 + 12 * i) {
            let (tag, kind, n) = (short(entry)?, short(entry + 2)?, long(entry + 4)?);
            let width = *[0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8, 4].get(kind)?;
            let total = n.checked_mul(width)?;
            let at = if total <= 4 {
                entry + 8
            } else {
                let at = long(entry + 8)?;
                end = end.max(at.checked_add(total)?);
                at
            };
            if !matches!(tag, 273 | 279 | 324 | 325 | 330 | 513 | 514 | 34665 | 34853) {
                continue;
            }
            let values = (0..n.min(1 << 16))
                .map(|i| match width {
                    2 => short(at + 2 * i),
                    _ => long(at + 4 * i),
                })
                .collect::<Option<Vec<_>>>()?;
            match tag {
                273 | 324 | 513 => offsets.extend(values),
                279 | 325 | 514 => sizes.extend(values),
                _ => tables.extend(values),
            }
        }
        for (at, size) in offsets.into_iter().zip(sizes) {
            end = end.max(at.checked_add(size)?);
        }
        let following = long(ifd + 2 + 12 * count)?;
        if following != 0 {
            tables.push(following);
        }
    }
    Some(end)
}

/// Largo del archivo que empieza en `d`, según su propia estructura. `None` si
/// todavía no se ve el final (o no lo tiene).
pub(crate) fn length(ext: &str, d: &[u8]) -> Option<usize> {
    let end = match ext {
        "png" => {
            let mut at = 8;
            loop {
                let len = be32(d, at)?;
                let kind = d.get(at + 4..at + 8)?;
                at = at.checked_add(12)?.checked_add(len)?;
                if kind == b"IEND" {
                    break at;
                }
            }
        }
        "jpg" => {
            let mut at = 2;
            let mut scanning = false;
            loop {
                let (a, b) = (*d.get(at)?, *d.get(at + 1)?);
                match b {
                    _ if a != 0xFF => {
                        if !scanning {
                            return None;
                        }
                        at += 1;
                    }
                    0xFF => at += 1,
                    0x00 | 0xD0..=0xD7 => at += 2,
                    0xD9 => break at + 2,
                    _ => {
                        let len = d.get(at + 2..at + 4)?;
                        at += 2 + usize::from(u16::from_be_bytes([len[0], len[1]])).max(2);
                        scanning = b == 0xDA;
                    }
                }
            }
        }
        "zip" => d.windows(22).enumerate().find_map(|(i, w)| {
            let closes = w.starts_with(b"PK\x05\x06")
                && le32(d, i + 12)?.checked_add(le32(d, i + 16)?)? == i;
            closes.then(|| i + 22 + le16(d, i + 20).unwrap_or(0))
        })?,
        "pdf" => {
            // Puede tener varias revisiones: la última antes de que empiece otro PDF.
            let limit = d[4..]
                .windows(5)
                .position(|w| w == b"%PDF-")
                .map_or(d.len(), |i| i + 4);
            let i = d[..limit].windows(5).rposition(|w| w == b"%%EOF")?;
            let mut end = i + 5;
            while d.get(end).is_some_and(|&b| b == b'\r' || b == b'\n') {
                end += 1;
            }
            end
        }
        "mp4" => {
            let mut at = 0usize;
            let known: [&[u8]; 10] = [
                b"ftyp", b"moov", b"mdat", b"free", b"wide", b"skip", b"uuid", b"meta", b"moof",
                b"mfra",
            ];
            while let (Some(size), Some(kind)) = (be32(d, at), d.get(at + 4..at + 8)) {
                if !known.contains(&kind) {
                    break;
                }
                let size = match size {
                    1 => u64::from_be_bytes(d.get(at + 8..at + 16)?.try_into().ok()?) as usize,
                    n => n,
                };
                if size < 8 {
                    break;
                }
                at = at.checked_add(size)?;
            }
            at
        }
        "riff" => le32(d, 4)?.checked_add(8)?,
        "gif" => gif(d)?,
        "tif" => tiff(d)?,
        "ogg" => {
            let mut at = 0;
            loop {
                let n = ogg_page(d, at)?;
                let last = d[at + 5] & 4 != 0;
                at += n;
                if last {
                    break at;
                }
            }
        }
        "mp3" => {
            let size = d
                .get(6..10)?
                .iter()
                .fold(0, |n, &b| n << 7 | usize::from(b & 0x7F));
            let mut at = 10 + size;
            let first = (at..d.len().min(at + 8192)).find(|&i| frame(d, i).is_some())?;
            at = first;
            let kind = frame(d, at)?.1;
            while let Some((n, k)) = frame(d, at) {
                if k != kind {
                    break;
                }
                at += n;
            }
            // Sin sitio para otra cabecera, todavía no se sabe si sigue.
            (at + 4 <= d.len()).then_some(at)?
        }
        _ => return None,
    };
    (end > 0 && end <= d.len()).then_some(end)
}

/// Solo capa III: es lo que usan los `.mp3`.
fn mp3(d: &[u8]) -> Verdict {
    let mut at = 0;
    if d.starts_with(b"ID3") && d.len() > 10 {
        let size = d[6..10]
            .iter()
            .fold(0, |n, &b| n << 7 | usize::from(b & 0x7F));
        at = 10 + size + if d[5] & 0x10 != 0 { 10 } else { 0 };
    }
    // Algunos programas dejan relleno entre la etiqueta y el audio.
    let first = (at..d.len().min(at + 8192)).find(|&i| {
        frame(d, i).is_some_and(|(n, kind)| frame(d, i + n).is_some_and(|f| f.1 == kind))
    });
    let Some(first) = first else {
        return Broken(tr!(
            "no hay audio donde debería",
            "there is no audio where it should be"
        ));
    };
    let (len, kind) = frame(d, first).expect("trama ya leída");
    // Cabecera Xing/Info: cuántos bytes de audio debe haber.
    let head = &d[first..d.len().min(first + len)];
    let declared = head
        .windows(4)
        .position(|w| w == b"Xing" || w == b"Info")
        .and_then(|i| {
            let flags = be32(head, i + 4)?;
            let skip = if flags & 1 != 0 { 4 } else { 0 };
            (flags & 2 != 0).then(|| be32(head, i + 8 + skip))?
        });
    at = first;
    while let Some((n, k)) = frame(d, at) {
        if k != kind {
            return Broken(tr!(
                "cambia de grabación a mitad",
                "switches to another recording halfway"
            ));
        }
        at += n;
    }
    let audio = at.min(d.len()) - first;
    if declared.is_some_and(|n| n.abs_diff(audio) > n / 50 + 4096) {
        return Broken(tr!(
            "la duración no cuadra con la que declara",
            "the length does not match the declared one"
        ));
    }
    let rest = d.get(at..).unwrap_or_default();
    // Lo que puede ir detrás: etiquetas, relleno o una trama cortada.
    let tagged =
        rest.starts_with(b"TAG") || rest.starts_with(b"APETAGEX") || rest.starts_with(b"LYRICS");
    if tagged || rest.len() < len.max(512) || rest.iter().all(|&b| b == 0) {
        Consistent
    } else {
        Broken(tr!(
            "el audio se corta y sigue otra cosa",
            "the audio breaks off and something else follows"
        ))
    }
}

fn pdf(d: &[u8]) -> Verdict {
    let tail = &d[d.len().saturating_sub(2048)..];
    let Some(end) = tail.windows(5).rposition(|w| w == b"%%EOF") else {
        return Broken(tr!("PDF sin final", "PDF with no end"));
    };
    let start = tail[..end]
        .windows(9)
        .rposition(|w| w == b"startxref")
        .and_then(|i| std::str::from_utf8(&tail[i + 9..end]).ok())
        .and_then(|s| s.trim().parse::<usize>().ok());
    // El índice apunta a `xref` o a un objeto "N 0 obj".
    let found = start
        .and_then(|at| d.get(at..))
        .is_some_and(|x| x.starts_with(b"xref") || x.first().is_some_and(u8::is_ascii_digit));
    if found {
        trailing(&tail[end + 5..], Consistent)
    } else {
        Broken(tr!(
            "el índice del PDF no cuadra: contenido mezclado",
            "the PDF index does not match: mixed content"
        ))
    }
}

fn boxes(d: &[u8]) -> Verdict {
    let mut at = 0usize;
    while at < d.len() {
        let Some(size) = be32(d, at) else { break };
        let size = match size {
            0 => d.len() - at,
            1 => d.get(at + 8..at + 16).map_or(0, |b| {
                u64::from_be_bytes(b.try_into().expect("8 bytes")) as usize
            }),
            n => n,
        };
        let named = d
            .get(at + 4..at + 8)
            .is_some_and(|t| t.iter().all(|c| c.is_ascii_graphic() || *c == b' '));
        if size < 8 || !named || size > d.len() - at {
            break;
        }
        at += size;
    }
    if at == d.len() {
        Consistent
    } else {
        Broken(tr!(
            "el vídeo o audio está cortado o mezclado",
            "the video or audio is truncated or mixed"
        ))
    }
}

fn riff(d: &[u8]) -> Verdict {
    match le32(d, 4) {
        Some(n) if (n + 8).abs_diff(d.len()) <= 1 => Consistent,
        // AVI de más de 1 GiB encadena varios bloques RIFF.
        Some(n) if d.get(n + 8..).is_some_and(|r| r.starts_with(b"RIFF")) => Consistent,
        _ => Broken(tr!(
            "el tamaño no coincide con el que declara",
            "the size does not match the declared one"
        )),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn zip_of(body: &[u8]) -> Vec<u8> {
        let mut z = b"PK\x03\x04".to_vec();
        z.extend([0; 22]);
        z.extend([1, 0, 0, 0, b'a']);
        z.extend(body);
        let dir = z.len();
        z.extend(b"PK\x01\x02");
        z.extend([0; 12]);
        for v in [crc32fast::hash(body), body.len() as u32, body.len() as u32] {
            z.extend(v.to_le_bytes());
        }
        z.extend([1, 0]);
        z.extend([0; 16]);
        z.push(b'a');
        let size = z.len() - dir;
        z.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        z.extend((size as u32).to_le_bytes());
        z.extend((dir as u32).to_le_bytes());
        z.extend([0, 0]);
        z
    }

    /// MPEG1 capa III, 128 kbps, 44,1 kHz: tramas de 417 bytes.
    fn song(frames: usize) -> Vec<u8> {
        let mut one = vec![0x55; 417];
        one[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        one.repeat(frames)
    }

    #[test]
    fn a_word_glued_to_a_song_is_never_accepted() {
        let word = zip_of(&[b'w'; 9000]);
        let music = song(40);
        assert_eq!(check("a.docx", &word), Verified);
        assert_eq!(check("a.mp3", &music), Consistent);
        // Un trozo de la canción en medio del documento.
        let mut mixed = word.clone();
        mixed[4000..8000].copy_from_slice(&music[..4000]);
        assert!(matches!(check("a.docx", &mixed), Broken(_)));
        // La canción con un trozo del documento en medio.
        let mut mixed = music.clone();
        mixed[4096..8192].copy_from_slice(&word[..4096]);
        assert!(matches!(check("a.mp3", &mixed), Broken(_)));
        // Uno detrás de otro.
        for glued in [[&word[..], &music].concat(), [&music[..], &word].concat()] {
            assert!(matches!(check("a.docx", &glued), Broken(_)));
            assert!(matches!(check("a.mp3", &glued), Broken(_)));
        }
    }

    #[test]
    fn png_and_jpeg_notice_foreign_blocks() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, body) in [(&b"IDAT"[..], &[7u8; 3000][..]), (b"IEND", b"")] {
            png.extend((body.len() as u32).to_be_bytes());
            let chunk = [kind, body].concat();
            png.extend(&chunk);
            png.extend(crc32fast::hash(&chunk).to_be_bytes());
        }
        assert_eq!(check("a.png", &png), Verified);
        png[1000] ^= 1;
        assert!(matches!(check("a.png", &png), Broken(_)));
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xDA, 0, 2];
        jpg.extend([0x11; 500]);
        jpg.extend([0xFF, 0xD9]);
        assert_eq!(check("a.jpg", &jpg), Consistent);
        jpg[200..204].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        assert!(matches!(check("a.jpg", &jpg), Broken(_)));
    }

    #[test]
    fn hostile_content_does_not_panic() {
        let mut x = 7u32;
        for n in 0..4000usize {
            let mut d: Vec<u8> = (0..n % 300)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (x >> 16) as u8
                })
                .collect();
            let magic: [&[u8]; 5] = [
                b"PK\x03\x04",
                b"\x89PNG\r\n\x1a\n",
                b"\xFF\xD8\xFF",
                b"ID3",
                b"%PDF",
            ];
            let m = magic[n % 5];
            d.splice(0..0, m.iter().copied());
            d.extend(b"PK\x05\x06\0\0\0\0\xFF\0\xFF\0\xFF\xFF\xFF\0\xFF\xFF\xFF\0\0\0");
            for ext in [
                "a.zip", "a.png", "a.jpg", "a.mp3", "a.pdf", "a.mp4", "a.wav",
            ] {
                check(ext, &d);
            }
        }
    }
}
