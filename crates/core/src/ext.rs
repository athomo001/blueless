//! Archivos borrados en ext2, ext3 y ext4 (docs/investigacion/12-ext.md).
//!
//! Desde Linux 5.13 el borrado limpia el nombre, y el tamaño y el mapa del inodo
//! se ponen a cero: casi todo sale de las copias antiguas que guarda el journal.

use crate::tr;
use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, UNIX_EPOCH};

use crate::ntfs::{self, Data, Found, Geometry, Scan, State, Times};
use crate::{BlockSource, salvage, u16le, u32le};

const ROOT: u32 = 2;
const JOURNAL: u32 = 8;
const FIRST_INODE: u32 = 11;
const JBD2: u32 = 0xC03B_3998;
// Límites propios frente a datos hostiles.
const MAX_JOURNAL: u64 = 1 << 20; // bloques
const MAX_MAP: usize = 1 << 22; // bloques de un archivo: 16 GiB con bloques de 4 KiB
const MAX_DIR: usize = 1 << 14; // bloques de una carpeta

struct Volume {
    start: u64,
    size: u64,
    block: u64,
    blocks: u64,
    first_data: u64,
    bpg: u64,
    ipg: u32,
    /// Bloques por cada bit del mapa (bigalloc).
    ratio: u64,
    inodes: u32,
    inode_size: usize,
    desc: usize,
    incompat: u32,
    /// Bloque del superbloque usado: la tabla de grupos va detrás.
    at: u64,
    journal_inum: u32,
    jnl_blocks: [u8; 60],
}

fn superblock(b: &[u8], at: u64, start: u64, size: u64) -> Option<Volume> {
    if u16le(b, 0x38) != 0xEF53 {
        return None;
    }
    let (log, cluster_log) = (u32le(b, 0x18), u32le(b, 0x1C));
    if log > 6 || cluster_log > 20 || cluster_log < log {
        return None;
    }
    let block = 1024u64 << log;
    let ratio = 1u64 << (cluster_log - log);
    let incompat = u32le(b, 0x60);
    let wide = incompat & 0x80 != 0;
    let high = if wide { u32le(b, 0x150) } else { 0 };
    let blocks = u64::from(high) << 32 | u64::from(u32le(b, 0x04));
    let first_data = u64::from(u32le(b, 0x14));
    let (bpg, ipg) = (u64::from(u32le(b, 0x20)), u32le(b, 0x28));
    let inode_size = match u32le(b, 0x4C) {
        0 => 128,
        _ => usize::from(u16le(b, 0x58)),
    };
    let desc = if wide {
        usize::from(u16le(b, 0xFE))
    } else {
        32
    };
    let sane = inode_size.is_power_of_two()
        && (128..=block as usize).contains(&inode_size)
        && desc.is_power_of_two()
        && (32..=block as usize).contains(&desc)
        && bpg > 0
        && bpg <= 8 * block * ratio
        && bpg % ratio == 0
        && ipg > 0
        && u64::from(ipg) <= 8 * block
        && blocks.min(size / block) > first_data
        && first_data <= 1;
    sane.then(|| Volume {
        start,
        size,
        block,
        // Nunca más de lo que cabe en el origen.
        blocks: blocks.min(size / block),
        first_data,
        bpg,
        ipg,
        ratio,
        inodes: u32le(b, 0),
        inode_size,
        desc,
        incompat,
        at,
        journal_inum: u32le(b, 0xE0),
        jnl_blocks: b[0x10C..0x10C + 60].try_into().expect("60 bytes"),
    })
}

