//! Copia a imagen de un disco que falla: primero todo lo sano, después lo dañado.

use crate::tr;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::{BlockSource, halted, salvage};

const CHUNK: u64 = 1 << 20;

/// (posición, longitud, estado de ddrescue): `?` sin probar, `*` falló, `-` ilegible.
pub type Range = (u64, u64, u8);

/// Recibe la fase, por dónde va y lo que falta, para guardar el mapa.
pub type Save<'a> = dyn FnMut(&str, u64, &[Range]) -> io::Result<()> + 'a;

/// Veces que se vuelve sobre lo ilegible (IM-02) y segundos a partir de los cuales una
/// lectura es tan lenta que conviene saltar adelante (IM-04).
static RETRIES: AtomicU64 = AtomicU64::new(0);
static SLOW: AtomicU64 = AtomicU64::new(5);

pub fn set_rescue(retries: u64, slow_seconds: u64) {
    RETRIES.store(retries, Relaxed);
    SLOW.store(slow_seconds, Relaxed);
}

/// Los bloques a ceros no se escriben: el destino ya lo está y, si es disperso,
/// no ocupan sitio. `zeroed` es falso cuando se escribe en un disco con restos.
fn put<W: Write + Seek>(out: &mut W, at: u64, data: &[u8], zeroed: bool) -> io::Result<()> {
    if zeroed && data.iter().all(|&b| b == 0) {
        return Ok(());
    }
    out.seek(SeekFrom::Start(at))?;
    out.write_all(data)
}

