//! Borrados en Btrfs (14). Cada cambio escribe nodos nuevos y deja los viejos: se leen
//! todas las hojas y se ofrece lo que ya no figura en ningún subvolumen vigente.
// shortcut: un solo dispositivo (perfiles simple y DUP) y sin descomprimir.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::time::{Duration, UNIX_EPOCH};

use crate::ntfs::{Data, Scan};
use crate::sweep::{self, sweep};
use crate::{BlockSource, tr};

pub(crate) const SUPER: u64 = 0x10000;
pub(crate) const MAGIC: &[u8] = b"_BHRfS_M";

const INODE: u8 = 1;
const INODE_REF: u8 = 12;
const EXTENT: u8 = 108;
const ROOT_ITEM: u8 = 132;
const CHUNK_ITEM: u8 = 228;
/// Primer subvolumen y primer inodo de usuario.
const FS_TREE: u64 = 5;
const FIRST: u64 = 256;
const HEADER: usize = 101;

fn le16(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}
fn le32(b: &[u8], at: usize) -> u32 {
    u32::from(le16(b, at)) | u32::from(le16(b, at + 2)) << 16
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from(le32(b, at)) | u64::from(le32(b, at + 4)) << 32
}

struct Key {
    id: u64,
    kind: u8,
    offset: u64,
}

fn key(b: &[u8]) -> Key {
    Key {
        id: le64(b, 0),
        kind: b.get(8).copied().unwrap_or(0),
        offset: le64(b, 9),
    }
}

/// Los elementos de una hoja.
fn items(node: &[u8]) -> impl Iterator<Item = (Key, &[u8])> {
    let count = (le32(node, 96) as usize).min(node.len().saturating_sub(HEADER) / 25);
    (0..count).filter_map(move |i| {
        let at = HEADER + 25 * i;
        let from = HEADER + le32(node, at + 17) as usize;
        let len = le32(node, at + 21) as usize;
        Some((key(&node[at..]), node.get(from..from.checked_add(len)?)?))
    })
}

/// (posición lógica, longitud, posición en el dispositivo).
#[derive(Default)]
struct Chunks(BTreeMap<u64, (u64, u64)>);

impl Chunks {
    /// Un reparto entre varios discos no se sabe leer: solo simple y DUP.
    fn add(&mut self, logical: u64, item: &[u8]) {
        let (length, kind) = (le64(item, 0), le64(item, 24));
        // RAID0, RAID1, RAID10, RAID5, RAID6, RAID1C3, RAID1C4.
        if kind & 0x7D8 == 0 && length > 0 && item.len() >= 80 {
            self.0.insert(logical, (length, le64(item, 56)));
        }
    }

    fn physical(&self, logical: u64, len: u64) -> Option<u64> {
        let (&from, &(size, at)) = self.0.range(..=logical).next_back()?;
        (logical - from)
            .checked_add(len)
            .filter(|&end| end <= size)?;
        at.checked_add(logical - from)
    }
}

#[derive(Clone, Default)]
struct File {
    size: u64,
    modified: u64,
    generation: u64,
    mode: u32,
    name: Option<(u64, String)>,
    /// Posición en el archivo -> (generación, elemento).
    extents: BTreeMap<u64, (u64, Vec<u8>)>,
}

/// (subvolumen, inodo) -> lo que se sabe de él.
#[derive(Default)]
struct Files(HashMap<(u64, u64), File>);

impl Files {
    fn leaf(&mut self, node: &[u8]) {
        let (generation, tree) = (le64(node, 80), le64(node, 88));
        if tree != FS_TREE && !(FIRST..1 << 62).contains(&tree) {
            return;
        }
        for (key, data) in items(node) {
            if key.id < FIRST {
                continue;
            }
            let file = self.0.entry((tree, key.id)).or_default();
            match key.kind {
                // Con tamaño cero es un paso del borrado: se queda lo anterior.
                INODE if data.len() >= 160 => {
                    file.mode = le32(data, 52);
                    let size = le64(data, 16);
                    if size > 0 && generation >= file.generation {
                        file.generation = generation;
                        file.size = size;
                        file.modified = le64(data, 136);
                    }
                }
                INODE_REF => {
                    let len = usize::from(le16(data, 8));
                    if let Some(name) = data.get(10..10 + len) {
                        let name = String::from_utf8_lossy(name).into_owned();
                        file.name = Some((key.offset, name));
                    }
                }
                EXTENT if data.len() >= 21 => {
                    let new = (generation, data.to_vec());
                    if file
                        .extents
                        .get(&key.offset)
                        .is_none_or(|e| e.0 <= generation)
                    {
                        file.extents.insert(key.offset, new);
                    }
                }
                _ => {}
            }
        }
    }
}

struct Volume<'a> {
    src: &'a mut dyn BlockSource,
    start: u64,
    node: usize,
    chunks: Chunks,
}