fn open(src: &mut dyn BlockSource, start: u64, size: u64) -> Option<Volume> {
    let mut read = |at: u64| {
        let mut b = [0; 1024];
        let from = start.checked_add(at).filter(|_| at + 1024 <= size)?;
        src.read_at(from, &mut b).ok()?;
        Some(b)
    };
    if let Some(v) = read(1024).and_then(|b| superblock(&b, u64::from(b[0x18] == 0), start, size)) {
        return Some(v);
    }
    // La copia del segundo grupo, para los tamaños de bloque habituales.
    [4096u64, 1024].iter().find_map(|&bs| {
        let at = u64::from(bs == 1024) + 8 * bs;
        let v = superblock(&read(at * bs)?, at, start, size)?;
        (v.block == bs).then_some(v)
    })
}

/// Lo que se sabe de cada grupo.
struct Groups {
    tables: Vec<u64>,
    /// Un bit por bloque (o clúster) ocupado.
    used: Vec<u8>,
    complete: bool,
}

struct Reader<'a> {
    src: &'a mut dyn BlockSource,
    v: Volume,
    bad: Vec<(u64, u64)>,
    /// Copias antiguas de cada bloque en el journal: (transacción, bloque, escapada).
    copies: HashMap<u64, Vec<Copy>>,
}