/// Copia los tramos `todo`, ordenados (todo el origen, o lo que falte según un
/// mapa anterior). `save` recibe lo que aún no está leído, para guardar el mapa.
/// Con `zeroed`, el destino ya lee ceros. Devuelve lo ilegible, que queda a ceros.
/// Con `stop()` guarda el mapa y termina con `Interrupted`: se puede reanudar.
pub fn copy<W: Write + Seek>(
    src: &mut dyn BlockSource,
    out: &mut W,
    todo: &[(u64, u64)],
    zeroed: bool,
    save: &mut Save<'_>,
) -> io::Result<Vec<Range>> {
    let total = src.len();
    let mut buf = vec![0; CHUNK as usize];
    let mut queue: VecDeque<(u64, u64)> = todo
        .iter()
        .map(|&(from, len)| (from.min(total), from.saturating_add(len).min(total)))
        .filter(|(from, stop)| from < stop)
        .collect();
    let (mut skipped, mut pending) = (Vec::<(u64, u64)>::new(), Vec::<Range>::new());
    let left = |queue: &VecDeque<(u64, u64)>, skipped: &[(u64, u64)], failed: &[Range]| {
        let untried = queue.iter().chain(skipped);
        let mut all: Vec<Range> = untried.map(|&(a, b)| (a, b - a, b'?')).collect();
        all.extend_from_slice(failed);
        all.sort_unstable();
        all
    };
    let (mut chunks, mut jump) = (0u64, CHUNK);
    let largest = (total / 100).next_multiple_of(CHUNK).max(CHUNK);
    // Pasada 1: hacia delante; ante un error o una zona lenta, salta.
    while let Some((pos, stop)) = queue.pop_front() {
        if halted() {
            queue.push_front((pos, stop));
            save(
                tr!("Detenido", "Stopped"),
                pos,
                &left(&queue, &skipped, &pending),
            )?;
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = CHUNK.min(stop - pos);
        let data = &mut buf[..n as usize];
        let started = Instant::now();
        let read = src.read_at(pos, data);
        // shortcut: una lectura colgada no se cancela, solo decide saltar tras volver.
        let slow = Duration::from_secs(SLOW.load(Relaxed));
        let trouble = read.is_err() || started.elapsed() > slow;
        match read {
            Ok(()) => put(out, pos, data, zeroed)?,
            Err(_) => pending.push((pos, n, b'*')),
        }
        let mut next = pos + n;
        if trouble {
            let to = stop.min(next + jump);
            skipped.extend((to > next).then_some((next, to)));
            next = to;
            jump = (jump * 2).min(largest);
        } else {
            jump = CHUNK;
        }
        if next < stop {
            queue.push_front((next, stop));
        }
        chunks += 1;
        if chunks.is_multiple_of(256) {
            out.flush()?;
            save(
                tr!("Copiando lo sano", "Copying healthy areas"),
                pos,
                &left(&queue, &skipped, &pending),
            )?;
        }
    }
    // Pasada 2: lo saltado, de atrás hacia delante.
    while let Some((from, stop)) = skipped.pop() {
        if halted() {
            skipped.push((from, stop));
            save(
                tr!("Detenido", "Stopped"),
                stop,
                &left(&queue, &skipped, &pending),
            )?;
            return Err(io::ErrorKind::Interrupted.into());
        }
        let at = from.max(stop.saturating_sub(CHUNK));
        let data = &mut buf[..(stop - at) as usize];
        match src.read_at(at, data) {
            Ok(()) => put(out, at, data, zeroed)?,
            Err(_) => pending.push((at, stop - at, b'*')),
        }
        if at > from {
            skipped.push((from, at));
        }
        chunks += 1;
        if chunks.is_multiple_of(256) {
            out.flush()?;
            save(
                tr!("Leyendo lo saltado", "Reading skipped areas"),
                at,
                &left(&queue, &skipped, &pending),
            )?;
        }
    }
    // Pasada 3: dentro de cada bloque fallido, hasta el sector.
    pending.sort_unstable();
    let mut bad: Vec<Range> = Vec::new();
    for (i, &(at, n, _)) in pending.iter().enumerate() {
        if halted() {
            let rest = [&bad[..], &pending[i..]].concat();
            save(tr!("Detenido", "Stopped"), at, &rest)?;
            return Err(io::ErrorKind::Interrupted.into());
        }
        let chunk = &mut buf[..n as usize];
        let mut lost = Vec::new();
        salvage(src, at, chunk, &mut lost);
        put(out, at, chunk, zeroed)?;
        out.flush()?;
        bad.extend(lost.into_iter().map(|(a, n)| (a, n, b'-')));
        let rest = [&bad[..], &pending[i + 1..]].concat();
        save(
            tr!("Rescatando zonas dañadas", "Rescuing damaged areas"),
            at + n,
            &rest,
        )?;
    }
    // Pasada 4, si se pide: insistir en lo ilegible.
    for _ in 0..RETRIES.load(Relaxed) {
        let mut still: Vec<Range> = Vec::new();
        for (i, &(at, n, _)) in bad.iter().enumerate() {
            if halted() {
                let rest = [&still[..], &bad[i..]].concat();
                save(tr!("Detenido", "Stopped"), at, &rest)?;
                return Err(io::ErrorKind::Interrupted.into());
            }
            // Los tramos contiguos se unen: se releen por partes del tamaño del búfer.
            let mut from = at;
            while from < at + n {
                let chunk = &mut buf[..CHUNK.min(at + n - from) as usize];
                let mut lost = Vec::new();
                salvage(src, from, chunk, &mut lost);
                put(out, from, chunk, zeroed)?;
                from += chunk.len() as u64;
                still.extend(lost.into_iter().map(|(a, n)| (a, n, b'-')));
            }
        }
        out.flush()?;
        bad = still;
        save(
            tr!("Reintentando lo ilegible", "Retrying unreadable areas"),
            total,
            &bad,
        )?;
    }
    out.flush()?;
    save(tr!("Terminado", "Finished"), total, &bad)?;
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
        let bad = copy(&mut src, &mut out, &all, false, &mut |_, _, _| Ok(())).unwrap();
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
        let bad = copy(&mut src, &mut out, &again, false, &mut |_, _, _| Ok(())).unwrap();
        assert!(bad.is_empty());
        assert!(out.into_inner().iter().all(|&b| b == 9));
    }

    #[test]
    fn retrying_gets_back_a_sector_that_answers_late() {
        struct Flaky(u32);
        impl BlockSource for Flaky {
            fn len(&self) -> u64 {
                4096
            }
            fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
                let bad = offset <= 1024 && 1024 < offset + buf.len() as u64;
                if bad && (buf.len() > 512 || self.0 < 2) {
                    self.0 += u32::from(buf.len() == 512);
                    return Err(io::Error::other("sector ilegible"));
                }
                buf.fill(9);
                Ok(())
            }
        }
        set_rescue(1, 5);
        let mut out = io::Cursor::new(Vec::new());
        let bad = copy(
            &mut Flaky(0),
            &mut out,
            &[(0, 4096)],
            false,
            &mut |_, _, _| Ok(()),
        )
        .unwrap();
        set_rescue(0, 5);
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
