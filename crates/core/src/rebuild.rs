//! Rearma un archivo partido (*bifragment gap carving*, Garfinkel 2007), apartando
//! antes los clusters que ya se sabe que son de otro. Solo acepta un resultado que
//! confirmen las sumas de control del propio formato. JPEG no las tiene: ver `jpeg_join`.

use crate::ntfs::{Data, Found};
use crate::validate::{Verdict, audio, check, frame};
use crate::{BlockSource, salvage};

const MAX_FILE: u64 = 64 << 20;
const MAX_GAP: u64 = 8192; // clusters; los huecos habituales llegan hasta aquí
const MAX_WINDOW: u64 = 256 << 20;
const BUDGET: u64 = 4 << 30; // bytes comprobados antes de rendirse

/// Marca de final que permite descartar huecos sin probarlos.
fn ending(name: &str) -> Option<(usize, &'static [u8])> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => Some((2, b"\xFF\xD9")),
        "mp4" | "mov" | "m4v" => Some((8, b"moov")),
        "png" => Some((12, b"\0\0\0\0IEND\xAE\x42\x60\x82")),
        // shortcut: ZIP sin comentario final, que es lo normal en Office.
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "jar" | "apk" | "epub" => {
            Some((22, b"PK\x05\x06"))
        }
        _ => None,
    }
}

/// Los bytes rearmados y si una suma de control los confirma.
pub struct Rebuilt {
    pub bytes: Vec<u8>,
    pub proven: bool,
}

/// `claimed`: tramos (posición, longitud) de archivos ya comprobados. Sus clusters
/// no pueden ser de este, y cada uno que se aparta acerca los trozos que sí lo son.
pub fn rebuild(src: &mut dyn BlockSource, f: &Found, claimed: &[(u64, u64)]) -> Option<Rebuilt> {
    let (back, mark) = ending(&f.path)?;
    let Data::Runs(runs) = &f.data else {
        return None;
    };
    let first = runs.first()?.0?;
    let g = f.geometry;
    let need = f.size.div_ceil(g.cluster);
    if f.unit > 0 || f.size > MAX_FILE || need < 2 || f.size < back as u64 {
        return None;
    }
    let from = first.checked_mul(g.cluster)?;
    let len = ((need + MAX_GAP) * g.cluster)
        .min(MAX_WINDOW)
        .min(g.size.checked_sub(from)?);
    let mut window = vec![0; len as usize];
    salvage(src, g.start + from, &mut window, &mut Vec::new());

    let cluster = g.cluster as usize;
    let taken = |at: u64| claimed.iter().any(|&(s, n)| at >= s && at - s < n);
    let free: Vec<&[u8]> = window
        .chunks(cluster)
        .enumerate()
        // El primero es suyo por definición: es donde apunta su entrada.
        .filter(|&(i, _)| i == 0 || !taken(g.start + from + i as u64 * g.cluster))
        .map(|(_, c)| c)
        .collect();
    let mut spent = 0;
    let all = free.concat();
    let proven = |bytes| Rebuilt {
        bytes,
        proven: true,
    };
    if mark == b"\xFF\xD9" {
        let bytes = jpeg_join(&all, f.size as usize, cluster, &mut spent)?;
        return Some(Rebuilt {
            bytes,
            proven: false,
        });
    }
    if mark == b"moov" {
        let size = f.size as usize;
        let bytes = mp4_join(&all, size, cluster, &mut spent)
            .or_else(|| mp4_pieces(&all, size, cluster, &mut spent))?;
        return Some(Rebuilt {
            bytes,
            proven: false,
        });
    }
    if let Some(file) = join(&all, f, cluster, back, mark, &mut spent) {
        return Some(proven(file));
    }
    let kind = match mark.len() {
        12 => &PNG,
        _ => &ZIP,
    };
    if let Some(file) = pieces(kind, &all, f.size as usize, cluster, &mut spent)
        && check(&f.path, &file) == Verdict::Verified
    {
        return Some(proven(file));
    }
    // Entrelazado con música: se apartan los clusters que son audio. En un cluster
    // pequeño puede caber una sola cabecera: vale si es igual a las de los seguros.
    let kinds: Vec<u32> = free
        .iter()
        .filter(|c| audio(c))
        .flat_map(|c| (0..c.len()).filter_map(|i| Some(frame(c, i)?.1)))
        .collect();
    let song = |c: &[u8]| {
        audio(c) || (0..c.len()).any(|i| frame(c, i).is_some_and(|f| kinds.contains(&f.1)))
    };
    let quiet: Vec<&[u8]> = free
        .iter()
        .enumerate()
        .filter(|&(i, c)| i == 0 || !song(c))
        .map(|(_, c)| *c)
        .collect();
    if quiet.len() == free.len() {
        return None;
    }
    join(&quiet.concat(), f, cluster, back, mark, &mut spent).map(proven)
}

