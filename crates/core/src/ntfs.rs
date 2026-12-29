//! Recuperación NTFS: barre todo el volumen en busca de registros FILE, también los
//! que dejó un formato anterior. Solo lee el origen.

use crate::tr;
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{BlockSource, salvage, u16le, u32le, u64le};

const CHUNK: usize = 1 << 20;
const INDEX_BLOCK: usize = 4096;

/// Un archivo que solo se conoce por la entrada que quedó en un índice.
#[derive(Debug, Clone, PartialEq)]
struct Listed {
    parent: (u64, u16),
    name: String,
    size: u64,
    times: (u64, u64),
}

/// Archivos vistos en los índices: (registro, secuencia) → entrada.
type Listing = HashMap<(u64, u16), Listed>;

#[derive(Default)]
struct Indexes {
    folders: Folders,
    files: Listing,
}

/// Carpetas vistas en los índices: (registro, secuencia) → padre, secuencia del
/// padre y nombre. `None` si dos entradas se contradicen.
// shortcut: un índice del formato nuevo puede coincidir en número y secuencia con
// una carpeta vieja; separar generaciones cuando se deduzca la geometría anterior.
type Folders = HashMap<(u64, u16), Option<(u64, u16, String)>>;

/// Lee un bloque `INDX`, también el hueco donde quedan las entradas borradas. De ahí
/// salen los nombres de carpetas cuyo registro ya se sobrescribió.
fn index_entries(mut block: Vec<u8>, out: &mut Indexes) {
    if !fixup(&mut block) {
        return;
    }
    // Las entradas van alineadas a 8, desde la cabecera del nodo hasta el final.
    for at in (40..block.len().saturating_sub(16 + 68)).step_by(8) {
        let entry = &block[at..];
        let len = usize::from(u16le(entry, 8));
        let key = usize::from(u16le(entry, 10));
        let name = &entry[16..];
        let chars = usize::from(name[64]);
        let space = name[65];
        // 2 es el nombre corto de DOS. El bit 28 marca que es una carpeta.
        if chars == 0
            || key != 66 + 2 * chars
            || len < 16 + key
            || len % 8 != 0
            || !matches!(space, 0 | 1 | 3)
        {
            continue;
        }
        let Some(text) = name.get(66..66 + 2 * chars) else {
            continue;
        };
        let (own, parent) = (u64le(entry, 0), u64le(name, 0));
        let low = 0xFFFF_FFFF_FFFF;
        let id = (own & low, (own >> 48) as u16);
        if u32le(name, 56) & 0x1000_0000 == 0 {
            out.files.entry(id).or_insert_with(|| Listed {
                parent: (parent & low, (parent >> 48) as u16),
                name: utf16(text),
                size: u64le(name, 48),
                times: (u64le(name, 8), u64le(name, 16)),
            });
            continue;
        }
        let found = (parent & low, (parent >> 48) as u16, utf16(text));
        out.folders
            .entry(id)
            .and_modify(|old| {
                if old.as_ref() != Some(&found) {
                    *old = None;
                }
            })
            .or_insert_with(|| Some(found.clone()));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State {
    /// Clusters libres. Sin validar el contenido todavía.
    Probable,
    /// No se pudo leer el mapa de espacio ocupado: puede estar sobrescrito.
    Unverified,
    /// Algún cluster está hoy asignado a otra cosa.
    Overwritten,
    /// Comprimido, cifrado o con *reparse point* (CompactOS, nube): aún no se sabe leer.
    Unsupported,
    /// Completo, pero hay fragmentos que se contradicen: revisar el contenido.
    Doubtful,
    /// Faltan fragmentos o el tamaño no es creíble. No se puede recuperar.
    Incomplete,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Data {
    Resident(Vec<u8>),
    /// (cluster, cantidad); `None` es un hueco *sparse*.
    Runs(Vec<(Option<u64>, u64)>),
}

/// Fechas originales de un archivo.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Times {
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
    /// FAT guarda la hora local sin decir de qué zona.
    pub(crate) local: bool,
}

/// FILETIME: centenas de nanosegundo desde 1601.
fn filetime(t: u64) -> Option<SystemTime> {
    let since = t.checked_sub(116_444_736_000_000_000)?;
    let secs = Duration::new(since / 10_000_000, (since % 10_000_000) as u32 * 100);
    UNIX_EPOCH.checked_add(secs)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Found {
    pub path: String,
    pub stream: Option<String>,
    pub size: u64,
    pub state: State,
    pub(crate) data: Data,
    pub(crate) initialized: u64,
    pub(crate) geometry: Geometry,
    /// Clusters por unidad de compresión; 0 si no está comprimido.
    pub(crate) unit: u64,
    pub times: Times,
}

impl Found {
    /// Lo que viene de una sesión guardada no debe poder romper la extracción.
    pub(crate) fn sane(&self) -> bool {
        self.geometry.cluster.is_power_of_two() && self.unit <= 256
    }

    /// Tramos del origen (posición, longitud) que ocupa el contenido.
    pub fn ranges(&self) -> Vec<(u64, u64)> {
        let Data::Runs(runs) = &self.data else {
            return Vec::new();
        };
        let g = self.geometry;
        runs.iter()
            .filter_map(|&(lcn, n)| {
                let at = lcn?.checked_mul(g.cluster)?.checked_add(g.start)?;
                Some((at, n.checked_mul(g.cluster)?))
            })
            .collect()
    }
}

/// Un tramo: cluster inicial (`None` si es disperso) y cantidad.
type Run = (Option<u64>, u64);

#[derive(Debug, Clone)]
struct Attr {
    stream: String,
    start_vcn: u64,
    last_vcn: u64,
    allocated: u64,
    size: u64,
    initialized: u64,
    flags: u16,
    unit: u64,
    data: Data,
}

struct Record {
    number: u64,
    seq: u16,
    flags: u16,
    base: (u64, u16),
    current: bool,
    /// 0 la tabla vigente y lo que no se sabe; 1, 2… tablas anteriores halladas.
    generation: u8,
    offset: u64,
    name: Option<(u64, u16, String, u8)>, // padre, secuencia del padre, nombre, espacio
    attrs: Vec<Attr>,
    reparse: bool,
    times: Times,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Geometry {
    pub(crate) start: u64,
    pub(crate) size: u64,
    pub(crate) cluster: u64,
    pub(crate) record: usize,
    pub(crate) mft: u64,
    pub(crate) mirror: u64,
}

fn geometry(src: &mut dyn BlockSource, start: u64, size: u64) -> io::Result<Option<Geometry>> {
    let Some(b) = crate::boot_sector(src, start, size) else {
        return Ok(None);
    };
    let (kind, cluster) = crate::identify(&b);
    let Some(cluster) = cluster.filter(|_| kind == crate::FsKind::Ntfs) else {
        return Ok(None);
    };
    let record = match b[64] as i8 {
        n if n < 0 => 1usize.checked_shl(u32::from(n.unsigned_abs())),
        n => (n as usize).checked_mul(cluster as usize),
    };
    let Some(record) = record.filter(|r| r.is_power_of_two() && (512..=65536).contains(r)) else {
        return Ok(None);
    };
    let Some(mft) = u64le(&b, 48).checked_mul(cluster) else {
        return Ok(None);
    };
    let mirror = u64le(&b, 56).saturating_mul(cluster);
    Ok(Some(Geometry {
        start,
        size,
        cluster,
        record,
        mft,
        mirror,
    }))
}

/// Aplica el *update sequence array*. `false` si el registro está dañado.
fn fixup(r: &mut [u8]) -> bool {
    let (at, count) = (u16le(r, 4) as usize, u16le(r, 6) as usize);
    if count == 0 || (count - 1) * 512 != r.len() || at + count * 2 > 510 {
        return false;
    }
    for i in 1..count {
        let end = i * 512 - 2;
        if r[end..end + 2] != r[at..at + 2] {
            return false;
        }
        r.copy_within(at + i * 2..at + i * 2 + 2, end);
    }
    true
}

fn utf16(b: &[u8]) -> String {
    char::decode_utf16(b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)))
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect()
}

fn runs(mut b: &[u8]) -> Option<Vec<(Option<u64>, u64)>> {
    let mut out = Vec::new();
    let mut lcn = 0i64;
    while let Some(&head) = b.first().filter(|&&h| h != 0) {
        let (len_size, off_size) = (usize::from(head & 15), usize::from(head >> 4));
        if len_size == 0 || len_size > 8 || off_size > 8 || b.len() < 1 + len_size + off_size {
            return None;
        }
        let mut raw = [0; 8];
        raw[..len_size].copy_from_slice(&b[1..1 + len_size]);
        let len = u64::from_le_bytes(raw);
        if off_size == 0 {
            out.push((None, len));
        } else {
            let negative = b[len_size + off_size] & 0x80 != 0;
            let mut raw = [if negative { 0xFF } else { 0 }; 8];
            raw[..off_size].copy_from_slice(&b[1 + len_size..1 + len_size + off_size]);
            lcn = lcn.checked_add(i64::from_le_bytes(raw))?;
            out.push((Some(u64::try_from(lcn).ok()?), len));
        }
        b = &b[1 + len_size + off_size..];
    }
    Some(out)
}

fn attribute(a: &[u8], record: &mut Record) -> Option<()> {
    let kind = u32le(a, 0);
    let name_len = usize::from(*a.get(9)?) * 2;
    let stream = utf16(a.get(usize::from(u16le(a, 10))..)?.get(..name_len)?);
    let resident = *a.get(8)? == 0;
    let content = || {
        let (len, at) = (
            u32le(a.get(16..20)?, 0) as usize,
            usize::from(u16le(a.get(20..22)?, 0)),
        );
        a.get(at..)?.get(..len)
    };
    match kind {
        0x10 if resident => {
            let c = content()?;
            record.times = Times {
                created: filetime(u64le(c.get(..8)?, 0)),
                modified: filetime(u64le(c.get(8..16)?, 0)),
                local: false,
            };
        }
        0x30 if resident => {
            let c = content()?;
            let name = c.get(66..66 + usize::from(*c.get(64)?) * 2)?;
            let space = c[65];
            // Preferir el nombre largo al 8.3 (espacio 2).
            if record.name.as_ref().is_none_or(|n| n.3 == 2) {
                let parent = u64le(c, 0);
                record.name = Some((
                    parent & 0xFFFF_FFFF_FFFF,
                    (parent >> 48) as u16,
                    utf16(name),
                    space,
                ));
            }
        }
        0x80 if resident => {
            let c = content()?;
            let size = c.len() as u64;
            record.attrs.push(Attr {
                stream,
                start_vcn: 0,
                last_vcn: 0,
                allocated: 0,
                size,
                initialized: size,
                flags: 0,
                unit: 0,
                data: Data::Resident(c.to_vec()),
            });
        }
        0x80 => {
            if a.len() < 64 {
                return None;
            }
            record.attrs.push(Attr {
                stream,
                start_vcn: u64le(a, 16),
                last_vcn: u64le(a, 24),
                allocated: u64le(a, 40),
                size: u64le(a, 48),
                initialized: u64le(a, 56),
                flags: u16le(a, 12),
                unit: 1u64 << u16le(a, 34).min(8),
                data: Data::Runs(runs(a.get(usize::from(u16le(a, 32))..)?)?),
            });
        }
        0xC0 => record.reparse = true,
        _ => {}
    }
    Some(())
}

fn parse(mut r: Vec<u8>, offset: u64) -> Option<Record> {
    if &r[..4] != b"FILE" || !fixup(&mut r) {
        return None;
    }
    let base = u64le(&r, 32);
    let mut record = Record {
        number: u64::from(u32le(&r, 44)),
        seq: u16le(&r, 16),
        flags: u16le(&r, 22),
        base: (base & 0xFFFF_FFFF_FFFF, (base >> 48) as u16),
        current: false,
        generation: 0,
        offset,
        name: None,
        attrs: Vec::new(),
        reparse: false,
        times: Times::default(),
    };
    let mut at = usize::from(u16le(&r, 20));
    while at + 24 <= r.len() && u32le(&r, at) != 0xFFFF_FFFF {
        let len = u32le(&r, at + 4) as usize;
        if len < 24 || len > r.len() - at {
            break;
        }
        // Un atributo dañado se ignora; el resto del registro sigue sirviendo.
        let _ = attribute(&r[at..at + len], &mut record);
        at += len;
    }
    Some(record)
}

/// Lee por bloques; si un bloque falla, reintenta por sector y salta los ilegibles.
fn scan_records(
    src: &mut dyn BlockSource,
    g: &Geometry,
    ranges: &[(u64, u64)],
    indexes: &mut Indexes,
    progress: &mut dyn FnMut(u64, u64),
) -> (Vec<Record>, u64) {
    let mut out = Vec::new();
    let mut unreadable = 0;
    let mut buf = vec![0; CHUNK + g.record.max(INDEX_BLOCK)];
    let total: u64 = ranges.iter().map(|r| r.1).sum();
    let mut done = 0;
    for &(from, len) in ranges {
        let (mut pos, stop) = (from, from + len);
        while pos < stop && !crate::halted() {
            let take = ((stop - pos) as usize).min(buf.len());
            let chunk = &mut buf[..take];
            let mut bad = Vec::new();
            salvage(src, g.start + pos, chunk, &mut bad);
            // La cola solapa con el bloque siguiente: no contar dos veces.
            let end = g.start + pos + CHUNK as u64;
            unreadable += bad
                .iter()
                .map(|&(at, len)| (at + len).min(end).saturating_sub(at))
                .sum::<u64>();
            for at in (0..take.min(CHUNK)).step_by(512) {
                if at + g.record <= take && &chunk[at..at + 4] == b"FILE" {
                    out.extend(parse(chunk[at..at + g.record].to_vec(), pos + at as u64));
                }
                if at + INDEX_BLOCK <= take && &chunk[at..at + 4] == b"INDX" {
                    index_entries(chunk[at..at + INDEX_BLOCK].to_vec(), indexes);
                }
            }
            done += (stop - pos).min(CHUNK as u64);
            pos += CHUNK as u64;
            progress(done, total);
        }
    }
    (out, unreadable)
}

/// Solo la tabla de archivos vigente: donde la ponga su propio registro 0.
fn current_mft(
    src: &mut dyn BlockSource,
    g: &Geometry,
    progress: &mut dyn FnMut(u64, u64),
) -> (Vec<Record>, u64) {
    let zero = [g.mft, g.mirror].iter().find_map(|&at| {
        let mut raw = vec![0; g.record];
        src.read_at(g.start.checked_add(at)?, &mut raw).ok()?;
        parse(raw, at).filter(|r| r.number == 0)
    });
    let Some(zero) = zero else {
        return (Vec::new(), 0);
    };
    let mut records = vec![zero];
    let mut read: Vec<(u64, u64)> = Vec::new();
    let mut unreadable = 0;
    // Una MFT muy fragmentada reparte sus tramos en registros que están en ella misma.
    loop {
        let next: Vec<(u64, u64)> = mft_runs(&records, 0)
            .iter()
            .filter_map(|&(lcn, count)| {
                let from = lcn?.checked_mul(g.cluster).filter(|&f| f < g.size)?;
                Some((from, count.saturating_mul(g.cluster).min(g.size - from)))
            })
            .filter(|r| !read.contains(r))
            .collect();
        if next.is_empty() {
            break;
        }
        let (more, lost) = scan_records(src, g, &next, &mut Indexes::default(), progress);
        // El primer registro suelto ya viene dentro del primer tramo.
        if read.is_empty() {
            records.clear();
        }
        records.extend(more);
        unreadable += lost;
        read.extend(next);
        if records.first().is_none_or(|r| r.number != 0) {
            break;
        }
    }
    (records, unreadable)
}

fn read_runs(
    src: &mut dyn BlockSource,
    g: &Geometry,
    runs: &[(Option<u64>, u64)],
    size: u64,
    initialized: u64,
    out: &mut dyn Write,
) -> io::Result<u64> {
    let incomplete = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            tr!(
                "ubicación fuera del volumen o incompleta",
                "location outside the volume or incomplete"
            ),
        )
    };
    let mut buf = vec![0; CHUNK];
    let mut done = 0;
    let mut bad = Vec::new();
    for &(lcn, count) in runs {
        let mut left = count
            .checked_mul(g.cluster)
            .ok_or_else(incomplete)?
            .min(size - done);
        let mut at = match lcn {
            Some(l) => Some(
                l.checked_mul(g.cluster)
                    .filter(|&o| o.checked_add(left).is_some_and(|e| e <= g.size))
                    .ok_or_else(incomplete)?,
            ),
            None => None,
        };
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            buf[..n].fill(0);
            if let Some(a) = at.as_mut() {
                // Lo posterior a `initialized` son ceros, aunque el disco tenga otra cosa.
                let valid = initialized.saturating_sub(done).min(n as u64) as usize;
                salvage(src, g.start + *a, &mut buf[..valid], &mut bad);
                *a += n as u64;
            }
            out.write_all(&buf[..n])?;
            done += n as u64;
            left -= n as u64;
        }
    }
    let lost = bad.iter().map(|&(_, len)| len).sum();
    if done == size {
        Ok(lost)
    } else {
        Err(incomplete())
    }
}

