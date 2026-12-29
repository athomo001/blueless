//! Vídeo MP4/MOV cortado antes de su índice (la cámara se quedó sin batería): se
//! reconstruye con la configuración de otro vídeo sano de la misma cámara, buscando los
//! fotogramas H.264 o H.265 que quedaron escritos.
// shortcut: solo el vídeo (el audio no dice dónde empieza cada muestra) y a ritmo fijo,
// sin `ctts`: con fotogramas B el orden de presentación sale alterado.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::rebuild::{child, frames, inside, number};
use crate::tr;

const MAX_FRAMES: usize = 1 << 22;

struct Model {
    stsd: Vec<u8>,
    hevc: bool,
    prefix: usize,
    timescale: u32,
    delta: u32,
    size: (u32, u32),
    /// Ninguna unidad creíble pasa de aquí.
    largest: u64,
}

fn unusable() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        tr!(
            "el vídeo de referencia no sirve: tiene que ser MP4 o MOV con H.264 o H.265",
            "the reference video cannot be used: it must be H.264 or H.265 MP4 or MOV"
        ),
    )
}

/// El `moov` de un archivo, saltando de caja en caja sin leerlo entero.
fn movie(file: &mut File) -> io::Result<Vec<u8>> {
    let size = file.metadata()?.len();
    let mut at = 0u64;
    while at + 8 <= size {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(at))?;
        let got = file.read(&mut head)?;
        let mut length = u64::from(u32::from_be_bytes(head[..4].try_into().expect("4")));
        let mut skip = 8;
        if length == 1 && got == 16 {
            length = u64::from_be_bytes(head[8..].try_into().expect("8"));
            skip = 16;
        }
        if length < skip || length > size - at {
            break;
        }
        if &head[4..8] == b"moov" && length <= 256 << 20 {
            let mut body = vec![0; (length - skip) as usize];
            file.seek(SeekFrom::Start(at + skip))?;
            file.read_exact(&mut body)?;
            return Ok(body);
        }
        at += length;
    }
    Err(unusable())
}

fn model(moov: &[u8]) -> Option<Model> {
    for (_, trak) in inside(moov).filter(|b| b.0 == b"trak") {
        let media = child(trak, "mdia")?;
        let table = child(child(media, "minf")?, "stbl")?;
        let stsd = child(table, "stsd")?;
        let Some((codec, entry)) = inside(stsd.get(8..)?).next() else {
            continue;
        };
        let (config, at, hevc) = match codec {
            b"avc1" | b"avc3" => ("avcC", 4, false),
            b"hvc1" | b"hev1" => ("hvcC", 21, true),
            _ => continue,
        };
        let prefix = 1 + usize::from(child(entry.get(78..)?, config)?.get(at)? & 3);
        let header = child(media, "mdhd")?;
        let timescale = number(header, if header.first() == Some(&1) { 20 } else { 12 }, 4)?;
        let delta = number(child(table, "stts")?, 12, 4)?;
        let track = child(trak, "tkhd")?;
        let edge = track.len().checked_sub(8)?;
        let largest = frames(moov)?.iter().map(|f| f.1 as u64).max()?;
        return Some(Model {
            stsd: stsd.to_vec(),
            hevc,
            prefix,
            timescale: u32::try_from(timescale).ok()?,
            delta: u32::try_from(delta).ok()?.max(1),
            size: (
                number(track, edge, 4)? as u32,
                number(track, edge + 4, 4)? as u32,
            ),
            largest: largest.saturating_mul(4),
        });
    }
    None
}

#[derive(Clone, Copy)]
struct Unit {
    /// Prefijo incluido.
    at: u64,
    len: u64,
    picture: bool,
    first: bool,
    key: bool,
}

/// Primer número Exp-Golomb y el siguiente, de los primeros bytes de un corte.
fn golomb(bytes: [u8; 4]) -> (u32, u32) {
    let bits = u32::from_be_bytes(bytes);
    let mut used = 0;
    let mut next = || {
        let rest = bits.checked_shl(used).unwrap_or(0);
        let zeros = rest.leading_zeros().min(15);
        let value = (rest.checked_shl(zeros).unwrap_or(0) >> (31 - zeros)).saturating_sub(1);
        used += 2 * zeros + 1;
        value
    };
    (next(), next())
}