/// JPEG de una sola pasada con marcadores de reinicio: están todos los que exige su
/// tamaño y en orden. Si no, dónde se nota el primer fallo (`None`: no se puede saber).
fn restarts(d: &[u8]) -> Result<(), Option<usize>> {
    let word = |at: usize| {
        d.get(at..at + 2)
            .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
    };
    let (mut at, mut interval, mut blocks) = (2, 0, 0);
    let expected = loop {
        let (Some(&[0xFF, marker]), Some(len)) = (d.get(at..at + 2), word(at + 2)) else {
            return Err(None);
        };
        match marker {
            0xC0 | 0xC1 => {
                let (Some(height), Some(width), Some(&n)) =
                    (word(at + 5), word(at + 7), d.get(at + 9))
                else {
                    return Err(None);
                };
                let (mut h, mut v) = (1, 1);
                // Con un solo componente, cada bloque va suelto.
                for c in 0..if n > 1 { usize::from(n) } else { 0 } {
                    let &s = d.get(at + 11 + 3 * c).ok_or(None)?;
                    h = h.max(usize::from(s >> 4));
                    v = v.max(usize::from(s & 15));
                }
                blocks = width.div_ceil(8 * h) * height.div_ceil(8 * v);
            }
            0xDD => interval = word(at + 4).ok_or(None)?,
            0xDA if interval > 0 && blocks > 0 => {
                at += 2 + len;
                break blocks.div_ceil(interval) - 1;
            }
            // Progresivo u otra variante: no hay cuenta fiable.
            0xDA | 0xC2..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(None),
            _ => {}
        }
        at += 2 + len;
    };
    let mut seen = 0;
    while let Some(&[byte, next]) = d.get(at..at + 2) {
        match (byte, next) {
            (0xFF, 0x00) => at += 2,
            (0xFF, 0xD0..=0xD7) if usize::from(next - 0xD0) == seen % 8 => {
                seen += 1;
                at += 2;
            }
            (0xFF, 0xD9) if seen == expected => return Ok(()),
            (0xFF, 0xFF) => at += 1,
            (0xFF, _) => return Err(Some(at)),
            _ => at += 1,
        }
    }
    Err(Some(d.len()))
}

pub(crate) fn number(d: &[u8], at: usize, bytes: usize) -> Option<usize> {
    let raw = d.get(at..at.checked_add(bytes)?)?;
    Some(raw.iter().fold(0, |n, &b| n << 8 | usize::from(b)))
}

/// Las cajas que hay dentro de `d`, como (nombre, contenido).
pub(crate) fn inside(mut d: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let size = number(d, 0, 4)?;
        let (this, rest) = d.split_at_checked(size).filter(|_| size >= 8)?;
        d = rest;
        Some((&this[4..8], &this[8..]))
    })
}

pub(crate) fn child<'a>(d: &'a [u8], name: &str) -> Option<&'a [u8]> {
    inside(d).find(|b| b.0 == name.as_bytes()).map(|b| b.1)
}

