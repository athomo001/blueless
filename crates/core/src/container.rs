//! Discos virtuales (VHD, VHDX, VMDK, QCOW2, VDI) e imágenes E01 como origen (RF-17), y
//! escritura de E01 como copia comprimida. Todos son lo mismo: un disco partido en trozos
//! y una tabla que dice dónde está cada uno. Lo leído es hostil: todo se acota.
// shortcut: sin discos diferenciales, VMDK por partes o comprimidos, ni diario VHDX
// pendiente; se rechazan con un mensaje.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::{decompress_to_vec_with_limit, decompress_to_vec_zlib_with_limit};

use crate::{BlockSource, tr};

const MAX_LEN: u64 = 1 << 50;
const MAX_UNIT: u64 = 256 << 20;
const MAX_ENTRIES: u64 = 1 << 27;

fn le32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |s| u32::from_le_bytes(s.try_into().expect("4")))
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from(le32(b, at)) | u64::from(le32(b, at + 4)) << 32
}
fn be32(b: &[u8], at: usize) -> u32 {
    le32(b, at).swap_bytes()
}
fn be64(b: &[u8], at: usize) -> u64 {
    u64::from(be32(b, at)) << 32 | u64::from(be32(b, at + 4))
}

fn bad(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "{}: {what}",
            tr!(
                "imagen dañada o no soportada",
                "damaged or unsupported image"
            )
        ),
    )
}

fn read(file: &mut File, at: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0; len];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut buf)?;
    Ok(buf)
}

/// Una tabla del archivo, sin reservar más de lo que el archivo puede tener.
fn entries(file: &mut File, at: u64, count: u64, width: u64) -> io::Result<Vec<u8>> {
    let size = file.metadata()?.len();
    let bytes = count
        .checked_mul(width)
        .filter(|&b| count <= MAX_ENTRIES && at.checked_add(b).is_some_and(|end| end <= size))
        .ok_or_else(|| bad("table"))?;
    read(file, at, bytes as usize)
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5000) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

/// Dónde está un trozo del disco virtual.
enum Place {
    Zero,
    At(usize, u64),
    /// Sin comprimir, con su Adler-32 detrás (E01).
    Checked(usize, u64),
    Deflate(usize, u64, usize),
    Zlib(usize, u64, usize),
}

struct Chunk {
    file: u16,
    at: u64,
    len: u32,
    packed: bool,
}

enum Map {
    /// El disco entero, tal cual (VHD fijo).
    Flat,
    /// Posición de cada bloque; `None` es un bloque de ceros.
    Blocks(Vec<Option<u64>>),
    Vmdk {
        directory: Vec<u8>,
        per_table: u64,
        table: (u64, Vec<u8>),
    },
    Qcow {
        l1: Vec<u8>,
        bits: u32,
        table: (u64, Vec<u8>),
    },
    Ewf(Vec<Chunk>),
}

pub struct Virtual {
    files: Vec<File>,
    len: u64,
    unit: u64,
    map: Map,
    /// El último trozo descomprimido.
    cache: (u64, Vec<u8>),
}

impl Virtual {
    fn new(file: File, len: u64, unit: u64, map: Map) -> io::Result<Self> {
        if len == 0 || len > MAX_LEN || !(512..=MAX_UNIT).contains(&unit) {
            return Err(bad("geometry"));
        }
        Ok(Self {
            files: vec![file],
            len,
            unit,
            map,
            cache: (u64::MAX, Vec::new()),
        })
    }

