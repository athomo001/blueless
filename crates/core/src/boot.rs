//! Qué escribir para reponer un sector de arranque desde su copia (RF-19, primera etapa).
//! Aquí solo se lee y se decide; quien escribe es `blueless-disk` (BO-01).

use std::io;

use crate::{BlockSource, tr};

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub fs: &'static str,
    /// De dónde sale la copia.
    pub from: u64,
    /// Lo que va al principio del volumen.
    pub bytes: Vec<u8>,
}

fn read(src: &mut dyn BlockSource, at: u64, len: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0; len];
    src.read_at(at, &mut buf).ok()?;
    Some(buf)
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    b[at..at + n]
        .iter()
        .rev()
        .fold(0, |v, &x| v << 8 | u64::from(x))
}

fn signed(boot: &[u8]) -> bool {
    boot[510..512] == [0x55, 0xAA]
}

fn ntfs(b: &[u8]) -> bool {
    signed(b) && &b[3..11] == b"NTFS    " && matches!(le(b, 11, 2), 512 | 1024 | 2048 | 4096)
}

fn fat32(b: &[u8]) -> bool {
    signed(b) && &b[82..90] == b"FAT32   " && matches!(le(b, 11, 2), 512 | 1024 | 2048 | 4096)
}

/// Los 12 sectores de arranque de exFAT, si su suma cuadra.
fn exfat(src: &mut dyn BlockSource, at: u64, shift: u8) -> Option<Vec<u8>> {
    let sector = 1usize << shift;
    let region = read(src, at, 12 * sector)?;
    if !signed(&region[..512]) || &region[3..11] != b"EXFAT   " || region[108] != shift {
        return None;
    }
    // Las banderas y el porcentaje en uso cambian sin rehacer la suma.
    let sum = region[..11 * sector]
        .iter()
        .enumerate()
        .filter(|&(i, _)| !matches!(i, 106 | 107 | 112))
        .fold(0u32, |s, (_, &b)| s.rotate_right(1).wrapping_add(b.into()));
    (le(&region, 11 * sector, 4) == u64::from(sum)).then_some(region)
}

/// El plan para el volumen `src`. `None` si el arranque está bien.
pub fn plan(src: &mut dyn BlockSource) -> io::Result<Option<Plan>> {
    let len = src.len();
    let first = read(src, 0, 512).unwrap_or_else(|| vec![0; 512]);
    let healthy =
        ntfs(&first) || fat32(&first) || (9..=12).any(|shift| exfat(src, 0, shift).is_some());
    if healthy {
        return Ok(None);
    }
    for shift in 9..=12u8 {
        let from = 12u64 << shift;
        if let Some(bytes) = exfat(src, from, shift) {
            return Ok(Some(Plan {
                fs: "exFAT",
                from,
                bytes,
            }));
        }
    }
    for sector in [512u64, 1024, 2048, 4096] {
        let from = 6 * sector;
        if let Some(bytes) = read(src, from, sector as usize)
            && fat32(&bytes)
            && le(&bytes, 11, 2) == sector
        {
            return Ok(Some(Plan {
                fs: "FAT32",
                from,
                bytes,
            }));
        }
    }
    // NTFS deja la copia justo detrás del volumen: su propio tamaño dice dónde está.
    let mut from = len.saturating_sub(16 * 512).next_multiple_of(512);
    while from + 512 <= len {
        if let Some(copy) = read(src, from, 512)
            && ntfs(&copy)
            && le(&copy, 40, 8).checked_mul(le(&copy, 11, 2)) == Some(from)
            && let Some(bytes) = read(src, from, le(&copy, 11, 2) as usize)
        {
            return Ok(Some(Plan {
                fs: "NTFS",
                from,
                bytes,
            }));
        }
        from += 512;
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        tr!(
            "no hay una copia del arranque que sirva; tiene que ser un volumen NTFS, exFAT o FAT32, no un disco entero",
            "there is no usable boot copy; it must be an NTFS, exFAT or FAT32 volume, not a whole disk"
        ),
    ))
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
            let at = at as usize;
            let data = self.0.get(at..at + buf.len());
            buf.copy_from_slice(data.ok_or(io::ErrorKind::UnexpectedEof)?);
            Ok(())
        }
    }

    fn sector(name: &[u8], at: usize) -> Vec<u8> {
        let mut b = vec![0; 512];
        b[at..at + name.len()].copy_from_slice(name);
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[510..512].copy_from_slice(&[0x55, 0xAA]);
        b
    }

    #[test]
    fn the_boot_copy_is_found_and_a_healthy_volume_is_left_alone() {
        let mut img = vec![0; 64 * 512];
        let fat = sector(b"FAT32   ", 82);
        img[6 * 512..7 * 512].copy_from_slice(&fat);
        let mut src = Mem(img.clone());
        let found = plan(&mut src).unwrap().unwrap();
        assert_eq!((found.fs, found.from), ("FAT32", 3072));
        src.0[..512].copy_from_slice(&fat);
        assert_eq!(plan(&mut src).unwrap(), None);

        let mut img = vec![0; 64 * 512];
        let mut ntfs = sector(b"NTFS    ", 3);
        ntfs[40..48].copy_from_slice(&63u64.to_le_bytes());
        img[63 * 512..].copy_from_slice(&ntfs);
        let found = plan(&mut Mem(img)).unwrap().unwrap();
        assert_eq!(
            (found.fs, found.from, found.bytes),
            ("NTFS", 63 * 512, ntfs)
        );
        assert!(plan(&mut Mem(vec![0; 64 * 512])).is_err());
    }
}