/// Dónde está cada fotograma, (posición, longitud, bytes del prefijo de cada unidad),
/// según las tablas del `moov`. Solo H.264 y H.265.
pub(crate) fn frames(moov: &[u8]) -> Option<Vec<(usize, usize, usize)>> {
    let mut out = Vec::new();
    for (_, trak) in inside(moov).filter(|b| b.0 == b"trak") {
        let Some(table) = child(trak, "mdia")
            .and_then(|m| child(m, "minf"))
            .and_then(|m| child(m, "stbl"))
        else {
            continue;
        };
        let Some((codec, entry)) = child(table, "stsd").and_then(|d| inside(d.get(8..)?).next())
        else {
            continue;
        };
        let (config, at) = match codec {
            b"avc1" | b"avc3" => ("avcC", 4),
            b"hvc1" | b"hev1" => ("hvcC", 21),
            _ => continue,
        };
        let prefix = 1 + (child(entry.get(78..)?, config)?.get(at)? & 3) as usize;
        let sizes = child(table, "stsz")?;
        let (fixed, count) = (number(sizes, 4, 4)?, number(sizes, 8, 4)?);
        let (offsets, wide) = match child(table, "stco") {
            Some(o) => (o, 4),
            None => (child(table, "co64")?, 8),
        };
        let runs = child(table, "stsc")?;
        let mut sample = 0;
        for chunk in 0..number(offsets, 4, 4)?.min(1 << 20) {
            let mut at = number(offsets, 8 + wide * chunk, wide)?;
            // Cuántos fotogramas lleva: la última entrada que no empieza más allá.
            let per = (0..number(runs, 4, 4)?.min(1 << 16))
                .map_while(|i| {
                    let first = number(runs, 8 + 12 * i, 4)?;
                    (first <= chunk + 1).then(|| number(runs, 12 + 12 * i, 4))?
                })
                .last()?;
            for _ in 0..per {
                if sample >= count || out.len() > 1 << 20 {
                    break;
                }
                let len = match fixed {
                    0 => number(sizes, 12 + 4 * sample, 4)?,
                    n => n,
                };
                out.push((at, len, prefix));
                at = at.checked_add(len)?;
                sample += 1;
            }
        }
    }
    out.sort_unstable();
    (!out.is_empty()).then_some(out)
}

/// Cada fotograma se llena exactamente con sus unidades; si no, dónde falla.
fn whole(file: &[u8], frames: &[(usize, usize, usize)]) -> Result<(), usize> {
    for &(start, len, prefix) in frames {
        let end = start.saturating_add(len);
        let mut at = start;
        while at < end {
            let next = number(file, at, prefix)
                .filter(|&n| n > 0)
                .and_then(|n| at.checked_add(prefix)?.checked_add(n))
                // El primer bit de una unidad de vídeo es siempre cero.
                .filter(|&n| n <= end && file.get(at + prefix).is_some_and(|b| b & 0x80 == 0));
            at = next.ok_or(at)?;
        }
    }
    Ok(())
}

/// Vídeo partido en dos con el `moov` al final, como lo escriben las cámaras. Sus
/// tablas dicen dónde cae cada fotograma; solo vale una unión que no admita otra.
// shortcut: con fotogramas mayores que el cluster suele haber varias: no se entrega.
fn mp4_join(window: &[u8], size: usize, cluster: usize, spent: &mut u64) -> Option<Vec<u8>> {
    let mut file = window.get(..size)?.to_vec();
    let mut only: Option<Vec<u8>> = None;
    for (name, _) in window.windows(4).enumerate().filter(|w| w.1 == b"moov") {
        // La caja es la última del archivo: su longitud dice dónde estaba.
        let Some(start) = name.checked_sub(4) else {
            continue;
        };
        let Some(length) = number(window, start, 4).filter(|&l| (8..size).contains(&l)) else {
            continue;
        };
        let origin = size - length;
        let Some(shift) = start.checked_sub(origin) else {
            continue;
        };
        if shift == 0 || shift % cluster != 0 || start + length > window.len() {
            continue;
        }
        let Some(frames) = frames(&window[start + 8..start + length]) else {
            continue;
        };
        let join = |file: &mut Vec<u8>, cut: usize| {
            file[..cut].copy_from_slice(&window[..cut]);
            file[cut..].copy_from_slice(&window[cut + shift..size + shift]);
        };
        let mut last = origin / cluster;
        join(&mut file, last * cluster);
        if let Err(fault) = whole(&file, &frames) {
            last = last.min(fault.div_ceil(cluster));
        }
        for i in (last.saturating_sub(64).max(1)..=last).rev() {
            join(&mut file, i * cluster);
            *spent += size as u64;
            if *spent > BUDGET {
                return None;
            }
            if whole(&file, &frames).is_ok() {
                match &only {
                    Some(other) if *other != file => return None,
                    _ => only = Some(file.clone()),
                }
            }
        }
    }
    only
}