    fn place(&mut self, n: u64) -> io::Result<Place> {
        let unit = self.unit;
        let file = &mut self.files[0];
        Ok(match &mut self.map {
            Map::Flat => Place::At(0, n * unit),
            Map::Blocks(list) => match list.get(n as usize) {
                Some(&Some(at)) => Place::At(0, at),
                Some(None) => Place::Zero,
                None => return Err(bad("block")),
            },
            Map::Vmdk {
                directory,
                per_table,
                table,
            } => {
                let at = (n / *per_table) as usize * 4;
                let sector =
                    u64::from(le32(directory.get(at..at + 4).ok_or_else(|| bad("gd"))?, 0));
                if sector == 0 {
                    return Ok(Place::Zero);
                }
                if table.0 != sector {
                    *table = (sector, entries(file, sector * 512, *per_table, 4)?);
                }
                match le32(&table.1, (n % *per_table) as usize * 4) {
                    0 | 1 => Place::Zero,
                    grain => Place::At(0, u64::from(grain) * 512),
                }
            }
            Map::Qcow { l1, bits, table } => {
                let per_table = 1u64 << (*bits - 3);
                let at = (n / per_table) as usize * 8;
                let l2 = be64(l1.get(at..at + 8).ok_or_else(|| bad("l1"))?, 0);
                let l2 = l2 & 0x00ff_ffff_ffff_fe00;
                if l2 == 0 {
                    return Ok(Place::Zero);
                }
                if table.0 != l2 {
                    *table = (l2, entries(file, l2, per_table, 8)?);
                }
                let entry = be64(&table.1, (n % per_table) as usize * 8);
                if entry >> 62 & 1 != 0 {
                    let split = 62 - (*bits - 8);
                    let at = entry & ((1 << split) - 1);
                    let sectors = (entry >> split & ((1 << (*bits - 8)) - 1)) + 1;
                    let len =
                        (sectors * 512 - at % 512).min(file.metadata()?.len().saturating_sub(at));
                    Place::Deflate(0, at, len as usize)
                } else {
                    match entry & 0x00ff_ffff_ffff_fe00 {
                        0 => Place::Zero,
                        _ if entry & 1 != 0 => Place::Zero,
                        at => Place::At(0, at),
                    }
                }
            }
            Map::Ewf(chunks) => {
                let c = chunks.get(n as usize).ok_or_else(|| bad("chunk"))?;
                if c.packed {
                    Place::Zlib(c.file.into(), c.at, c.len as usize)
                } else {
                    Place::Checked(c.file.into(), c.at)
                }
            }
        })
    }

    /// Lee `buf` desde `from` dentro del trozo `n`.
    fn part(&mut self, n: u64, from: u64, buf: &mut [u8]) -> io::Result<()> {
        let unit = self.unit as usize;
        let data = match self.place(n)? {
            Place::Zero => {
                buf.fill(0);
                return Ok(());
            }
            Place::At(file, at) => {
                let file = &mut self.files[file];
                file.seek(SeekFrom::Start(at.saturating_add(from)))?;
                return file.read_exact(buf);
            }
            _ if self.cache.0 == n => None,
            Place::Checked(file, at) => {
                // El último trozo puede ser más corto.
                let size = (self.len - n * self.unit).min(self.unit) as usize;
                let mut data = read(&mut self.files[file], at, size + 4)?;
                let sum = le32(&data, size);
                data.truncate(size);
                if adler32(&data) != sum {
                    return Err(bad("checksum"));
                }
                Some(data)
            }
            Place::Deflate(file, at, len) => {
                let packed = read(&mut self.files[file], at, len.min(2 * unit + 512))?;
                // El tramo redondea a sectores: sobra cola tras el final comprimido.
                let data = match decompress_to_vec_with_limit(&packed, unit) {
                    Ok(data) => data,
                    Err(e) if e.output.len() == unit => e.output,
                    Err(_) => return Err(bad("deflate")),
                };
                Some(data)
            }
            Place::Zlib(file, at, len) => {
                let packed = read(&mut self.files[file], at, len.min(2 * unit + 512))?;
                Some(decompress_to_vec_zlib_with_limit(&packed, unit).map_err(|_| bad("zlib"))?)
            }
        };
        if let Some(data) = data {
            self.cache = (n, data);
        }
        let from = from as usize;
        let source = self.cache.1.get(from..from + buf.len());
        buf.copy_from_slice(source.ok_or_else(|| bad("short chunk"))?);
        Ok(())
    }
}

impl BlockSource for Virtual {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if offset
            .checked_add(buf.len() as u64)
            .is_none_or(|end| end > self.len)
        {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut done = 0;
        while done < buf.len() {
            let at = offset + done as u64;
            let (n, from) = (at / self.unit, at % self.unit);
            let take = (self.unit - from).min((buf.len() - done) as u64) as usize;
            self.part(n, from, &mut buf[done..done + take])?;
            done += take;
        }
        Ok(())
    }
}

/// `None` si el archivo es una imagen en bruto.
pub fn open(path: &Path) -> io::Result<Option<Virtual>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size < 512 {
        return Ok(None);
    }
    let head = read(&mut file, 0, 512)?;
    let disk = if head.starts_with(b"QFI\xfb") {
        qcow(file, &head)?
    } else if head.starts_with(b"KDMV") {
        vmdk(file, &head)?
    } else if head.starts_with(b"# Disk DescriptorFile") {
        return Err(bad("VMDK split/flat"));
    } else if head.starts_with(b"vhdxfile") {
        vhdx(file)?
    } else if le32(&head, 0x40) == 0xbeda_107f {
        vdi(file, &head)?
    } else if head.starts_with(b"EVF\x09\x0d\x0a\xff\x00") {
        ewf(file, path)?
    } else {
        let footer = read(&mut file, size - 512, 512)?;
        if !footer.starts_with(b"conectix") {
            return Ok(None);
        }
        vhd(file, &footer)?
    };
    Ok(Some(disk))
}