/// Mapa de clusters ocupados hoy, leído de `$Bitmap` (registro 6). El segundo valor
/// indica si se leyó entero.
fn bitmap(src: &mut dyn BlockSource, g: &Geometry, records: &[Record]) -> (Vec<u8>, bool) {
    let six = records
        .iter()
        .find(|r| r.offset == g.mft.saturating_add(6 * g.record as u64));
    let mut out = Vec::new();
    let mut complete = false;
    if let Some(a) = six.and_then(|r| r.attrs.iter().find(|a| a.stream.is_empty())) {
        // Un byte por cada 8 clusters: nunca más grande que esto.
        if let Data::Runs(r) = &a.data
            && a.size <= g.size / g.cluster / 8 + 4096
        {
            match read_runs(src, g, r, a.size, a.initialized, &mut out) {
                Ok(lost) => complete = lost == 0,
                Err(_) => out.clear(),
            }
        }
    }
    (out, complete)
}

fn is_base(r: &Record) -> bool {
    r.base == (0, 0)
}

/// Marca los registros que pertenecen a la MFT vigente; el resto son restos.
/// `false` si no se pudo saber dónde está la MFT.
fn mark_current(g: &Geometry, records: &mut [Record]) -> bool {
    // Registro 0; si está dañado, su copia en $MFTMirr.
    let zero = [g.mft, g.mirror]
        .iter()
        .find_map(|&at| records.iter().position(|r| r.offset == at && r.number == 0));
    let Some(zero) = zero else { return false };
    let parts = mft_runs(records, zero);
    for r in records.iter_mut() {
        r.current = parts.iter().any(|&(lcn, count)| {
            let start = lcn.and_then(|l| l.checked_mul(g.cluster));
            start.is_some_and(|s| r.offset >= s && r.offset - s < count.saturating_mul(g.cluster))
        });
    }
    !parts.is_empty()
}