/// Vídeo en tres trozos o más: donde dos fotogramas seguidos dejan de cuadrar se busca el
/// salto que los arregla. El `moov` dice cuánto suman todos los huecos. Si en algún salto
/// caben dos resultados distintos, no se entrega.
// shortcut: solo saltos hacia delante y con fotogramas menores que el cluster.
fn mp4_pieces(window: &[u8], size: usize, cluster: usize, spent: &mut u64) -> Option<Vec<u8>> {
    let tables = window.windows(4).enumerate().filter_map(|(name, w)| {
        let start = name.checked_sub(4).filter(|_| w == b"moov")?;
        let length = number(window, start, 4).filter(|&l| (8..size).contains(&l))?;
        let total = start.checked_sub(size - length)?;
        let fits = total > 0 && total % cluster == 0 && start + length <= window.len();
        let moov = fits.then(|| &window[start + 8..start + length])?;
        Some((size - length, total, frames(moov)?))
    });
    for (origin, total, frames) in tables {
        if frames
            .iter()
            .any(|f| f.0.checked_add(f.1).is_none_or(|e| e > origin))
        {
            continue;
        }
        let mut file = window.get(..size)?.to_vec();
        let (mut shift, mut done) = (0, 0);
        for k in 0..frames.len() {
            let pair = &frames[k..(k + 2).min(frames.len())];
            if whole(&file, pair).is_ok() {
                continue;
            }
            let last = frames[(k + 2).min(frames.len() - 1)];
            let (from, to) = (frames[k].0, last.0 + last.1);
            let first = (from + 1).max(done + 1).next_multiple_of(cluster);
            let end = pair[pair.len() - 1].0 + pair[pair.len() - 1].1;
            let mut found: Option<(usize, usize, Vec<u8>)> = None;
            for cut in (first..end).step_by(cluster) {
                for new in (shift + cluster..=total).step_by(cluster) {
                    file[cut..to].copy_from_slice(&window[cut + new..to + new]);
                    let fits = whole(&file, pair).is_ok();
                    if fits {
                        match &found {
                            Some(other) if other.2 != file[from..to] => return None,
                            Some(_) => {}
                            None => found = Some((cut, new, file[from..to].to_vec())),
                        }
                    }
                    file[cut..to].copy_from_slice(&window[cut + shift..to + shift]);
                    *spent += (to - cut) as u64;
                    if *spent > BUDGET {
                        return None;
                    }
                }
            }
            let (cut, new, _) = found?;
            file[cut..].copy_from_slice(&window[cut + new..size + new]);
            (shift, done) = (new, cut);
        }
        // Un salto entre el último fotograma y el `moov` solo vale si no hay duda de dónde.
        if shift != total {
            let end = frames.iter().map(|f| f.0 + f.1).max()?;
            let cut = end.max(done + 1).next_multiple_of(cluster);
            if cut > origin || cut + cluster <= origin {
                continue;
            }
            file[cut..].copy_from_slice(&window[cut + total..size + total]);
        }
        if whole(&file, &frames).is_ok() {
            return Some(file);
        }
    }
    None
}

