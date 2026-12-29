//! Motor de Blueless. Todo lo leído del origen es entrada hostil.

pub mod apfs;
pub mod audit;
pub mod boot;
pub mod btrfs;
pub mod carve;
mod container;
pub mod drive;
pub mod ext;
pub mod fat;
pub mod hfs;
pub mod image;
pub mod lang;
pub mod linux;
pub mod luks;
mod lznt1;
pub mod mp4fix;
pub mod ntfs;
mod pool;
pub mod rebuild;
pub mod refs;
pub mod session;
pub mod shadow;
mod sweep;
mod title;
pub mod usn;
pub mod validate;
pub mod xfs;

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

// shortcut: un solo escaneo a la vez por proceso; con varios, pasar esto a `Options`.
static STOP: AtomicBool = AtomicBool::new(false);
static PAUSE: AtomicBool = AtomicBool::new(false);

/// Termina los recorridos largos; lo ya encontrado se conserva.
pub fn stop() {
    STOP.store(true, Relaxed);
}

pub fn pause(on: bool) {
    PAUSE.store(on, Relaxed);
}

/// Antes de empezar otra búsqueda.
pub fn resume() {
    STOP.store(false, Relaxed);
    PAUSE.store(false, Relaxed);
}

/// Espera mientras esté en pausa; `true` si hay que dejarlo.
pub(crate) fn halted() -> bool {
    while PAUSE.load(Relaxed) && !STOP.load(Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    STOP.load(Relaxed)
}

/// Origen de datos. No tiene ningún método de escritura (RS-01).
pub trait BlockSource {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Volúmenes que el origen ya sabe dónde están, como (posición, tamaño).
    fn parts(&self) -> Option<Vec<(u64, u64)>> {
        None
    }
}

/// Varios discos de un RAID o LVM se nombran `conjunto:a,b,c`.
pub fn members(path: &Path) -> Vec<std::path::PathBuf> {
    if let Some(inner) = path.to_str().and_then(|p| p.strip_prefix("luks:")) {
        return members(Path::new(inner));
    }
    match path.to_str().and_then(|p| p.strip_prefix("conjunto:")) {
        Some(list) => list.split(',').map(Into::into).collect(),
        None => vec![path.into()],
    }
}

/// Imagen en disco o dispositivo crudo (`\\.\E:`, `/dev/sdb`; requiere administrador).
pub struct ImageFile {
    file: File,
    len: u64,
    /// Los dispositivos exigen leer múltiplos del sector.
    align: u64,
    /// Tramos que el mapa `<imagen>.map` declara no leídos.
    bad: Vec<(u64, u64)>,
    /// Si el origen son varios discos, se lee de ellos y no de `file`.
    set: Option<Box<dyn BlockSource>>,
    /// Linux: el mismo dispositivo sin caché, con su tamaño de sector.
    direct: Option<(File, u64)>,
}

impl ImageFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let several = members(path);
        if let Some(inner) = path.to_str().and_then(|p| p.strip_prefix("luks:")) {
            let opened = luks::Opened::new(Box::new(Self::open(Path::new(inner))?))?;
            return Ok(Self {
                file: File::open(&several[0])?,
                len: opened.len(),
                align: 1,
                bad: Vec::new(),
                set: Some(Box::new(opened)),
                direct: None,
            });
        }
        if path.to_string_lossy().starts_with("conjunto:") {
            let opened = several
                .iter()
                .map(|p| Ok(Box::new(Self::open(p)?) as Box<dyn BlockSource>))
                .collect::<io::Result<Vec<_>>>()?;
            let set = pool::Set::assemble(opened)?;
            return Ok(Self {
                file: File::open(&several[0])?,
                len: set.len(),
                align: 1,
                bad: Vec::new(),
                set: Some(Box::new(set)),
                direct: None,
            });
        }
        let mut file = File::open(path)?; // File::open es solo lectura
        if path.to_string_lossy().starts_with(r"\\.\") {
            let len = probe_len(&mut file)?;
            return Ok(Self {
                file,
                len,
                align: 4096,
                bad: Vec::new(),
                set: None,
                direct: None,
            });
        }
        // Un disco virtual o un E01 se lee como el disco que lleva dentro.
        let inside = container::open(path)?;
        let len = match &inside {
            Some(disk) => disk.len(),
            None => file.seek(SeekFrom::End(0))?,
        };
        let mut map = path.as_os_str().to_owned();
        map.push(".map");
        let bad = match std::fs::read_to_string(map) {
            Ok(text) => image::unread(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        Ok(Self {
            file,
            len,
            align: 1,
            bad,
            set: inside.map(|disk| Box::new(disk) as Box<dyn BlockSource>),
            direct: open_direct(path),
        })
    }
}

/// Lee sin pasar por la caché: posición, tamaño y memoria alineados al sector.
fn read_direct(file: &mut File, sector: u64, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    let start = offset - offset % sector;
    let size = ((offset + buf.len() as u64).next_multiple_of(sector) - start) as usize;
    let mut memory = vec![0; size + 4096];
    let skip = (4096 - memory.as_ptr() as usize % 4096) % 4096;
    let aligned = &mut memory[skip..skip + size];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(aligned)?;
    buf.copy_from_slice(&aligned[(offset - start) as usize..][..buf.len()]);
    Ok(())
}

/// Solo para dispositivos de bloques de Linux; si algo falla, se sigue con caché.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn open_direct(path: &Path) -> Option<(File, u64)> {
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    // `O_DIRECT` no vale lo mismo en todas las arquitecturas.
    const O_DIRECT: i32 = if cfg!(target_arch = "aarch64") {
        0o200000
    } else {
        0o40000
    };
    if !std::fs::metadata(path).ok()?.file_type().is_block_device() {
        return None;
    }
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECT)
        .open(path)
        .ok()?;
    // Un disco de sectores de 4096 rechaza leer 512.
    let sector = match read_direct(&mut file, 512, 512, &mut [0; 512]) {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => 4096,
        _ => 512,
    };
    Some((file, sector))
}

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn open_direct(_: &Path) -> Option<(File, u64)> {
    None
}

