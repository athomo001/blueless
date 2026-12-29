//! Borrados en APFS (13). APFS nunca reescribe un nodo en su sitio: las versiones
//! anteriores de su árbol siguen en el disco. Se leen todas las hojas y se ofrece lo
//! que ya no figura en el árbol vigente de ningún volumen.
// shortcut: no descifra volúmenes (FileVault), no descomprime (decmpfs) y, con
// varios volúmenes, no distingue de cuál era cada resto (los ids pueden repetirse).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::time::{Duration, UNIX_EPOCH};

use crate::ntfs::{Data, Scan};
use crate::sweep::{self, sweep};
use crate::{BlockSource, tr};

const ROOT: u64 = 2;
const INODE: u64 = 3;
const EXTENT: u64 = 8;
const ID: u64 = (1 << 60) - 1;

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

/// Fletcher-64 de los objetos de APFS: dice si el bloque está entero.
fn intact(block: &[u8]) -> bool {
    let (mut a, mut b) = (0u64, 0u64);
    for word in block[8..].as_chunks::<4>().0 {
        a = (a + u64::from(u32::from_le_bytes(*word))) % 0xFFFF_FFFF;
        b = (b + a) % 0xFFFF_FFFF;
    }
    let low = 0xFFFF_FFFF - (a + b) % 0xFFFF_FFFF;
    let high = 0xFFFF_FFFF - (a + low) % 0xFFFF_FFFF;
    le64(block, 0) == high << 32 | low
}

/// Las parejas (clave, valor) de un nodo de árbol B; `fixed` son los tamaños cuando
/// todas miden igual.
fn entries(node: &[u8], fixed: (usize, usize)) -> Vec<(&[u8], &[u8])> {
    let flags = le16(node, 32);
    let count = le32(node, 36) as usize;
    let toc = 56 + usize::from(le16(node, 40));
    let keys = toc + usize::from(le16(node, 42));
    let end = node.len() - if flags & 1 != 0 { 40 } else { 0 };
    let size = if flags & 4 != 0 { 4 } else { 8 };
    (0..count.min(node.len() / size))
        .filter_map(|i| {
            let e = toc + i * size;
            let (k, klen, v, vlen) = if flags & 4 != 0 {
                (le16(node, e), fixed.0, le16(node, e + 2), fixed.1)
            } else {
                let klen = usize::from(le16(node, e + 2));
                let vlen = usize::from(le16(node, e + 6));
                (le16(node, e), klen, le16(node, e + 4), vlen)
            };
            // En los nodos intermedios el valor es el identificador del hijo.
            let vlen = if flags & 2 == 0 { 8 } else { vlen };
            let k = keys + usize::from(k);
            let v = end.checked_sub(usize::from(v))?;
            Some((node.get(k..k + klen)?, node.get(v..v + vlen)?))
        })
        .collect()
}

struct Inode {
    parent: u64,
    stream: u64,
    modified: u64,
    name: String,
    size: u64,
    mode: u16,
    compressed: bool,
    xid: u64,
}

fn inode(value: &[u8], xid: u64) -> Option<Inode> {
    value.get(..92)?;
    let mut i = Inode {
        parent: le64(value, 0),
        stream: le64(value, 8),
        modified: le64(value, 24),
        name: String::new(),
        size: 0,
        mode: le16(value, 80),
        // UF_COMPRESSED
        compressed: le32(value, 68) & 0x20 != 0,
        xid,
    };
    // Campos extra: una lista de (tipo, tamaño) y después los datos, de 8 en 8.
    let count = usize::from(le16(value, 92));
    let mut data = 96 + 4 * count;
    for n in 0..count.min(32) {
        let (kind, len) = (
            *value.get(96 + 4 * n)?,
            usize::from(le16(value, 98 + 4 * n)),
        );
        let field = value.get(data..data + len)?;
        match kind {
            4 => {
                let name = String::from_utf8_lossy(field);
                i.name = name.trim_end_matches('\0').into();
            }
            8 => i.size = le64(field, 0),
            _ => {}
        }
        data += len.next_multiple_of(8);
    }
    (!i.name.is_empty()).then_some(i)
}

/// `(flujo, posición en el archivo)` -> (bloque, bytes, transacción).
type Extents = BTreeMap<(u64, u64), (u64, u64, u64)>;

#[derive(Default)]
struct Tree {
    inodes: HashMap<u64, Inode>,
    extents: Extents,
}

