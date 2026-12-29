//! Borrados en FAT12/16/32 y exFAT. Guía: docs/investigacion/02-fat-exfat.md.
//! Recorre el árbol y después barre el volumen en busca de carpetas huérfanas,
//! que es lo que queda tras un formato rápido.

use crate::ntfs::Times;
use crate::tr;
use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::ntfs::{Data, Found, Geometry, Scan, State};
use crate::validate::signature;
use crate::{BlockSource, salvage, u16le, u32le, u64le};

const MAX_DIR: usize = 16 << 20; // límite propio por carpeta
const MAX_DEPTH: usize = 64;

/// Geometría común: el cluster 2 es el primero de la zona de datos.
struct Vol {
    heap: Geometry,
    /// Primer cluster que no existe.
    end: u32,
    fat: Vec<u8>,
    bits: u8, // 12, 16, 32; 64 = exFAT
    root: u32,
    /// Carpeta raíz de FAT12/16: zona fija (inicio, bytes).
    fixed_root: Option<(u64, usize)>,
    bitmap: Vec<u8>,
}

impl Vol {
    fn next(&self, c: u32) -> u32 {
        let c = c as usize;
        let at = match self.bits {
            12 => c + c / 2,
            16 => c * 2,
            _ => c * 4,
        };
        match (self.bits, self.fat.get(at..at + 2)) {
            (12, Some(b)) => u32::from(u16::from_le_bytes([b[0], b[1]]) >> (4 * (c & 1))) & 0xFFF,
            (16, Some(b)) => u16le(b, 0).into(),
            (32, Some(_)) if at + 4 <= self.fat.len() => u32le(&self.fat, at) & 0x0FFF_FFFF,
            (64, Some(_)) if at + 4 <= self.fat.len() => u32le(&self.fat, at),
            _ => 0,
        }
    }

    fn valid(&self, c: u32) -> bool {
        c >= 2 && c < self.end
    }

    fn used(&self, c: u32) -> bool {
        if self.bits < 64 {
            return self.next(c) != 0;
        }
        let i = (c - 2) as usize;
        self.bitmap
            .get(i / 8)
            .is_some_and(|b| b & 1 << (i % 8) != 0)
    }

    /// Cadena de la FAT, cortada en el primer valor imposible o repetido.
    fn chain(&self, first: u32, max: usize) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut c = first;
        let mut out = Vec::new();
        while self.valid(c) && out.len() < max && seen.insert(c) {
            out.push(c);
            c = self.next(c);
        }
        out
    }

    /// `n` clusters libres desde `first`. El segundo valor: hubo que saltar ocupados.
    fn free_run(&self, first: u32, n: usize) -> (Vec<u32>, bool) {
        let mut out = Vec::new();
        let mut skipped = false;
        for c in first..self.end {
            if out.len() == n {
                break;
            }
            if self.used(c) {
                skipped = true;
            } else {
                out.push(c);
            }
        }
        (out, skipped)
    }

    fn read(
        &self,
        src: &mut dyn BlockSource,
        clusters: &[u32],
        bad: &mut Vec<(u64, u64)>,
    ) -> Vec<u8> {
        let size = self.heap.cluster as usize;
        let mut out = vec![0; clusters.len() * size];
        for (&c, chunk) in clusters.iter().zip(out.chunks_mut(size)) {
            let at = self.heap.start + u64::from(c - 2) * self.heap.cluster;
            salvage(src, at, chunk, bad);
        }
        out
    }

    fn head(&self, src: &mut dyn BlockSource, c: u32) -> [u8; 16] {
        let mut b = [0; 16];
        let at = self.heap.start + u64::from(c - 2) * self.heap.cluster;
        if src.read_at(at, &mut b).is_err() {
            b = [0; 16];
        }
        b
    }
}

fn runs(clusters: &[u32]) -> Data {
    let mut out: Vec<(Option<u64>, u64)> = Vec::new();
    for &c in clusters {
        let lcn = u64::from(c - 2);
        match out.last_mut() {
            Some((Some(start), n)) if *start + *n == lcn => *n += 1,
            _ => out.push((Some(lcn), 1)),
        }
    }
    Data::Runs(out)
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        tr!(
            "no es un volumen FAT o exFAT legible",
            "not a readable FAT or exFAT volume"
        ),
    )
}

/// Lee un tramo del volumen (tablas), contando lo ilegible.
fn table(
    src: &mut dyn BlockSource,
    at: u64,
    len: u64,
    bad: &mut Vec<(u64, u64)>,
) -> io::Result<Vec<u8>> {
    let fits = at.checked_add(len).is_some_and(|e| e <= src.len());
    if !fits || len > 1 << 30 {
        return Err(invalid());
    }
    let mut out = vec![0; len as usize];
    salvage(src, at, &mut out, bad);
    Ok(out)
}