/// JPEG no trae sumas: solo se acepta si los marcadores cuadran y todas las uniones
/// que cuadran dan el mismo archivo.
// shortcut: dos trozos y el corte a lo sumo 64 clusters antes de donde se nota.
fn jpeg_join(window: &[u8], size: usize, cluster: usize, spent: &mut u64) -> Option<Vec<u8>> {
    let mut file = window.get(..size)?.to_vec();
    let Err(Some(fault)) = restarts(&file) else {
        return None;
    };
    let last = fault.div_ceil(cluster).min(size.div_ceil(cluster) - 1);
    let mut only: Option<Vec<u8>> = None;
    for shift in (1..).map(|gap| gap * cluster) {
        let Some(tail) = window.get(size - 2 + shift..size + shift) else {
            break;
        };
        if tail != b"\xFF\xD9" {
            continue;
        }
        for i in (last.saturating_sub(64).max(1)..=last).rev() {
            let cut = i * cluster;
            file[..cut].copy_from_slice(&window[..cut]);
            file[cut..].copy_from_slice(&window[cut + shift..size + shift]);
            *spent += size as u64;
            // Sin probarlo todo no se sabe si es la única.
            if *spent > BUDGET {
                return None;
            }
            if restarts(&file).is_ok() {
                match &only {
                    Some(other) if *other != file => return None,
                    _ => only = Some(file.clone()),
                }
            }
        }
    }
    only
}

/// Un formato hecho de partes, cada una con su suma de control.
struct Parts {
    /// Dónde empieza la primera.
    start: usize,
    /// Bytes de cabecera que dicen dónde acaba la parte.
    head: usize,
    /// Fin de la parte que empieza en `at`, si su cabecera tiene sentido.
    end: fn(&[u8], usize) -> Option<usize>,
    intact: fn(&[u8]) -> bool,
    /// Lo que empieza aquí ya no son partes: se terminó.
    over: fn(&[u8]) -> bool,
}

const PNG: Parts = Parts {
    start: 8,
    head: 4,
    end: |head, at| {
        let len = u32::from_be_bytes(head.get(..4)?.try_into().ok()?) as usize;
        at.checked_add(len)?.checked_add(12)
    },
    intact: |part| {
        let Some((body, sum)) = part.get(4..).and_then(|p| p.split_last_chunk::<4>()) else {
            return false;
        };
        *sum == crc32fast::hash(body).to_be_bytes()
    },
    over: |part| part.ends_with(b"IEND\xAE\x42\x60\x82"),
};

/// ZIP y por tanto Office: cada miembro declara su tamaño y su suma.
// shortcut: no los que dejan el tamaño detrás de los datos (bit 3).
const ZIP: Parts = Parts {
    start: 0,
    head: 30,
    end: |head, at| {
        let h: &[u8; 30] = head.get(..30)?.try_into().ok()?;
        if !h.starts_with(b"PK\x03\x04") || h[6] & 8 != 0 {
            return None;
        }
        let size = u32::from_le_bytes([h[18], h[19], h[20], h[21]]) as usize;
        let name = usize::from(u16::from_le_bytes([h[26], h[27]]));
        let extra = usize::from(u16::from_le_bytes([h[28], h[29]]));
        at.checked_add(30 + name + extra)?.checked_add(size)
    },
    intact: |part| {
        let Some(h) = part.first_chunk::<30>() else {
            return false;
        };
        let name = usize::from(u16::from_le_bytes([h[26], h[27]]));
        let extra = usize::from(u16::from_le_bytes([h[28], h[29]]));
        let Some(data) = part.get(30 + name + extra..) else {
            return false;
        };
        let sum = u32::from_le_bytes([h[14], h[15], h[16], h[17]]);
        match h[8] {
            0 => crc32fast::hash(data) == sum,
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_FILE as usize)
                .is_ok_and(|out| crc32fast::hash(&out) == sum),
            _ => false,
        }
    },
    over: |part| part.starts_with(b"PK\x01\x02"),
};