/// Tramos de la MFT según el registro `zero` y sus extensiones.
fn mft_runs(records: &[Record], zero: usize) -> Vec<Run> {
    let seq = records[zero].seq;
    let mut parts: Vec<(u64, &[Run])> = records
        .iter()
        .enumerate()
        .filter(|(i, r)| *i == zero || (r.base == (0, seq) && r.number < 24))
        .flat_map(|(_, r)| &r.attrs)
        .filter(|a| a.stream.is_empty())
        .filter_map(|a| match &a.data {
            Data::Runs(runs) => Some((a.start_vcn, runs.as_slice())),
            Data::Resident(_) => None,
        })
        .collect();
    parts.sort_by_key(|p| p.0);
    parts.iter().flat_map(|p| p.1.iter().copied()).collect()
}

fn path_of(
    records: &[Record],
    by_number: &HashMap<u64, Vec<usize>>,
    folders: &Folders,
    i: usize,
) -> String {
    let Some((parent, seq, name, _)) = &records[i].name else {
        return String::new();
    };
    let (mut parent, mut seq) = (*parent, *seq);
    let mut parts = vec![name.clone()];
    let mut seen = HashSet::from([records[i].number]);
    while parent != 5 {
        // La secuencia sube al borrar, así que un padre borrado tiene seq + 1.
        let record = by_number.get(&parent).and_then(|c| {
            c.iter().map(|&p| &records[p]).find(|r| {
                // El padre debe ser de la misma generación que el hijo.
                r.current == records[i].current
                    && r.generation == records[i].generation
                    && r.flags & 2 != 0
                    && (r.seq == seq || (r.flags & 1 == 0 && r.seq == seq.wrapping_add(1)))
            })
        });
        let next = record
            .and_then(|r| r.name.as_ref())
            .map(|(p, s, n, _)| (*p, *s, n.clone()))
            // Sin su registro, el índice de la carpeta de arriba aún puede nombrarla.
            .or_else(|| folders.get(&(parent, seq)).cloned().flatten());
        match next.filter(|_| seen.insert(parent) && parts.len() < 128) {
            Some((up, up_seq, name)) => {
                parts.push(name);
                (parent, seq) = (up, up_seq);
            }
            None => {
                parts.push(format!("_huerfanos_{parent}"));
                break;
            }
        }
    }
    parts.reverse();
    parts.join("/")
}