fn mount(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    bad: &mut Vec<(u64, u64)>,
) -> io::Result<Vol> {
    let b = crate::boot_sector(src, start, size).ok_or_else(invalid)?;
    let exfat = &b[3..11] == b"EXFAT   ";
    let (bps, spc, fat_at, fat_len, heap_at, count, root, bits, fixed_root);
    if exfat {
        let (s, c) = (u32::from(b[108]), u32::from(b[109]));
        if !(9..=12).contains(&s) || c > 25 - s {
            return Err(invalid());
        }
        (bps, spc) = (1u64 << s, 1u64 << c);
        fat_at = u64::from(u32le(&b, 80)) * bps;
        fat_len = u64::from(u32le(&b, 84)) * bps;
        heap_at = u64::from(u32le(&b, 88)) * bps;
        count = u64::from(u32le(&b, 92));
        root = u32le(&b, 96);
        bits = 64;
        fixed_root = None;
    } else {
        bps = u64::from(u16le(&b, 11));
        spc = u64::from(b[13]);
        let reserved = u64::from(u16le(&b, 14));
        let fats = u64::from(b[16]);
        let entries = u64::from(u16le(&b, 17));
        let short = |at: usize, long: usize| match u16le(&b, at) {
            0 => u64::from(u32le(&b, long)),
            n => u64::from(n),
        };
        let (total, per_fat) = (short(19, 32), short(22, 36));
        let sane = (512..=4096).contains(&bps)
            && bps.is_power_of_two()
            && spc.is_power_of_two()
            && reserved > 0
            && (1..=4).contains(&fats)
            && per_fat > 0;
        if !sane {
            return Err(invalid());
        }
        let root_sectors = (entries * 32).div_ceil(bps);
        let data = reserved + fats * per_fat + root_sectors;
        count = total.checked_sub(data).ok_or_else(invalid)? / spc;
        bits = if count < 4085 {
            12
        } else if count < 65525 {
            16
        } else {
            32
        };
        fat_at = reserved * bps;
        fat_len = per_fat * bps;
        heap_at = data * bps;
        root = if bits == 32 { u32le(&b, 44) } else { 0 };
        fixed_root =
            (bits != 32).then(|| (start + (data - root_sectors) * bps, (entries * 32) as usize));
    }
    if count == 0 || count > 0x0FFF_FFF5 {
        return Err(invalid());
    }
    // Solo la parte de la FAT que corresponde a clusters que existen.
    let needed = (count + 2)
        * if bits == 12 {
            2
        } else {
            u64::from(bits.min(32) / 8)
        };
    let fat = table(src, start + fat_at, fat_len.min(needed), bad)?;
    let cluster = bps * spc;
    let heap = Geometry {
        start: start + heap_at,
        // Un volumen declarado más grande que el origen se recorta.
        size: (count * cluster).min(size.saturating_sub(heap_at)),
        cluster,
        record: 0,
        mft: 0,
        mirror: 0,
    };
    Ok(Vol {
        heap,
        end: count as u32 + 2,
        fat,
        bits,
        root,
        fixed_root,
        bitmap: Vec::new(),
    })
}

/// Una entrada de carpeta, de FAT o de exFAT.
struct Entry {
    name: String,
    deleted: bool,
    folder: bool,
    first: u32,
    size: u64,
    valid: u64,
    contiguous: bool, // exFAT NoFatChain
    times: Times,
}

/// Fecha y hora de DOS (año desde 1980, segundos de dos en dos).
fn dos_time(date: u16, time: u16) -> Option<SystemTime> {
    let (year, month, day) = (
        u64::from(date >> 9) + 1980,
        u64::from(date >> 5 & 15),
        u64::from(date & 31),
    );
    if !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    // Días desde 1970 con el año empezando en marzo (algoritmo de H. Hinnant).
    let y = year - u64::from(month < 3);
    let yoe = y % 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = y / 400 * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let secs =
        u64::from(time >> 11) * 3600 + u64::from(time >> 5 & 63) * 60 + u64::from(time & 31) * 2;
    UNIX_EPOCH.checked_add(Duration::from_secs(days * 86_400 + secs))
}

/// exFAT: marca de tiempo de 32 bits y su zona en cuartos de hora.
fn exfat_time(stamp: u32, zone: u8) -> Option<SystemTime> {
    let at = dos_time((stamp >> 16) as u16, stamp as u16)?;
    if zone & 0x80 == 0 {
        return Some(at);
    }
    // Siete bits con signo.
    let quarters = i64::from(((zone << 1) as i8) >> 1);
    let shift = Duration::from_secs(quarters.unsigned_abs() * 900);
    if quarters < 0 {
        at.checked_add(shift)
    } else {
        at.checked_sub(shift)
    }
}

