//! Borrados en XFS (14). Al borrar, el inodo queda con modo, tamaño y cuenta de tramos a
//! cero, pero los tramos suelen seguir escritos; en las carpetas sigue el nombre, con los
//! 4 primeros bytes de su número de inodo pisados. Se recorre el volumen una vez.
//! Si un bloque entero de inodos queda libre, XFS no lo reescribe: esos inodos parecen
//! vivos, y solo el índice de inodos (inobt) dice que ya no lo están.
// shortcut: inodos cuyos tramos pasaron a un árbol (archivos muy fragmentados) y
// carpetas en línea ya reescritas no dan nada; la búsqueda por contenido sigue aparte.

use std::collections::HashMap;
use std::io;
use std::time::{Duration, UNIX_EPOCH};

use crate::ntfs::{Data, Found, Geometry, Scan, State, Times};
use crate::{BlockSource, salvage, tr};

const CHUNK: u64 = 1 << 20;

fn be16(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .map_or(0, |s| u16::from_be_bytes([s[0], s[1]]))
}
fn be32(b: &[u8], at: usize) -> u32 {
    u32::from(be16(b, at)) << 16 | u32::from(be16(b, at + 2))
}
fn be64(b: &[u8], at: usize) -> u64 {
    u64::from(be32(b, at)) << 32 | u64::from(be32(b, at + 4))
}

struct Volume {
    block: u64,
    /// Bloques por grupo y en total.
    per_group: u64,
    blocks: u64,
    group_bits: u8,
    per_block_bits: u8,
    inode: usize,
    root: u64,
    dir_block: u64,
    sector: u64,
    ftype: bool,
}

fn superblock(b: &[u8; 512]) -> Option<Volume> {
    let v5 = be16(b, 100) & 0xF == 5;
    let v = Volume {
        block: be32(b, 4).into(),
        blocks: be64(b, 8),
        root: be64(b, 56),
        per_group: be32(b, 84).into(),
        inode: be16(b, 104).into(),
        per_block_bits: b[123],
        group_bits: b[124],
        dir_block: u64::from(be32(b, 4)) << b[192].min(4),
        sector: be16(b, 102).into(),
        ftype: if v5 {
            be32(b, 216) & 1 != 0
        } else {
            be32(b, 200) & 0x200 != 0
        },
    };
    let sane = b.starts_with(b"XFSB")
        && v.block.is_power_of_two()
        && (512..=65536).contains(&v.block)
        && v.inode.is_power_of_two()
        && (256..=2048).contains(&v.inode)
        && v.per_group > 0
        && v.group_bits < 32
        && v.per_block_bits < 16
        && v.dir_block <= CHUNK;
    sane.then_some(v)
}

impl Volume {
    /// XFS numera los bloques por grupo; esto es su posición en el volumen.
    fn linear(&self, fsblock: u64, count: u64) -> Option<u64> {
        let inside = fsblock & ((1 << self.group_bits) - 1);
        let at = (fsblock >> self.group_bits)
            .checked_mul(self.per_group)?
            .checked_add(inside)?;
        let fits = inside.checked_add(count)? <= self.per_group;
        (fits && at > 0 && at.checked_add(count)? <= self.blocks).then_some(at)
    }

    /// Los tramos escritos desde `from`, en orden de archivo y con sus huecos.
    fn extents(&self, fork: &[u8]) -> Vec<(Option<u64>, u64)> {
        let mut runs = Vec::new();
        let mut next = 0u64;
        for record in fork.as_chunks::<16>().0 {
            let v = u128::from_be_bytes(*record);
            let unwritten = v >> 127 != 0;
            let offset = (v >> 73) as u64 & ((1 << 54) - 1);
            let start = (v >> 21) as u64 & ((1 << 52) - 1);
            let count = v as u64 & ((1 << 21) - 1);
            // Lo que ya no encaja es resto de una lista anterior.
            let Some(at) = self.linear(start, count) else {
                break;
            };
            if count == 0 || offset < next || offset - next > self.blocks {
                break;
            }
            if offset > next {
                runs.push((None, offset - next));
            }
            runs.push(((!unwritten).then_some(at), count));
            next = offset + count;
        }
        runs
    }
}