/// Tres trozos o más: cuando una parte falla se busca solo el salto que la arregla
/// y se sigue (solo saltos hacia delante).
fn pieces(
    kind: &Parts,
    window: &[u8],
    size: usize,
    cluster: usize,
    spent: &mut u64,
) -> Option<Vec<u8>> {
    let mut file = window.get(..size)?.to_vec();
    let (mut at, mut shift) = (kind.start, 0);
    while at < size {
        let end = file
            .get(at..at + kind.head)
            .and_then(|h| (kind.end)(h, at))
            .filter(|&e| e <= size);
        if let Some(end) = end.filter(|&e| (kind.intact)(&file[at..e])) {
            if (kind.over)(&file[at..end]) {
                return Some(file);
            }
            at = end;
            continue;
        }
        if (kind.over)(&file[at..]) {
            return Some(file);
        }
        let limit = end.unwrap_or(at + kind.head).min(size);
        let (cut, extra) = (1..).map(|n| shift + n * cluster).find_map(|to| {
            if size + to > window.len() || *spent > BUDGET {
                return Some(None);
            }
            let mut cut = at.next_multiple_of(cluster);
            while cut < limit {
                // La parte tal como quedaría saltando desde `cut`.
                let byte = |i: usize| if i < cut { file[i] } else { window[i + to] };
                let head: Vec<u8> = (at..(at + kind.head).min(size)).map(byte).collect();
                let fits = head.len() == kind.head;
                if let Some(end) = (kind.end)(&head, at).filter(|&e| fits && e <= size) {
                    let part: Vec<u8> = (at..end).map(byte).collect();
                    *spent += part.len() as u64;
                    if (kind.intact)(&part) {
                        return Some(Some((cut, to)));
                    }
                } else if (kind.over)(&head) {
                    return Some(Some((cut, to)));
                }
                cut += cluster;
            }
            None
        })??;
        file[cut..].copy_from_slice(&window[cut + extra..size + extra]);
        shift = extra;
    }
    None
}