/// Dónde y con qué cluster se escribió una tabla anterior.
#[derive(Clone, Copy)]
struct Older {
    cluster: u64,
    /// Inicio de aquel volumen, en bytes desde el principio del origen.
    start: u64,
}

/// El cluster con que se escribió un registro: lo delata cualquier atributo suyo.
fn own_cluster(r: &Record) -> Option<u64> {
    r.attrs.iter().find_map(|a| {
        let clusters = a.last_vcn.wrapping_add(1);
        let sized = a.start_vcn == 0 && a.flags == 0 && a.allocated > 0 && clusters > 0;
        let c = sized.then(|| a.allocated / clusters)?;
        (c.is_power_of_two() && (512..=2 << 20).contains(&c)).then_some(c)
    })
}

/// Busca los registros 0 de tablas anteriores: su primer tramo dice dónde empezaba
/// aquel volumen (01 §20 C). Marca los registros que caen en cada una.
fn older_tables(g: &Geometry, records: &mut [Record]) -> Vec<Older> {
    let mut out = Vec::new();
    for zero in 0..records.len() {
        let r = &records[zero];
        let named = r.name.as_ref().is_some_and(|n| n.2 == "$MFT");
        if r.current || r.number != 0 || !named || out.len() == 250 {
            continue;
        }
        let Some(cluster) = own_cluster(r) else {
            continue;
        };
        let parts = mft_runs(records, zero);
        let Some(&(Some(first), _)) = parts.first() else {
            continue;
        };
        let at = g.start.saturating_add(r.offset);
        let Some(start) = first.checked_mul(cluster).and_then(|b| at.checked_sub(b)) else {
            continue;
        };
        out.push(Older { cluster, start });
        let generation = out.len() as u8;
        for r in records.iter_mut().filter(|r| !r.current) {
            let pos = g.start.saturating_add(r.offset);
            let inside = parts.iter().any(|&(lcn, count)| {
                let from = lcn.and_then(|l| l.checked_mul(cluster)?.checked_add(start));
                from.is_some_and(|f| pos >= f && pos - f < count.saturating_mul(cluster))
            });
            if inside {
                r.generation = generation;
            }
        }
    }
    out
}

/// La geometría con la que hay que leer el contenido de un registro.
fn geometry_of(g: &Geometry, older: &[Older], r: &Record) -> Geometry {
    if r.current {
        return *g;
    }
    let end = g.start.saturating_add(g.size);
    match r
        .generation
        .checked_sub(1)
        .and_then(|i| older.get(usize::from(i)))
    {
        Some(o) => Geometry {
            start: o.start,
            size: end.saturating_sub(o.start),
            cluster: o.cluster,
            ..*g
        },
        // Sin su registro 0, se supone el mismo inicio y vale su propio cluster.
        None => Geometry {
            cluster: own_cluster(r).unwrap_or(g.cluster),
            ..*g
        },
    }
}

fn listed_path(folders: &Folders, listed: &Listed) -> String {
    let (mut parent, mut seq) = listed.parent;
    let mut parts = vec![listed.name.clone()];
    while parent != 5 && parts.len() < 128 {
        let Some(Some((up, up_seq, name))) = folders.get(&(parent, seq)) else {
            parts.push(format!("_huerfanos_{parent}"));
            break;
        };
        parts.push(name.clone());
        (parent, seq) = (*up, *up_seq);
    }
    parts.reverse();
    parts.join("/")
}

