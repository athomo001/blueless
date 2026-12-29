//! Qué escribir para reponer el arranque de un volumen, o la tabla GPT de un disco, desde su
//! copia (RF-19, primera etapa).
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

/// Una cabecera GPT entera: firma y suma correctas.
fn gpt_header(b: &[u8]) -> bool {
    let len = le(b, 12, 4) as usize;
    &b[..8] == b"EFI PART" && (92..=512).contains(&len) && {
        let mut head = b[..len].to_vec();
        head[16..20].fill(0);
        u64::from(crc32fast::hash(&head)) == le(b, 16, 4)
    }
}

/// La tabla de particiones que la cabecera `head` describe, si su suma cuadra.
fn gpt_entries(src: &mut dyn BlockSource, head: &[u8], sector: u64) -> Option<Vec<u8>> {
    let (count, size) = (le(head, 80, 4), le(head, 84, 4));
    if count == 0 || count > 1024 || !(128..=512).contains(&size) {
        return None;
    }
    let at = le(head, 72, 8).checked_mul(sector)?;
    let entries = read(src, at, (count * size) as usize)?;
    (u64::from(crc32fast::hash(&entries)) == le(head, 88, 4)).then_some(entries)
}

enum Gpt {
    Healthy,
    Restore(Plan),
    Other,
}

/// La GPT principal dañada se rehace con la del final del disco.
fn gpt(src: &mut dyn BlockSource, sector: u64) -> Gpt {
    let len = src.len();
    if let Some(head) = read(src, sector, sector as usize)
        && gpt_header(&head)
        && gpt_entries(src, &head, sector).is_some()
    {
        return Gpt::Healthy;
    }
    let Some(from) = len.checked_sub(sector).filter(|at| at % sector == 0) else {
        return Gpt::Other;
    };
    let Some(mut head) =
        read(src, from, sector as usize).filter(|h| gpt_header(h) && le(h, 24, 8) == from / sector)
    else {
        return Gpt::Other;
    };
    let Some(mut entries) = gpt_entries(src, &head, sector) else {
        return Gpt::Other;
    };
    entries.resize(entries.len().next_multiple_of(sector as usize), 0);
    // La tabla no puede pisar el sitio de ninguna partición.
    if le(&head, 40, 8) < 2 + entries.len() as u64 / sector {
        return Gpt::Other;
    }
    let mut mbr = read(src, 0, sector as usize).unwrap_or_else(|| vec![0; sector as usize]);
    let protective = signed(&mbr) && (0..4).any(|i| mbr[450 + i * 16] == 0xEE);
    if !protective {
        // Con otra tabla o un sistema de archivos encima, la GPT del final es un resto viejo.
        if mbr.iter().any(|&b| b != 0) || crate::other(src, 0) != crate::FsKind::Unknown {
            return Gpt::Other;
        }
        mbr[447..454].copy_from_slice(&[0, 2, 0, 0xEE, 0xFF, 0xFF, 0xFF]);
        mbr[454..458].copy_from_slice(&1u32.to_le_bytes());
        let count = u32::try_from(from / sector).unwrap_or(u32::MAX);
        mbr[458..462].copy_from_slice(&count.to_le_bytes());
        mbr[510..512].copy_from_slice(&[0x55, 0xAA]);
    }
    // La principal es la copia con su sitio, el de la otra y el de la tabla cambiados.
    head[24..32].copy_from_slice(&1u64.to_le_bytes());
    head[32..40].copy_from_slice(&(from / sector).to_le_bytes());
    head[72..80].copy_from_slice(&2u64.to_le_bytes());
    head[16..20].fill(0);
    let sum = crc32fast::hash(&head[..le(&head, 12, 4) as usize]);
    head[16..20].copy_from_slice(&sum.to_le_bytes());
    Gpt::Restore(Plan {
        fs: "GPT",
        from,
        bytes: [mbr, head, entries].concat(),
    })
}

/// El plan para el volumen o disco `src`. `None` si el arranque está bien.
pub fn plan(src: &mut dyn BlockSource) -> io::Result<Option<Plan>> {
    let len = src.len();
    let first = read(src, 0, 512).unwrap_or_else(|| vec![0; 512]);
    let healthy =
        ntfs(&first) || fat32(&first) || (9..=12).any(|shift| exfat(src, 0, shift).is_some());
    if healthy {
        return Ok(None);
    }
    for sector in [512, 4096] {
        match gpt(src, sector) {
            Gpt::Healthy => return Ok(None),
            Gpt::Restore(plan) => return Ok(Some(plan)),
            Gpt::Other => {}
        }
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
            "no hay una copia que sirva; tiene que ser un volumen NTFS, exFAT o FAT32, o un disco con GPT",
            "there is no usable copy; it must be an NTFS, exFAT or FAT32 volume, or a GPT disk"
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

    #[test]
    fn the_partition_table_comes_back_from_the_end_of_the_disk() {
        // Disco de 128 sectores: tabla de respaldo en el 95 y su cabecera en el último.
        let mut img = vec![0; 128 * 512];
        img[95 * 512..95 * 512 + 16].fill(7);
        let entries = crc32fast::hash(&img[95 * 512..127 * 512]);
        let head = &mut img[127 * 512..];
        head[..8].copy_from_slice(b"EFI PART");
        for (at, value) in [(12, 92), (80, 128), (84, 128), (88, entries)] {
            head[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
        }
        for (at, value) in [(24, 127u64), (32, 1), (40, 34), (72, 95)] {
            head[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        let sum = crc32fast::hash(&head[..92]);
        head[16..20].copy_from_slice(&sum.to_le_bytes());

        let mut src = Mem(img);
        let found = plan(&mut src).unwrap().unwrap();
        assert_eq!((found.fs, found.bytes.len()), ("GPT", 34 * 512));
        // Una vez escrita está sana y ya no se toca.
        src.0[..found.bytes.len()].copy_from_slice(&found.bytes);
        assert_eq!(plan(&mut src).unwrap(), None);
        // Con otra tabla encima, la del final es un resto viejo.
        src.0[..34 * 512].fill(0);
        src.0[450] = 0x83;
        src.0[510..512].copy_from_slice(&[0x55, 0xAA]);
        assert!(plan(&mut src).is_err());
    }
}