impl Volume<'_> {
    fn read(&mut self, logical: u64) -> Option<Vec<u8>> {
        let at = self.chunks.physical(logical, self.node as u64)?;
        let mut node = vec![0; self.node];
        self.src.read_at(self.start + at, &mut node).ok()?;
        (le64(&node, 48) == logical).then_some(node)
    }

    /// Entrega las hojas del árbol vigente que cuelga de `root`.
    fn walk(&mut self, root: u64, see: &mut dyn FnMut(&[u8])) -> bool {
        let mut pending = vec![root];
        let mut seen = HashSet::new();
        let mut complete = true;
        while let Some(at) = pending.pop() {
            if !seen.insert(at) {
                continue;
            }
            let Some(node) = self.read(at) else {
                complete = false;
                continue;
            };
            if node[100] == 0 {
                see(&node);
                continue;
            }
            let count = (le32(&node, 96) as usize).min((node.len() - HEADER) / 33);
            pending.extend((0..count).map(|i| le64(&node, HEADER + 33 * i + 17)));
        }
        complete
    }
}

/// Elemento de datos en línea o tramos, listo para extraer.
fn content(file: &File, chunks: &Chunks, sector: u64) -> (Data, bool, Vec<(u64, u64)>) {
    let mut runs = Vec::new();
    let mut used = Vec::new();
    let mut at = 0;
    let mut readable = true;
    for (&offset, (_, e)) in &file.extents {
        // Comprimido o cifrado.
        readable &= e[16] == 0 && e[17] == 0;
        if e[20] == 0 {
            return (Data::Resident(e[21..].to_vec()), readable, used);
        }
        let (disk, skip, len) = (le64(e, 21), le64(e, 37), le64(e, 45));
        if offset < at || offset % sector != 0 {
            continue;
        }
        if offset > at {
            runs.push((None, (offset - at) / sector));
        }
        let count = len.div_ceil(sector);
        // Reservado sin escribir o hueco: ceros.
        let place = (disk > 0 && e[20] == 1)
            .then(|| chunks.physical(disk.saturating_add(skip), len))
            .flatten();
        if disk > 0 && e[20] == 1 && (place.is_none() || place.is_some_and(|p| p % sector != 0)) {
            break;
        }
        runs.push((place.map(|p| p / sector), count));
        used.extend(place.map(|p| (p, len)));
        at = offset.saturating_add(count.saturating_mul(sector));
    }
    (Data::Runs(runs), readable, used)
}

pub fn scan(
    src: &mut dyn BlockSource,
    start: u64,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Scan> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            tr!(
                "no es un volumen Btrfs legible",
                "not a readable Btrfs volume"
            ),
        )
    };
    let size = size.min(src.len().saturating_sub(start));
    let mut head = vec![0; 4096];
    src.read_at(start.checked_add(SUPER).ok_or_else(invalid)?, &mut head)?;
    let sector = u64::from(le32(&head, 0x90));
    let node = le32(&head, 0x94) as usize;
    if &head[0x40..0x48] != MAGIC
        || !sector.is_power_of_two()
        || !(512..=65536).contains(&sector)
        || !node.is_power_of_two()
        || !(4096..=65536).contains(&node)
    {
        return Err(invalid());
    }
    let fsid = head[0x20..0x30].to_vec();

    // El superbloque trae los primeros tramos: (clave, elemento) seguidos.
    let mut chunks = Chunks::default();
    let array = &head[0x32B..0x32B + (le32(&head, 0xA0) as usize).min(2048)];
    let mut at = 0;
    while let Some(item) = array.get(at + 17..).filter(|i| i.len() >= 80) {
        chunks.add(key(&array[at..]).offset, item);
        at += 17 + 48 + 32 * usize::from(le16(item, 44)).max(1);
    }

    let mut old = Files::default();
    let end = size - size % sector;
    let unreadable = sweep(src, start, end, node, progress, &mut |_, chunk, own| {
        for from in (0..own).step_by(sector as usize) {
            let Some(leaf) = chunk.get(from..from + node) else {
                break;
            };
            // Cabecera de este sistema de archivos, hoja y con su suma correcta.
            if leaf[0x20..0x30] != fsid[..]
                || leaf[100] != 0
                || (le16(&head, 0xC4) == 0 && le32(leaf, 0) != crc32c(&leaf[32..]))
            {
                continue;
            }
            if le64(leaf, 88) == 3 {
                for (key, item) in items(leaf) {
                    if key.kind == CHUNK_ITEM {
                        chunks.add(key.offset, item);
                    }
                }
            } else {
                old.leaf(leaf);
            }
        }
    });

    let mut volume = Volume {
        src,
        start,
        node,
        chunks,
    };
    let mut roots = Vec::new();
    let mut complete = volume.walk(le64(&head, 0x50), &mut |leaf| {
        for (key, item) in items(leaf) {
            let tree = key.id == FS_TREE || (FIRST..1 << 62).contains(&key.id);
            if key.kind == ROOT_ITEM && tree && item.len() >= 184 {
                roots.push(le64(item, 176));
            }
        }
    });
    complete &= !roots.is_empty();
    let mut live = Files::default();
    for root in roots {
        complete &= volume.walk(root, &mut |leaf| live.leaf(leaf));
    }
    let chunks = volume.chunks;
    let allocated = sweep::merged(
        live.0
            .values()
            .flat_map(|f| content(f, &chunks, sector).2)
            .map(|(at, len)| (start.saturating_add(at), len))
            .collect(),
    );

    // Las carpetas, de cualquier época: una borrada sigue dando nombre a lo suyo.
    let folders: HashMap<(u64, u64), ((u64, u64), String)> = old
        .0
        .iter()
        .chain(&live.0)
        .filter(|(_, f)| f.mode >> 12 == 4)
        .filter_map(|(&(tree, ino), f)| {
            let (parent, name) = f.name.clone()?;
            Some(((tree, ino), ((tree, parent), name)))
        })
        .collect();
    let geometry = sweep::geometry(start, size, sector);
    let found = old
        .0
        .iter()
        .filter(|(id, f)| f.mode >> 12 == 8 && f.size > 0 && !live.0.contains_key(id))
        .map(|(&(tree, ino), f)| {
            let (parent, name) = f.name.clone().unwrap_or((FIRST, format!("inodo_{ino}")));
            let (data, readable, used) = content(f, &chunks, sector);
            let taken = used
                .iter()
                .any(|&(at, len)| sweep::overlaps(&allocated, start.saturating_add(at), len));
            let mut path = sweep::path(&folders, (tree, FIRST), (tree, parent), &name);
            if tree != FS_TREE {
                path = format!("subvolumen{tree}/{path}");
            }
            let modified = UNIX_EPOCH.checked_add(Duration::from_secs(f.modified));
            sweep::found(
                path,
                f.size,
                data,
                geometry,
                modified,
                (taken, complete, readable),
            )
        })
        .collect();
    Ok(sweep::finish(found, unreadable, allocated))
}