/// Une los fragmentos de un flujo. Devuelve los tramos, si está completo y si
/// sobró algún fragmento que contradice a los elegidos.
fn assemble(group: &[&Attr], cluster: u64) -> (Data, bool, bool) {
    let first = group[0];
    if let Data::Resident(d) = &first.data {
        return (Data::Resident(d.clone()), true, group.len() > 1);
    }
    let mut runs = Vec::new();
    let mut next = 0u64;
    let mut conflict = false;
    for a in group {
        let Data::Runs(r) = &a.data else {
            conflict = true;
            continue;
        };
        let count = r.iter().fold(0u64, |n, x| n.saturating_add(x.1));
        if a.start_vcn == next && a.last_vcn.wrapping_add(1) == next.saturating_add(count) {
            next = next.saturating_add(count);
            runs.extend_from_slice(r);
        } else {
            conflict = true;
        }
    }
    let complete = next.saturating_mul(cluster) >= first.size && first.start_vcn == 0;
    (Data::Runs(runs), complete, conflict)
}

/// Resultado de un escaneo, con lo que no se pudo comprobar.
#[derive(Debug)]
pub struct Scan {
    pub found: Vec<Found>,
    /// Bytes del volumen que no se pudieron leer: puede faltar algún archivo.
    pub unreadable: u64,
    /// No se localizó la MFT: la lista puede incluir archivos que no están borrados.
    pub mft_unknown: bool,
    /// Los restos apuntan a otro tamaño de cluster: su contenido saldría mal.
    pub other_cluster: Option<u64>,
    /// Tramos (posición, longitud) que hoy ocupan archivos vivos.
    pub allocated: Vec<(u64, u64)>,
}

/// Tramos ocupados del volumen a partir de una pregunta por cluster.
pub(crate) fn allocated(g: &Geometry, used: impl Fn(u64) -> bool) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    for c in 0..g.size / g.cluster {
        if !used(c) {
            continue;
        }
        let at = g.start + c * g.cluster;
        match out.last_mut() {
            Some((from, len)) if *from + *len == at => *len += g.cluster,
            _ => out.push((at, g.cluster)),
        }
    }
    out
}

/// Vota el tamaño de cluster que usaban los registros que no son de la MFT vigente.
fn other_cluster(records: &[Record], cluster: u64) -> Option<u64> {
    let mut votes: HashMap<u64, u32> = HashMap::new();
    for r in records.iter().filter(|r| !r.current) {
        for a in &r.attrs {
            let clusters = a.last_vcn.wrapping_add(1);
            if a.start_vcn == 0 && a.flags == 0 && a.allocated > 0 && clusters > 0 {
                *votes.entry(a.allocated / clusters).or_default() += 1;
            }
        }
    }
    let best = votes.into_iter().max_by_key(|v| v.1)?.0;
    Some(best).filter(|&b| b != cluster && b.is_power_of_two())
}

/// Tramos ocupados de un volumen, sin escanearlo: solo su `$Bitmap`.
pub fn in_use(src: &mut dyn BlockSource, start: u64, size: u64) -> io::Result<Vec<(u64, u64)>> {
    let size = size.min(src.len().saturating_sub(start));
    let unreadable = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            tr!("mapa de ocupación ilegible", "unreadable allocation map"),
        )
    };
    let g = geometry(src, start, size)?.ok_or_else(unreadable)?;
    let at = g.mft.saturating_add(6 * g.record as u64);
    let mut raw = vec![0; g.record];
    src.read_at(start.saturating_add(at), &mut raw)?;
    let record = parse(raw, at).ok_or_else(unreadable)?;
    let (used, complete) = bitmap(src, &g, &[record]);
    if !complete {
        return Err(unreadable());
    }
    let mut out = allocated(&g, |c| {
        used.get((c / 8) as usize)
            .is_some_and(|b| b & (1 << (c % 8)) != 0)
    });
    // La copia del sector de arranque, al final.
    out.push((start + size.saturating_sub(4096), size.min(4096)));
    Ok(out)
}

/// Archivos borrados o de un formato anterior en el volumen que empieza en `start`.
/// Recorre el volumen entero.
pub fn scan(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    scan_with(src, start, size, Pass::Full, progress)
}

/// Solo lo borrado que sigue en la tabla de archivos vigente: segundos, no horas.
pub fn quick(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    scan_with(src, start, size, Pass::Quick, progress)
}

/// La zona de la MFT: tras un formateo, ahí suelen seguir los registros antiguos
/// con sus nombres y carpetas. Lo primero que hay que mirar.
pub fn nearby(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    scan_with(src, start, size, Pass::Nearby, progress)
}

// Un millón de registros.
const NEARBY: u64 = 1 << 30;

#[derive(Clone, Copy)]
enum Pass {
    Quick,
    Nearby,
    Full,
}