/// Primer inodo (relativo al grupo) de cada bloque de 64 que el grupo tiene asignado.
/// `None` si el índice no se puede leer entero.
fn chunks(src: &mut dyn BlockSource, v: &Volume, start: u64, group: u64) -> Option<Vec<u32>> {
    let base = group.checked_mul(v.per_group)?.checked_mul(v.block)?;
    let mut agi = [0; 512];
    let at = start.checked_add(base)?.checked_add(2 * v.sector)?;
    src.read_at(at, &mut agi).ok()?;
    if !agi.starts_with(b"XAGI") {
        return None;
    }
    let mut todo = vec![(u64::from(be32(&agi, 20)), be32(&agi, 24))];
    let mut out = Vec::new();
    let mut block = vec![0; v.block as usize];
    let mut left = 1 << 16; // un árbol corrupto no puede dar vueltas sin fin
    while let Some((at, levels)) = todo.pop() {
        left -= 1;
        if left == 0 || at >= v.per_group || levels == 0 || levels > 8 {
            return None;
        }
        let from = start.checked_add(base)?.checked_add(at * v.block)?;
        src.read_at(from, &mut block).ok()?;
        let header = match block.get(..4)? {
            b"IAB3" => 56,
            b"IABT" => 16,
            _ => return None,
        };
        let records = usize::from(be16(&block, 6));
        if be16(&block, 4) == 0 {
            for i in 0..records.min((block.len() - header) / 16) {
                out.push(be32(&block, header + 16 * i));
            }
        } else {
            let room = (block.len() - header) / 8;
            for i in 0..records.min(room) {
                let child = be32(&block, header + 4 * room + 4 * i);
                todo.push((child.into(), levels - 1));
            }
        }
    }
    out.sort_unstable();
    Some(out)
}

#[derive(Clone)]
struct Name {
    parent: Option<u32>,
    name: String,
}

/// Nombres por los 32 bits bajos del número de inodo: (vigentes, borrados).
#[derive(Default)]
struct Names {
    live: HashMap<u32, Name>,
    gone: HashMap<u32, Name>,
}

fn text(raw: &[u8]) -> Option<String> {
    let name = String::from_utf8_lossy(raw).into_owned();
    (!name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])).then_some(name)
}

/// Carpeta guardada dentro de su propio inodo.
fn short_folder(v: &Volume, fork: &[u8], me: u32, names: &mut Names) {
    let (Some(&count), Some(&wide)) = (fork.first(), fork.get(1)) else {
        return;
    };
    let size = if wide > 0 { 8 } else { 4 };
    let mut at = 2 + size;
    for _ in 0..count {
        let Some(&len) = fork.get(at) else {
            return;
        };
        let end = at + 3 + usize::from(len);
        let number = end + usize::from(v.ftype);
        let (Some(raw), Some(_)) = (fork.get(at + 3..end), fork.get(number + size - 1)) else {
            return;
        };
        if let Some(name) = text(raw) {
            let child = be32(fork, number + size - 4);
            let parent = Some(me);
            names.live.insert(child, Name { parent, name });
        }
        at = number + size;
    }
}

/// Carpeta en línea borrada: las entradas siguen escritas aunque la cuenta diga otra
/// cosa. Se reconocen por su forma; lo vigente manda sobre lo hallado así.
fn loose_entries(v: &Volume, fork: &[u8], me: u32, names: &mut Names) {
    // Sin el byte de tipo no hay con qué distinguir una entrada de la basura.
    if !v.ftype {
        return;
    }
    for at in 0..fork.len() {
        let len = usize::from(fork[at]);
        let offset = u64::from(be16(fork, at + 1));
        if len == 0 || offset < 0x30 || offset % 8 != 0 || offset >= v.dir_block {
            continue;
        }
        let end = at + 3 + len;
        let (Some(raw), Some(&kind), Some(_)) =
            (fork.get(at + 3..end), fork.get(end), fork.get(end + 4))
        else {
            continue;
        };
        let child = be32(fork, end + 1);
        if !matches!(kind, 1 | 2 | 7) || child == 0 || raw.iter().any(|&c| c < 0x20) {
            continue;
        }
        if std::str::from_utf8(raw).is_err() {
            continue;
        }
        if let Some(name) = text(raw) {
            let parent = Some(me);
            names.gone.entry(child).or_insert(Name { parent, name });
        }
    }
}