fn vhd(mut file: File, footer: &[u8]) -> io::Result<Virtual> {
    let len = be64(footer, 48);
    match be32(footer, 60) {
        2 if len <= file.metadata()?.len() - 512 => Virtual::new(file, len, 1 << 20, Map::Flat),
        3 => {
            let header = read(&mut file, be64(footer, 16), 1024)?;
            if !header.starts_with(b"cxsparse") {
                return Err(bad("VHD header"));
            }
            let unit = u64::from(be32(&header, 32));
            let count = len.div_ceil(unit.max(512));
            if count > u64::from(be32(&header, 28)) {
                return Err(bad("VHD table"));
            }
            let table = entries(&mut file, be64(&header, 16), count, 4)?;
            // Delante de cada bloque va su mapa de sectores, redondeado a 512.
            let bitmap = (unit / 512).div_ceil(8).next_multiple_of(512);
            let blocks = table
                .as_chunks::<4>()
                .0
                .iter()
                .map(|e| match u32::from_be_bytes(*e) {
                    u32::MAX => None,
                    sector => Some(u64::from(sector) * 512 + bitmap),
                })
                .collect();
            Virtual::new(file, len, unit, Map::Blocks(blocks))
        }
        _ => Err(bad("VHD differencing")),
    }
}

fn guid(text: &str) -> [u8; 16] {
    let hex: Vec<u8> = text
        .bytes()
        .filter(u8::is_ascii_hexdigit)
        .collect::<Vec<_>>()
        .chunks(2)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).expect("ascii"), 16).expect("hex"))
        .collect();
    let mut out: [u8; 16] = hex.try_into().expect("16 bytes");
    // Los tres primeros campos se guardan al revés.
    out[..4].reverse();
    out[4..6].reverse();
    out[6..8].reverse();
    out
}

fn vhdx(mut file: File) -> io::Result<Virtual> {
    // La cabecera vigente es la de mayor número de secuencia.
    let mut current: Option<Vec<u8>> = None;
    for at in [64 << 10, 128 << 10] {
        let header = read(&mut file, at, 80)?;
        if header.starts_with(b"head")
            && current
                .as_ref()
                .is_none_or(|c| le64(&header, 8) > le64(c, 8))
        {
            current = Some(header);
        }
    }
    let header = current.ok_or_else(|| bad("VHDX header"))?;
    if header[48..64].iter().any(|&b| b != 0) {
        return Err(bad("VHDX log pending"));
    }
    let regions = read(&mut file, 192 << 10, 64 << 10)?;
    if !regions.starts_with(b"regi") {
        return Err(bad("VHDX regions"));
    }
    let region = |id: [u8; 16]| {
        (0..le32(&regions, 8).min(2000) as usize)
            .map(|i| 16 + 32 * i)
            .find(|&at| regions.get(at..at + 16) == Some(&id[..]))
            .map(|at| (le64(&regions, at + 16), le32(&regions, at + 24)))
            .ok_or_else(|| bad("VHDX region"))
    };
    let (bat_at, _) = region(guid("2DC27766-F623-4200-9D64-115E9BFD4A08"))?;
    let (meta_at, _) = region(guid("8B7CA206-4790-4B9A-B8FE-575F050F886E"))?;
    let meta = read(&mut file, meta_at, 64 << 10)?;
    if !meta.starts_with(b"metadata") {
        return Err(bad("VHDX metadata"));
    }
    let count = (le32(&meta, 10) & 0xFFFF).min(2047) as usize;
    let item = |file: &mut File, id: [u8; 16]| {
        let at = (0..count)
            .map(|i| 32 + 32 * i)
            .find(|&at| meta.get(at..at + 16) == Some(&id[..]))
            .ok_or_else(|| bad("VHDX item"))?;
        let from = meta_at
            .checked_add(le32(&meta, at + 16).into())
            .ok_or_else(|| bad("VHDX item"))?;
        read(file, from, 8)
    };
    let parameters = item(&mut file, guid("CAA16737-FA36-4D43-B3B6-33F0AA44E76B"))?;
    let len = le64(
        &item(&mut file, guid("2FA54224-CD1B-4876-B211-5DBED83BF4B8"))?,
        0,
    );
    let sector = le32(
        &item(&mut file, guid("8141BF1D-A96F-4709-BA47-F233A8FAAB5F"))?,
        0,
    );
    let unit = u64::from(le32(&parameters, 0));
    if le32(&parameters, 4) & 2 != 0 {
        return Err(bad("VHDX differencing"));
    }
    if !matches!(sector, 512 | 4096) || !(1 << 20..=MAX_UNIT).contains(&unit) || len > MAX_LEN {
        return Err(bad("VHDX geometry"));
    }
    // Cada tantos bloques de datos, la tabla intercala uno de mapa de sectores.
    let ratio = (u64::from(sector) << 23) / unit;
    let blocks = len.div_ceil(unit);
    let total = blocks + blocks.saturating_sub(1) / ratio.max(1);
    let table = entries(&mut file, bat_at, total, 8)?;
    let list = (0..blocks)
        .map(|i| {
            let entry = le64(&table, ((i + i / ratio.max(1)) * 8) as usize);
            (entry & 7 == 6).then_some(entry & !0xF_FFFF)
        })
        .collect();
    Virtual::new(file, len, unit, Map::Blocks(list))
}