impl Reader<'_> {
    fn block(&mut self, n: u64) -> Option<Vec<u8>> {
        if n >= self.v.blocks {
            return None;
        }
        let mut b = vec![0; self.v.block as usize];
        let at = self.v.start + n * self.v.block;
        salvage(self.src, at, &mut b, &mut self.bad);
        Some(b)
    }

    fn copy(&mut self, (_, at, escaped): (u32, u64, bool)) -> Option<Vec<u8>> {
        let mut b = self.block(at)?;
        if escaped {
            b[..4].copy_from_slice(&JBD2.to_be_bytes());
        }
        Some(b)
    }

    fn groups(&mut self) -> Option<Groups> {
        let v = &self.v;
        let count = (v.blocks - v.first_data).div_ceil(v.bpg);
        let bytes = count.checked_mul(v.desc as u64)?;
        if bytes > v.size || count > 1 << 22 {
            return None;
        }
        let (desc, block, wide) = (v.desc, v.block, v.incompat & 0x80 != 0 && v.desc >= 64);
        let (from, bitmap) = (v.at + 1, (v.bpg / v.ratio / 8) as usize);
        let mut table = Vec::new();
        for i in 0..bytes.div_ceil(block) {
            table.extend(self.block(from + i)?);
        }
        let mut out = Groups {
            tables: Vec::new(),
            used: Vec::new(),
            complete: true,
        };
        for d in table.chunks(desc).take(count as usize) {
            let field = |lo: usize, hi: usize| {
                let high = if wide { u32le(d, hi) } else { 0 };
                u64::from(high) << 32 | u64::from(u32le(d, lo))
            };
            out.tables.push(field(0x08, 0x28));
            let lost = self.bad.len();
            // BLOCK_UNINIT: el mapa del disco no vale; el grupo está libre.
            let map = match u16le(d, 0x12) & 2 {
                0 => self.block(field(0x00, 0x20)),
                _ => Some(vec![0; block as usize]),
            };
            out.complete &= map.is_some() && self.bad.len() == lost;
            let mut map = map.unwrap_or_default();
            map.resize(bitmap, 0);
            out.used.extend(map);
        }
        Some(out)
    }

    fn inode_raw(&mut self, groups: &Groups, ino: u32) -> Option<Vec<u8>> {
        let index = ino.checked_sub(1)?;
        let table = *groups.tables.get((index / self.v.ipg) as usize)?;
        let byte = (index % self.v.ipg) as usize * self.v.inode_size;
        let block = self.block(table.checked_add((byte as u64) / self.v.block)?)?;
        let at = byte % self.v.block as usize;
        block.get(at..at + self.v.inode_size).map(<[u8]>::to_vec)
    }

    /// Tramos (bloque lógico, bloque físico, largo) de un nodo de extensiones.
    fn extents(
        &mut self,
        node: &[u8],
        depth: Option<u16>,
        nodes: &mut usize,
        out: &mut Vec<(u64, Option<u64>, u64)>,
    ) -> Option<()> {
        let (entries, max) = (usize::from(u16le(node, 2)), usize::from(u16le(node, 4)));
        let level = u16le(node, 6);
        *nodes += 1;
        if u16le(node, 0) != 0xF30A
            || entries > max
            || 12 + 12 * entries > node.len()
            || level > 5
            || depth.is_some_and(|d| d != level)
            || *nodes > 1 << 16
        {
            return None;
        }
        for e in node[12..12 + 12 * entries].as_chunks::<12>().0 {
            let logical = u64::from(u32le(e, 0));
            if level == 0 {
                let mut len = u64::from(u16le(e, 4));
                // Sin inicializar: se lee como ceros.
                let unwritten = len > 32768;
                if unwritten {
                    len -= 32768;
                }
                let physical = u64::from(u16le(e, 6)) << 32 | u64::from(u32le(e, 8));
                let end = physical.checked_add(len)?;
                if len == 0 || physical <= self.v.first_data || end > self.v.blocks {
                    return None;
                }
                out.push((logical, (!unwritten).then_some(physical), len));
            } else {
                let child = u64::from(u16le(e, 8)) << 32 | u64::from(u32le(e, 4));
                // El bloque puede estar ya reutilizado: entonces, sus copias.
                let mut versions = self.copies.get(&child).cloned().unwrap_or_default();
                versions.sort_unstable_by_key(|c| std::cmp::Reverse(c.0));
                let kept = out.len();
                let current = self.block(child)?;
                if self
                    .extents(&current, Some(level - 1), nodes, out)
                    .is_some()
                {
                    continue;
                }
                let found = versions.into_iter().take(4).any(|c| {
                    out.truncate(kept);
                    self.copy(c)
                        .is_some_and(|b| self.extents(&b, Some(level - 1), nodes, out).is_some())
                });
                if !found {
                    return None;
                }
            }
        }
        Some(())
    }

    /// Bloques indirectos de ext2/3: `level` saltos hasta los datos.
    fn indirect(&mut self, block: u64, level: u32, need: usize, out: &mut Vec<Option<u64>>) {
        let each = (self.v.block / 4) as usize;
        if block == 0 || block >= self.v.blocks {
            let holes = each.saturating_pow(level).min(need - out.len());
            out.resize(out.len() + holes, None);
            return;
        }
        let Some(table) = self.block(block) else {
            return;
        };
        for p in table.as_chunks::<4>().0 {
            if out.len() >= need {
                return;
            }
            let p = u64::from(u32::from_le_bytes(*p));
            if level == 1 {
                out.push(Some(p).filter(|&p| p != 0 && p < self.v.blocks));
            } else {
                self.indirect(p, level - 1, need, out);
            }
        }
    }

    /// Dónde está el contenido de un inodo, como tramos de bloques. `None` si el
    /// mapa ya no existe o no es creíble.
    fn map(&mut self, inode: &Inode) -> Option<Map> {
        let need = usize::try_from(inode.size.div_ceil(self.v.block)).ok()?;
        if need == 0 || need > MAX_MAP {
            return None;
        }
        let mut blocks = Vec::new();
        if inode.flags & 0x80000 != 0 {
            let mut extents = Vec::new();
            self.extents(&inode.map, None, &mut 0, &mut extents)?;
            if extents.is_empty() {
                return None;
            }
            extents.sort_unstable_by_key(|e| e.0);
            for (logical, physical, len) in extents {
                let logical = usize::try_from(logical).ok()?;
                if logical < blocks.len() {
                    return None; // solapados
                }
                blocks.resize(logical.min(need), None);
                let take = (len as usize).min(need - blocks.len());
                blocks.extend((0..take).map(|i| physical.map(|p| p + i as u64)));
            }
        } else {
            let pointers: Vec<u64> = inode
                .map
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&p| u64::from(u32::from_le_bytes(p)))
                .collect();
            if pointers.iter().all(|&p| p == 0) {
                return None;
            }
            for &p in pointers.iter().take(12).take(need) {
                blocks.push(Some(p).filter(|&p| p != 0 && p < self.v.blocks));
            }
            for level in 1..=3 {
                if blocks.len() < need {
                    self.indirect(pointers[11 + level], level as u32, need, &mut blocks);
                }
            }
        }
        blocks.resize(need, None);
        let mut runs: Vec<(Option<u64>, u64)> = Vec::new();
        for b in blocks {
            match runs.last_mut() {
                Some((None, n)) if b.is_none() => *n += 1,
                Some((Some(from), n)) if b == Some(*from + *n) => *n += 1,
                _ => runs.push((b, 1)),
            }
        }
        Some(runs)
    }

    /// Lee la cadena de descriptores de todo el journal, no solo la parte vigente.
    fn read_journal(&mut self, groups: &Groups, progress: &mut dyn FnMut(u64, u64)) {
        let own = (self.v.journal_inum == JOURNAL)
            .then(|| self.inode_raw(groups, JOURNAL))
            .flatten()
            .and_then(|r| Inode::parse(&r));
        // Si el inodo está dañado, el superbloque guarda una copia de su mapa.
        let backup = Inode {
            flags: if u16le(&self.v.jnl_blocks, 0) == 0xF30A {
                0x80000
            } else {
                0
            },
            size: MAX_JOURNAL * self.v.block,
            map: self.v.jnl_blocks,
            ..Inode::default()
        };
        let runs = match own.and_then(|i| self.map(&i)) {
            Some(runs) => runs,
            None => self.map(&backup).unwrap_or_default(),
        };
        let at: Vec<u64> = runs
            .iter()
            .filter_map(|&(b, n)| Some((b?, n)))
            .flat_map(|(b, n)| b..b + n)
            .take(MAX_JOURNAL as usize)
            .collect();
        let Some(head) = at.first().and_then(|&b| self.block(b)) else {
            return;
        };
        let be = |b: &[u8], i: usize| u32::from_be_bytes(b[i..i + 4].try_into().expect("4 bytes"));
        if be(&head, 0) != JBD2 || u64::from(be(&head, 0x0C)) != self.v.block {
            return;
        }
        let incompat = if be(&head, 4) == 4 {
            be(&head, 0x28)
        } else {
            0
        };
        let (wide, v2, v3) = (incompat & 2 != 0, incompat & 8 != 0, incompat & 0x10 != 0);
        let len = (be(&head, 0x10) as usize).min(at.len());
        let first = (be(&head, 0x14) as usize).max(1);
        if first >= len {
            return;
        }
        let size = match (v3, wide) {
            (true, _) => 16,
            (false, true) => 12,
            (false, false) => 8,
        } + if v2 && !v3 { 2 } else { 0 };
        let end = self.v.block as usize - if v2 || v3 { 4 } else { 0 };
        for i in first..len {
            if crate::halted() {
                return;
            }
            progress(i as u64, len as u64);
            let Some(d) = self.block(at[i]) else { continue };
            if be(&d, 0) != JBD2 || be(&d, 4) != 1 {
                continue;
            }
            let tid = be(&d, 8);
            let (mut p, mut next) = (12, i);
            while p + size <= end {
                let flags = if v3 {
                    be(&d, p + 4)
                } else {
                    u32::from(u16::from_be_bytes([d[p + 6], d[p + 7]]))
                };
                let high = match (v3, wide) {
                    (true, _) => be(&d, p + 8),
                    (false, true) => be(&d, p + 8),
                    (false, false) => 0,
                };
                let block = u64::from(high) << 32 | u64::from(be(&d, p));
                next += 1;
                if next >= len {
                    next = first + (next - len);
                }
                if block < self.v.blocks
                    && let Some(&data) = at.get(next)
                {
                    let copy = (tid, data, flags & 1 != 0);
                    self.copies.entry(block).or_default().push(copy);
                }
                p += size + if flags & 2 == 0 { 16 } else { 0 };
                if flags & 8 != 0 {
                    break;
                }
            }
        }
    }
}