fn scan_with(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    pass: Pass,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    let size = size.min(src.len().saturating_sub(start));
    let Some(g) = geometry(src, start, size)? else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            tr!(
                "no es un volumen NTFS legible",
                "not a readable NTFS volume"
            ),
        ));
    };
    let mut indexes = Indexes::default();
    let (mut records, unreadable) = match pass {
        Pass::Quick => current_mft(src, &g, progress),
        Pass::Nearby => {
            let from = g.mft.min(g.size);
            let zone = [(from, NEARBY.min(g.size - from))];
            scan_records(src, &g, &zone, &mut indexes, progress)
        }
        Pass::Full => scan_records(src, &g, &[(0, g.size)], &mut indexes, progress),
    };
    let mft_unknown = !mark_current(&g, &mut records);
    let (used, complete_bitmap) = bitmap(src, &g, &records);
    let older = older_tables(&g, &mut records);
    let other_cluster = other_cluster(&records, g.cluster);
    let taken_now = allocated(&g, |c| {
        used.get((c / 8) as usize)
            .is_some_and(|b| b & (1 << (c % 8)) != 0)
    });

    let mut by_number: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut extensions: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        if is_base(r) {
            by_number.entry(r.number).or_default().push(i);
        } else {
            extensions.entry(r.base.0).or_default().push(i);
        }
    }
    let belongs = |records: &[Record], base: usize, e: usize| {
        let (b, x) = (&records[base], &records[e]);
        x.current == b.current && (x.base.1 == b.seq || x.base.1.wrapping_add(1) == b.seq)
    };
    // El nombre puede vivir en un registro de extensión.
    for i in 0..records.len() {
        if is_base(&records[i]) && records[i].name.is_none() {
            let name = extensions
                .get(&records[i].number)
                .into_iter()
                .flatten()
                .filter(|&&e| belongs(&records, i, e))
                .find_map(|&e| records[e].name.clone());
            records[i].name = name;
        }
    }

    let mut found = Vec::new();
    for (i, r) in records.iter().enumerate() {
        let live = r.current && r.flags & 1 != 0;
        // Fuera: vivos, extensiones, carpetas y archivos internos de NTFS (< 24).
        if live || !is_base(r) || r.number < 24 || r.name.is_none() {
            continue;
        }
        let mut attrs: Vec<&Attr> = r.attrs.iter().collect();
        let mut reparse = r.reparse;
        for &e in extensions.get(&r.number).into_iter().flatten() {
            if belongs(&records, i, e) {
                attrs.extend(&records[e].attrs);
                reparse |= records[e].reparse;
            }
        }
        // Orden estable: ante dos fragmentos iguales gana el del registro base.
        attrs.sort_by(|a, b| (&a.stream, a.start_vcn).cmp(&(&b.stream, b.start_vcn)));
        let wof = attrs.iter().any(|a| a.stream == "WofCompressedData");
        let path = path_of(&records, &by_number, &indexes.folders, i);
        let geometry = geometry_of(&g, &older, r);
        for group in attrs.chunk_by(|a, b| a.stream == b.stream) {
            let first = group[0];
            let (data, complete, conflict) = assemble(group, geometry.cluster);
            // Con otra geometría los números de cluster no son los de hoy: en bytes.
            let taken = match &data {
                Data::Runs(runs) => runs.iter().any(|&(lcn, count)| {
                    let at = lcn
                        .and_then(|l| l.checked_mul(geometry.cluster)?.checked_add(geometry.start));
                    at.is_some_and(|at| {
                        let end = at.saturating_add(count.saturating_mul(geometry.cluster));
                        let i = taken_now.partition_point(|&(from, n)| from + n <= at);
                        taken_now.get(i).is_some_and(|&(from, _)| from < end)
                    })
                }),
                Data::Resident(_) => false,
            };
            // Bits de atributo: 0x0001 LZNT1, 0x00FF otra compresión, 0x4000 cifrado.
            let packed = first.flags & 0xFF == 1 && first.unit > 1;
            let other = first.flags & 0x4000 != 0 || (first.flags & 0xFF != 0 && !packed);
            let state = if other || reparse || wof {
                State::Unsupported
            } else if !complete || first.size > geometry.size {
                State::Incomplete
            } else if taken {
                State::Overwritten
            } else if conflict {
                State::Doubtful
            } else if !complete_bitmap && matches!(data, Data::Runs(_)) {
                State::Unverified
            } else {
                State::Probable
            };
            found.push(Found {
                path: path.clone(),
                stream: Some(first.stream.clone()).filter(|s| !s.is_empty()),
                size: first.size,
                state,
                data,
                initialized: first.initialized,
                geometry,
                unit: if packed { first.unit } else { 0 },
                times: r.times,
            });
        }
    }
    // Lo que solo queda en un índice: se sabe el nombre y el tamaño, no dónde estaba.
    for (&(number, seq), listed) in &indexes.files {
        let known = by_number.get(&number).is_some_and(|c| {
            c.iter()
                .any(|&i| records[i].seq == seq || records[i].seq == seq.wrapping_add(1))
        });
        if known || number < 24 {
            continue;
        }
        found.push(Found {
            path: listed_path(&indexes.folders, listed),
            stream: None,
            size: listed.size,
            state: State::Incomplete,
            data: Data::Runs(Vec::new()),
            initialized: 0,
            geometry: g,
            unit: 0,
            times: Times {
                created: filetime(listed.times.0),
                modified: filetime(listed.times.1),
                local: false,
            },
        });
    }
    found.sort_by(|a, b| (&a.path, &a.stream).cmp(&(&b.path, &b.stream)));
    Ok(Scan {
        found,
        unreadable,
        mft_unknown,
        other_cluster,
        allocated: taken_now,
    })
}

/// Escribe el contenido de un hallazgo.
/// Devuelve cuántos bytes eran ilegibles y quedaron a ceros.
pub fn extract(src: &mut dyn BlockSource, f: &Found, out: &mut dyn Write) -> io::Result<u64> {
    if matches!(f.state, State::Incomplete | State::Unsupported) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            tr!("incompleto o no soportado", "incomplete or unsupported"),
        ));
    }
    match &f.data {
        Data::Resident(d) => out.write_all(d).map(|()| 0),
        Data::Runs(runs) if f.unit > 0 => read_compressed(src, f, runs, out),
        Data::Runs(runs) => read_runs(src, &f.geometry, runs, f.size, f.initialized, out),
    }
}