fn utf16(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn fat_entries(dir: &[u8]) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut long: Vec<(u8, Vec<u16>)> = Vec::new(); // (suma, 13 unidades)
    for e in dir.as_chunks::<32>().0 {
        if e[0] == 0 {
            long.clear();
            continue;
        }
        if e[11] & 0x3F == 0x0F {
            let units = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
                .map(|at| u16::from_le_bytes([e[at], e[at + 1]]));
            if long.len() < 20 {
                long.push((e[13], units.to_vec()));
            }
            continue;
        }
        let parts = std::mem::take(&mut long);
        // Etiqueta de volumen, "." y "..".
        if e[11] & 0x08 != 0 || e[0] == b'.' {
            continue;
        }
        let deleted = e[0] == 0xE5;
        let sum = e[..11]
            .iter()
            .fold(0u8, |s, &c| s.rotate_right(1).wrapping_add(c));
        let checksum = parts.last().map(|p| p.0);
        let matches = checksum.is_some_and(|c| deleted || c == sum);
        let name = if matches {
            // Los trozos van del último al primero.
            let units: Vec<u16> = parts
                .iter()
                .rev()
                .take_while(|p| Some(p.0) == checksum)
                .flat_map(|p| p.1.iter().copied())
                .collect();
            utf16(&units)
        } else {
            let mut base = e[..8].to_vec();
            if deleted {
                base[0] = b'_';
            }
            let ascii = |b: &[u8]| String::from_utf8_lossy(b).trim_end().to_string();
            // Windows no crea nombre largo si todo va en minúsculas: lo anota en el byte 12.
            let cased = |text: String, bit: u8| match e[12] & bit {
                0 => text,
                _ => text.to_ascii_lowercase(),
            };
            let stem = cased(ascii(&base), 0x08);
            match cased(ascii(&e[8..11]), 0x10) {
                x if x.is_empty() => stem,
                x => format!("{stem}.{x}"),
            }
        };
        let size = u64::from(u32le(e, 28));
        out.push(Entry {
            name,
            deleted,
            folder: e[11] & 0x10 != 0,
            first: u32::from(u16le(e, 20)) << 16 | u32::from(u16le(e, 26)),
            size,
            valid: size,
            contiguous: false,
            times: Times {
                created: dos_time(u16le(e, 16), u16le(e, 14)),
                modified: dos_time(u16le(e, 24), u16le(e, 22)),
                local: true,
            },
        });
    }
    out
}

fn exfat_entries(dir: &[u8]) -> Vec<Entry> {
    let slots = dir.as_chunks::<32>().0;
    let mut out = Vec::new();
    let mut i = 0;
    while i < slots.len() {
        let head = slots[i];
        let count = usize::from(head[1]);
        i += 1;
        if head[0] | 0x80 != 0x85 || count < 2 || count > slots.len() - (i - 1) - 1 {
            continue;
        }
        // Al borrar solo se apaga el bit 7: se repone antes de sumar.
        let mut set = slots[i - 1..i + count].concat();
        for slot in set.chunks_mut(32) {
            slot[0] |= 0x80;
        }
        let sum = set
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != 2 && *at != 3)
            .fold(0u16, |s, (_, &b)| s.rotate_right(1).wrapping_add(b.into()));
        let stream = &set[32..64];
        if sum != u16le(&head, 2) || stream[0] != 0xC0 {
            continue;
        }
        i += count;
        let units: Vec<u16> = set[64..]
            .as_chunks::<32>()
            .0
            .iter()
            .filter(|s| s[0] == 0xC1)
            .flat_map(|s| {
                s[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&u| u16::from_le_bytes(u))
            })
            .take(usize::from(stream[3]))
            .collect();
        out.push(Entry {
            name: utf16(&units),
            deleted: head[0] & 0x80 == 0,
            folder: head[4] & 0x10 != 0,
            first: u32le(stream, 20),
            size: u64le(stream, 24),
            valid: u64le(stream, 8),
            contiguous: stream[1] & 2 != 0,
            times: Times {
                created: exfat_time(u32le(&set, 8), set[22]),
                modified: exfat_time(u32le(&set, 12), set[23]),
                local: set[23] & 0x80 == 0,
            },
        });
    }
    out
}

/// FAT32 puede perder la mitad alta del cluster al borrar: se prueba cada una
/// y vale la única cuyo contenido tiene la firma que pide el nombre.
fn high_word(v: &Vol, src: &mut dyn BlockSource, e: &Entry) -> Option<(u32, bool)> {
    if v.bits != 32 || !e.deleted || e.first >= 0x1_0000 || v.end <= 0x1_0000 {
        return None;
    }
    let mut hits = Vec::new();
    for high in 0..=(v.end - 1) >> 16 {
        let c = high << 16 | e.first;
        if v.valid(c) && !v.used(c) && signature(&e.name, &v.head(src, c)) == Some(true) {
            hits.push(c);
        }
    }
    match hits[..] {
        [one] => Some((one, true)),
        [first, ..] => Some((first, false)),
        [] => Some((e.first, false)),
    }
}