fn vmdk(mut file: File, head: &[u8]) -> io::Result<Virtual> {
    let len = le64(head, 12).saturating_mul(512);
    let unit = le64(head, 20).saturating_mul(512);
    let per_table = u64::from(le32(head, 44));
    let gd = le64(head, 56);
    let compressed = head[77] != 0 || head[78] != 0;
    if compressed || gd == u64::MAX {
        return Err(bad("VMDK stream-optimized"));
    }
    if per_table == 0 || per_table > 1 << 20 || !(512..=MAX_UNIT).contains(&unit) || len > MAX_LEN {
        return Err(bad("VMDK geometry"));
    }
    let count = len.div_ceil(unit).div_ceil(per_table);
    let directory = entries(&mut file, gd.saturating_mul(512), count, 4)?;
    let map = Map::Vmdk {
        directory,
        per_table,
        table: (0, Vec::new()),
    };
    Virtual::new(file, len, unit, map)
}

fn qcow(mut file: File, head: &[u8]) -> io::Result<Virtual> {
    let version = be32(head, 4);
    let bits = be32(head, 20);
    let len = be64(head, 24);
    if !(2..=3).contains(&version) || !(9..=21).contains(&bits) || len > MAX_LEN {
        return Err(bad("QCOW2 header"));
    }
    if be64(head, 8) != 0 || be32(head, 32) != 0 {
        return Err(bad("QCOW2 backing file or encryption"));
    }
    // De lo que obliga a entenderlo, solo se admite el aviso de «sucio».
    if version == 3 && be64(head, 72) & !1 != 0 {
        return Err(bad("QCOW2 features"));
    }
    let l1 = entries(&mut file, be64(head, 40), be32(head, 36).into(), 8)?;
    let map = Map::Qcow {
        l1,
        bits,
        table: (0, Vec::new()),
    };
    Virtual::new(file, len, 1 << bits, map)
}

fn vdi(mut file: File, head: &[u8]) -> io::Result<Virtual> {
    if !matches!(le32(head, 0x4C), 1 | 2) {
        return Err(bad("VDI differencing"));
    }
    let data = u64::from(le32(head, 0x158));
    let len = le64(head, 0x170);
    let unit = u64::from(le32(head, 0x178));
    if !(512..=MAX_UNIT).contains(&unit) || len > MAX_LEN {
        return Err(bad("VDI geometry"));
    }
    let table = entries(&mut file, le32(head, 0x154).into(), len.div_ceil(unit), 4)?;
    let blocks = table
        .as_chunks::<4>()
        .0
        .iter()
        .map(|e| {
            let n = u32::from_le_bytes(*e);
            (n < 0xFFFF_FFFE).then(|| data + u64::from(n) * unit)
        })
        .collect();
    Virtual::new(file, len, unit, Map::Blocks(blocks))
}

