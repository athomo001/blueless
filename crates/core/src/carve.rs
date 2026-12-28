//! Recuperación por contenido: para lo que ya no tiene nombre ni entrada (por
//! ejemplo, la raíz de un FAT formateado). Solo archivos en un único tramo.

use std::io;

use crate::validate::{ASF, Verdict, check, length};
use crate::{BlockSource, salvage};

const STEP: usize = 512; // todo archivo no residente empieza en un sector
const BLOCK: usize = 1 << 20;
// Lo mayor no cabe en memoria: solo vídeos, cuyo largo se sabe leyendo cabeceras.
const MAX: usize = 64 << 20;

pub struct Carved {
    pub offset: u64,
    pub ext: &'static str,
    pub len: u64,
    /// `None` si es demasiado grande: se copia del origen por tramos.
    pub data: Option<Vec<u8>>,
    pub verdict: Verdict,
}

/// Tipo que anuncia el principio de un sector. Solo firmas largas, para no inventar.
fn kind(s: &[u8]) -> Option<&'static str> {
    Some(match s {
        _ if s.starts_with(b"\x89PNG\r\n\x1a\n") => "png",
        [0xFF, 0xD8, 0xFF, 0xC0..=0xFE, ..] => "jpg",
        _ if s.starts_with(b"PK\x03\x04") => "zip",
        _ if s.starts_with(b"%PDF-") => "pdf",
        _ if s.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") => "ole",
        _ if s.starts_with(b"ID3") && s[3] < 5 && s[4] == 0 => "mp3",
        _ if s[4..8] == *b"ftyp" => "mp4",
        _ if s.starts_with(b"RIFF") && (s[8..12] == *b"WAVE" || s[8..12] == *b"AVI ") => "riff",
        _ if s.starts_with(b"GIF87a") || s.starts_with(b"GIF89a") => "gif",
        _ if s.starts_with(b"BM") && s[6..10] == [0; 4] => "bmp",
        // Solo la primera página de una grabación (que puede ser también la última).
        _ if s.starts_with(b"OggS\0") && s[5] & 3 == 2 => "ogg",
        _ if s.starts_with(b"II*\0") || s.starts_with(b"MM\0*") => "tif",
        _ if s.starts_with(&ASF) => "asf",
        _ if s.starts_with(b"\x1A\x45\xDF\xA3") => "mkv",
        _ if s.starts_with(b"7z\xBC\xAF\x27\x1C") => "7z",
        _ if s.starts_with(b"SQLite format 3\0") => "sqlite",
        _ => return None,
    })
}

/// Identificador de una pista de vídeo dentro de ASF.
const ASF_VIDEO: [u8; 16] = [
    0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44, 0x2B,
];
/// Objeto de ASF que declara el tamaño del archivo.
const ASF_FILE: [u8; 16] = [
    0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];