/// Dónde está el contenido de un archivo y cuánto hay que fiarse.
fn locate(v: &Vol, src: &mut dyn BlockSource, e: &Entry) -> (Data, State) {
    if e.size == 0 {
        return (Data::Resident(Vec::new()), State::Probable);
    }
    let (first, sure) = high_word(v, src, e).unwrap_or((e.first, true));
    let need = e.size.div_ceil(v.heap.cluster);
    if !v.valid(first) || need > u64::from(v.end - 2) || e.size > v.heap.size {
        return (Data::Runs(Vec::new()), State::Incomplete);
    }
    let need = need as usize;
    let taken = if sure {
        State::Probable
    } else {
        State::Doubtful
    };
    if e.contiguous {
        if need as u64 > u64::from(v.end - first) {
            return (Data::Runs(Vec::new()), State::Incomplete);
        }
        let all: Vec<u32> = (first..first + need as u32).collect();
        let state = if all.iter().any(|&c| v.used(c)) {
            State::Overwritten
        } else {
            taken
        };
        return (runs(&all), state);
    }
    if v.used(first) {
        return (runs(&v.free_run(first, need).0), State::Overwritten);
    }
    // exFAT puede conservar la cadena de un archivo fragmentado.
    if v.bits == 64 {
        let chain = v.chain(first, need);
        if chain.len() == need
            && v.next(chain[need - 1]) == u32::MAX
            && !chain.iter().any(|&c| v.used(c))
        {
            return (runs(&chain), taken);
        }
    }
    // Sin cadena: se supone seguido, saltando lo que hoy usa otro archivo.
    let (found, skipped) = v.free_run(first, need);
    let state = match found.len() == need {
        false => State::Incomplete,
        true if skipped || (v.bits == 64 && need > 1) => State::Doubtful,
        true => taken,
    };
    (runs(&found), state)
}

struct Walk<'a> {
    v: Vol,
    /// Clusters que ya se han leído como carpeta.
    listed: HashSet<u32>,
    src: &'a mut dyn BlockSource,
    bad: Vec<(u64, u64)>,
    seen: HashSet<u32>,
    found: Vec<Found>,
    /// Tramos (inicio, fin, dueño) que se atribuyen a lo borrado.
    claims: Vec<(u64, u64, usize)>,
    /// Carpetas borradas: sus clusters tampoco son de ningún archivo.
    folders: usize,
    /// Inicio de la zona de datos dentro del volumen.
    heap_offset: u64,
    /// Se está usando la disposición de un formato anterior.
    old: bool,
}