/// `.E01`, `.E02`… `.E99`, `.EAA`… `.EZZ`.
fn segment(first: &Path, n: u32) -> std::path::PathBuf {
    let tail = if n < 100 {
        format!("{n:02}")
    } else {
        let k = n - 100;
        format!(
            "{}{}",
            char::from(b'A' + (k / 26 % 26) as u8),
            char::from(b'A' + (k % 26) as u8)
        )
    };
    let e = first.extension().and_then(|e| e.to_str()).unwrap_or("E01");
    first.with_extension(format!("{}{tail}", e.get(..1).unwrap_or("E")))
}

fn ewf(first: File, path: &Path) -> io::Result<Virtual> {
    let mut files = vec![first];
    let mut chunks = Vec::new();
    let (mut unit, mut len) = (0u64, 0u64);
    'segments: for number in 0..776u16 {
        let file = usize::from(number);
        if file == files.len() {
            files.push(File::open(segment(path, u32::from(number) + 1))?);
        }
        let size = files[file].metadata()?.len();
        let (mut at, mut sectors_end) = (13u64, 0u64);
        loop {
            let descriptor = read(&mut files[file], at, 76)?;
            let kind = descriptor[..16]
                .split(|&b| b == 0)
                .next()
                .unwrap_or_default();
            let next = le64(&descriptor, 16);
            let body = le64(&descriptor, 24).saturating_sub(76);
            match kind {
                b"volume" | b"disk" => {
                    let v = read(&mut files[file], at + 76, 94)?;
                    let per_chunk = u64::from(le32(&v, 8));
                    let sector = u64::from(le32(&v, 12));
                    let count = if body >= 1052 {
                        le64(&v, 16)
                    } else {
                        le32(&v, 16).into()
                    };
                    unit = per_chunk.saturating_mul(sector);
                    len = count.saturating_mul(sector);
                }
                b"sectors" => sectors_end = (at + 76).saturating_add(body),
                b"table" => {
                    let header = read(&mut files[file], at + 76, 24)?;
                    let count = u64::from(le32(&header, 0));
                    let base = le64(&header, 8);
                    let table = entries(&mut files[file], at + 100, count, 4)?;
                    let offset = |i: usize| {
                        base.saturating_add(u64::from(le32(&table, 4 * i)) & 0x7FFF_FFFF)
                    };
                    for i in 0..count as usize {
                        let from = offset(i);
                        let to = if i + 1 < count as usize {
                            offset(i + 1)
                        } else if sectors_end > from {
                            sectors_end
                        } else {
                            at
                        };
                        let length = to
                            .checked_sub(from)
                            .filter(|&l| l > 0 && l <= 2 * MAX_UNIT && to <= size)
                            .ok_or_else(|| bad("E01 table"))?;
                        chunks.push(Chunk {
                            file: number,
                            at: from,
                            len: length as u32,
                            packed: le32(&table, 4 * i) >> 31 != 0,
                        });
                    }
                    if chunks.len() as u64 > MAX_ENTRIES {
                        return Err(bad("E01 too large"));
                    }
                }
                b"next" => continue 'segments,
                b"done" => break 'segments,
                _ => {}
            }
            if next <= at || next >= size {
                return Err(bad("E01 sections"));
            }
            at = next;
        }
    }
    if unit == 0 || (chunks.len() as u64) < len.div_ceil(unit) {
        return Err(bad("E01 incomplete"));
    }
    let mut disk = Virtual::new(files.remove(0), len, unit, Map::Ewf(chunks))?;
    disk.files.append(&mut files);
    Ok(disk)
}

const E01_CHUNK: usize = 64 * 512;
/// Lo que las herramientas antiguas admiten en una tabla.
const E01_GROUP: usize = 16375;

fn descriptor(kind: &str, body: u64, next: u64) -> [u8; 76] {
    let mut d = [0; 76];
    d[..kind.len()].copy_from_slice(kind.as_bytes());
    d[16..24].copy_from_slice(&next.to_le_bytes());
    d[24..32].copy_from_slice(&(76 + body).to_le_bytes());
    let sum = adler32(&d[..72]);
    d[72..].copy_from_slice(&sum.to_le_bytes());
    d
}

fn section<W: Write + Seek>(out: &mut W, kind: &str, body: &[u8]) -> io::Result<()> {
    let at = out.stream_position()?;
    let next = at + 76 + body.len() as u64;
    out.write_all(&descriptor(kind, body.len() as u64, next))?;
    out.write_all(body)
}