#[derive(Clone)]
struct Inode {
    mode: u16,
    links: u16,
    dtime: u32,
    size: u64,
    flags: u32,
    generation: u32,
    map: [u8; 60],
    times: Times,
}

impl Default for Inode {
    fn default() -> Self {
        Self {
            mode: 0,
            links: 0,
            dtime: 0,
            size: 0,
            flags: 0,
            generation: 0,
            map: [0; 60],
            times: Times::default(),
        }
    }
}

impl Inode {
    fn parse(r: &[u8]) -> Option<Self> {
        let mode = u16le(r.get(..128)?, 0);
        // Solo archivos y carpetas.
        if !matches!(mode & 0xF000, 0x8000 | 0x4000) {
            return None;
        }
        let time = |at: usize| {
            let secs = u32le(r, at);
            (secs > 0).then(|| UNIX_EPOCH + Duration::from_secs(secs.into()))
        };
        let created = r.len() >= 0x94 && u16le(r, 0x80) >= 0x14;
        Some(Self {
            mode,
            links: u16le(r, 0x1A),
            dtime: u32le(r, 0x14),
            size: u64::from(u32le(r, 0x6C)) << 32 | u64::from(u32le(r, 0x04)),
            flags: u32le(r, 0x20),
            generation: u32le(r, 0x64),
            map: r[0x28..0x28 + 60].try_into().expect("60 bytes"),
            times: Times {
                created: created.then(|| time(0x90)).flatten(),
                modified: time(0x10),
                local: false,
            },
        })
    }