impl Walk<'_> {
    fn folder(&mut self, e: &Entry) -> Vec<u8> {
        if !self.v.valid(e.first) || !self.seen.insert(e.first) {
            return Vec::new();
        }
        let size = self.v.heap.cluster;
        let clusters = if e.contiguous || (e.deleted && self.v.bits == 64) {
            let n = e.size.div_ceil(size).min(MAX_DIR as u64 / size) as u32;
            (e.first..e.first.saturating_add(n).min(self.v.end)).collect()
        } else if e.deleted {
            // FAT no guarda el tamaño de una carpeta: seguir mientras esté llena.
            let mut list = Vec::new();
            for c in self.v.free_run(e.first, MAX_DIR / size as usize).0 {
                let data = self.v.read(self.src, &[c], &mut self.bad);
                // Una carpeta empieza por "."; las siguientes partes, por una entrada.
                if (list.is_empty() && data[0] != b'.') || data[11] & 0xC0 != 0 {
                    break;
                }
                list.push(c);
                if data.as_chunks::<32>().0.iter().any(|s| s[0] == 0) {
                    break;
                }
            }
            list
        } else {
            self.v.chain(e.first, MAX_DIR / size as usize)
        };
        if e.deleted {
            // Dueños de carpeta: números que ningún archivo usa.
            self.folders += 1;
            let owner = usize::MAX - self.folders;
            self.claims.extend(
                clusters
                    .iter()
                    .map(|&c| (u64::from(c - 2), u64::from(c - 1), owner)),
            );
        }
        self.listed.extend(&clusters);
        self.v.read(self.src, &clusters, &mut self.bad)
    }

    /// Lee el volumen entero buscando carpetas a las que ya nadie apunta.
    fn sweep(&mut self, size: u64, progress: &mut dyn FnMut(u64, u64)) {
        let start = self.v.heap.start;
        let cluster = self.v.heap.cluster;
        let volume = start - self.heap_offset;
        let mut dots = Vec::new(); // FAT: (posición, cluster propio, padre)
        let mut sets = Vec::new(); // exFAT: posiciones que empiezan por un conjunto
        let mut files = Vec::new(); // exFAT: (nombre, primer cluster) de lo visto en ellos
        let mut heads = Vec::new(); // exFAT: (posición, comienzo) de lo que parece un archivo
        let mut buf = vec![0; 1 << 20];
        let mut pos = 0;
        while pos < size && !crate::halted() {
            let take = (size - pos).min(buf.len() as u64) as usize;
            salvage(self.src, volume + pos, &mut buf[..take], &mut Vec::new());
            for at in (0..take.saturating_sub(511)).step_by(512) {
                let s = &buf[at..at + 512];
                if self.v.bits < 64 {
                    let entry = |e: &[u8], name: &[u8; 11]| &e[..11] == name && e[11] & 0x10 != 0;
                    if entry(&s[..32], b".          ") && entry(&s[32..64], b"..         ") {
                        let n = |e: &[u8]| u32::from(u16le(e, 20)) << 16 | u32::from(u16le(e, 26));
                        dots.push((pos + at as u64, n(&s[..32]), n(&s[32..64])));
                    }
                } else if s[0] | 0x80 == 0x85 {
                    sets.push(pos + at as u64);
                    if files.len() < 256 {
                        let near = &buf[at..take.min(at + 4096)];
                        files.extend(
                            exfat_entries(near)
                                .into_iter()
                                .filter(|e| !e.folder && e.size > 0 && e.first >= 2)
                                .map(|e| (e.name, e.first)),
                        );
                    }
                } else if heads.len() < 4096
                    && ["a.jpg", "a.png", "a.pdf", "a.zip"]
                        .iter()
                        .any(|n| signature(n, &s[..16]) == Some(true))
                {
                    let head: [u8; 16] = s[..16].try_into().expect("un sector");
                    heads.push((pos + at as u64, head));
                }
            }
            pos += take as u64;
            progress(pos, size);
        }

        let old = if self.v.bits < 64 {
            old_geometry(&dots, cluster, self.heap_offset)
        } else {
            old_by_content(&files, &heads, cluster, self.heap_offset)
        };
        if let Some(old) = old {
            // El formato nuevo cambió la disposición: se usa la de las carpetas viejas.
            (self.v.heap.cluster, self.heap_offset) = old;
            self.v.heap.start = volume + self.heap_offset;
            self.v.heap.size = size.saturating_sub(self.heap_offset);
            let count = self.v.heap.size / self.v.heap.cluster;
            self.v.end = count.min(0x0FFF_FFF5) as u32 + 2;
            self.v.fat.clear(); // la FAT actual no habla de estos clusters
            self.v.bitmap.clear(); // ni el mapa de ocupación
            self.seen.clear();
            self.listed.clear();
            self.old = true;
        }

        let here = |v: &Vol, offset: u64, &(p, n, _): &(u64, u32, u32)| {
            v.valid(n) && p == offset + u64::from(n - 2) * v.heap.cluster
        };
        dots.retain(|d| here(&self.v, self.heap_offset, d));
        // Ya con la disposición buena: en qué cluster cae cada conjunto.
        let (heap, cluster) = (self.heap_offset, self.v.heap.cluster);
        let sets: Vec<u32> = sets
            .iter()
            .filter_map(|p| p.checked_sub(heap))
            .filter(|rel| rel % cluster == 0)
            .filter_map(|rel| u32::try_from(rel / cluster + 2).ok())
            .collect();
        let orphans: HashSet<u32> = dots
            .iter()
            .map(|d| d.1)
            .chain(sets.iter().copied())
            .collect();
        // Primero las que no cuelgan de otra huérfana, para conservar las rutas.
        dots.sort_by_key(|d| (orphans.contains(&d.2), d.1));
        for n in dots.iter().map(|d| d.1).chain(sets) {
            if !self.v.valid(n) || self.listed.contains(&n) {
                continue;
            }
            // FAT: la carpeta puede seguir en los clusters de al lado.
            let e = Entry {
                name: String::new(),
                deleted: true,
                folder: true,
                first: n,
                size: self.v.heap.cluster,
                valid: 0,
                contiguous: self.v.bits == 64,
                times: Times::default(),
            };
            let data = self.folder(&e);
            self.walk(&data, &format!("_huerfanos_{n}"), true, 1);
        }
    }

    fn walk(&mut self, dir: &[u8], path: &str, inside_deleted: bool, depth: usize) {
        let entries = if self.v.bits == 64 {
            exfat_entries(dir)
        } else {
            fat_entries(dir)
        };
        for mut e in entries {
            e.deleted |= inside_deleted;
            let full = if path.is_empty() {
                e.name.clone()
            } else {
                format!("{path}/{}", e.name)
            };
            if e.folder {
                if depth < MAX_DEPTH {
                    let data = self.folder(&e);
                    self.walk(&data, &full, e.deleted, depth + 1);
                }
            } else if e.deleted {
                let (data, mut state) = locate(&self.v, self.src, &e);
                if self.old && state == State::Probable {
                    state = State::Unverified;
                }
                if let Data::Runs(r) = &data {
                    let owner = self.found.len();
                    let claims = r
                        .iter()
                        .filter_map(|&(lcn, n)| Some((lcn?, lcn? + n, owner)));
                    self.claims.extend(claims);
                }
                self.found.push(Found {
                    path: full,
                    stream: None,
                    size: e.size,
                    state,
                    data,
                    initialized: e.valid.min(e.size),
                    geometry: self.v.heap,
                    unit: 0,
                    times: e.times,
                });
            }
        }
    }
}