impl Tree {
    fn leaf(&mut self, node: &[u8]) {
        let xid = le64(node, 16);
        for (key, value) in entries(node, (0, 0)) {
            if key.len() < 8 {
                continue;
            }
            let (id, kind) = (le64(key, 0) & ID, le64(key, 0) >> 60);
            if kind == INODE
                && let Some(new) = inode(value, xid)
                && self.inodes.get(&id).is_none_or(|old| old.xid <= xid)
            {
                self.inodes.insert(id, new);
            }
            if kind == EXTENT && key.len() >= 16 && value.len() >= 16 {
                let at = (id, le64(key, 8));
                let new = (le64(value, 8), le64(value, 0) & ((1 << 56) - 1), xid);
                if self.extents.get(&at).is_none_or(|old| old.2 <= xid) {
                    self.extents.insert(at, new);
                }
            }
        }
    }
}

struct Container<'a> {
    src: &'a mut dyn BlockSource,
    start: u64,
    block: u64,
    blocks: u64,
}

impl Container<'_> {
    fn read(&mut self, number: u64) -> Option<Vec<u8>> {
        (number < self.blocks).then_some(())?;
        let mut out = vec![0; self.block as usize];
        self.src
            .read_at(self.start + number * self.block, &mut out)
            .ok()?;
        intact(&out).then_some(out)
    }

    /// El mapa de un volumen: identificador virtual -> bloque donde está hoy.
    fn object_map(&mut self, omap: u64) -> Option<HashMap<u64, u64>> {
        let root = le64(&self.read(omap)?, 48);
        let mut map: HashMap<u64, (u64, u64)> = HashMap::new();
        let mut pending = vec![root];
        let mut seen = HashSet::new();
        while let Some(number) = pending.pop() {
            if !seen.insert(number) {
                continue;
            }
            let node = self.read(number)?;
            let leaf = le16(&node, 32) & 2 != 0;
            for (key, value) in entries(&node, (16, 16)) {
                if !leaf {
                    pending.push(le64(value, 0));
                } else if key.len() >= 16 && value.len() >= 16 {
                    let (oid, xid) = (le64(key, 0), le64(key, 8));
                    let new = (xid, le64(value, 8));
                    if map.get(&oid).is_none_or(|old| old.0 <= xid) {
                        map.insert(oid, new);
                    }
                }
            }
        }
        Some(map.into_iter().map(|(oid, (_, at))| (oid, at)).collect())
    }

    /// Recorre el árbol vigente de un volumen.
    fn current(&mut self, volume: &[u8], into: &mut Tree) -> Option<()> {
        let map = self.object_map(le64(volume, 128))?;
        let mut pending = vec![le64(volume, 136)];
        let mut seen = HashSet::new();
        while let Some(oid) = pending.pop() {
            if !seen.insert(oid) {
                continue;
            }
            let node = self.read(*map.get(&oid)?)?;
            if le16(&node, 32) & 2 != 0 {
                into.leaf(&node);
            } else {
                pending.extend(entries(&node, (0, 0)).iter().map(|e| le64(e.1, 0)));
            }
        }
        Some(())
    }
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
                "no es un contenedor APFS legible",
                "not a readable APFS container"
            ),
        )
    };
    let size = size.min(src.len().saturating_sub(start));
    let mut head = [0; 512];
    src.read_at(start, &mut head)?;
    let block = u64::from(le32(&head, 36));
    if &head[32..36] != b"NXSB" || !block.is_power_of_two() || !(4096..=65536).contains(&block) {
        return Err(invalid());
    }
    let blocks = le64(&head, 40).min(size / block);
    let end = blocks * block;

    let mut old = Tree::default();
    // Volumen (identificador) -> su superbloque más reciente.
    let mut volumes: HashMap<u64, Vec<u8>> = HashMap::new();
    let step = block as usize;
    let unreadable = sweep(src, start, end, 0, progress, &mut |_, chunk, own| {
        for node in chunk[..own].chunks_exact(step) {
            let kind = le32(node, 24) & 0xFFFF;
            // Hojas del árbol de archivos (subtipo 0x0E).
            if (kind == 2 || kind == 3) && le32(node, 28) == 0x0E && le16(node, 32) & 2 != 0 {
                if intact(node) {
                    old.leaf(node);
                }
            } else if &node[32..36] == b"APSB" && intact(node) {
                let newer = volumes
                    .get(&le64(node, 8))
                    .is_none_or(|v| le64(v, 16) <= le64(node, 16));
                if newer {
                    volumes.insert(le64(node, 8), node.to_vec());
                }
            }
        }
    });

    let mut container = Container {
        src,
        start,
        block,
        blocks,
    };
    let mut live = Tree::default();
    let mut complete = !volumes.is_empty();
    for volume in volumes.values() {
        complete &= container.current(volume, &mut live).is_some();
    }
    let bytes = |&(number, len, _): &(u64, u64, u64)| {
        (number > 0).then(|| (start.saturating_add(number.saturating_mul(block)), len))
    };
    let allocated = sweep::merged(live.extents.values().filter_map(bytes).collect());

    let folders: HashMap<u64, (u64, String)> = old
        .inodes
        .iter()
        .chain(&live.inodes)
        .filter(|(_, i)| i.mode >> 12 == 4)
        .map(|(&id, i)| (id, (i.parent, i.name.clone())))
        .collect();
    let geometry = sweep::geometry(start, size, block);
    let found = old
        .inodes
        .iter()
        .filter(|(id, i)| i.mode >> 12 == 8 && !live.inodes.contains_key(id))
        .map(|(_, i)| {
            let mut runs = Vec::new();
            let (mut at, mut taken) = (0, false);
            for (&(_, logical), e) in old.extents.range((i.stream, 0)..=(i.stream, u64::MAX)) {
                if logical < at || logical % block != 0 {
                    continue;
                }
                if logical > at {
                    runs.push((None, (logical - at) / block));
                }
                let count = e.1.div_ceil(block);
                runs.push(((e.0 > 0).then_some(e.0), count));
                taken |= bytes(e).is_some_and(|(a, n)| sweep::overlaps(&allocated, a, n));
                at = logical.saturating_add(count.saturating_mul(block));
            }
            let modified = UNIX_EPOCH.checked_add(Duration::from_nanos(i.modified));
            sweep::found(
                sweep::path(&folders, ROOT, i.parent, &i.name),
                i.size,
                Data::Runs(runs),
                geometry,
                modified,
                (taken, complete, !i.compressed),
            )
        })
        .filter(|f| f.size > 0)
        .collect();
    Ok(sweep::finish(found, unreadable, allocated))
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

    fn seal(block: &mut [u8]) {
        let (mut a, mut b) = (0u64, 0u64);
        for word in block[8..].as_chunks::<4>().0 {
            a = (a + u64::from(u32::from_le_bytes(*word))) % 0xFFFF_FFFF;
            b = (b + a) % 0xFFFF_FFFF;
        }
        let low = 0xFFFF_FFFF - (a + b) % 0xFFFF_FFFF;
        let high = 0xFFFF_FFFF - (a + low) % 0xFFFF_FFFF;
        put(block, 0, &(high << 32 | low).to_le_bytes());
    }

    #[test]
    fn a_leaf_left_behind_still_names_the_file_and_its_blocks() {
        let mut img = vec![0; 16 * 4096];
        put(&mut img, 32, b"NXSB");
        put(&mut img, 36, &4096u32.to_le_bytes());
        put(&mut img, 40, &16u64.to_le_bytes());

        // Hoja suelta en el bloque 3: el inodo 20 y su único tramo, en el bloque 9.
        let mut node = vec![0; 4096];
        put(&mut node, 24, &3u32.to_le_bytes());
        put(&mut node, 28, &0x0Eu32.to_le_bytes());
        put(&mut node, 32, &2u16.to_le_bytes());
        put(&mut node, 36, &2u32.to_le_bytes());
        put(&mut node, 42, &16u16.to_le_bytes());
        let mut value = vec![0; 92];
        put(&mut value, 0, &ROOT.to_le_bytes());
        put(&mut value, 8, &20u64.to_le_bytes());
        put(&mut value, 80, &0o100644u16.to_le_bytes());
        value.extend([2, 0, 0, 0]);
        value.extend([4, 0, 6, 0, 8, 0, 40, 0]);
        value.extend(b"a.txt\0\0\0");
        value.extend(9u64.to_le_bytes());
        value.extend([0; 32]);
        let extent = [4096u64.to_le_bytes(), 9u64.to_le_bytes()].concat();
        let pairs = [
            ((INODE << 60 | 20).to_le_bytes().to_vec(), value),
            (
                [(EXTENT << 60 | 20).to_le_bytes(), 0u64.to_le_bytes()].concat(),
                extent,
            ),
        ];
        let (mut key, mut used) = (0, 0);
        for (i, (k, v)) in pairs.iter().enumerate() {
            used += v.len();
            let at = 56 + 8 * i;
            for (n, x) in [key, k.len(), used, v.len()].into_iter().enumerate() {
                put(&mut node, at + 2 * n, &(x as u16).to_le_bytes());
            }
            put(&mut node, 72 + key, k);
            put(&mut node, 4096 - used, v);
            key += k.len();
        }
        seal(&mut node);
        put(&mut img, 3 * 4096, &node);
        put(&mut img, 9 * 4096, b"contenido");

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