/// Escribe `src` como E01 de un solo archivo. Lo ilegible queda a ceros y se devuelve
/// como (posición, longitud). `progress` recibe los bytes copiados.
pub fn write_e01<W: Write + Seek>(
    src: &mut dyn BlockSource,
    out: &mut W,
    progress: &mut dyn FnMut(u64),
) -> io::Result<Vec<(u64, u64)>> {
    let total = src.len();
    let sectors = total.div_ceil(512);
    let chunks = (sectors * 512).div_ceil(E01_CHUNK as u64);
    out.write_all(b"EVF\x09\x0d\x0a\xff\x00\x01\x01\x00\x00\x00")?;
    let header = "1\nmain\nc\tn\ta\te\tt\tav\tov\tm\tu\tp\n\t\t\t\t\tBlueless\t\t0\t0\t0\n\n";
    section(out, "header", &compress_to_vec_zlib(header.as_bytes(), 6))?;
    let mut volume = vec![0; 1052];
    volume[0] = 1; // disco fijo
    volume[4..8].copy_from_slice(
        &u32::try_from(chunks)
            .map_err(|_| bad("size"))?
            .to_le_bytes(),
    );
    volume[8..12].copy_from_slice(&64u32.to_le_bytes());
    volume[12..16].copy_from_slice(&512u32.to_le_bytes());
    volume[16..24].copy_from_slice(&sectors.to_le_bytes());
    volume[36] = 1; // es una imagen
    let sum = adler32(&volume[..1048]);
    volume[1048..].copy_from_slice(&sum.to_le_bytes());
    section(out, "volume", &volume)?;

    let mut buf = vec![0; E01_CHUNK];
    let mut lost = Vec::new();
    let mut pos = 0;
    while pos < sectors * 512 {
        let start = out.stream_position()?;
        out.write_all(&[0; 76])?;
        let data_start = start + 76;
        // Con las posiciones absolutas mientras quepan en 31 bits: así da igual si el
        // lector aplica o no la base de la tabla.
        let fits = data_start + (E01_GROUP * (E01_CHUNK + 4)) as u64 <= 0x7FFF_FFFF;
        let base = if fits { 0 } else { data_start };
        let mut table = Vec::new();
        let mut at = data_start;
        while pos < sectors * 512 && table.len() < E01_GROUP * 4 {
            if crate::halted() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let size = (sectors * 512 - pos).min(E01_CHUNK as u64) as usize;
            buf.fill(0);
            let real = (total - pos).min(size as u64) as usize;
            crate::salvage(src, pos, &mut buf[..real], &mut lost);
            let data = &buf[..size];
            let mut packed = compress_to_vec_zlib(data, 1);
            let compressed = packed.len() < data.len();
            if !compressed {
                packed = data.to_vec();
                packed.extend(adler32(data).to_le_bytes());
            }
            let entry = (at - base) as u32 | u32::from(compressed) << 31;
            table.extend(entry.to_le_bytes());
            out.write_all(&packed)?;
            at += packed.len() as u64;
            pos += size as u64;
            progress(pos.min(total));
        }
        out.seek(SeekFrom::Start(start))?;
        out.write_all(&descriptor("sectors", at - data_start, at))?;
        out.seek(SeekFrom::Start(at))?;
        let mut body = vec![0; 24];
        body[..4].copy_from_slice(&(table.len() as u32 / 4).to_le_bytes());
        body[8..16].copy_from_slice(&base.to_le_bytes());
        let sum = adler32(&body[..20]);
        body[20..].copy_from_slice(&sum.to_le_bytes());
        body.extend(&table);
        body.extend(adler32(&table).to_le_bytes());
        section(out, "table", &body)?;
        section(out, "table2", &body)?;
    }
    let at = out.stream_position()?;
    out.write_all(&descriptor("done", 0, at))?;
    out.flush()?;
    Ok(lost)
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
    fn an_e01_reads_back_what_was_written() {
        // Un trozo que comprime, otro que no y un final corto.
        let mut data = vec![7u8; E01_CHUNK];
        data.extend(
            (0..E01_CHUNK as u32).flat_map(|i| (i.wrapping_mul(2_654_435_761)).to_le_bytes()),
        );
        data.truncate(E01_CHUNK * 3 + 1024);
        let path = std::env::temp_dir().join(format!("blueless-{}.E01", std::process::id()));
        let mut file = File::create(&path).unwrap();
        write_e01(&mut Mem(data.clone()), &mut file, &mut |_| {}).unwrap();
        drop(file);
        let mut disk = open(&path).unwrap().expect("es un E01");
        assert_eq!(disk.len(), data.len() as u64);
        let mut out = vec![0; data.len()];
        disk.read_at(0, &mut out).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(out == data);
    }
}
