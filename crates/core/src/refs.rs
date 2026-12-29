//! Nombres de un volumen ReFS: registros de carpeta (tipo 0x30) hallados barriendo, en
//! páginas vivas y en las antiguas que la copia al escribir deja atrás.
//! Formato según la documentación de libfsrefs (solo hechos; sin su código).
// shortcut: solo nombres, sin ruta, fecha ni contenido; para eso hacen falta el árbol de
// objetos y la tabla de contenedores.

use std::collections::BTreeSet;
use std::io;

use crate::sweep::sweep;
use crate::{BlockSource, ImageFile};

/// Cabecera del registro (hasta 32) más la clave con un nombre de 255 caracteres.
const REACH: usize = 32 + 4 + 510;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
}

fn le(b: &[u8], at: usize, n: usize) -> usize {
    b.get(at..at + n).map_or(0, |s| {
        s.iter().rev().fold(0, |v, &x| v << 8 | usize::from(x))
    })
}

/// Un registro de carpeta bien formado, o nada.
fn entry(b: &[u8]) -> Option<Entry> {
    let size = le(b, 0, 4);
    let (key, key_len) = (le(b, 4, 2), le(b, 6, 2));
    let (value, value_len) = (le(b, 10, 2), le(b, 12, 2));
    let sane = (14..=32).contains(&key)
        && (6..=4 + 510).contains(&key_len)
        && key_len.is_multiple_of(2)
        && value >= key + key_len
        && value + value_len <= size
        && size <= 1 << 16;
    if !sane {
        return None;
    }
    let key = b.get(key..key + key_len)?;
    // 1 es un archivo (nodo incrustado); 2, una carpeta.
    let folder = match (le(key, 0, 2), le(key, 2, 2)) {
        (0x30, 1) if value_len >= 128 => false,
        // La fuente dice 72; el de Windows Server no lo es.
        (0x30, 2) if value_len >= 72 => true,
        _ => return None,
    };
    let units: Vec<u16> = (4..key_len)
        .step_by(2)
        .map(|i| le(key, i, 2) as u16)
        .collect();
    let name = String::from_utf16(&units).ok()?;
    if name
        .chars()
        .any(|c| c.is_control() || c == '/' || c == '\\')
    {
        return None;
    }
    Some(Entry { name, folder })
}

pub fn names(
    source: &std::path::Path,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<Vec<Entry>> {
    let mut src = ImageFile::open(source)?;
    Ok(read(&mut src, progress))
}

fn read(src: &mut dyn BlockSource, progress: &mut dyn FnMut(u64, u64)) -> Vec<Entry> {
    let mut found = BTreeSet::new();
    let end = src.len();
    sweep(src, 0, end, REACH, progress, &mut |_, chunk, own| {
        for at in (0..own).step_by(4) {
            if let Some(e) = entry(&chunk[at..]) {
                found.insert(e);
            }
        }
    });
    found.into_iter().collect()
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
    fn folder_records_give_names_and_noise_does_not() {
        let record = |kind: u16, name: &str, value: usize| {
            let mut key = vec![0x30, 0];
            key.extend(kind.to_le_bytes());
            key.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
            let at = (16 + key.len()).next_multiple_of(8);
            let mut r = vec![0; at + value];
            let size = r.len() as u32;
            r[..4].copy_from_slice(&size.to_le_bytes());
            r[4] = 16;
            r[6..8].copy_from_slice(&(key.len() as u16).to_le_bytes());
            r[10..12].copy_from_slice(&(at as u16).to_le_bytes());
            r[12..14].copy_from_slice(&(value as u16).to_le_bytes());
            r[16..16 + key.len()].copy_from_slice(&key);
            r
        };
        let mut img = record(2, "Fotos", 72);
        img.extend(record(1, "playa.jpg", 200));
        // Una carpeta con el valor de otro tamaño no lo es.
        img.extend(record(2, "ruido", 40));
        img.resize(8192, 0);
        let found = read(&mut Mem(img), &mut |_, _| {});
        let names: Vec<_> = found.iter().map(|e| (e.name.as_str(), e.folder)).collect();
        assert_eq!(names, [("Fotos", true), ("playa.jpg", false)]);
    }
}