/// Lo que hay en `at`, si tiene forma de unidad de vídeo.
fn unit(src: &mut BufReader<File>, pos: &mut u64, at: u64, end: u64, m: &Model) -> Option<Unit> {
    let mut head = [0; 12];
    let want = (end - at).min(12) as usize;
    src.seek_relative(at as i64 - *pos as i64).ok()?;
    *pos = at;
    src.read_exact(&mut head[..want]).ok()?;
    *pos += want as u64;
    let length = head[..m.prefix]
        .iter()
        .fold(0u64, |n, &b| n << 8 | u64::from(b));
    let total = m.prefix as u64 + length;
    if length < 2 || length > m.largest || at + total > end {
        return None;
    }
    let body = &head[m.prefix..];
    if body[0] & 0x80 != 0 {
        return None;
    }
    let (picture, first, key) = if m.hevc {
        let kind = body[0] >> 1;
        // Capa 0 y capa temporal presente.
        if body[0] & 1 != 0 || body[1] >> 3 != 0 || body[1] & 7 == 0 {
            return None;
        }
        match kind {
            0..=21 => (true, body[2] & 0x80 != 0, kind >= 16),
            32..=40 => (false, false, false),
            _ => return None,
        }
    } else {
        let (kind, reference) = (body[0] & 0x1F, body[0] >> 5);
        match kind {
            1 | 5 => {
                let (mb, slice) = golomb(body[1..5].try_into().expect("4"));
                if slice > 9 || mb > 1 << 17 || (kind == 5 && reference == 0) {
                    return None;
                }
                (true, mb == 0, kind == 5)
            }
            6 | 9 if reference == 0 => (false, false, false),
            7 | 8 if reference != 0 => (false, false, false),
            _ => return None,
        }
    };
    Some(Unit {
        at,
        len: total,
        picture,
        first,
        key,
    })
}

struct Frame {
    at: u64,
    len: u64,
    key: bool,
}

/// Los fotogramas enteros que hay a partir de `from`, saltando el audio intercalado.
fn scan(src: &mut BufReader<File>, from: u64, end: u64, m: &Model) -> Vec<Frame> {
    let mut out: Vec<Frame> = Vec::new();
    // Unidades sin imagen que preceden al siguiente fotograma.
    let mut pending: Option<(u64, u64)> = None;
    let mut open = false;
    let (mut at, mut pos) = (from, 0);
    if src.rewind().is_err() {
        return out;
    }
    while at + m.prefix as u64 + 2 <= end && out.len() < MAX_FRAMES && !crate::halted() {
        let Some(u) = unit(src, &mut pos, at, end, m) else {
            (pending, open) = (None, false);
            at += 1;
            continue;
        };
        at += u.len;
        if !u.picture {
            pending = Some(pending.map_or((u.at, u.len), |p| (p.0, p.1 + u.len)));
            open = false;
        } else if u.first {
            let (start, len) = pending.take().unwrap_or((u.at, 0));
            out.push(Frame {
                at: start,
                len: len + u.len,
                key: u.key,
            });
            open = true;
        } else if let Some(last) = out.last_mut().filter(|_| open) {
            last.len += u.len;
        }
    }
    out
}

fn boxed(name: &str, body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend(name.as_bytes());
    out.extend(body);
    out
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// El índice nuevo: una sola pista y todos los fotogramas seguidos desde `data`.
fn index(m: &Model, list: &[Frame], data: u64) -> io::Result<Vec<u8>> {
    let count = list.len() as u32;
    let duration = u32::try_from(u64::from(count) * u64::from(m.delta)).map_err(|_| unusable())?;
    let matrix = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];
    let mut mvhd = words(&[0, 0, 0, m.timescale, duration, 0x1_0000, 0x0100_0000, 0, 0]);
    mvhd.extend(words(&matrix));
    mvhd.extend(words(&[0, 0, 0, 0, 0, 0, 2]));
    let mut tkhd = words(&[3, 0, 0, 1, 0, duration, 0, 0, 0, 0]);
    tkhd.extend(words(&matrix));
    tkhd.extend(words(&[m.size.0, m.size.1]));
    let mdhd = words(&[0, 0, 0, m.timescale, duration, 0x55C4_0000]);
    let mut hdlr = words(&[0, 0]);
    hdlr.extend(b"vide");
    hdlr.extend([0; 13]);
    let url = boxed("url ", &words(&[1]));
    let mut dref = words(&[0, 1]);
    dref.extend(url);
    let sizes: Vec<u32> = list.iter().map(|f| f.len as u32).collect();
    let keys: Vec<u32> = (1..=count).filter(|&i| list[i as usize - 1].key).collect();
    let mut stsz = words(&[0, 0, count]);
    stsz.extend(words(&sizes));
    let mut stss = words(&[0, keys.len() as u32]);
    stss.extend(words(&keys));
    let mut co64 = words(&[0, 1]);
    co64.extend(data.to_be_bytes());
    let table = [
        boxed("stsd", &m.stsd),
        boxed("stts", &words(&[0, 1, count, m.delta])),
        boxed("stss", &stss),
        boxed("stsc", &words(&[0, 1, 1, count, 1])),
        boxed("stsz", &stsz),
        boxed("co64", &co64),
    ]
    .concat();
    let information = [
        boxed("vmhd", &words(&[1, 0, 0])),
        boxed("dinf", &boxed("dref", &dref)),
        boxed("stbl", &table),
    ]
    .concat();
    let media = [
        boxed("mdhd", &mdhd),
        boxed("hdlr", &hdlr),
        boxed("minf", &information),
    ]
    .concat();
    let track = [boxed("tkhd", &tkhd), boxed("mdia", &media)].concat();
    let movie = [boxed("mvhd", &mvhd), boxed("trak", &track)].concat();
    Ok(boxed("moov", &movie))
}