    fn folder(&self) -> bool {
        self.mode & 0xF000 == 0x4000
    }

    fn alive(&self) -> bool {
        self.links > 0 && self.dtime == 0
    }
}

/// Entradas de un bloque de carpeta: (inodo, nombre, borrada). Las borradas son las
/// que quedaron escondidas en el hueco de la anterior.
fn entries(b: &[u8], inodes: u32) -> Vec<(u32, String, bool)> {
    // Devuelve (inodo, rec_len, nombre) si en `at` hay algo con forma de entrada.
    let entry = |at: usize| {
        let head = b.get(at..at + 8)?;
        let (ino, rec, len) = (
            u32le(head, 0),
            usize::from(u16le(head, 4)),
            head[6] as usize,
        );
        let name = b.get(at + 8..at + 8 + len)?;
        let valid = rec >= 8 + len
            && rec % 4 == 0
            && at + rec <= b.len()
            && len > 0
            && head[7] <= 7
            && ino <= inodes
            && !name.contains(&0)
            && !name.contains(&b'/');
        valid.then(|| (ino, rec, String::from_utf8_lossy(name).into_owned()))
    };
    let mut out = Vec::new();
    let mut add = |ino: u32, name: String, gone: bool| {
        if ino != 0 && name != "." && name != ".." {
            out.push((ino, name, gone));
        }
    };
    let mut at = 0;
    while at + 8 <= b.len() {
        let rec = usize::from(u16le(b, at + 4));
        if rec < 8 || rec % 4 != 0 || at + rec > b.len() {
            break;
        }
        let mut hidden = at + 8 + usize::from(b[at + 6]).next_multiple_of(4);
        if let Some((ino, _, name)) = entry(at) {
            add(ino, name, false);
        }
        while hidden + 8 <= at + rec {
            match entry(hidden) {
                Some((ino, _, name)) if ino != 0 => {
                    hidden += 8 + name.len().next_multiple_of(4);
                    add(ino, name, true);
                }
                _ => hidden += 4,
            }
        }
        at += rec;
    }
    out
}

/// Tramos de bloques de un archivo; `None` es un hueco.
type Map = Vec<(Option<u64>, u64)>;