/// Bloque de datos de una carpeta: entradas vigentes y las que se liberaron.
fn folder_block(v: &Volume, b: &[u8], names: &mut Names) {
    let (header, mut owner) = match b.get(..4) {
        Some(b"XDB3" | b"XDD3") => (64, Some(be32(b, 44))),
        Some(b"XD2B" | b"XD2D") => (16, None),
        _ => return,
    };
    // Sin dueño en la cabecera, lo dice la entrada «.» del primer bloque.
    if owner.is_none() && b.get(header + 8..header + 10) == Some(b"\x01.") {
        owner = Some(be32(b, header + 4));
    }
    for at in (header..b.len().saturating_sub(12)).step_by(8) {
        let len = usize::from(b[at + 8]);
        let end = at + (8 + 1 + len + usize::from(v.ftype) + 2).next_multiple_of(8);
        // La marca final repite dónde empieza la entrada, borrada o no.
        if len == 0 || end > b.len() || usize::from(be16(b, end - 2)) != at {
            continue;
        }
        let Some(name) = text(&b[at + 9..at + 9 + len]) else {
            continue;
        };
        let child = be32(b, at + 4);
        let name = Name {
            parent: owner,
            name,
        };
        if be16(b, at) == 0xFFFF {
            names.gone.insert(child, name);
        } else {
            names.live.insert(child, name);
        }
    }
}

struct Deleted {
    number: u64,
    /// Solo lo conservan los inodos de un bloque liberado entero.
    size: Option<u64>,
    runs: Vec<(Option<u64>, u64)>,
    times: Times,
}

fn modified(raw: &[u8]) -> Times {
    // Con `bigtime`, nanosegundos desde 1901; antes, segundos y nanosegundos.
    let (secs, nanos) = if raw[4] == 3 && be64(raw, 120) & 8 != 0 {
        let t = be64(raw, 40);
        ((t / 1_000_000_000).checked_sub(1 << 31), 0)
    } else {
        (Some(be32(raw, 40).into()), be32(raw, 44).min(999_999_999))
    };
    Times {
        modified: secs
            .filter(|&s| s > 0)
            .and_then(|s| UNIX_EPOCH.checked_add(Duration::new(s, nanos))),
        ..Times::default()
    }
}

fn path(names: &Names, root: u32, number: u32) -> String {
    let Some(mut here) = names.gone.get(&number).or_else(|| names.live.get(&number)) else {
        return format!("_sin_nombre/inodo_{number}");
    };
    let mut parts = vec![here.name.clone()];
    for _ in 0..64 {
        let Some(parent) = here.parent else {
            break;
        };
        if parent == root {
            parts.reverse();
            return parts.join("/");
        }
        let up = names.live.get(&parent).or_else(|| names.gone.get(&parent));
        let Some(up) = up else {
            break;
        };
        parts.push(up.name.clone());
        here = up;
    }
    parts.push("_sin_carpeta".into());
    parts.reverse();
    parts.join("/")
}

