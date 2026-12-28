//! Rearma un archivo partido (*bifragment gap carving*, Garfinkel 2007), apartando
//! antes los clusters que ya se sabe que son de otro. Solo acepta un resultado que
//! confirmen las sumas de control del propio formato.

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
        "png" => Some((12, b"\0\0\0\0IEND\xAE\x42\x60\x82")),
        // shortcut: ZIP sin comentario final, que es lo normal en Office.
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "jar" | "apk" | "epub" => {
            Some((22, b"PK\x05\x06"))
        }
        _ => None,
    }
}

/// `claimed`: tramos (posición, longitud) de archivos ya comprobados. Sus clusters
/// no pueden ser de este, y cada uno que se aparta acerca los trozos que sí lo son.
pub fn rebuild(src: &mut dyn BlockSource, f: &Found, claimed: &[(u64, u64)]) -> Option<Vec<u8>> {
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
    if let Some(file) = join(&all, f, cluster, back, mark, &mut spent) {
        return Some(file);
    }
    let kind = match mark.len() {
        12 => &PNG,
        _ => &ZIP,
    };
    if let Some(file) = pieces(kind, &all, f.size as usize, cluster, &mut spent)
        && check(&f.path, &file) == Verdict::Verified
    {
        return Some(file);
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
    join(&quiet.concat(), f, cluster, back, mark, &mut spent)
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
