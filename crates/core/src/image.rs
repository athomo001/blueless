//! Copia a imagen de un disco que falla: primero todo lo sano, después lo dañado.

use std::fmt::Write as _;
use std::io::{self, Seek, SeekFrom, Write};

use crate::{BlockSource, salvage};

const CHUNK: u64 = 1 << 20;

/// (posición, longitud, estado de ddrescue): `?` sin probar, `*` falló, `-` ilegible.
pub type Range = (u64, u64, u8);

/// Recibe la fase, por dónde va y lo que falta, para guardar el mapa.
pub type Save<'a> = dyn FnMut(&str, u64, &[Range]) -> io::Result<()> + 'a;

/// Copia los tramos `todo`, ordenados (todo el origen, o lo que falte según un
/// mapa anterior). `save` recibe lo que aún no está leído, para guardar el mapa.
/// Devuelve lo ilegible; en la imagen queda a ceros.
pub fn copy<W: Write + Seek>(
    src: &mut dyn BlockSource,
    out: &mut W,
    todo: &[(u64, u64)],
    save: &mut Save<'_>,
) -> io::Result<Vec<Range>> {
    let total = src.len();
    let mut buf = vec![0; CHUNK as usize];
    let mut pending: Vec<Range> = Vec::new();
    let mut chunks = 0u64;
    // Pasada 1: bloques grandes; lo que falla se deja para el final.
    for (i, &(from, len)) in todo.iter().enumerate() {
        let stop = from.saturating_add(len).min(total);
        let mut pos = from.min(total);
        while pos < stop {
            let n = CHUNK.min(stop - pos);
            if src.read_at(pos, &mut buf[..n as usize]).is_ok() {
                out.seek(SeekFrom::Start(pos))?;
                out.write_all(&buf[..n as usize])?;
            } else {
                pending.push((pos, n, b'*'));
            }
            pos += n;
            chunks += 1;
            if chunks.is_multiple_of(256) {
                out.flush()?;
                let mut left = pending.clone();
                left.extend((pos < stop).then(|| (pos, stop - pos, b'?')));
                left.extend(todo[i + 1..].iter().map(|&(a, n)| (a, n, b'?')));
                save("Copiando lo sano", pos, &left)?;
            }
        }
    }
    // Pasada 2: dentro de cada bloque fallido, hasta el sector.
    let mut bad: Vec<Range> = Vec::new();
    for (i, &(at, n, _)) in pending.iter().enumerate() {
        let chunk = &mut buf[..n as usize];
        let mut lost = Vec::new();
        salvage(src, at, chunk, &mut lost);
        out.seek(SeekFrom::Start(at))?;
        out.write_all(chunk)?;
        out.flush()?;
        bad.extend(lost.into_iter().map(|(a, n)| (a, n, b'-')));
        let left = [&bad[..], &pending[i + 1..]].concat();
        save("Rescatando zonas dañadas", at + n, &left)?;
    }
    out.flush()?;
    save("Terminado", total, &bad)?;
    Ok(bad)
}

/// Mapa compatible con GNU ddrescue: `+` leído; el resto, según cada tramo.
pub fn mapfile(total: u64, left: &[Range]) -> String {
    let mut map = String::from("# Mapa creado por Blueless\n0x0  +  1\n");
    let mut pos = 0;
    for &(at, len, status) in left.iter().chain(&[(total, 0, b'+')]) {
        if at > pos {
            let _ = writeln!(map, "0x{pos:X}  0x{:X}  +", at - pos);
        }
        if len > 0 {
            let _ = writeln!(map, "0x{at:X}  0x{len:X}  {}", status as char);
        }
        pos = at + len;
    }
    map
}

/// Tramos de un mapa (propio o de ddrescue) que no están leídos.
pub fn unread(map: &str) -> Vec<(u64, u64)> {
    let hex = |s: &str| u64::from_str_radix(s.strip_prefix("0x")?, 16).ok();
    map.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut t = l.split_whitespace();
            let (at, len, status) = (hex(t.next()?)?, hex(t.next()?)?, t.next()?);
            (status != "+").then_some((at, len))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Damaged(Vec<u8>, u64);
    impl BlockSource for Damaged {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            if self.1 < offset + buf.len() as u64 && offset < self.1 + 512 {
                return Err(io::Error::other("sector ilegible"));
            }
            buf.copy_from_slice(&self.0[offset as usize..][..buf.len()]);
            Ok(())
        }
    }

    #[test]
    fn copies_everything_except_the_bad_sector() {
        let size = 3 * CHUNK as usize;
        let mut src = Damaged(vec![9; size], CHUNK + 4096);
        let mut out = io::Cursor::new(Vec::new());
        let all = [(0, size as u64)];
        let bad = copy(&mut src, &mut out, &all, &mut |_, _, _| Ok(())).unwrap();
        assert_eq!(bad, [(CHUNK + 4096, 512, b'-')]);
        let out = out.into_inner();
        assert_eq!(out.len(), size);
        assert_eq!(out.iter().filter(|&&b| b == 0).count(), 512);
        assert!(mapfile(size as u64, &bad).contains("0x101000  0x200  -\n"));
        let again = unread(&mapfile(size as u64, &bad));
        assert_eq!(again, [(CHUNK + 4096, 512)]);
        // Reanudar solo vuelve a leer lo pendiente.
        src.1 = u64::MAX - 512;
        let mut out = io::Cursor::new(out);
        let bad = copy(&mut src, &mut out, &again, &mut |_, _, _| Ok(())).unwrap();
        assert!(bad.is_empty());
        assert!(out.into_inner().iter().all(|&b| b == 9));
    }

    #[test]
    fn a_bad_sector_does_not_shrink_the_device() {
        struct Disk(u64, u64); // posición actual, sector malo
        impl io::Read for Disk {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let end = self.0 + buf.len() as u64;
                if end > 1000 * 4096 || (self.0 <= self.1 && self.1 < end) {
                    return Err(io::Error::other("fuera o ilegible"));
                }
                self.0 = end;
                Ok(buf.len())
            }
        }
        impl Seek for Disk {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                if let SeekFrom::Start(p) = to {
                    self.0 = p;
                }
                Ok(self.0)
            }
        }
        // Bloques que la búsqueda consulta: potencias de dos y puntos medios.
        for bad in [0, 1, 512, 768, 998] {
            let len = crate::probe_len(&mut Disk(0, bad * 4096)).unwrap();
            assert_eq!(len, 1000 * 4096, "sector malo en el bloque {bad}");
        }
    }
}