/// Cada carpeta FAT dice en "." su número de cluster: con dos se despejan el
/// tamaño de cluster y el inicio de datos (02 §7.2). `None` si no difiere del actual.
fn old_geometry(dots: &[(u64, u32, u32)], cluster: u64, heap: u64) -> Option<(u64, u64)> {
    let fits = |c: u64, h: u64| {
        dots.iter()
            .filter(|d| d.1 >= 2 && h.checked_add(u64::from(d.1 - 2) * c) == Some(d.0))
            .count()
    };
    let mut best = (fits(cluster, heap).max(1), None);
    for pair in dots.windows(2).take(64) {
        let (p1, n1, p2, n2) = (pair[0].0, pair[0].1, pair[1].0, pair[1].1);
        if n1 < 2 || n2 <= n1 || p2 <= p1 || (p2 - p1) % u64::from(n2 - n1) != 0 {
            continue;
        }
        let c = (p2 - p1) / u64::from(n2 - n1);
        if !c.is_power_of_two() || !(512..=1 << 19).contains(&c) {
            continue;
        }
        let Some(h) = p1.checked_sub(u64::from(n1 - 2) * c) else {
            continue;
        };
        let votes = fits(c, h);
        if votes > best.0 {
            best = (votes, Some((c, h)));
        }
    }
    best.1
}

/// exFAT no escribe en sus carpetas su propio cluster: el tamaño y el inicio de
/// datos anteriores se votan con la posición de archivos cuya firma coincide con su
/// nombre. Solo cambia la disposición si al menos tres coinciden y ganan a la actual.
fn old_by_content(
    files: &[(String, u32)],
    heads: &[(u64, [u8; 16])],
    cluster: u64,
    heap: u64,
) -> Option<(u64, u64)> {
    let mut votes: HashMap<(u64, u64), usize> = HashMap::new();
    for (name, first) in files {
        let fits = heads.iter().filter(|h| signature(name, &h.1) == Some(true));
        for &(at, _) in fits {
            for shift in 9..=20 {
                let c = 1u64 << shift;
                if let Some(h) = at.checked_sub(u64::from(first - 2) * c) {
                    *votes.entry((c, h)).or_default() += 1;
                }
            }
        }
    }
    let now = votes.get(&(cluster, heap)).copied().unwrap_or(0);
    // A igualdad, siempre la misma: el resultado no puede depender del azar.
    let (best, count) = votes
        .into_iter()
        .max_by_key(|&(layout, n)| (n, std::cmp::Reverse(layout)))?;
    (count >= 3 && count > now).then_some(best)
}

/// exFAT: el mapa de espacio libre está descrito en la raíz (entrada 0x81).
fn load_bitmap(
    v: &mut Vol,
    src: &mut dyn BlockSource,
    root: &[u8],
    bad: &mut Vec<(u64, u64)>,
) -> io::Result<()> {
    let entry = root.as_chunks::<32>().0.iter().find(|s| s[0] == 0x81);
    let Some(entry) = entry else {
        return Err(invalid());
    };
    let (first, len) = (u32le(entry, 20), u64le(entry, 24));
    // Un bit por cluster: nunca hace falta más, diga lo que diga la entrada.
    let len = len.min(u64::from(v.end).div_ceil(8));
    let n = len.div_ceil(v.heap.cluster);
    let clusters: Vec<u32> = (first..first.saturating_add(n as u32))
        .filter(|&c| v.valid(c))
        .collect();
    v.bitmap = v.read(src, &clusters, bad);
    if v.bitmap.is_empty() {
        return Err(invalid());
    }
    Ok(())
}

/// Tramos ocupados de un volumen, sin escanearlo: sus tablas y lo que marcan.
pub fn in_use(src: &mut dyn BlockSource, start: u64, size: u64) -> io::Result<Vec<(u64, u64)>> {
    let size = size.min(src.len().saturating_sub(start));
    let mut bad = Vec::new();
    let mut v = mount(src, start, size, &mut bad)?;
    if v.bits == 64 {
        let chain = v.chain(v.root, MAX_DIR / v.heap.cluster as usize);
        let root = v.read(src, &chain, &mut bad);
        load_bitmap(&mut v, src, &root, &mut bad)?;
    }
    // Con una tabla a medias no se sabe qué está ocupado.
    if !bad.is_empty() {
        return Err(invalid());
    }
    let mut out = crate::ntfs::allocated(&v.heap, |c| {
        u32::try_from(c + 2).is_ok_and(|c| v.valid(c) && v.used(c))
    });
    out.push((start, v.heap.start - start));
    Ok(out)
}