pub fn scan(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    let size = size.min(src.len().saturating_sub(start));
    let mut v = crate::boot_sector(src, start, size)
        .and_then(|b| superblock(&b))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                tr!("no es un volumen XFS legible", "not a readable XFS volume"),
            )
        })?;
    // Lo que declara el disco no puede pasar de lo que hay: así nada desborda.
    v.blocks = v.blocks.min(size / v.block);
    let geometry = Geometry {
        start,
        size,
        cluster: v.block,
        record: 0,
        mft: 0,
        mirror: 0,
    };
    let end = v.blocks.saturating_mul(v.block).min(size);
    let core = |raw: &[u8]| if raw[4] == 3 { 176 } else { 100 };
    let mut names = Names::default();
    let mut deleted = Vec::new();
    let mut allocated = Vec::new();
    let mut unreadable = 0;
    let mut groups: HashMap<u64, Option<Vec<u32>>> = HashMap::new();
    let mut buf = vec![0; (CHUNK + v.dir_block) as usize];
    let mut pos = 0;
    while pos < end && !crate::halted() {
        let take = ((end - pos) as usize).min(buf.len());
        let chunk = &mut buf[..take];
        let mut bad = Vec::new();
        salvage(src, start + pos, chunk, &mut bad);
        let tail = start + pos + CHUNK;
        unreadable += bad
            .iter()
            .map(|&(at, len)| (at + len).min(tail).saturating_sub(at))
            .sum::<u64>();
        for at in (0..take.min(CHUNK as usize)).step_by(v.inode.min(v.block as usize)) {
            if (at as u64).is_multiple_of(v.block) {
                let dir = &chunk[at..(at + v.dir_block as usize).min(take)];
                folder_block(&v, dir, &mut names);
            }
            let Some(raw) = chunk.get(at..at + v.inode) else {
                continue;
            };
            if !raw.starts_with(b"IN") || !(1..=3).contains(&raw[4]) {
                continue;
            }
            let number = if raw[4] == 3 {
                be64(raw, 152)
            } else {
                let block = (pos + at as u64) / v.block;
                let index = (at as u64 % v.block) / v.inode as u64;
                (block / v.per_group) << (v.group_bits + v.per_block_bits)
                    | (block % v.per_group) << v.per_block_bits
                    | index
            };
            let (mode, format) = (be16(raw, 2), raw[5]);
            let fork = &raw[core(raw).min(raw.len())..];
            // ¿Escrito como vivo en un bloque de inodos que ya no está asignado?
            let bits = v.group_bits + v.per_block_bits;
            let (group, inside) = (number >> bits, (number & ((1 << bits) - 1)) as u32);
            let freed = mode != 0
                && group < v.blocks.div_ceil(v.per_group)
                && groups
                    .entry(group)
                    .or_insert_with(|| chunks(src, &v, start, group))
                    .as_ref()
                    .is_some_and(|list| {
                        let after = list.partition_point(|&first| first <= inside);
                        after == 0 || inside - list[after - 1] >= 64
                    });
            // Una carpeta borrada conserva sus entradas, con modo cero o sin él.
            if mode == 0 || mode >> 12 == 4 {
                loose_entries(&v, fork, number as u32, &mut names);
            }
            match (mode >> 12, format) {
                // Carpeta en línea.
                (4, 1) => short_folder(&v, fork, number as u32, &mut names),
                (8, 2) if freed => {
                    let count = (be32(raw, 76) as usize).min(fork.len() / 16);
                    let runs = v.extents(&fork[..count * 16]);
                    if !runs.is_empty() {
                        deleted.push(Deleted {
                            number,
                            size: Some(be64(raw, 56)),
                            runs,
                            times: modified(raw),
                        });
                    }
                }
                // Archivo vivo con sus tramos a la vista.
                (8, 2) => {
                    let count = (be32(raw, 76) as usize).min(fork.len() / 16);
                    for (block, n) in v.extents(&fork[..count * 16]) {
                        if let Some(block) = block {
                            allocated.push((start + block * v.block, n * v.block));
                        }
                    }
                }
                (0, 2) if mode == 0 && be64(raw, 56) == 0 && be32(raw, 76) == 0 => {
                    let runs = v.extents(fork);
                    if !runs.is_empty() {
                        deleted.push(Deleted {
                            number,
                            size: None,
                            runs,
                            times: modified(raw),
                        });
                    }
                }
                _ => {}
            }
        }
        pos += CHUNK;
        progress(pos.min(end), end);
    }
    allocated.sort_unstable();
    let taken = |at: u64, len: u64| {
        let i = allocated.partition_point(|&(from, n)| from + n <= at);
        allocated.get(i).is_some_and(|&(from, _)| from < at + len)
    };

    let mut found = Vec::new();
    for d in deleted {
        // Los tramos de una carpeta borrada no son un archivo.
        if let Some(&(Some(block), _)) = d.runs.first() {
            let mut magic = [0; 4];
            let read = src.read_at(start + block * v.block, &mut magic);
            if read.is_ok() && [b"XDB3", b"XDD3", b"XD2B", b"XD2D"].contains(&&magic) {
                continue;
            }
        }
        let blocks = d.runs.iter().fold(0u64, |sum, r| sum.saturating_add(r.1));
        let whole = blocks.saturating_mul(v.block);
        let bytes = d.size.filter(|&s| s > 0 && s <= whole).unwrap_or(whole);
        let used = d.runs.iter().any(|&(block, n)| {
            block.is_some_and(|b| taken(start + b * v.block, n.saturating_mul(v.block)))
        });
        found.push(Found {
            path: path(&names, v.root as u32, d.number as u32),
            stream: None,
            size: bytes,
            state: if bytes > size {
                State::Incomplete
            } else if used {
                State::Overwritten
            } else {
                // Sin mirar el mapa de libres: lo confirma el contenido.
                State::Unverified
            },
            data: Data::Runs(d.runs),
            initialized: bytes,
            geometry,
            unit: 0,
            times: d.times,
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Scan {
        found,
        unreadable,
        mft_unknown: false,
        other_cluster: None,
        allocated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);
    impl BlockSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            buf.copy_from_slice(&self.0[offset as usize..][..buf.len()]);
            Ok(())
        }
    }

    fn put(img: &mut [u8], at: usize, data: &[u8]) {
        img[at..at + data.len()].copy_from_slice(data);
    }

    #[test]
    fn a_deleted_file_keeps_its_name_and_extents() {
        let mut img = vec![0; 64 * 4096];
        put(&mut img, 0, b"XFSB");
        put(&mut img, 4, &4096u32.to_be_bytes());
        put(&mut img, 8, &64u64.to_be_bytes());
        put(&mut img, 56, &16u64.to_be_bytes());
        put(&mut img, 84, &64u32.to_be_bytes());
        put(&mut img, 100, &5u16.to_be_bytes());
        put(&mut img, 104, &512u16.to_be_bytes());
        put(&mut img, 123, &[3, 6]);
        put(&mut img, 216, &1u32.to_be_bytes());
        // Carpeta raíz (inodo 16) con la entrada del inodo 65, ya liberada.
        let dir = 3 * 4096;
        put(&mut img, dir, b"XDD3");
        put(&mut img, dir + 44, &16u32.to_be_bytes());
        let entry = dir + 64;
        put(&mut img, entry, &[0xFF, 0xFF, 0, 24]);
        put(&mut img, entry + 4, &65u32.to_be_bytes());
        put(&mut img, entry + 8, b"\x08foto.txt\x01");
        put(&mut img, entry + 22, &64u16.to_be_bytes());
        let inode = 8 * 4096 + 512;
        put(&mut img, inode, b"IN");
        put(&mut img, inode + 4, &[3, 2]);
        put(&mut img, inode + 152, &65u64.to_be_bytes());
        put(&mut img, inode + 176, &(10u128 << 21 | 1).to_be_bytes());
        put(&mut img, 10 * 4096, b"contenido");

        let mut src = Mem(img);
        let size = src.len();
        let scan = scan(&mut src, 0, size, &mut |_, _| {}).unwrap();
        assert_eq!(scan.found.len(), 1);
        let f = &scan.found[0];
        assert_eq!((f.path.as_str(), f.size), ("foto.txt", 4096));
        let mut out = Vec::new();
        crate::ntfs::extract(&mut src, f, &mut out).unwrap();
        assert!(out.starts_with(b"contenido") && out.len() == 4096);

        // Otro inodo que parece vivo, en un bloque que el índice ya no tiene asignado.
        let mut img = src.0;
        put(&mut img, 102, &512u16.to_be_bytes());
        put(&mut img, 1024, b"XAGI");
        put(&mut img, 1024 + 20, &5u32.to_be_bytes());
        put(&mut img, 1024 + 24, &1u32.to_be_bytes());
        put(&mut img, 5 * 4096, b"IAB3");
        put(&mut img, 5 * 4096 + 6, &1u16.to_be_bytes());
        let inode = 9 * 4096;
        put(&mut img, inode, b"IN");
        put(&mut img, inode + 2, &0o100_644u16.to_be_bytes());
        put(&mut img, inode + 4, &[3, 2]);
        put(&mut img, inode + 56, &9u64.to_be_bytes());
        put(&mut img, inode + 76, &1u32.to_be_bytes());
        put(&mut img, inode + 152, &72u64.to_be_bytes());
        put(&mut img, inode + 176, &(10u128 << 21 | 1).to_be_bytes());
        let mut src = Mem(img);
        let scan = super::scan(&mut src, 0, size, &mut |_, _| {}).unwrap();
        assert!(scan.found.iter().any(|f| f.size == 9));
    }
}