/// Copia de un bloque en el journal: (transacción, bloque donde está, escapada).
type Copy = (u32, u64, bool);

/// Un nombre visto: en qué transacción, dentro de qué carpeta.
type Sighting = (u32, u32, String);

/// La versión más útil de un archivo: (transacción en que se vio, inodo, mapa).
type Version = (u32, Inode, Map);

fn path_of(names: &HashMap<u32, Vec<Sighting>>, ino: u32, when: u32) -> String {
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    let (mut current, mut when) = (ino, when);
    while current != ROOT {
        // El nombre que tenía entonces: un número de inodo se reutiliza.
        let best = names.get(&current).and_then(|all| {
            let before = all.iter().filter(|s| s.0 <= when).max_by_key(|s| s.0);
            before.or_else(|| all.iter().min_by_key(|s| s.0))
        });
        let Some((_, parent, name)) = best else {
            parts.push(format!("inodo_{current}"));
            parts.push("_huerfanos".into());
            break;
        };
        if !seen.insert(current) || parts.len() > 64 {
            break;
        }
        parts.push(name.clone());
        (current, when) = (*parent, u32::MAX);
    }
    parts.reverse();
    parts.join("/")
}

/// Archivos borrados del volumen ext que empieza en `start`. Lee las tablas de
/// inodos, las carpetas y el journal, no el volumen entero.
pub fn scan(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            tr!("no es un volumen ext legible", "not a readable ext volume"),
        )
    };
    let size = size.min(src.len().saturating_sub(start));
    let v = open(src, start, size).ok_or_else(invalid)?;
    if v.incompat & 0x10 != 0 {
        // shortcut: meta_bg reparte la tabla de grupos; mke2fs no lo usa por defecto.
        return Err(io::Error::other(tr!(
            "ext con meta_bg: todavía no soportado",
            "ext with meta_bg: not supported yet"
        )));
    }
    let mut r = Reader {
        src,
        v,
        bad: Vec::new(),
        copies: HashMap::new(),
    };
    let groups = r.groups().ok_or_else(invalid)?;
    r.read_journal(&groups, progress);

    // 1. Las tablas de inodos de ahora.
    let per_block = r.v.block as usize / r.v.inode_size;
    let table_blocks = u64::from(r.v.ipg).div_ceil(per_block as u64);
    let mut places = HashMap::new(); // bloque de tabla -> primer inodo
    let mut current: HashMap<u32, Inode> = HashMap::new();
    for (g, &table) in groups.tables.iter().enumerate() {
        if crate::halted() {
            break;
        }
        progress(g as u64 + 1, groups.tables.len() as u64);
        let base = g as u64 * u64::from(r.v.ipg) + 1;
        for i in 0..table_blocks {
            let Ok(first) = u32::try_from(base + i * per_block as u64) else {
                break;
            };
            places.insert(table + i, first);
            let Some(block) = r.block(table + i) else {
                break;
            };
            for (n, raw) in block.chunks(r.v.inode_size).enumerate() {
                let ino = first.saturating_add(n as u32);
                if (ino == ROOT || ino >= FIRST_INODE)
                    && ino <= r.v.inodes
                    && let Some(inode) = Inode::parse(raw)
                {
                    current.insert(ino, inode);
                }
            }
        }
    }

    // 2. Las versiones antiguas de esas tablas, y la mejor de cada archivo.
    let mut versions: HashMap<(u32, u32), Version> = HashMap::new();
    let mut folders: Vec<(u32, Map)> = Vec::new();
    let mut old: Vec<(u64, u32, Vec<Copy>)> = places
        .iter()
        .filter_map(|(b, &first)| Some((*b, first, r.copies.get(b)?.clone())))
        .collect();
    old.sort_unstable_by_key(|o| o.0);
    let mut candidates: Vec<(u32, u32, Inode)> = Vec::new(); // (transacción, inodo)
    for (_, first, copies) in old {
        for copy in copies {
            let Some(block) = r.copy(copy) else { continue };
            for (n, raw) in block.chunks(r.v.inode_size).enumerate() {
                let ino = first.saturating_add(n as u32);
                if (ino == ROOT || ino >= FIRST_INODE)
                    && let Some(inode) = Inode::parse(raw).filter(|i| i.size > 0)
                {
                    candidates.push((copy.0, ino, inode));
                }
            }
        }
    }
    // Lo que se borró sin limpiar el inodo (kernels viejos, otras herramientas).
    for (&ino, inode) in &current {
        candidates.push((u32::MAX, ino, inode.clone()));
    }
    candidates.sort_by_key(|c| (std::cmp::Reverse(c.0), c.1));
    let mut done_folders = HashSet::new();
    for (tid, ino, inode) in candidates {
        if inode.folder() {
            // Borrada, su inodo de ahora no tiene bloques: hay que llegar a la copia antigua.
            if !done_folders.contains(&ino)
                && let Some(map) = r.map(&inode)
            {
                done_folders.insert(ino);
                folders.push((ino, map));
            }
            continue;
        }
        // Sigue existiendo: no está borrado.
        let exists = current
            .get(&ino)
            .is_some_and(|c| c.alive() && c.generation == inode.generation);
        let key = (ino, inode.generation);
        if exists || inode.size == 0 || versions.contains_key(&key) {
            continue;
        }
        if let Some(map) = r.map(&inode) {
            versions.insert(key, (tid, inode, map));
        }
    }

    // 3. Los nombres: carpetas de ahora (con sus huecos) y sus copias antiguas.
    let mut names: HashMap<u32, Vec<Sighting>> = HashMap::new();
    for (parent, map) in folders {
        let blocks = map
            .iter()
            .filter_map(|&(b, n)| Some((b?, n)))
            .flat_map(|(b, n)| b..b + n)
            .take(MAX_DIR);
        for block in blocks {
            let mut see = |when: u32, data: Vec<u8>, inodes: u32| {
                for (ino, name, gone) in entries(&data, inodes) {
                    // Un hueco no dice cuándo: solo sirve si no hay nada mejor.
                    let when = if gone { 0 } else { when };
                    names.entry(ino).or_default().push((when, parent, name));
                }
            };
            for copy in r.copies.get(&block).cloned().unwrap_or_default() {
                if let Some(data) = r.copy(copy) {
                    see(copy.0, data, r.v.inodes);
                }
            }
            if let Some(data) = r.block(block) {
                see(u32::MAX, data, r.v.inodes);
            }
        }
    }

    // 4. Cada versión, con su ruta y lo fiable que es.
    let geometry = Geometry {
        start,
        size,
        cluster: r.v.block,
        record: 0,
        mft: 0,
        mirror: 0,
    };
    let (first_data, ratio) = (r.v.first_data, r.v.ratio);
    let used = |block: u64| {
        let bit = block.saturating_sub(first_data) / ratio;
        block >= first_data
            && groups
                .used
                .get((bit / 8) as usize)
                .is_some_and(|b| b & (1 << (bit % 8)) != 0)
    };
    let mut found = Vec::new();
    let mut claims = Vec::new();
    for ((ino, _), (tid, inode, map)) in versions {
        let taken = map
            .iter()
            .filter_map(|&(b, n)| Some((b?, n)))
            .any(|(b, n)| (b..b + n).any(used));
        let state = if taken {
            State::Overwritten
        } else if !groups.complete {
            State::Unverified
        } else {
            State::Probable
        };
        let owner = found.len();
        claims.extend(map.iter().filter_map(|&(b, n)| Some((b?, b? + n, owner))));
        found.push(Found {
            path: path_of(&names, ino, tid),
            stream: None,
            size: inode.size,
            state,
            data: Data::Runs(map),
            initialized: inode.size,
            geometry,
            unit: 0,
            times: inode.times,
        });
    }
    // Dos borrados que reclaman el mismo bloque: ninguno se da por bueno.
    claims.sort_unstable();
    let mut reach = (0, 0);
    for (from, to, owner) in claims {
        if from < reach.0 && owner != reach.1 {
            for i in [owner, reach.1] {
                if found[i].state == State::Probable {
                    found[i].state = State::Doubtful;
                }
            }
        }
        if to > reach.0 {
            reach = (to, owner);
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Scan {
        found,
        unreadable: r.bad.iter().map(|b| b.1).sum(),
        mft_unknown: false,
        other_cluster: None,
        allocated: ntfs::allocated(&geometry, used),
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
        fn read_at(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
            let from = usize::try_from(at).ok();
            let data = from.and_then(|a| self.0.get(a..a.checked_add(buf.len())?));
            buf.copy_from_slice(data.ok_or(io::ErrorKind::UnexpectedEof)?);
            Ok(())
        }
    }

    fn put(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// ext2 de un grupo, bloques de 1 KiB, con un archivo borrado a la antigua:
    /// el inodo conserva su mapa y el nombre queda en el hueco de la carpeta.
    fn small() -> Vec<u8> {
        let mut img = vec![0; 128 * 1024];
        let sb = &mut img[1024..2048];
        for (at, v) in [(0, 32), (4, 128), (0x14, 1), (0x20, 8192), (0x28, 32)] {
            put(sb, at, v);
        }
        sb[0x38..0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        // Tabla de grupos: mapa en el bloque 3, inodos desde el 5.
        put(&mut img, 2 * 1024, 3);
        put(&mut img, 2 * 1024 + 8, 5);
        let inode = |n: usize| 5 * 1024 + (n - 1) * 128;
        for (n, mode, size, links, block) in [(2, 0x41ED, 1024, 2, 20), (12, 0x81A4, 5, 0, 30)] {
            let at = inode(n);
            img[at..at + 2].copy_from_slice(&u16::to_le_bytes(mode));
            put(&mut img, at + 4, size);
            img[at + 0x1A] = links;
            put(&mut img, at + 0x28, block);
        }
        // Raíz: "." y detrás, escondida, la entrada borrada.
        let dir = &mut img[20 * 1024..21 * 1024];
        put(dir, 0, 2);
        (dir[4], dir[5], dir[6], dir[7], dir[8]) = (0, 4, 1, 2, b'.');
        put(dir, 12, 12);
        (dir[16], dir[18], dir[19]) = (16, 8, 1);
        dir[20..28].copy_from_slice(b"nota.txt");
        img[30 * 1024..30 * 1024 + 5].copy_from_slice(b"hola\n");
        img
    }

    #[test]
    fn recovers_a_file_whose_name_hides_in_the_folder_slack() {
        let mut src = Mem(small());
        let len = src.len();
        let found = scan(&mut src, 0, len, &mut |_, _| {}).unwrap().found;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "nota.txt");
        let mut out = Vec::new();
        ntfs::extract(&mut src, &found[0], &mut out).unwrap();
        assert_eq!(out, b"hola\n");
    }

    #[test]
    fn hostile_volumes_do_not_panic() {
        let base = small();
        let mut x = 1u32;
        let mut random = move |n: usize| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (x >> 8) as usize % n
        };
        for _ in 0..600 {
            let mut img = base.clone();
            // Superbloque, tabla de grupos, inodos y carpeta con bytes al azar.
            for _ in 0..12 {
                let at = [
                    1024 + random(256),
                    2048 + random(32),
                    5 * 1024 + random(4096),
                    20 * 1024 + random(64),
                ][random(4)];
                img[at] = random(256) as u8;
            }
            let mut src = Mem(img);
            let len = src.len();
            let _ = scan(&mut src, 0, len, &mut |_, _| {});
        }
    }
}