/// Archivos borrados en el volumen FAT o exFAT que empieza en `start`.
/// Además recorre el volumen entero buscando carpetas huérfanas.
pub fn scan(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    scan_with(src, start, size, true, progress)
}

/// Solo las carpetas alcanzables desde la raíz.
pub fn quick(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    scan_with(src, start, size, false, progress)
}

fn scan_with(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    deep: bool,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    let size = size.min(src.len().saturating_sub(start));
    let mut bad = Vec::new();
    let v = mount(src, start, size, &mut bad)?;
    let heap_offset = v.heap.start - start;
    let mut walk = Walk {
        heap_offset,
        old: false,
        listed: HashSet::new(),
        v,
        src,
        bad,
        seen: HashSet::new(),
        found: Vec::new(),
        claims: Vec::new(),
        folders: 0,
    };
    let root = match walk.v.fixed_root {
        Some((at, len)) => table(walk.src, at, len as u64, &mut walk.bad)?,
        None => {
            let chain = walk
                .v
                .chain(walk.v.root, MAX_DIR / walk.v.heap.cluster as usize);
            walk.seen.insert(walk.v.root);
            walk.listed.extend(&chain);
            walk.v.read(walk.src, &chain, &mut walk.bad)
        }
    };
    if walk.v.bits == 64 {
        load_bitmap(&mut walk.v, walk.src, &root, &mut walk.bad)?;
    }
    walk.walk(&root, "", false, 0);
    if deep {
        walk.sweep(size, progress);
    }

    // Si dos borrados reclaman el mismo cluster, al menos uno saldría mezclado:
    // ninguno de los dos se da por bueno sin que su contenido lo confirme.
    walk.claims.sort_unstable();
    let mut reach = (0, 0); // (fin, dueño) del tramo que llega más lejos
    let mut clash = HashSet::new();
    for &(from, to, owner) in &walk.claims {
        if from < reach.0 && owner != reach.1 {
            clash.extend([owner, reach.1]);
        }
        if to > reach.0 {
            reach = (to, owner);
        }
    }
    for (i, f) in walk.found.iter_mut().enumerate() {
        if clash.contains(&i) && f.state == State::Probable {
            f.state = State::Doubtful;
        }
    }
    let unreadable = walk.bad.iter().map(|b| b.1).sum();
    let mut found = walk.found;
    found.sort_by(|a, b| a.path.cmp(&b.path));
    let v = &walk.v;
    let allocated = crate::ntfs::allocated(&v.heap, |c| {
        u32::try_from(c + 2).is_ok_and(|c| v.valid(c) && v.used(c))
    });
    Ok(Scan {
        found,
        unreadable,
        mft_unknown: false,
        other_cluster: None,
        allocated,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) struct Mem(pub(crate) Vec<u8>);
    impl BlockSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            let from = usize::try_from(at).ok();
            let data = from.and_then(|a| self.0.get(a..a.checked_add(buf.len())?));
            buf.copy_from_slice(data.ok_or(io::ErrorKind::UnexpectedEof)?);
            Ok(())
        }
    }

    /// FAT16 mínimo: arranque, FAT de 16 sectores, raíz de 1 sector y datos.
    pub(crate) fn fat16(files: &[(&[u8; 11], u16, u32)]) -> Mem {
        let mut img = vec![0; 5018 * 512];
        for (at, v) in [(11, 512u16), (14, 1), (17, 16), (19, 5018), (22, 16)] {
            img[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        (img[13], img[16]) = (1, 1);
        img[54..62].copy_from_slice(b"FAT16   ");
        for (i, (name, cluster, size)) in files.iter().enumerate() {
            let e = 17 * 512 + i * 32;
            img[e..e + 11].copy_from_slice(*name);
            img[e] = 0xE5;
            img[e + 26..e + 28].copy_from_slice(&cluster.to_le_bytes());
            img[e + 28..e + 32].copy_from_slice(&size.to_le_bytes());
        }
        Mem(img)
    }

    #[test]
    fn a_short_name_keeps_the_lowercase_windows_noted() {
        let mut entry = [0; 32];
        entry[..11].copy_from_slice(b"IMAGEN1 PNG");
        entry[12] = 0x18;
        assert_eq!(fat_entries(&entry)[0].name, "imagen1.png");
    }

    #[test]
    fn dos_dates_become_real_dates() {
        // 2024-03-01 12:30:10, el día siguiente a un 29 de febrero.
        let date = (44 << 9) | (3 << 5) | 1;
        let time = (12 << 11) | (30 << 5) | 5;
        let at = |secs| Some(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(dos_time(date, time), at(1_709_296_210));
        assert_eq!(dos_time(0, 0), None);
        // La misma hora dicha en UTC-3.
        let stamp = u32::from(date) << 16 | u32::from(time);
        assert_eq!(exfat_time(stamp, 0x80 | (0x80 - 12)), at(1_709_307_010));
    }

    #[test]
    fn two_deleted_files_claiming_the_same_place_are_not_trusted() {
        let mut src = fat16(&[
            (b"AAAAAAAATXT", 2, 2048),
            (b"BBBBBBBBTXT", 3, 512),
            (b"CCCCCCCCTXT", 20, 512),
        ]);
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        let states: Vec<_> = found.iter().map(|f| f.state).collect();
        assert_eq!(states, [State::Doubtful, State::Doubtful, State::Probable]);
        assert_eq!(found[2].path, "_CCCCCCC.TXT");
    }

    #[test]
    fn rebuilds_a_document_split_in_two() {
        let doc = crate::validate::tests::zip_of(&[b'w'; 1800]);
        let mut src = fat16(&[(b"A       ZIP", 10, doc.len() as u32)]);
        let data = (1 + 16 + 1) * 512;
        let at = |cluster: usize| data + (cluster - 2) * 512;
        // Dos clusters del documento, tres ajenos y el resto.
        src.0[at(10)..at(12)].copy_from_slice(&doc[..1024]);
        src.0[at(12)..at(15)].fill(0xAB);
        src.0[at(15)..][..doc.len() - 1024].copy_from_slice(&doc[1024..]);
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        assert_eq!(
            crate::rebuild::rebuild(&mut src, &found[0], &[]).map(|r| r.bytes),
            Some(doc)
        );
    }

    #[test]
    fn rebuilds_a_document_interleaved_with_a_song() {
        let doc = crate::validate::tests::zip_of(&[b'w'; 3000]);
        let mut src = fat16(&[(b"A       ZIP", 10, doc.len() as u32)]);
        let data = (1 + 16 + 1) * 512;
        let mut frame = vec![0x55; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        let song = frame.repeat(30);
        // Un cluster de documento, uno de canción, y así.
        for (i, part) in doc.chunks(512).enumerate() {
            let at = data + (8 + 2 * i) * 512;
            src.0[at..at + part.len()].copy_from_slice(part);
            src.0[at + 512..at + 1024].copy_from_slice(&song[i * 512..][..512]);
        }
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        assert_eq!(
            crate::rebuild::rebuild(&mut src, &found[0], &[]).map(|r| r.bytes),
            Some(doc)
        );
    }

    #[test]
    fn a_previous_exfat_layout_is_voted_by_the_content() {
        let mut jpg = [0; 16];
        jpg[..4].copy_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        let files: Vec<_> = [5u32, 9, 30].map(|c| (format!("{c}.jpg"), c)).to_vec();
        // Antes: clusters de 8 KiB y datos a partir de 1 MiB.
        let heads: Vec<_> = files
            .iter()
            .map(|f| ((1 << 20) + u64::from(f.1 - 2) * 8192, jpg))
            .collect();
        assert_eq!(
            old_by_content(&files, &heads, 4096, 2 << 20),
            Some((8192, 1 << 20))
        );
        assert_eq!(old_by_content(&files, &heads, 8192, 1 << 20), None);
        assert_eq!(old_by_content(&files[..2], &heads, 4096, 0), None);
    }

    #[test]
    fn hostile_volumes_do_not_panic() {
        let base = fat16(&[(b"AAAAAAAATXT", 2, 9000)]).0;
        let mut x = 1u32;
        let mut random = move |n: usize| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (x >> 8) as usize % n
        };
        for round in 0..600 {
            let mut img = base.clone();
            if round % 2 == 1 {
                img[3..11].copy_from_slice(b"EXFAT   ");
                (img[108], img[109]) = (9, 0);
                for (at, v) in [(80, 24u32), (84, 64), (88, 100), (92, 4000), (96, 2)] {
                    img[at..at + 4].copy_from_slice(&v.to_le_bytes());
                }
                img[100 * 512] = 0x81;
                img[100 * 512 + 20] = 3;
                img[100 * 512 + 25] = 2;
            }
            // Arranque, FAT y carpetas con bytes al azar.
            for _ in 0..12 {
                let at = [
                    random(120),
                    512 + random(64),
                    17 * 512 + random(512),
                    100 * 512 + random(512),
                ];
                img[at[random(4)]] = random(256) as u8;
            }
            let mut src = Mem(img);
            let len = src.len();
            if let Ok(s) = scan(&mut src, 0, len, &mut |_, _| {}) {
                for f in s.found.iter().take(5) {
                    let _ = crate::ntfs::extract(&mut src, f, &mut io::sink());
                }
            }
        }
    }
}