/// Un dispositivo no informa su tamaño con `seek`: se busca el último bloque legible.
fn probe_len(file: &mut (impl Read + Seek)) -> io::Result<u64> {
    let mut buf = [0; 4096];
    // "Existe algo desde aquí": se miran varios bloques para que un sector malo
    // no se confunda con el final del disco.
    let mut readable = |block: u64| {
        std::iter::once(0).chain((0..17).map(|i| 1 << i)).any(|d| {
            file.seek(SeekFrom::Start((block + d) * 4096))
                .and_then(|_| file.read_exact(&mut buf))
                .is_ok()
        })
    };
    if !readable(0) {
        return Err(io::Error::other(tr!(
            "no se puede leer el dispositivo",
            "the device cannot be read"
        )));
    }
    let (mut low, mut high) = (0, 1);
    while high < 1 << 40 && readable(high) {
        (low, high) = (high, high * 2);
    }
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if readable(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    Ok((low + 1) * 4096)
}

impl BlockSource for ImageFile {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let stop = offset.saturating_add(buf.len() as u64);
        // Las posiciones salen del disco: una absurda es un error, no un desbordamiento.
        if stop > self.len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if self
            .bad
            .iter()
            .any(|&(at, len)| at < stop && offset < at.saturating_add(len))
        {
            return Err(io::Error::other(tr!(
                "tramo que no se pudo copiar del disco original",
                "range that could not be copied from the original disk"
            )));
        }
        if let Some(set) = &mut self.set {
            return set.read_at(offset, buf);
        }
        let start = offset - offset % self.align;
        let end = (offset + buf.len() as u64).next_multiple_of(self.align);
        self.file.seek(SeekFrom::Start(start))?;
        let read = if start == offset && end == offset + buf.len() as u64 {
            self.file.read_exact(buf)
        } else {
            let mut wide = vec![0; (end - start) as usize];
            self.file.read_exact(&mut wide).map(|()| {
                buf.copy_from_slice(&wide[(offset - start) as usize..][..buf.len()]);
            })
        };
        // Con caché, un sector malo arrastra a sus vecinos sanos (IM-03).
        match (read, &mut self.direct) {
            (Err(_), Some((file, sector))) => read_direct(file, *sector, offset, buf),
            (read, _) => read,
        }
    }
    fn parts(&self) -> Option<Vec<(u64, u64)>> {
        self.set.as_ref()?.parts()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsKind {
    Ntfs,
    ExFat,
    Fat,
    /// Se reconocen para avisar; no se escanean como disco normal (RF-25).
    Ext,
    Xfs,
    Btrfs,
    Apfs,
    Hfs,
    Refs,
    BitLocker,
    Luks,
    Lvm,
    Raid,
    Unknown,
}

impl FsKind {
    pub fn supported(self) -> bool {
        matches!(
            self,
            Self::Ntfs
                | Self::ExFat
                | Self::Fat
                | Self::Ext
                | Self::Xfs
                | Self::Btrfs
                | Self::Apfs
                | Self::Hfs
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Volume {
    pub offset: u64,
    pub size: u64,
    pub fs: FsKind,
    pub cluster_size: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    pub table: &'static str,
    pub sector_size: u64,
    pub volumes: Vec<Volume>,
}

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("rango fijo"))
}
fn u64le(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("rango fijo"))
}

/// Identifica el sistema de archivos y el tamaño de cluster desde el sector de arranque.
fn identify(boot: &[u8; 512]) -> (FsKind, Option<u64>) {
    let shift_size = |a: u8, b: u8| {
        1u64.checked_shl(u32::from(a) + u32::from(b))
            .filter(|&c| c <= 32 << 20)
    };
    // BitLocker To Go se disfraza de FAT32: lo delata su identificador en 424.
    const TO_GO: [u8; 16] = [
        0x3B, 0xD6, 0x67, 0x49, 0x29, 0x2E, 0xD8, 0x4A, 0x83, 0x99, 0xF6, 0xA3, 0x39, 0xE3, 0xD0,
        0x01,
    ];
    if &boot[3..11] == b"-FVE-FS-" || boot[424..440] == TO_GO {
        return (FsKind::BitLocker, None);
    }
    if &boot[3..7] == b"ReFS" {
        return (FsKind::Refs, None);
    }
    if boot.starts_with(b"XFSB") {
        let block = u32::from_be_bytes([boot[4], boot[5], boot[6], boot[7]]);
        let block = Some(u64::from(block)).filter(|b| b.is_power_of_two());
        return (FsKind::Xfs, block);
    }
    if &boot[32..36] == b"NXSB" {
        let block = u32::from_le_bytes([boot[36], boot[37], boot[38], boot[39]]);
        return (FsKind::Apfs, Some(block.into()));
    }
    if boot.starts_with(b"LUKS\xBA\xBE") {
        return (FsKind::Luks, None);
    }
    if &boot[3..11] == b"EXFAT   " {
        return (FsKind::ExFat, shift_size(boot[108], boot[109]));
    }
    let fs = if &boot[3..11] == b"NTFS    " {
        FsKind::Ntfs
    } else if &boot[82..87] == b"FAT32" || &boot[54..57] == b"FAT" {
        FsKind::Fat
    } else {
        return (FsKind::Unknown, None);
    };
    let bytes = u64::from(u16le(boot, 11));
    // NTFS codifica clusters grandes como exponente negativo (0xF4 = 2^12 sectores).
    let sectors = match boot[13] {
        n if n > 0x80 => 1u64.checked_shl(256 - u32::from(n)),
        n => Some(u64::from(n)),
    };
    let cluster = sectors
        .and_then(|s| s.checked_mul(bytes))
        .filter(|&c| bytes.is_power_of_two() && c.is_power_of_two() && c <= 2 << 20);
    (fs, cluster)
}

/// Lee todo lo que se pueda: ante un error divide el tramo hasta llegar al sector.
/// Lo ilegible queda a ceros y se anota en `bad` como (posición, longitud).
pub fn salvage(src: &mut dyn BlockSource, offset: u64, buf: &mut [u8], bad: &mut Vec<(u64, u64)>) {
    if buf.is_empty() || src.read_at(offset, buf).is_ok() {
        return;
    }
    if buf.len() <= 512 {
        // Un solo reintento: insistir desgasta un disco que ya falla.
        if src.read_at(offset, buf).is_err() {
            buf.fill(0);
            match bad.last_mut() {
                Some((at, len)) if *at + *len == offset => *len += buf.len() as u64,
                _ => bad.push((offset, buf.len() as u64)),
            }
        }
        return;
    }
    let half = (buf.len() / 2).next_multiple_of(512).min(buf.len() - 1);
    let (a, b) = buf.split_at_mut(half);
    salvage(src, offset, a, bad);
    salvage(src, offset + half as u64, b, bad);
}

/// Sistemas que no se reconocen por el primer sector.
fn other(src: &mut dyn BlockSource, offset: u64) -> FsKind {
    let mut at = |plus: u64| offset.checked_add(plus).and_then(|o| read_sector(src, o));
    if at(512).is_some_and(|b| b.starts_with(b"LABELONE")) {
        FsKind::Lvm
    } else if at(4096).is_some_and(|b| b.starts_with(&[0xFC, 0x4E, 0x2B, 0xA9])) {
        FsKind::Raid
    } else if at(1024).is_some_and(|b| b[56..58] == [0x53, 0xEF]) {
        FsKind::Ext
    } else if at(1024).is_some_and(|b| hfs::is_volume(&b)) {
        FsKind::Hfs
    } else if at(btrfs::SUPER).is_some_and(|b| b[0x40..0x48] == *btrfs::MAGIC) {
        FsKind::Btrfs
    } else {
        FsKind::Unknown
    }
}

/// Sector de arranque: si el principal está dañado, su copia (NTFS al final,
/// FAT32 en el sector 6, exFAT en el 12).
fn boot_sector(src: &mut dyn BlockSource, offset: u64, size: u64) -> Option<[u8; 512]> {
    let primary = read_sector(src, offset);
    if primary.is_some_and(|b| identify(&b).0 != FsKind::Unknown) {
        return primary;
    }
    let last = offset.checked_add(size)?.checked_sub(512)?;
    let copies = [
        (Some(last), FsKind::Ntfs),
        (offset.checked_add(6 * 512), FsKind::Fat),
        (offset.checked_add(12 * 512), FsKind::ExFat),
    ];
    for (at, kind) in copies {
        let copy = at.and_then(|at| read_sector(src, at));
        if copy.is_some_and(|b| identify(&b).0 == kind) {
            return copy;
        }
    }
    primary
}

/// `None` si está fuera del origen o no se puede leer.
fn read_sector(src: &mut dyn BlockSource, offset: u64) -> Option<[u8; 512]> {
    if offset.checked_add(512).is_none_or(|end| end > src.len()) {
        return None;
    }
    let mut buf = [0; 512];
    src.read_at(offset, &mut buf).ok()?;
    Some(buf)
}

fn volume(offset: u64, size: u64, boot: Option<[u8; 512]>) -> Volume {
    let (fs, cluster_size) = boot.map_or((FsKind::Unknown, None), |b| identify(&b));
    Volume {
        offset,
        size,
        fs,
        cluster_size,
    }
}

fn partition(src: &mut dyn BlockSource, offset: u64, size: u64) -> Volume {
    let boot = boot_sector(src, offset, size);
    let mut v = volume(offset, size, boot);
    if v.fs == FsKind::Unknown {
        v.fs = other(src, offset);
    }
    v
}

/// Mapa de particiones de Apple: una entrada por sector, desde el segundo.
fn apple_map(src: &mut dyn BlockSource) -> Option<Vec<Volume>> {
    let be =
        |b: &[u8; 512], at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let first = read_sector(src, 512).filter(|b| b.starts_with(b"PM"))?;
    let mut volumes = Vec::new();
    for i in 1..=u64::from(be(&first, 4).min(128)) {
        let Some(e) = read_sector(src, i * 512).filter(|b| b.starts_with(b"PM")) else {
            break;
        };
        let start = u64::from(be(&e, 8)) * 512;
        let size = u64::from(be(&e, 12)) * 512;
        volumes.push(partition(src, start, size));
    }
    Some(volumes)
}

/// Particiones lógicas: cada EBR da una y apunta al siguiente, contando desde el primero.
fn extended(src: &mut dyn BlockSource, base: u64, sector: u64, out: &mut Vec<Volume>) {
    let mut at = base;
    for _ in 0..128 {
        let Some(ebr) = read_sector(src, at).filter(|b| b[510..] == [0x55, 0xAA]) else {
            return;
        };
        let start = u64::from(u32le(&ebr, 454)) * sector;
        let size = u64::from(u32le(&ebr, 458)) * sector;
        if size > 0 {
            out.push(partition(src, at.saturating_add(start), size));
        }
        let next = u64::from(u32le(&ebr, 470)) * sector;
        if next == 0 || base.saturating_add(next) <= at {
            return;
        }
        at = base.saturating_add(next);
    }
}

/// Devuelve `None` si no hay una cabecera GPT utilizable para ese tamaño de sector.
fn gpt(src: &mut dyn BlockSource, sector: u64) -> Option<Vec<Volume>> {
    let signed = |b: &[u8; 512]| &b[0..8] == b"EFI PART";
    let intact = |b: &[u8; 512]| {
        let len = u32le(b, 12) as usize;
        (92..=512).contains(&len) && {
            let mut head = b[..len].to_vec();
            head[16..20].fill(0);
            signed(b) && crc32fast::hash(&head) == u32le(b, 16)
        }
    };
    let main = read_sector(src, sector);
    // La cabecera principal dañada se cambia por la copia del final del disco.
    let head = main.filter(intact).or_else(|| {
        let last = src.len().checked_sub(sector)?;
        read_sector(src, last)
            .filter(intact)
            .or(main.filter(signed))
    })?;
    let (count, size) = (u32le(&head, 80), u32le(&head, 84));
    if count > 1024 || !(128..=512).contains(&size) || !size.is_power_of_two() {
        return None;
    }
    let table = u64le(&head, 72).checked_mul(sector)?;
    let mut volumes = Vec::new();
    for i in 0..u64::from(count) {
        let Some(at) = table.checked_add(i * u64::from(size)) else {
            break;
        };
        // La entrada es múltiplo de 128 y cabe en un sector de 512.
        let Some(block) = read_sector(src, at - at % 512) else {
            continue;
        };
        let e = &block[(at % 512) as usize..][..48];
        if e[..16] == [0; 16] {
            continue;
        }
        let (first, last) = (u64le(e, 32), u64le(e, 40));
        let start = first.checked_mul(sector);
        let len = last
            .checked_sub(first)
            .and_then(|n| n.checked_add(1)?.checked_mul(sector));
        if let (Some(start), Some(len)) = (start, len) {
            volumes.push(partition(src, start, len));
        }
    }
    Some(volumes)
}

/// Sin tabla de particiones: busca sectores de arranque donde Windows y Linux
/// colocan las particiones (cada MiB, y el sector 63 de los discos antiguos).
// shortcut: no ve las que no estén alineadas a 1 MiB, ni usa la copia del arranque.
pub fn lost_volumes(src: &mut dyn BlockSource, progress: &mut dyn FnMut(u64, u64)) -> Vec<Volume> {
    let len = src.len();
    let mut found: Vec<Volume> = Vec::new();
    let mut at = 63 * 512;
    while at < len && !halted() && found.len() < 128 {
        if let Some(boot) = read_sector(src, at).filter(|b| b[510..] == [0x55, 0xAA]) {
            let (fs, cluster_size) = identify(&boot);
            let bytes = u64::from(u16le(&boot, 11));
            let sectors = match fs {
                FsKind::Ntfs => u64le(&boot, 40).checked_add(1),
                FsKind::ExFat => Some(u64le(&boot, 72)),
                FsKind::Fat => Some(match u16le(&boot, 19) {
                    0 => u32le(&boot, 32).into(),
                    n => n.into(),
                }),
                _ => None,
            };
            let bytes = match fs {
                FsKind::ExFat => 1u64.checked_shl(boot[108].into()).unwrap_or(0),
                _ => bytes,
            };
            let size = sectors.and_then(|s| s.checked_mul(bytes)).unwrap_or(0);
            let inside = found.last().is_some_and(|v| at < v.offset + v.size);
            if size > 0 && !inside {
                found.push(Volume {
                    offset: at,
                    size: size.min(len - at),
                    fs,
                    cluster_size,
                });
            }
        }
        at = if at < 1 << 20 {
            1 << 20
        } else {
            at + (1 << 20)
        };
        if at % (256 << 20) == 0 {
            progress(at.min(len), len);
        }
    }
    found
}

/// Busca volúmenes: sistema de archivos sin tabla, GPT (512 o 4096) o MBR.
pub fn diagnose(src: &mut dyn BlockSource) -> io::Result<Layout> {
    let mut layout = partitions(src)?;
    layout.volumes = std::mem::take(&mut layout.volumes)
        .into_iter()
        .flat_map(|v| pool::open(src, v))
        .collect();
    Ok(layout)
}

/// Como `diagnose`, sin mirar dentro de LVM ni de RAID.
pub(crate) fn partitions(src: &mut dyn BlockSource) -> io::Result<Layout> {
    let len = src.len();
    if let Some(parts) = src.parts() {
        return Ok(Layout {
            table: "conjunto",
            sector_size: 512,
            volumes: parts
                .into_iter()
                .map(|(at, size)| partition(src, at, size))
                .collect(),
        });
    }
    let layout = |table, sector_size, volumes| {
        Ok(Layout {
            table,
            sector_size,
            volumes,
        })
    };
    let first = read_sector(src, 0);
    let whole = volume(0, len, first);
    if whole.fs != FsKind::Unknown {
        return layout("ninguna", 512, vec![whole]);
    }
    for sector in [512, 4096] {
        if let Some(volumes) = gpt(src, sector) {
            return layout("GPT", sector, volumes);
        }
    }
    if let Some(volumes) = apple_map(src) {
        return layout("APM", 512, volumes);
    }
    if let Some(mbr) = first.filter(|m| m[510..] == [0x55, 0xAA]) {
        let mut at = |sector: u64| {
            let mut volumes = Vec::new();
            for e in mbr[446..510].as_chunks::<16>().0 {
                let (kind, start, count) = (e[4], u32le(e, 8), u32le(e, 12));
                if kind != 0 && count != 0 {
                    let (start, size) = (u64::from(start) * sector, u64::from(count) * sector);
                    if matches!(kind, 0x05 | 0x0F | 0x85) {
                        extended(src, start, sector, &mut volumes);
                    } else {
                        volumes.push(partition(src, start, size));
                    }
                }
            }
            volumes
        };
        let known = |v: &[Volume]| v.iter().any(|v| v.fs != FsKind::Unknown);
        let volumes = at(512);
        if !known(&volumes) {
            // Disco 4Kn: el MBR cuenta en sectores de 4096.
            let big = at(4096);
            if known(&big) {
                return layout("MBR", 4096, big);
            }
        }
        if !volumes.is_empty() {
            return layout("MBR", 512, volumes);
        }
    }
    // Sin tabla: la copia del final solo vale si su tamaño declarado cuadra con el origen.
    let backup = len.checked_sub(512).and_then(|at| read_sector(src, at));
    let fits = |b: &[u8; 512]| {
        let declared = u64le(b, 40).checked_add(1).and_then(|n| n.checked_mul(512));
        declared.is_some_and(|d| d <= len && len - d < 1 << 20)
    };
    if let Some(v) = backup.filter(fits).map(|b| volume(0, len, Some(b)))
        && v.fs == FsKind::Ntfs
    {
        return layout("ninguna", 512, vec![v]);
    }
    // FAT32 y exFAT guardan su copia cerca del principio.
    for (at, kind) in [(6 * 512, FsKind::Fat), (12 * 512, FsKind::ExFat)] {
        let v = volume(0, len, read_sector(src, at));
        if v.fs == kind {
            return layout("ninguna", 512, vec![v]);
        }
    }
    match other(src, 0) {
        FsKind::Unknown => layout("ninguna", 512, Vec::new()),
        fs => layout(
            "ninguna",
            512,
            vec![Volume {
                fs,
                ..volume(0, len, None)
            }],
        ),
    }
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

    fn put(img: &mut [u8], at: usize, bytes: &[u8]) {
        img[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn ntfs_boot(img: &mut [u8], at: usize) {
        put(img, at + 3, b"NTFS    ");
        put(img, at + 11, &512u16.to_le_bytes());
        put(img, at + 13, &[8]);
        put(img, at + 510, &[0x55, 0xAA]);
    }

    fn gpt_image(sector: usize) -> Vec<u8> {
        let mut img = vec![0; sector * 64];
        put(&mut img, sector, b"EFI PART");
        put(&mut img, sector + 72, &2u64.to_le_bytes());
        put(&mut img, sector + 80, &128u32.to_le_bytes());
        put(&mut img, sector + 84, &128u32.to_le_bytes());
        put(&mut img, sector * 2, &[1; 16]);
        put(&mut img, sector * 2 + 32, &40u64.to_le_bytes());
        put(&mut img, sector * 2 + 40, &47u64.to_le_bytes());
        ntfs_boot(&mut img, sector * 40);
        img
    }

    #[test]
    fn gpt_with_512_and_4096_sectors() {
        for sector in [512, 4096] {
            let l = diagnose(&mut Mem(gpt_image(sector))).unwrap();
            assert_eq!((l.table, l.sector_size), ("GPT", sector as u64));
            let v = Volume {
                offset: 40 * sector as u64,
                size: 8 * sector as u64,
                fs: FsKind::Ntfs,
                cluster_size: Some(4096),
            };
            assert_eq!(l.volumes, [v]);
        }
    }

    #[test]
    fn mbr_partition() {
        let mut img = vec![0; 512 * 16];
        put(&mut img, 446 + 4, &[7]);
        put(&mut img, 446 + 8, &8u32.to_le_bytes());
        put(&mut img, 446 + 12, &8u32.to_le_bytes());
        put(&mut img, 510, &[0x55, 0xAA]);
        ntfs_boot(&mut img, 512 * 8);
        let l = diagnose(&mut Mem(img)).unwrap();
        assert_eq!(
            (l.table, l.volumes[0].offset, l.volumes[0].fs),
            ("MBR", 4096, FsKind::Ntfs)
        );
    }

    #[test]
    fn logical_partitions_and_things_that_are_only_reported() {
        let mut img = vec![0; 512 * 64];
        put(&mut img, 446 + 4, &[0x0F]);
        put(&mut img, 446 + 8, &8u32.to_le_bytes());
        put(&mut img, 446 + 12, &56u32.to_le_bytes());
        put(&mut img, 510, &[0x55, 0xAA]);
        let ebr = 512 * 8;
        put(&mut img, ebr + 454, &4u32.to_le_bytes());
        put(&mut img, ebr + 458, &8u32.to_le_bytes());
        put(&mut img, ebr + 510, &[0x55, 0xAA]);
        put(&mut img, 512 * 12 + 3, b"-FVE-FS-");
        let l = diagnose(&mut Mem(img)).unwrap();
        assert_eq!(
            (l.volumes[0].offset, l.volumes[0].fs),
            (512 * 12, FsKind::BitLocker)
        );
    }

    #[test]
    fn a_partition_without_table_is_found() {
        let mut img = vec![0; 3 << 20];
        ntfs_boot(&mut img, 1 << 20);
        put(&mut img, (1 << 20) + 40, &100u64.to_le_bytes());
        let found = lost_volumes(&mut Mem(img), &mut |_, _| {});
        assert_eq!(
            (found.len(), found[0].offset, found[0].size),
            (1, 1 << 20, 101 * 512)
        );
    }

    #[test]
    fn hostile_input_does_not_panic() {
        for len in [0, 100, 512, 4096, 65536] {
            diagnose(&mut Mem(vec![0xFF; len])).unwrap();
        }
        let mut img = gpt_image(512);
        put(&mut img, 512 + 72, &u64::MAX.to_le_bytes());
        diagnose(&mut Mem(img)).unwrap();
        let mut img = gpt_image(512);
        put(&mut img, 512 * 2 + 32, &u64::MAX.to_le_bytes());
        diagnose(&mut Mem(img)).unwrap();
    }

    #[test]
    fn the_backup_boot_of_the_last_partition_does_not_hide_the_table() {
        let mut img = vec![0; 512 * 256];
        put(&mut img, 446 + 4, &[7]);
        put(&mut img, 446 + 8, &64u32.to_le_bytes());
        put(&mut img, 446 + 12, &192u32.to_le_bytes());
        put(&mut img, 510, &[0x55, 0xAA]);
        ntfs_boot(&mut img, 512 * 64);
        ntfs_boot(&mut img, 512 * 255);
        let l = diagnose(&mut Mem(img)).unwrap();
        assert_eq!((l.table, l.volumes[0].offset), ("MBR", 512 * 64));
    }

    #[test]
    fn reads_an_mbr_counted_in_4096_byte_sectors() {
        let mut img = vec![0; 4096 * 64];
        put(&mut img, 446 + 4, &[7]);
        put(&mut img, 446 + 8, &4u32.to_le_bytes());
        put(&mut img, 446 + 12, &32u32.to_le_bytes());
        put(&mut img, 510, &[0x55, 0xAA]);
        ntfs_boot(&mut img, 4096 * 4);
        let l = diagnose(&mut Mem(img)).unwrap();
        assert_eq!((l.sector_size, l.volumes[0].offset), (4096, 16384));
    }

    #[test]
    fn an_image_remembers_what_could_not_be_copied() {
        let path = std::env::temp_dir().join(format!("blueless-map-{}.img", std::process::id()));
        let map = format!("{}.map", path.display());
        std::fs::write(&path, vec![1; 4096]).unwrap();
        std::fs::write(&map, image::mapfile(4096, &[(1024, 512, b'-')])).unwrap();
        let mut img = ImageFile::open(&path).unwrap();
        assert!(img.read_at(0, &mut [0; 1024]).is_ok());
        assert!(img.read_at(1000, &mut [0; 100]).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(map).unwrap();
    }

    #[test]
    fn image_file_is_not_modified() {
        let path = std::env::temp_dir().join(format!("blueless-test-{}.img", std::process::id()));
        let img = gpt_image(512);
        std::fs::write(&path, &img).unwrap();
        diagnose(&mut ImageFile::open(&path).unwrap()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), img);
        std::fs::remove_file(path).unwrap();
    }
}