/// Extensión definitiva según lo que hay dentro.
fn refine(ext: &'static str, d: &[u8]) -> &'static str {
    let has = |name: &[u8]| d.windows(name.len()).any(|w| w == name);
    // Los nombres internos de Office antiguo van en UTF-16.
    let wide = |name: &str| has(&name.bytes().flat_map(|b| [b, 0]).collect::<Vec<u8>>());
    match ext {
        "ole" if wide("WordDocument") => "doc",
        "ole" if wide("Workbook") => "xls",
        "ole" if wide("PowerPoint Document") => "ppt",
        "mp4" => match d.get(8..12) {
            Some(b"qt  ") => "mov",
            Some(b"heic" | b"heix" | b"hevc" | b"mif1" | b"msf1") => "heic",
            Some(b"M4A " | b"M4B ") => "m4a",
            Some(b"crx ") => "cr3",
            Some([b'3', b'g', ..]) => "3gp",
            _ => "mp4",
        },
        "zip" if has(b"application/vnd.oasis.opendocument.text") => "odt",
        "zip" if has(b"application/vnd.oasis.opendocument.spreadsheet") => "ods",
        "zip" if has(b"application/vnd.oasis.opendocument.presentation") => "odp",
        "zip" if has(b"application/epub+zip") => "epub",
        "ogg" if has(b"OpusHead") => "opus",
        "mkv" if d[..d.len().min(64)].windows(4).any(|w| w == b"webm") => "webm",
        "tif" if d.get(8..11) == Some(b"CR\x02") => "cr2",
        "tif" if has(b"NIKON") => "nef",
        "asf" if has(&ASF_VIDEO) => "wmv",
        "asf" => "wma",
        "zip" if has(b"word/document.xml") => "docx",
        "zip" if has(b"xl/workbook.xml") => "xlsx",
        "zip" if has(b"ppt/presentation.xml") => "pptx",
        "riff" if d.get(8..12) == Some(b"WAVE") => "wav",
        "riff" => "avi",
        other => other,
    }
}

/// Lee desde `at` hasta que la estructura del archivo diga dónde acaba.
fn extent(src: &mut dyn BlockSource, at: u64, end: u64, ext: &str) -> Option<Vec<u8>> {
    let limit = (end - at).min(MAX as u64) as usize;
    let mut data = Vec::new();
    let mut step = BLOCK;
    loop {
        let had = data.len();
        data.resize((had + step).min(limit), 0);
        salvage(src, at + had as u64, &mut data[had..], &mut Vec::new());
        // En PDF y MP4 puede haber más detrás: se mira con margen o al final.
        let n = length(ext, &data).filter(|&n| {
            data.len() == limit || !matches!(ext, "pdf" | "mp4") || n + BLOCK <= data.len()
        });
        if let Some(n) = n {
            data.truncate(n);
            return Some(data);
        }
        if data.len() == limit {
            return None;
        }
        step *= 2;
    }
}

fn at_most<const N: usize>(src: &mut dyn BlockSource, at: u64, end: u64) -> Option<[u8; N]> {
    let mut out = [0; N];
    (at.checked_add(N as u64)? <= end).then(|| src.read_at(at, &mut out).ok())??;
    Some(out)
}

/// Largo de un MP4/MOV saltando de caja en caja, sin cargarlo en memoria.
fn movie(src: &mut dyn BlockSource, at: u64, end: u64) -> Option<u64> {
    let (mut pos, mut index, mut media) = (at, false, false);
    while let Some(head) = at_most::<8>(src, pos, end) {
        let kind: [u8; 4] = head[4..].try_into().ok()?;
        match &kind {
            b"ftyp" if pos > at => break, // empieza el siguiente
            b"moov" => index = true,
            b"mdat" => media = true,
            b"ftyp" | b"free" | b"wide" | b"skip" | b"uuid" | b"meta" | b"moof" | b"mfra" => {}
            _ => break,
        }
        let size = match u32::from_be_bytes(head[..4].try_into().ok()?) {
            1 => u64::from_be_bytes(at_most::<8>(src, pos + 8, end)?),
            n => n.into(),
        };
        if size < 8 {
            break;
        }
        pos = pos.checked_add(size).filter(|&p| p <= end)?;
    }
    (index && media).then_some(pos - at)
}

/// Largo de un AVI o WAV según sus cabeceras; los AVI grandes encadenan bloques.
fn riff(src: &mut dyn BlockSource, at: u64, end: u64) -> Option<u64> {
    let mut pos = at;
    while let Some(head) = at_most::<12>(src, pos, end) {
        if &head[..4] != b"RIFF" || (pos > at && &head[8..] != b"AVIX") {
            break;
        }
        let size = u64::from(u32::from_le_bytes(head[4..8].try_into().ok()?)) + 8;
        pos = pos
            .checked_add(size.next_multiple_of(2))
            .filter(|&p| p <= end)?;
    }
    (pos > at).then_some(pos - at)
}

/// Largo de un .doc/.xls/.ppt: hasta el último sector que su tabla da por usado.
// shortcut: hasta 109 sectores de tabla (unos 7 MiB); más exige seguir la DIFAT.
fn ole(src: &mut dyn BlockSource, at: u64, end: u64) -> Option<u64> {
    let head = at_most::<512>(src, at, end)?;
    let le = |i: usize| head[i..i + 4].try_into().ok().map(u32::from_le_bytes);
    let shift = head[30];
    let tables = le(44)?;
    if !matches!(shift, 9 | 12) || !(1..=109).contains(&tables) {
        return None;
    }
    let sector = 1u64 << shift;
    let mut last = None;
    let mut table = vec![0; sector as usize];
    for i in 0..tables as usize {
        let place = at + (u64::from(le(76 + 4 * i)?) + 1) * sector;
        if place + sector > end || src.read_at(place, &mut table).is_err() {
            return None;
        }
        for (j, entry) in table.as_chunks::<4>().0.iter().enumerate() {
            if u32::from_le_bytes(*entry) != u32::MAX {
                last = Some(i as u64 * (sector / 4) + j as u64);
            }
        }
    }
    Some((last? + 2) * sector).filter(|&n| n <= end - at && n <= MAX as u64)
}

/// Número de largo variable de Matroska: (valor, bytes que ocupa).
fn vint(src: &mut dyn BlockSource, at: u64, end: u64) -> Option<(u64, u64)> {
    let first = at_most::<1>(src, at, end)?[0];
    let width = u64::from(first.leading_zeros()) + 1;
    if width > 8 {
        return None;
    }
    let mut value = u64::from(first) & (0xFF >> width);
    for i in 1..width {
        value = value << 8 | u64::from(at_most::<1>(src, at + i, end)?[0]);
    }
    // Todo a unos es "tamaño sin declarar".
    (value != (1 << (7 * width)) - 1).then_some((value, width))
}

/// Formatos que dicen su tamaño en la cabecera: no hace falta buscar el final.
fn declared(src: &mut dyn BlockSource, at: u64, end: u64, ext: &str) -> Option<u64> {
    let le32 = |b: &[u8]| b.try_into().ok().map(u32::from_le_bytes);
    let le64 = |b: &[u8]| b.try_into().ok().map(u64::from_le_bytes);
    let len = match ext {
        "bmp" => {
            let h = at_most::<18>(src, at, end)?;
            let header = le32(&h[14..18])?;
            let len = le32(&h[2..6])?;
            let known = [12, 40, 52, 56, 64, 108, 124].contains(&header);
            (known && len > 26).then_some(len.into())?
        }
        "asf" => {
            let h = at_most::<30>(src, at, end)?;
            let stop = at.checked_add(le64(&h[16..24])?)?;
            let mut pos = at + 30;
            let mut len = None;
            for _ in 0..64 {
                if pos >= stop {
                    break;
                }
                let object = at_most::<24>(src, pos, end)?;
                if object[..16] == ASF_FILE {
                    len = Some(u64::from_le_bytes(at_most::<8>(src, pos + 40, end)?));
                    break;
                }
                pos = pos.checked_add(le64(&object[16..24])?.max(24))?;
            }
            len?
        }
        "mkv" => {
            let (head, width) = vint(src, at + 4, end)?;
            let segment = at.checked_add(4 + width)?.checked_add(head)?;
            if at_most::<4>(src, segment, end)? != [0x18, 0x53, 0x80, 0x67] {
                return None;
            }
            let (body, width) = vint(src, segment + 4, end)?;
            (segment - at).checked_add(4 + width)?.checked_add(body)?
        }
        "7z" => {
            let h = at_most::<32>(src, at, end)?;
            if crc32fast::hash(&h[12..32]) != le32(&h[8..12])? {
                return None;
            }
            32u64
                .checked_add(le64(&h[12..20])?)?
                .checked_add(le64(&h[20..28])?)?
        }
        "sqlite" => {
            let h = at_most::<100>(src, at, end)?;
            let be32 = |i: usize| h[i..i + 4].try_into().ok().map(u32::from_be_bytes);
            let page = match u16::from_be_bytes([h[16], h[17]]) {
                1 => 65536,
                n => u64::from(n),
            };
            // El número de páginas solo vale si se escribió con el último cambio.
            let fresh = be32(92)? == be32(24)? && be32(28)? > 0;
            (fresh && page >= 512 && page.is_power_of_two())
                .then(|| page * u64::from(be32(28).unwrap_or(0)))?
        }
        _ => return None,
    };
    (len <= end - at).then_some(len)
}

/// Recorre el volumen y entrega cada archivo reconocible cuyo principio no esté
/// en `skip` (lo que ya se recuperó por sus metadatos).
pub fn carve(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    skip: &[(u64, u64)],
    progress: &mut dyn FnMut(u64, u64),
    hit: &mut dyn FnMut(Carved, &mut dyn BlockSource) -> io::Result<()>,
) -> io::Result<()> {
    let end = start.saturating_add(size).min(src.len());
    let mut skip = skip.to_vec();
    skip.sort_unstable();
    // Fin acumulado: los tramos pueden solaparse.
    let mut reach = 0;
    for s in &mut skip {
        reach = reach.max(s.0.saturating_add(s.1));
        s.1 = reach;
    }
    let mut buf = vec![0; BLOCK];
    let mut pos = start;
    let mut next = start; // lo anterior pertenece al último archivo encontrado
    while pos < end && !crate::halted() {
        let take = (end - pos).min(BLOCK as u64) as usize;
        salvage(src, pos, &mut buf[..take], &mut Vec::new());
        for (i, s) in buf[..take].as_chunks::<STEP>().0.iter().enumerate() {
            let at = pos + (i * STEP) as u64;
            if at < next {
                continue;
            }
            let Some(ext) = kind(s) else { continue };
            let before = skip.partition_point(|r| r.0 <= at);
            if before > 0 && skip[before - 1].1 > at {
                continue;
            }
            let long = match ext {
                "mp4" => movie(src, at, end),
                "riff" => riff(src, at, end),
                _ => declared(src, at, end, ext),
            };
            if let Some(len) = long.filter(|&n| n > MAX as u64) {
                let mut head = vec![0; 1 << 16];
                salvage(src, at, &mut head, &mut Vec::new());
                let ext = refine(ext, &head);
                next = at + len;
                let found = Carved {
                    offset: at,
                    ext,
                    len,
                    data: None,
                    verdict: Verdict::Consistent,
                };
                hit(found, src)?;
                continue;
            }
            let data = match ext {
                "ole" | "bmp" | "asf" | "mkv" | "7z" | "sqlite" => {
                    let len = match ext {
                        "ole" => ole(src, at, end),
                        _ => long,
                    };
                    len.map(|len| {
                        let mut data = vec![0; len as usize];
                        salvage(src, at, &mut data, &mut Vec::new());
                        data
                    })
                }
                _ => extent(src, at, end, ext),
            };
            let Some(data) = data else { continue };
            let ext = refine(ext, &data);
            let verdict = check(&format!("a.{ext}"), &data);
            if matches!(verdict, Verdict::Broken(_)) {
                continue;
            }
            next = at + data.len() as u64;
            let found = Carved {
                offset: at,
                ext,
                len: data.len() as u64,
                data: Some(data),
                verdict,
            };
            hit(found, src)?;
        }
        pos += take as u64;
        progress(pos - start, end - start);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::tests::zip_of;

    struct Mem(Vec<u8>);
    impl BlockSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            buf.copy_from_slice(&self.0[at as usize..][..buf.len()]);
            Ok(())
        }
    }

    #[test]
    fn measures_videos_and_old_office_without_loading_them() {
        let mut img = vec![0; 64 * 512];
        for (at, size, kind) in [(0, 16u32, b"ftyp"), (16, 100, b"moov"), (116, 900, b"mdat")] {
            img[at..at + 4].copy_from_slice(&size.to_be_bytes());
            img[at + 4..at + 8].copy_from_slice(kind);
        }
        let len = img.len() as u64;
        assert_eq!(movie(&mut Mem(img.clone()), 0, len), Some(1016));
        // Cabecera OLE: una tabla en el sector 0, con sectores usados hasta el 5.
        let doc = 4096;
        img[doc + 30] = 9;
        img[doc + 44] = 1;
        img[doc + 512..doc + 1024].fill(0xFF);
        img[doc + 512 + 5 * 4..][..4].fill(0);
        assert_eq!(ole(&mut Mem(img), doc as u64, len), Some(7 * 512));
    }

    #[test]
    fn finds_formats_that_say_where_they_end() {
        let gif = [
            &b"GIF89a\x01\0\x01\0\0\0\0"[..],
            b",\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;",
        ]
        .concat();
        let mut bmp = vec![0; 70];
        bmp[..2].copy_from_slice(b"BM");
        bmp[2] = 70;
        bmp[14] = 40;
        let mut ogg = b"OggS\0\x06".to_vec();
        ogg.resize(26, 0);
        ogg.extend([1, 3, b'a', b'b', b'c']);
        let crc = crate::validate::ogg_crc(&ogg);
        ogg[22..26].copy_from_slice(&crc.to_le_bytes());
        // Una tabla con una tira de 4 bytes detrás.
        let mut tif = b"II*\0\x08\0\0\0\x02\0".to_vec();
        for (tag, value) in [(273u16, 38u32), (279, 4)] {
            tif.extend(tag.to_le_bytes());
            tif.extend([4, 0, 1, 0, 0, 0]);
            tif.extend(value.to_le_bytes());
        }
        tif.extend([0, 0, 0, 0, 9, 9, 9, 9]);
        let mut seven = b"7z\xBC\xAF\x27\x1C\0\x04".to_vec();
        seven.resize(40, 0);
        seven[12] = 5;
        seven[20] = 3;
        let crc = crc32fast::hash(&seven[12..32]);
        seven[8..12].copy_from_slice(&crc.to_le_bytes());
        let mkv = [
            &[0x1A, 0x45, 0xDF, 0xA3, 0x84, b'w', b'e', b'b', b'm'][..],
            &[0x18, 0x53, 0x80, 0x67, 0x83, 1, 2, 3],
        ]
        .concat();
        let mut heic = 16u32.to_be_bytes().to_vec();
        heic.extend(b"ftypheic\0\0\0\0");
        heic.extend(12u32.to_be_bytes());
        heic.extend(b"mdatxxxx");

        let files = [
            (gif, "gif"),
            (bmp, "bmp"),
            (ogg, "ogg"),
            (tif, "tif"),
            (seven, "7z"),
            (mkv, "webm"),
            (heic, "heic"),
        ];
        let mut img = vec![0; 64 * 512];
        for (i, (data, _)) in files.iter().enumerate() {
            img[(2 + 4 * i) * 512..][..data.len()].copy_from_slice(data);
        }
        let mut found = Vec::new();
        let len = img.len() as u64;
        carve(&mut Mem(img), 0, len, &[], &mut |_, _| {}, &mut |c, _| {
            found.push((c.ext, c.data));
            Ok(())
        })
        .unwrap();
        let expected: Vec<_> = files.into_iter().map(|(d, e)| (e, Some(d))).collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn finds_files_without_any_entry_and_respects_what_is_already_recovered() {
        let zip = zip_of(&[b'z'; 3000]);
        let mut img = vec![0; 64 * 512];
        for at in [4, 30] {
            img[at * 512..][..zip.len()].copy_from_slice(&zip);
        }
        // Una firma sin archivo detrás no produce nada.
        img[50 * 512..][..4].copy_from_slice(b"PK\x03\x04");
        let mut found = Vec::new();
        let skip = [(30 * 512, 4096)];
        let len = img.len() as u64;
        carve(&mut Mem(img), 0, len, &skip, &mut |_, _| {}, &mut |c, _| {
            found.push((c.offset, c.ext, c.data.as_ref() == Some(&zip), c.verdict));
            Ok(())
        })
        .unwrap();
        assert_eq!(found, [(4 * 512, "zip", true, Verdict::Verified)]);
    }
}