/// CRC-32C (Castagnoli), la suma por defecto de Btrfs.
fn crc32c(data: &[u8]) -> u32 {
    static TABLE: std::sync::LazyLock<[u32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| (c >> 1) ^ (0x82F6_3B78 * (c & 1))))
    });
    !data
        .iter()
        .fold(!0, |c, &b| TABLE[usize::from(c as u8 ^ b)] ^ (c >> 8))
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
    fn an_old_leaf_gives_back_a_small_file_with_its_name() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        let mut img = vec![0; 128 * 1024];
        let sb = SUPER as usize;
        put(&mut img, sb + 0x20, &[7; 16]);
        put(&mut img, sb + 0x40, MAGIC);
        put(&mut img, sb + 0x90, &4096u32.to_le_bytes());
        put(&mut img, sb + 0x94, &4096u32.to_le_bytes());

        // Hoja vieja del subvolumen 5: el inodo 257, su nombre y sus datos en línea.
        let mut leaf = vec![0; 4096];
        put(&mut leaf, 0x20, &[7; 16]);
        put(&mut leaf, 88, &FS_TREE.to_le_bytes());
        put(&mut leaf, 96, &3u32.to_le_bytes());
        let mut inode = vec![0; 160];
        put(&mut inode, 16, &9u64.to_le_bytes());
        put(&mut inode, 52, &0o100644u32.to_le_bytes());
        let name = [&[0; 8][..], &[5, 0], b"a.txt"].concat();
        let data = [&[0; 21][..], b"contenido"].concat();
        let mut end = 4096 - HEADER;
        for (i, (kind, offset, item)) in
            [(INODE, 0, inode), (INODE_REF, 256, name), (EXTENT, 0, data)]
                .into_iter()
                .enumerate()
        {
            end -= item.len();
            let at = HEADER + 25 * i;
            put(&mut leaf, at, &257u64.to_le_bytes());
            put(&mut leaf, at + 8, &[kind]);
            put(&mut leaf, at + 9, &u64::to_le_bytes(offset));
            put(&mut leaf, at + 17, &(end as u32).to_le_bytes());
            put(&mut leaf, at + 21, &(item.len() as u32).to_le_bytes());
            put(&mut leaf, HEADER + end, &item);
        }
        let sum = crc32c(&leaf[32..]);
        put(&mut leaf, 0, &sum.to_le_bytes());
        put(&mut img, 24 * 4096, &leaf);

        let mut src = Mem(img);
        let size = src.len();
        let scan = scan(&mut src, 0, size, &mut |_, _| {}).unwrap();
        assert_eq!(scan.found.len(), 1);
        let f = &scan.found[0];
        assert_eq!((f.path.as_str(), f.size), ("a.txt", 9));
        let mut out = Vec::new();
        crate::ntfs::extract(&mut src, f, &mut out).unwrap();
        assert_eq!(out, b"contenido");
    }
}