/// Prueba a leer `window` seguido y saltando un hueco de cada tamaño.
fn join(
    window: &[u8],
    f: &Found,
    cluster: usize,
    back: usize,
    mark: &[u8],
    spent: &mut u64,
) -> Option<Vec<u8>> {
    let size = f.size as usize;
    let need = size.div_ceil(cluster);
    let mut file = vec![0; size];
    for gap in 0.. {
        let shift = gap * cluster;
        let tail = window.get(size - back + shift..size + shift)?;
        if !tail.starts_with(mark) {
            continue;
        }
        // Punto de corte: cuántos clusters pertenecen al primer trozo.
        let cuts = if gap == 0 { 1 } else { need - 1 };
        for i in (1..=cuts).rev() {
            let cut = i * cluster;
            file[..cut].copy_from_slice(&window[..cut]);
            file[cut..].copy_from_slice(&window[cut + shift..size + shift]);
            if check(&f.path, &file) == Verdict::Verified {
                return Some(file);
            }
            *spent += f.size;
            if *spent > BUDGET {
                return None;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_png_in_four_pieces_is_put_back_together() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, len) in [
            (b"IDAT", 900usize),
            (b"IDAT", 900),
            (b"IDAT", 900),
            (b"IEND", 0),
        ] {
            png.extend((len as u32).to_be_bytes());
            let part = [&kind[..], &vec![5; len]].concat();
            png.extend(&part);
            png.extend(crc32fast::hash(&part).to_be_bytes());
        }
        // Tres huecos ajenos, cada uno partiendo una parte distinta.
        let mut disk = Vec::new();
        for (i, chunk) in png.chunks(512).enumerate() {
            if [1, 3, 5].contains(&i) {
                disk.extend([0xEE; 512]);
            }
            disk.extend(chunk);
        }
        disk.resize(disk.len() + 4096, 0);
        let mut spent = 0;
        assert_eq!(pieces(&PNG, &disk, png.len(), 512, &mut spent), Some(png));
        assert_eq!(pieces(&PNG, &[0xEE; 4096], 2000, 512, &mut spent), None);
    }

    #[test]
    fn a_jpeg_in_two_pieces_needs_its_restart_markers() {
        // 16 bloques de 8×8 en gris, un marcador tras cada uno salvo el último.
        let photo = |interval: u8| {
            let mut jpg = vec![
                0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 128, 1, 1, 0x11, 0,
            ];
            jpg.extend([0xFF, 0xDD, 0, 4, 0, interval]);
            jpg.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
            for block in 0..16u8 {
                jpg.extend([block + 1; 300]);
                if interval > 0 && block < 15 {
                    jpg.extend([0xFF, 0xD0 + block % 8]);
                }
            }
            jpg.extend([0xFF, 0xD9]);
            jpg
        };
        let scattered = |jpg: &[u8]| {
            let mut disk = jpg[..1536].to_vec();
            disk.extend([0xEE; 512]);
            disk.extend(&jpg[1536..]);
            disk.resize(disk.len() + 4096, 0);
            disk
        };
        let jpg = photo(1);
        assert_eq!(restarts(&jpg), Ok(()));
        let mut spent = 0;
        let back = jpeg_join(&scattered(&jpg), jpg.len(), 512, &mut spent);
        assert_eq!(back, Some(jpg));
        let plain = photo(0);
        assert_eq!(
            jpeg_join(&scattered(&plain), plain.len(), 512, &mut spent),
            None
        );
    }

    #[test]
    fn a_video_in_pieces_is_joined_by_its_frame_lengths() {
        let boxed = |name: &str, body: &[u8]| {
            let size = (body.len() as u32 + 8).to_be_bytes();
            [&size[..], name.as_bytes(), body].concat()
        };
        let word = |n: u32| n.to_be_bytes();
        // 12 fotogramas de 300 bytes, cada uno una sola unidad.
        let mut mdat = Vec::new();
        for i in 0..12u8 {
            mdat.extend(word(296));
            mdat.push(0x65);
            mdat.extend([i + 1; 295]);
        }
        let entry = [vec![0; 78], boxed("avcC", &[1, 0, 0, 0, 3])].concat();
        let stsd = [&word(0)[..], &word(1), &boxed("avc1", &entry)].concat();
        let stsz = [word(0), word(300), word(12)].concat();
        let stsc = [word(0), word(1), word(1), word(12), word(1)].concat();
        let stco = [word(0), word(1), word(24)].concat();
        let stbl = [
            boxed("stsd", &stsd),
            boxed("stsz", &stsz),
            boxed("stsc", &stsc),
            boxed("stco", &stco),
        ]
        .concat();
        let trak = boxed(
            "trak",
            &boxed("mdia", &boxed("minf", &boxed("stbl", &stbl))),
        );
        let video = [
            boxed("ftyp", b"isom\0\0\0\0"),
            boxed("mdat", &mdat),
            boxed("moov", &trak),
        ]
        .concat();
        let mut disk = video[..1536].to_vec();
        disk.extend([0xEE; 512]);
        disk.extend(&video[1536..]);
        disk.resize(disk.len() + 4096, 0);
        let mut spent = 0;
        let back = mp4_join(&disk, video.len(), 512, &mut spent);
        assert_eq!(back.as_ref(), Some(&video));

        // Cuatro trozos: tres huecos ajenos.
        let mut disk = Vec::new();
        for (i, chunk) in video.chunks(512).enumerate() {
            if [1, 3, 5].contains(&i) {
                disk.extend([0xEE; 512]);
            }
            disk.extend(chunk);
        }
        disk.resize(disk.len() + 4096, 0);
        assert_eq!(mp4_join(&disk, video.len(), 512, &mut spent), None);
        assert_eq!(mp4_pieces(&disk, video.len(), 512, &mut spent), Some(video));
    }

    #[test]
    fn a_zip_in_several_pieces_is_put_back_together() {
        let mut zip = Vec::new();
        for name in [b"a", b"b", b"c"] {
            let data = [name[0]; 900];
            zip.extend(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0");
            zip.extend(crc32fast::hash(&data).to_le_bytes());
            zip.extend(900u32.to_le_bytes());
            zip.extend(900u32.to_le_bytes());
            zip.extend([1, 0, 0, 0]);
            zip.extend(name);
            zip.extend(data);
        }
        zip.extend(b"PK\x01\x02");
        zip.resize(zip.len() + 60, 0);
        let mut disk = Vec::new();
        for (i, chunk) in zip.chunks(512).enumerate() {
            if [1, 3].contains(&i) {
                disk.extend([0xEE; 512]);
            }
            disk.extend(chunk);
        }
        disk.resize(disk.len() + 4096, 0);
        let mut spent = 0;
        assert_eq!(pieces(&ZIP, &disk, zip.len(), 512, &mut spent), Some(zip));
    }
}