/// Cada unidad va entera sin comprimir, entera a ceros (hueco) o comprimida al
/// principio y con un hueco detrás.
fn read_compressed(
    src: &mut dyn BlockSource,
    f: &Found,
    runs: &[Run],
    out: &mut dyn Write,
) -> io::Result<u64> {
    let g = &f.geometry;
    let bad_data = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            tr!("compresión dañada", "damaged compression"),
        )
    };
    let unit_bytes = f.unit.checked_mul(g.cluster).ok_or_else(bad_data)?;
    if unit_bytes > 1 << 21 {
        return Err(bad_data());
    }
    let mut runs = runs.iter().copied();
    let mut current: Run = (None, 0);
    let (mut done, mut lost) = (0, 0);
    while done < f.size {
        // Clusters asignados de esta unidad.
        let mut parts: Vec<Run> = Vec::new();
        let (mut left, mut real) = (f.unit, 0);
        while left > 0 {
            if current.1 == 0 {
                current = runs.next().ok_or_else(bad_data)?;
                continue;
            }
            let n = current.1.min(left);
            if let Some(lcn) = current.0 {
                parts.push((Some(lcn), n));
                real += n;
                current.0 = lcn.checked_add(n);
            }
            current.1 -= n;
            left -= n;
        }
        let mut raw = Vec::new();
        let bytes = real * g.cluster;
        if real > 0 {
            lost += read_runs(src, g, &parts, bytes, bytes, &mut raw)?;
        }
        let mut plain = if real == 0 || real == f.unit {
            raw
        } else {
            crate::lznt1::decompress(&raw, unit_bytes as usize).ok_or_else(bad_data)?
        };
        plain.resize(unit_bytes as usize, 0);
        // Lo posterior a `initialized` son ceros.
        let valid = f.initialized.saturating_sub(done).min(unit_bytes) as usize;
        plain[valid..].fill(0);
        let n = unit_bytes.min(f.size - done);
        out.write_all(&plain[..n as usize])?;
        done += n;
    }
    Ok(lost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_runs() {
        assert_eq!(
            runs(&[0x31, 8, 0x48, 0xD8, 1, 0]),
            Some(vec![(Some(120_904), 8)])
        );
        // Segundo salto negativo y un hueco.
        assert_eq!(
            runs(&[0x11, 4, 0x40, 0x11, 4, 0xE0, 0x01, 2, 0]),
            Some(vec![(Some(64), 4), (Some(32), 4), (None, 2)])
        );
        for hostile in [&[0x99, 1][..], &[0x11, 1, 0xFF, 0], &[0x11, 1]] {
            assert_eq!(runs(hostile), None);
        }
    }

    /// Falla toda lectura que toque uno de los sectores marcados como malos.
    struct Mem(Vec<u8>, Vec<u64>);
    impl BlockSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            let end = offset + buf.len() as u64;
            if self.1.iter().any(|&s| s < end && offset < s + 512) {
                return Err(io::Error::other("sector ilegible"));
            }
            buf.copy_from_slice(&self.0[offset as usize..][..buf.len()]);
            Ok(())
        }
    }

    /// Registro de 1024 bytes con un atributo residente o no residente por entrada.
    fn record(number: u32, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0; 1024];
        r[..8].copy_from_slice(&[b'F', b'I', b'L', b'E', 48, 0, 3, 0]);
        r[16] = 1;
        r[20] = 56;
        r[22] = 1; // en uso
        r[44..48].copy_from_slice(&number.to_le_bytes());
        let mut at = 56;
        for a in attrs {
            r[at..at + a.len()].copy_from_slice(a);
            at += a.len();
        }
        r[at..at + 4].copy_from_slice(&[0xFF; 4]);
        r
    }

    fn resident(kind: u32, content: &[u8]) -> Vec<u8> {
        let mut a = vec![0; (24 + content.len()).next_multiple_of(8)];
        a[..4].copy_from_slice(&kind.to_le_bytes());
        let len = a.len() as u32;
        a[4..8].copy_from_slice(&len.to_le_bytes());
        a[16..20].copy_from_slice(&(content.len() as u32).to_le_bytes());
        a[20] = 24;
        a[24..24 + content.len()].copy_from_slice(content);
        a
    }

    fn non_resident(runs: &[u8], size: u64) -> Vec<u8> {
        let mut a = vec![0; 80];
        a[..4].copy_from_slice(&0x80u32.to_le_bytes());
        a[4] = 80;
        a[8] = 1;
        a[32] = 64;
        a[48..56].copy_from_slice(&size.to_le_bytes());
        a[56..64].copy_from_slice(&size.to_le_bytes());
        a[64..64 + runs.len()].copy_from_slice(runs);
        let clusters: u64 = super::runs(runs).unwrap().iter().map(|r| r.1).sum();
        a[24..32].copy_from_slice(&clusters.wrapping_sub(1).to_le_bytes());
        a
    }

    fn file_name(name: &str) -> Vec<u8> {
        let mut c = vec![0; 66];
        c[0] = 5; // en la raíz
        c[64] = name.len() as u8;
        c.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        resident(0x30, &c)
    }

    #[test]
    fn a_bad_sector_loses_only_itself() {
        let mut img = vec![0; 128 * 1024];
        img[3..11].copy_from_slice(b"NTFS    ");
        img[12] = 2;
        img[13] = 8;
        img[48] = 4;
        img[64] = 0xF6;
        img[16384..17408].copy_from_slice(&record(0, &[non_resident(&[0x11, 2, 4, 0], 8192)]));
        let old = record(
            40,
            &[file_name("foto.bin"), non_resident(&[0x11, 2, 20, 0], 8192)],
        );
        img[65536..66560].copy_from_slice(&old);
        img[81920..90112].fill(7);
        // Sector malo en medio del archivo; el arranque principal también, hay copia.
        let backup = img[..512].to_vec();
        img[128 * 1024 - 512..].copy_from_slice(&backup);
        let mut src = Mem(img, vec![0, 81920 + 1024]);

        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        // Sin $Bitmap legible no se puede afirmar que esté libre.
        assert_eq!(found[0].state, State::Unverified);
        let mut out = Vec::new();
        assert_eq!(extract(&mut src, &found[0], &mut out).unwrap(), 512);
        assert_eq!(out.len(), 8192);
        assert!(out[1024..1536].iter().all(|&b| b == 0));
        assert!(out[..1024].iter().chain(&out[1536..]).all(|&b| b == 7));
    }

    /// Volumen vacío de 128 KiB con la MFT en el cluster 4 y un registro viejo aparte.
    fn volume_with(attrs: &[Vec<u8>]) -> Mem {
        let mut img = vec![0; 128 * 1024];
        img[3..11].copy_from_slice(b"NTFS    ");
        img[12] = 2;
        img[13] = 8;
        img[48] = 4;
        img[64] = 0xF6;
        img[16384..17408].copy_from_slice(&record(0, &[non_resident(&[0x11, 2, 4, 0], 8192)]));
        let mut all = vec![file_name("x.bin")];
        all.extend_from_slice(attrs);
        img[65536..66560].copy_from_slice(&record(40, &all));
        Mem(img, Vec::new())
    }

    #[test]
    fn a_folder_without_record_is_named_by_the_index() {
        let mut name = vec![0; 66];
        name[0] = 30; // dentro de la carpeta 30, cuyo registro no existe
        name[6] = 1;
        name[64] = 5;
        name.extend("x.bin".encode_utf16().flat_map(u16::to_le_bytes));
        let mut img = volume_with(&[]);
        let file = record(40, &[resident(0x30, &name), resident(0x80, b"hola")]);
        img.0[65536..66560].copy_from_slice(&file);
        let path = |img: &[u8]| {
            let mut src = Mem(img.to_vec(), Vec::new());
            let len = src.len();
            scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found[0]
                .path
                .clone()
        };
        assert_eq!(path(&img.0), "_huerfanos_30/x.bin");

        // La entrada queda en el hueco de un índice de la raíz.
        let block = &mut img.0[98304..][..4096];
        block[..8].copy_from_slice(&[b'I', b'N', b'D', b'X', 40, 0, 9, 0]);
        let entry = &mut block[64..];
        entry[0] = 30;
        entry[6] = 1;
        entry[8] = 96; // largo de la entrada
        entry[10] = 76; // y de su clave: 66 + 2 × 5
        entry[16] = 5; // padre: la raíz
        entry[16 + 56..][..4].copy_from_slice(&0x1000_0000u32.to_le_bytes());
        entry[16 + 64] = 5;
        entry[16 + 65] = 1;
        for (i, unit) in "Fotos".encode_utf16().enumerate() {
            entry[16 + 66 + 2 * i..][..2].copy_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(path(&img.0), "Fotos/x.bin");
    }

    fn only_state(mut src: Mem) -> State {
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        assert_eq!(found.len(), 1);
        let mut out = Vec::new();
        let state = found[0].state;
        let refused = matches!(state, State::Incomplete | State::Unsupported);
        assert_eq!(extract(&mut src, &found[0], &mut out).is_err(), refused);
        state
    }

    #[test]
    fn never_returns_false_content_as_good() {
        // Falta el primer fragmento: antes salía un archivo vacío "recuperado".
        let mut tail = non_resident(&[0x11, 1, 20, 0], 4096);
        tail[16] = 5;
        tail[24] = 5;
        assert_eq!(only_state(volume_with(&[tail])), State::Incomplete);
        // Faltan clusters para el tamaño declarado.
        let short = non_resident(&[0x11, 1, 20, 0], 8192);
        assert_eq!(only_state(volume_with(&[short])), State::Incomplete);
        // Tamaño mayor que el volumen: llenaría el destino.
        let huge = non_resident(&[0x04, 0, 0, 0, 1, 0], 1 << 36);
        assert_eq!(only_state(volume_with(&[huge])), State::Incomplete);
        // Reparse point (CompactOS, nube): los ceros no son el contenido.
        let sparse = non_resident(&[0x01, 1, 0], 4096);
        let reparse = resident(0xC0, &[0; 8]);
        assert_eq!(
            only_state(volume_with(&[sparse, reparse])),
            State::Unsupported
        );
        // Dos fragmentos que reclaman el mismo sitio.
        let a = non_resident(&[0x11, 1, 20, 0], 4096);
        let b = non_resident(&[0x11, 1, 21, 0], 4096);
        let state = only_state(volume_with(&[a, b]));
        assert!(matches!(state, State::Doubtful), "{state:?}");
    }

    #[test]
    fn finds_files_left_by_a_previous_format() {
        let mut img = vec![0; 128 * 1024];
        img[3..11].copy_from_slice(b"NTFS    ");
        img[12] = 2; // 512 bytes por sector
        img[13] = 8; // clusters de 4096
        img[48] = 4; // MFT nueva en el cluster 4
        img[64] = 0xF6; // registros de 1024
        // La MFT nueva ocupa 2 clusters: su registro 0 y nada más.
        img[16384..17408].copy_from_slice(&record(0, &[non_resident(&[0x11, 2, 4, 0], 8192)]));
        // Resto del sistema anterior: fuera de la MFT nueva y todavía marcado "en uso".
        let old = record(
            40,
            &[file_name("viejo.txt"), non_resident(&[0x11, 1, 20, 0], 9)],
        );
        img[65536..66560].copy_from_slice(&old);
        img[20 * 4096..20 * 4096 + 9].copy_from_slice(b"sigo aqui");

        let mut src = Mem(img, Vec::new());
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].path.as_str(), found[0].state),
            ("viejo.txt", State::Unverified)
        );
        let mut out = Vec::new();
        extract(&mut src, &found[0], &mut out).unwrap();
        assert_eq!(out, b"sigo aqui");
        // La rápida no sale de la MFT vigente: el resto viejo queda para la profunda.
        let found = quick(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        assert!(found.is_empty());
    }

    #[test]
    fn an_older_table_gives_back_its_own_geometry() {
        let mut img = vec![0; 128 * 1024];
        img[3..11].copy_from_slice(b"NTFS    ");
        img[12] = 2;
        img[13] = 8; // hoy: clusters de 4096
        img[48] = 4;
        img[64] = 0xF6;
        img[16384..17408].copy_from_slice(&record(0, &[non_resident(&[0x11, 2, 4, 0], 8192)]));
        // Antes: clusters de 2048 y el volumen empezaba 8 KiB más adelante.
        let sized = |runs: &[u8], size: u64, clusters: u64| {
            let mut a = non_resident(runs, size);
            a[40..48].copy_from_slice(&(clusters * 2048).to_le_bytes());
            a
        };
        let start = 8192;
        let mft = start + 24 * 2048;
        let zero = record(0, &[file_name("$MFT"), sized(&[0x11, 2, 24, 0], 4096, 2)]);
        img[mft..mft + 1024].copy_from_slice(&zero);
        let old = record(
            30,
            &[file_name("viejo.txt"), sized(&[0x11, 1, 40, 0], 9, 1)],
        );
        img[mft + 1024..mft + 2048].copy_from_slice(&old);
        img[start + 40 * 2048..][..9].copy_from_slice(b"sigo aqui");

        let mut src = Mem(img, Vec::new());
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        let file = found.iter().find(|f| f.path == "viejo.txt").unwrap();
        let mut out = Vec::new();
        extract(&mut src, file, &mut out).unwrap();
        assert_eq!(out, b"sigo aqui");
    }

    #[test]
    fn hostile_records_do_not_panic() {
        for fill in [0x00, 0xFF, 0x41] {
            let mut r = vec![fill; 1024];
            r[..8].copy_from_slice(&[b'F', b'I', b'L', b'E', 48, 0, 3, 0]);
            r[48..54].copy_from_slice(&[0; 6]);
            r[510..512].fill(0);
            r[1022..].fill(0);
            let _ = parse(r, 0);
        }
    }
}
