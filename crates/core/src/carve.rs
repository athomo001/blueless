//! Recuperación por contenido: para lo que ya no tiene nombre ni entrada (por
//! ejemplo, la raíz de un FAT formateado). Solo archivos en un único tramo.

use std::io;

use crate::validate::{Verdict, check, length};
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
        _ => return None,
    })
}

/// Extensión definitiva según lo que hay dentro.
fn refine(ext: &'static str, d: &[u8]) -> &'static str {
    let has = |name: &[u8]| d.windows(name.len()).any(|w| w == name);
    // Los nombres internos de Office antiguo van en UTF-16.
    let wide = |name: &str| has(&name.bytes().flat_map(|b| [b, 0]).collect::<Vec<u8>>());
    match ext {
        "ole" if wide("WordDocument") => "doc",
        "ole" if wide("Workbook") => "xls",
        "ole" if wide("PowerPoint Document") => "ppt",
        "mp4" if d.get(8..12) == Some(b"qt  ") => "mov",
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
                _ => None,
            };
            if let Some(len) = long.filter(|&n| n > MAX as u64) {
                let ext = refine(ext, s);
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
            let data = if ext == "ole" {
                let Some(len) = ole(src, at, end) else {
                    continue;
                };
                let mut data = vec![0; len as usize];
                salvage(src, at, &mut data, &mut Vec::new());
                data
            } else {
                let Some(data) = extent(src, at, end, ext) else {
                    continue;
                };
                data
            };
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
