//! Borrados en HFS+ y HFSX (13). Al borrar, el registro sale del índice del catálogo,
//! pero sus bytes suelen quedar en los huecos de los nodos, en nodos libres o en el
//! diario. Se buscan por su forma y se descarta lo que aún figura en el catálogo.
// shortcut: solo los 8 tramos que caben en el registro (los demás viven en otro árbol)
// y sin archivos comprimidos por el sistema (decmpfs).

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, UNIX_EPOCH};

use crate::ntfs::{Data, Scan};
use crate::sweep::{self, sweep};
use crate::{BlockSource, tr};

const ROOT: u32 = 2;
/// De 1904, el origen de las fechas de HFS+, a 1970.
const EPOCH: u64 = 2_082_844_800;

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

pub(crate) fn is_volume(header: &[u8]) -> bool {
    matches!(header.get(..4), Some(b"H+\x00\x04" | b"HX\x00\x05"))
}

struct Volume {
    start: u64,
    block: u64,
    blocks: u64,
}

impl Volume {
    /// Los tramos de una bifurcación, si todos caen dentro del volumen.
    fn extents(&self, fork: &[u8]) -> Option<Vec<(u64, u64)>> {
        let mut runs = Vec::new();
        for n in 0..8 {
            let at = u64::from(be32(fork, 16 + 8 * n));
            let count = u64::from(be32(fork, 20 + 8 * n));
            if count == 0 {
                break;
            }
            if at.checked_add(count)? > self.blocks {
                return None;
            }
            runs.push((at, count));
        }
        Some(runs)
    }

    /// Lee un archivo interno (catálogo, mapa de bloques) entero, hasta 256 MiB.
    fn internal(&self, src: &mut dyn BlockSource, fork: &[u8]) -> Option<Vec<u8>> {
        let size = be64(fork, 0).min(256 << 20) as usize;
        let mut out = Vec::new();
        for (at, count) in self.extents(fork)? {
            let take = (count * self.block).min((size - out.len()) as u64) as usize;
            let from = out.len();
            out.resize(from + take, 0);
            src.read_at(self.start + at * self.block, &mut out[from..])
                .ok()?;
        }
        Some(out)
    }
}

struct Record {
    parent: u32,
    name: String,
    id: u32,
    /// `None` es una carpeta.
    file: Option<(u64, Vec<(u64, u64)>)>,
    modified: u64,
}

/// Lee una clave del catálogo seguida de su registro de archivo o carpeta.
fn record(v: &Volume, b: &[u8]) -> Option<Record> {
    let key = usize::from(be16(b, 0));
    let parent = be32(b, 2);
    let chars = usize::from(be16(b, 6));
    if !(1..=255).contains(&chars) || key != 6 + 2 * chars || parent < 1 {
        return None;
    }
    let data = b.get(2 + key..)?;
    let kind = be16(data, 0);
    let id = be32(data, 8);
    if !(1..=2).contains(&kind) || id < 16 {
        return None;
    }
    let name: Vec<u16> = (0..chars).map(|i| be16(b, 8 + 2 * i)).collect();
    let name = String::from_utf16(&name).ok()?;
    if name.starts_with('\0') || name == "." || name == ".." {
        return None;
    }
    let file = if kind == 2 {
        let fork = data.get(88..168)?;
        let size = be64(fork, 0);
        let runs = v.extents(fork)?;
        let held: u64 = runs.iter().map(|r| r.1).sum();
        // El total declarado debe cuadrar con los tramos: así no cuela basura.
        if held > u64::from(be32(fork, 12)) || (size > 0 && held == 0) {
            return None;
        }
        Some((size, runs))
    } else {
        data.get(..88)?;
        None
    };
    Some(Record {
        parent,
        name,
        id,
        file,
        modified: be32(data, 16).into(),
    })
}