/// Escribe en `out` (nuevo: nunca sobrescribe) lo que se pueda ver de `damaged`.
/// Devuelve cuántos fotogramas salvó.
pub fn repair(damaged: &Path, reference: &Path, out: &Path) -> io::Result<usize> {
    let m = model(&movie(&mut File::open(reference)?)?).ok_or_else(unusable)?;
    let mut file = File::open(damaged)?;
    let end = file.metadata()?.len();
    let mut head = vec![0; end.min(1 << 16) as usize];
    file.read_exact(&mut head)?;
    let from = head
        .windows(4)
        .position(|w| w == b"mdat")
        .map_or(0, |at| at as u64 + 4);
    let mut src = BufReader::with_capacity(1 << 20, file);
    let list = scan(&mut src, from, end, &m);
    if list.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            tr!(
                "no se encontró ningún fotograma",
                "no video frames were found"
            ),
        ));
    }
    let target = OpenOptions::new().write(true).create_new(true).open(out)?;
    let mut target = BufWriter::new(target);
    let start = boxed("ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let total: u64 = list.iter().map(|f| f.len).sum();
    target.write_all(&start)?;
    target.write_all(&1u32.to_be_bytes())?;
    target.write_all(b"mdat")?;
    target.write_all(&(total + 16).to_be_bytes())?;
    for f in &list {
        src.seek(SeekFrom::Start(f.at))?;
        io::copy(&mut (&mut src).take(f.len), &mut target)?;
    }
    target.write_all(&index(&m, &list, start.len() as u64 + 16)?)?;
    target.flush()?;
    Ok(list.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_video_gets_its_frames_indexed_again() {
        let avcc = boxed("avcC", &[1, 100, 0, 31, 0xFF, 0xE0, 0]);
        let mut entry = vec![0; 78];
        entry.extend(avcc);
        let mut stsd = words(&[0, 1]);
        stsd.extend(boxed("avc1", &entry));
        let reference = Model {
            stsd,
            hevc: false,
            prefix: 4,
            timescale: 30,
            delta: 1,
            size: (64 << 16, 64 << 16),
            largest: 1 << 20,
        };
        // Una imagen clave, «audio» en medio, otra imagen y una cortada.
        let slice = |kind: u8| {
            let mut u = words(&[40]);
            u.extend([kind, 0x88]);
            u.extend([0x55; 38]);
            u
        };
        let mut damaged = vec![0, 0, 0, 0];
        damaged.extend(b"mdat");
        damaged.extend(slice(0x65));
        damaged.extend([0xAA; 100]);
        damaged.extend(slice(0x41));
        damaged.extend(&slice(0x41)[..20]);

        let dir = std::env::temp_dir().join(format!("blueless-mp4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (broken, good, fixed) = (dir.join("roto"), dir.join("sano"), dir.join("hecho"));
        std::fs::write(&broken, damaged).unwrap();
        let sample = [Frame {
            at: 0,
            len: 44,
            key: true,
        }];
        std::fs::write(&good, index(&reference, &sample, 0).unwrap()).unwrap();
        let count = repair(&broken, &good, &fixed);
        let moov = movie(&mut File::open(&fixed).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(count.unwrap(), 2);
        assert_eq!(frames(&moov.unwrap()).unwrap().len(), 2);
    }
}
