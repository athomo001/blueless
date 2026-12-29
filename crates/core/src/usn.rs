//! Catálogo de lo que existió (RF-21): el diario de cambios de NTFS (`$UsnJrnl`) anota
//! cada borrado con su nombre, carpeta y fecha, aunque ya no quede nada que recuperar.
// shortcut: solo nombres que el propio diario mencione; lo anterior a él no aparece.

use std::collections::HashMap;
use std::io;

use crate::sweep::{path, sweep};
use crate::{BlockSource, ImageFile};

/// Registro 5 de la MFT: la raíz.
const ROOT: u64 = 5;
const DELETED: u32 = 0x200;

#[derive(Debug, PartialEq, Eq)]
pub struct Gone {
    pub path: String,
    /// Segundos desde 1970.
    pub when: u64,
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n)
        .map_or(0, |s| s.iter().rev().fold(0, |v, &x| v << 8 | u64::from(x)))
}

struct Record {
    file: u64,
    parent: u64,
    name: String,
    folder: bool,
    reason: u32,
    when: u64,
}

/// Un `USN_RECORD_V2` bien formado, o nada.
fn record(b: &[u8]) -> Option<Record> {
    let length = le(b, 0, 4) as usize;
    let chars = le(b, 56, 2) as usize;
    let sane = (64..=600).contains(&length)
        && length.is_multiple_of(8)
        && le(b, 4, 4) == 2
        && le(b, 58, 2) == 60
        && chars > 0
        && chars.is_multiple_of(2)
        && 60 + chars <= length
        && length <= b.len();
    if !sane {
        return None;
    }
    // FILETIME entre 2000 y 2100: descarta casi cualquier casualidad.
    let ticks = le(b, 32, 8);
    if !(125_911_584_000_000_000..157_469_184_000_000_000).contains(&ticks) {
        return None;
    }
    let units: Vec<u16> = (0..chars / 2)
        .map(|i| le(b, 60 + 2 * i, 2) as u16)
        .collect();
    Some(Record {
        file: le(b, 8, 8) & 0xFFFF_FFFF_FFFF,
        parent: le(b, 16, 8) & 0xFFFF_FFFF_FFFF,
        name: String::from_utf16_lossy(&units),
        folder: le(b, 52, 4) & 0x10 != 0,
        reason: le(b, 40, 4) as u32,
        when: ticks / 10_000_000 - 11_644_473_600,
    })
}

pub fn catalog(
    source: &std::path::Path,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Vec<Gone>> {
    let mut src = ImageFile::open(source)?;
    Ok(read(&mut src, progress))
}

fn read(src: &mut dyn BlockSource, progress: &mut dyn FnMut(u64, u64)) -> Vec<Gone> {
    // Las copias del diario interno de NTFS pisan los 2 últimos bytes de cada sector: un
    // registro que no cruce ninguno vale más que otro que sí.
    let mut folders: HashMap<u64, (u64, String, bool)> = HashMap::new();
    let mut deleted: HashMap<(u64, u64), (Record, bool)> = HashMap::new();
    let end = src.len();
    sweep(src, 0, end, 600, progress, &mut |base, chunk, own| {
        for at in (0..own).step_by(8) {
            let Some(r) = record(&chunk[at..]) else {
                continue;
            };
            let start = base + at as u64;
            let clean = (start / 512 + 1) * 512 - 2 >= start + le(&chunk[at..], 0, 4);
            if r.folder && (clean || !folders.get(&r.file).is_some_and(|f| f.2)) {
                folders.insert(r.file, (r.parent, r.name.clone(), clean));
            }
            if r.reason & DELETED != 0 {
                let key = (r.file, r.when);
                if clean || !deleted.contains_key(&key) {
                    deleted.insert(key, (r, clean));
                }
            }
        }
    });
    let folders = folders
        .into_iter()
        .map(|(file, (parent, name, _))| (file, (parent, name)))
        .collect();
    let mut out: Vec<Gone> = deleted
        .into_values()
        .map(|(r, _)| Gone {
            path: path(&folders, ROOT, r.parent, &r.name),
            when: r.when,
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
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
            buf.copy_from_slice(&self.0[at as usize..][..buf.len()]);
            Ok(())
        }
    }

    #[test]
    fn a_deletion_in_the_journal_is_listed_with_its_folder() {
        let entry = |file: u64, parent: u64, attributes: u32, reason: u32, name: &str| {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let mut r = vec![0; (60 + name.len()).next_multiple_of(8)];
            let length = r.len() as u32;
            r[..4].copy_from_slice(&length.to_le_bytes());
            r[4] = 2;
            r[8..16].copy_from_slice(&file.to_le_bytes());
            r[16..24].copy_from_slice(&parent.to_le_bytes());
            r[32..40].copy_from_slice(&133_000_000_000_000_000u64.to_le_bytes());
            r[40..44].copy_from_slice(&reason.to_le_bytes());
            r[52..56].copy_from_slice(&attributes.to_le_bytes());
            r[56] = name.len() as u8;
            r[58] = 60;
            r[60..60 + name.len()].copy_from_slice(&name);
            r
        };
        let mut img = entry(40, 5, 0x10, 0x100, "Fotos");
        img.extend(entry(41, 40, 0x20, DELETED, "playa.jpg"));
        // Una copia posterior con la carpeta pisada al final del sector.
        img.resize(448, 0);
        img.extend(entry(40, 5, 0x10, 0x100, "Fxtos"));
        img.resize(4096, 0);
        let found = read(&mut Mem(img), &mut |_, _| {});
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "Fotos/playa.jpg");
    }
}