/// Los identificadores que el catálogo vigente todavía contiene.
fn live(v: &Volume, catalog: &[u8]) -> Option<HashSet<u32>> {
    let node = usize::from(be16(catalog, 32));
    (node.is_power_of_two() && node >= 512).then_some(())?;
    let mut ids = HashSet::new();
    let mut next = be32(catalog, 24) as usize;
    let mut steps = catalog.len() / node;
    while next != 0 && steps > 0 {
        let at = next.checked_mul(node)?;
        let leaf = catalog.get(at..at + node)?;
        for i in 0..usize::from(be16(leaf, 10)).min(node / 4) {
            let from = usize::from(be16(leaf, node - 2 * (i + 1)));
            if let Some(r) = leaf.get(from..).and_then(|b| record(v, b)) {
                ids.insert(r.id);
            }
        }
        next = be32(leaf, 0) as usize;
        steps -= 1;
    }
    Some(ids)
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
                "no es un volumen HFS+ legible",
                "not a readable HFS+ volume"
            ),
        )
    };
    let size = size.min(src.len().saturating_sub(start));
    let mut header = [0; 512];
    src.read_at(start.checked_add(1024).ok_or_else(invalid)?, &mut header)?;
    let mut v = Volume {
        start,
        block: be32(&header, 40).into(),
        blocks: be32(&header, 44).into(),
    };
    if !is_volume(&header) || !v.block.is_power_of_two() || v.block < 512 {
        return Err(invalid());
    }
    v.blocks = v.blocks.min(size / v.block);
    let bitmap = v.internal(src, &header[112..192]);
    let catalog = v.internal(src, &header[272..352]);
    let current = catalog.and_then(|c| live(&v, &c));
    let used = |block: u64| {
        bitmap.as_ref().and_then(|b| {
            let byte = b.get((block / 8) as usize)?;
            Some(byte & (0x80 >> (block % 8)) != 0)
        })
    };

    let mut folders: HashMap<u32, (u32, String)> = HashMap::new();
    let mut files: Vec<Record> = Vec::new();
    let mut seen = HashSet::new();
    let end = v.blocks.saturating_mul(v.block).min(size);
    let unreadable = sweep(src, start, end, 1024, progress, &mut |_, chunk, own| {
        for at in (0..own).step_by(2) {
            let Some(r) = record(&v, &chunk[at..]) else {
                continue;
            };
            match &r.file {
                None => {
                    folders.insert(r.id, (r.parent, r.name));
                }
                Some((size, runs))
                    if *size > 0
                        && !current.as_ref().is_some_and(|c| c.contains(&r.id))
                        && seen.insert((r.id, runs.clone())) =>
                {
                    files.push(r);
                }
                Some(_) => {}
            }
        }
    });

    let geometry = sweep::geometry(start, size, v.block);
    let found = files
        .into_iter()
        .filter_map(|r| {
            let (bytes, runs) = r.file?;
            let (mut taken, mut checked) = (false, current.is_some());
            for block in runs.iter().flat_map(|&(at, n)| at..at + n) {
                match used(block) {
                    Some(true) => taken = true,
                    Some(false) => {}
                    None => checked = false,
                }
                // Ya no puede cambiar el veredicto.
                if taken || !checked {
                    break;
                }
            }
            let modified = r
                .modified
                .checked_sub(EPOCH)
                .and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s)));
            let data = Data::Runs(runs.into_iter().map(|(at, n)| (Some(at), n)).collect());
            Some(sweep::found(
                sweep::path(&folders, ROOT, r.parent, &r.name),
                bytes,
                data,
                geometry,
                modified,
                (taken, checked, true),
            ))
        })
        .collect();
    Ok(sweep::finish(found, unreadable, Vec::new()))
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
    fn a_record_left_in_free_space_is_a_deleted_file() {
        let mut img = vec![0; 64 * 4096];
        put(&mut img, 1024, b"H+\x00\x04");
        put(&mut img, 1024 + 40, &4096u32.to_be_bytes());
        put(&mut img, 1024 + 44, &64u32.to_be_bytes());
        // Registro suelto en el bloque 5: «a.txt» en la raíz, 9 bytes en el bloque 10.
        let at = 5 * 4096 + 100;
        put(&mut img, at, &16u16.to_be_bytes());
        put(&mut img, at + 2, &2u32.to_be_bytes());
        put(
            &mut img,
            at + 6,
            &[0, 5, 0, b'a', 0, b'.', 0, b't', 0, b'x', 0, b't'],
        );
        let data = at + 18;
        put(&mut img, data, &2u16.to_be_bytes());
        put(&mut img, data + 8, &20u32.to_be_bytes());
        put(&mut img, data + 88, &9u64.to_be_bytes());
        put(&mut img, data + 100, &1u32.to_be_bytes());
        put(&mut img, data + 104, &10u32.to_be_bytes());
        put(&mut img, data + 108, &1u32.to_be_bytes());
        put(&mut img, 10 * 4096, b"contenido");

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
