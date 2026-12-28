//! Lo que hay dentro de miembros de LVM2 y de RAID de Linux (RF-25). Con un disco,
//! lo que ya es contiguo (volúmenes lógicos de un tramo y espejos); con todos
//! juntos (`Set`), RAID 0/1/4/5/6/10 y volúmenes lógicos repartidos.
// shortcut: no RAID10 «far»/«offset», dos discos ausentes en RAID6, ni LV raid o thin.

use std::collections::HashMap;
use std::io;

use crate::{BlockSource, FsKind, Volume, partition, tr};

const SECTOR: u64 = 512;
const MAX_TEXT: u64 = 1 << 20;

/// Los volúmenes que contiene `v`; el propio `v` si no es un conjunto o si algo de
/// él queda sin poder leerse, para que se avise.
pub(crate) fn open(src: &mut dyn BlockSource, v: Volume) -> Vec<Volume> {
    match v.fs {
        FsKind::Raid => mirror(src, &v).map_or(vec![v], |inner| vec![inner]),
        FsKind::Lvm => {
            let Some((mut inner, complete)) = logical(src, &v) else {
                return vec![v];
            };
            if !complete {
                inner.push(v);
            }
            inner
        }
        _ => vec![v],
    }
}

fn bytes<const N: usize>(src: &mut dyn BlockSource, at: u64) -> Option<[u8; N]> {
    let mut buf = [0; N];
    (at.checked_add(N as u64)? <= src.len()).then_some(())?;
    src.read_at(at, &mut buf).ok()?;
    Some(buf)
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn le64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Superbloque 1.2 de md: en un espejo, los datos están seguidos a partir de `data_offset`.
fn mirror(src: &mut dyn BlockSource, v: &Volume) -> Option<Volume> {
    let sb: [u8; 512] = bytes(src, v.offset.checked_add(4096)?)?;
    (le32(&sb, 72)? == 1).then_some(())?;
    let from = le64(&sb, 128)?.checked_mul(SECTOR)?;
    let size = le64(&sb, 136)?.checked_mul(SECTOR)?;
    let fits = size > 0 && from.checked_add(size)? <= v.size;
    fits.then(|| partition(src, v.offset + from, size))
}

/// Identificador de este volumen físico y su copia vigente de los metadatos.
fn metadata(src: &mut dyn BlockSource, v: &Volume) -> Option<(String, String)> {
    let label: [u8; 512] = bytes(src, v.offset.checked_add(SECTOR)?)?;
    let header = le32(&label, 20)? as usize;
    let id = String::from_utf8(label.get(header..header + 32)?.to_vec()).ok()?;
    // Dos listas acabadas en ceros: zonas de datos y zonas de metadatos.
    let mut at = header + 40;
    while le64(&label, at)? != 0 {
        at += 16;
    }
    let area = le64(&label, at + 16)?;
    let area_size = le64(&label, at + 24)?;
    let start = v.offset.checked_add(area)?;
    let head: [u8; 512] = bytes(src, start)?;
    (head.get(4..20)? == b" LVM2 x[5A%r0N*>").then_some(())?;
    let (from, len) = (le64(&head, 40)?, le64(&head, 48)?);
    (len > 0 && len <= MAX_TEXT && from >= SECTOR && from < area_size).then_some(())?;
    let mut text = vec![0; len as usize];
    // El texto da la vuelta dentro de su zona, saltándose la cabecera.
    let first = len.min(area_size - from) as usize;
    src.read_at(start.checked_add(from)?, &mut text[..first])
        .ok()?;
    if first < text.len() {
        src.read_at(start + SECTOR, &mut text[first..]).ok()?;
    }
    Some((id, String::from_utf8_lossy(&text).into_owned()))
}

enum Node {
    Section(HashMap<String, Node>),
    Value(Vec<String>),
}

impl Node {
    fn get(&self, name: &str) -> Option<&Node> {
        match self {
            Node::Section(s) => s.get(name),
            Node::Value(_) => None,
        }
    }
    fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Node::Value(v) => v.first().map(String::as_str),
            Node::Section(_) => None,
        }
    }
    fn number(&self, name: &str) -> Option<u64> {
        self.text(name)?.parse().ok()
    }
}

/// Palabras, cadenas sin comillas y signos; los comentarios sobran.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let (word, len) = match c {
            '#' => (None, rest.find('\n').unwrap_or(rest.len())),
            '"' => {
                let end = rest[1..].find('"').map_or(rest.len(), |e| e + 1);
                (Some(&rest[1..end]), (end + 1).min(rest.len()))
            }
            '{' | '}' | '[' | ']' | '=' | ',' => (Some(&rest[..1]), 1),
            c if c.is_whitespace() || c == '\0' => (None, c.len_utf8()),
            _ => {
                let end = rest
                    .find(|c: char| c.is_whitespace() || "{}[]=,#\"\0".contains(c))
                    .unwrap_or(rest.len());
                (Some(&rest[..end]), end)
            }
        };
        out.extend(word);
        rest = &rest[len..];
    }
    out
}

fn section(words: &mut std::slice::Iter<'_, &str>, depth: u8) -> HashMap<String, Node> {
    let mut out = HashMap::new();
    while let Some(&name) = words.next() {
        if name == "}" {
            break;
        }
        match words.next() {
            Some(&"{") if depth < 8 => {
                out.insert(name.into(), Node::Section(section(words, depth + 1)));
            }
            Some(&"=") => {
                let mut values = Vec::new();
                match words.next() {
                    Some(&"[") => values.extend(
                        words
                            .by_ref()
                            .take_while(|&&w| w != "]")
                            .filter(|&&w| w != ",")
                            .map(|w| w.to_string()),
                    ),
                    Some(w) => values.push(w.to_string()),
                    None => break,
                }
                out.insert(name.into(), Node::Value(values));
            }
            _ => break,
        }
    }
    out
}

/// Dónde están de verdad los bytes de un tramo del conjunto. Las posiciones son
/// (miembro, byte desde el que empiezan sus datos).
enum Map {
    Linear(usize, u64),
    /// Reparto de LVM: un trozo en cada uno, en orden.
    Stripe(Vec<(usize, u64)>, u64),
    Md {
        level: u32,
        layout: u32,
        chunk: u64,
        /// Un hueco por papel en el conjunto; `None` es un disco que falta.
        slots: Vec<Option<(usize, u64)>>,
    },
}

struct Piece {
    from: u64,
    len: u64,
    map: Map,
}

/// Varios discos leídos como uno solo.
pub(crate) struct Set {
    members: Vec<Box<dyn BlockSource>>,
    pieces: Vec<Piece>,
    /// Los volúmenes lógicos, si el conjunto es LVM.
    parts: Option<Vec<(u64, u64)>>,
}

fn bad_set(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

/// Lo que dice de sí un miembro de md (superbloque 1.2).
struct Member {
    set: [u8; 16],
    level: u32,
    layout: u32,
    chunk: u64,
    disks: usize,
    used: u64,
    role: Option<usize>,
    events: u64,
    data: u64,
    data_len: u64,
}

fn md_member(src: &mut dyn BlockSource) -> Option<Member> {
    let sb: [u8; 2048] = bytes(src, 4096)?;
    (sb.starts_with(&[0xFC, 0x4E, 0x2B, 0xA9])).then_some(())?;
    let number = le32(&sb, 160)? as usize;
    let role = sb.get(256 + 2 * number..258 + 2 * number)?;
    let role = u16::from_le_bytes([role[0], role[1]]);
    let sectors = |at| le64(&sb, at)?.checked_mul(SECTOR);
    Some(Member {
        set: sb[16..32].try_into().ok()?,
        level: le32(&sb, 72)?,
        layout: le32(&sb, 76)?,
        chunk: u64::from(le32(&sb, 88)?) * SECTOR,
        disks: le32(&sb, 92)? as usize,
        used: sectors(80)?,
        role: (role < 0xFFFE).then_some(role.into()),
        events: le64(&sb, 200)?,
        data: sectors(128)?,
        data_len: sectors(136)?,
    })
}

fn md(found: &[Member]) -> Option<Piece> {
    let first = found.iter().max_by_key(|m| m.events)?;
    let n = first.disks;
    (1..=128).contains(&n).then_some(())?;
    let mut slots = vec![None; n];
    for (i, m) in found.iter().enumerate() {
        // Un disco que se quedó atrás tiene datos viejos: se trata como ausente.
        if m.set == first.set
            && m.events + 1 >= first.events
            && let Some(slot) = m.role.and_then(|r| slots.get_mut(r))
        {
            *slot = Some((i, m.data));
        }
    }
    let have = slots.iter().flatten().count();
    let per = found.iter().map(|m| m.data_len).min()?;
    let chunk = first.chunk;
    let striped = chunk >= 512 && chunk.is_power_of_two();
    let used = if first.used > 0 {
        first.used.min(per)
    } else {
        per
    };
    let near = u64::from(first.layout & 0xFF);
    let (ok, len) = match first.level {
        1 => (have >= 1, used),
        0 => (
            have == n && striped,
            (per - per % chunk.max(1)).checked_mul(n as u64)?,
        ),
        4 | 5 => (
            have + 1 >= n && n >= 2 && striped && first.layout < 4,
            used.checked_mul(n as u64 - 1)?,
        ),
        6 => (
            have + 1 >= n && n >= 4 && striped && first.layout == 2,
            used.checked_mul(n as u64 - 2)?,
        ),
        10 => (
            striped && (1..=n as u64).contains(&near) && first.layout >> 8 == 1,
            used.checked_mul(n as u64)? / near.max(1),
        ),
        _ => (false, 0),
    };
    (ok && len > 0).then_some(Piece {
        from: 0,
        len,
        map: Map::Md {
            level: first.level,
            layout: first.layout,
            chunk: chunk.max(512),
            slots,
        },
    })
}

/// Junta los volúmenes lógicos de los volúmenes físicos presentes, uno tras otro.
type Volumes = (Vec<Piece>, Vec<(u64, u64)>);

fn lvm(members: &mut [Box<dyn BlockSource>]) -> Option<Volumes> {
    let mut ids = Vec::new();
    let mut newest: Option<(u64, String)> = None;
    for m in members.iter_mut() {
        let whole = Volume {
            offset: 0,
            size: m.len(),
            fs: FsKind::Lvm,
            cluster_size: None,
        };
        let (id, text) = metadata(m.as_mut(), &whole)?;
        ids.push(id);
        let root = Node::Section(section(&mut words(&text).iter(), 0));
        let seqno = group(&root).and_then(|g| g.number("seqno")).unwrap_or(0);
        if newest.as_ref().is_none_or(|(s, _)| seqno > *s) {
            newest = Some((seqno, text));
        }
    }
    let root = Node::Section(section(&mut words(&newest?.1).iter(), 0));
    let group = group(&root)?;
    let extent = group.number("extent_size")?.checked_mul(SECTOR)?;
    let Node::Section(physical) = group.get("physical_volumes")? else {
        return None;
    };
    // Nombre del volumen físico -> (miembro, dónde empiezan sus extents).
    let places: HashMap<&str, (usize, u64)> = physical
        .iter()
        .filter_map(|(name, pv)| {
            let id = pv.text("id")?.replace('-', "");
            let member = ids.iter().position(|i| *i == id)?;
            let data = pv.number("pe_start")?.checked_mul(SECTOR)?;
            Some((name.as_str(), (member, data)))
        })
        .collect();
    let Node::Section(volumes) = group.get("logical_volumes")? else {
        return None;
    };
    let mut names: Vec<&String> = volumes.keys().collect();
    names.sort_unstable();
    let (mut pieces, mut parts, mut at) = (Vec::new(), Vec::new(), 0u64);
    for name in names {
        let lv = &volumes[name];
        let mine = (|| {
            let mut mine = Vec::new();
            let mut len = 0u64;
            for n in 1..=lv.number("segment_count")?.min(1 << 16) {
                let s = lv.get(&format!("segment{n}"))?;
                let Node::Value(stripes) = s.get("stripes")? else {
                    return None;
                };
                (s.text("type") == Some("striped")).then_some(())?;
                (s.number("start_extent")?.checked_mul(extent)? == len).then_some(())?;
                let size = s.number("extent_count")?.checked_mul(extent)?;
                let on = stripes
                    .chunks(2)
                    .map(|pair| {
                        let [pv, start] = pair else { return None };
                        let &(member, data) = places.get(pv.as_str())?;
                        let start = start.parse::<u64>().ok()?.checked_mul(extent)?;
                        Some((member, data.checked_add(start)?))
                    })
                    .collect::<Option<Vec<_>>>()?;
                let map = match on[..] {
                    [] => return None,
                    [(member, from)] => Map::Linear(member, from),
                    _ => {
                        let chunk = s.number("stripe_size")?.checked_mul(SECTOR)?;
                        (chunk > 0).then_some(())?;
                        Map::Stripe(on, chunk)
                    }
                };
                mine.push(Piece {
                    from: at.checked_add(len)?,
                    len: size,
                    map,
                });
                len = len.checked_add(size)?;
            }
            (len > 0).then_some((mine, len))
        })();
        // Al que le falte un disco o sea de otro tipo se le deja fuera.
        if let Some((mine, len)) = mine {
            pieces.extend(mine);
            parts.push((at, len));
            at = at.checked_add(len)?;
        }
    }
    (!parts.is_empty()).then_some((pieces, parts))
}

fn group(root: &Node) -> Option<&Node> {
    let Node::Section(top) = root else {
        return None;
    };
    top.values().find(|n| n.get("logical_volumes").is_some())
}

impl Set {
    pub(crate) fn assemble(mut members: Vec<Box<dyn BlockSource>>) -> io::Result<Self> {
        let raid: Vec<Option<Member>> = members.iter_mut().map(|m| md_member(m.as_mut())).collect();
        if raid.iter().all(Option::is_some) {
            let raid: Vec<Member> = raid.into_iter().flatten().collect();
            let piece = md(&raid).ok_or_else(|| {
                bad_set(tr!(
                    "faltan discos del RAID o su distribución no está soportada",
                    "RAID disks are missing or its layout is not supported"
                ))
            })?;
            return Ok(Self {
                members,
                pieces: vec![piece],
                parts: None,
            });
        }
        let (pieces, parts) = lvm(&mut members).ok_or_else(|| {
            bad_set(tr!(
                "esos discos no forman un RAID de Linux ni un LVM que se sepa leer",
                "those disks do not form a readable Linux RAID or LVM"
            ))
        })?;
        Ok(Self {
            members,
            pieces,
            parts: Some(parts),
        })
    }
}

impl BlockSource for Set {
    fn parts(&self) -> Option<Vec<(u64, u64)>> {
        self.parts.clone()
    }

    fn len(&self) -> u64 {
        self.pieces
            .iter()
            .map(|p| p.from + p.len)
            .max()
            .unwrap_or(0)
    }

    fn read_at(&mut self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let i = self.pieces.partition_point(|p| p.from + p.len <= offset);
            let piece = self
                .pieces
                .get(i)
                .filter(|p| p.from <= offset)
                .ok_or(io::ErrorKind::UnexpectedEof)?;
            let inside = offset - piece.from;
            let chunk = match &piece.map {
                Map::Linear(..) => piece.len,
                Map::Stripe(_, chunk) | Map::Md { chunk, .. } => *chunk,
            };
            let n = (buf.len() as u64)
                .min(chunk - inside % chunk)
                .min(piece.len - inside) as usize;
            let (now, later) = buf.split_at_mut(n);
            read_piece(&mut self.members, &piece.map, inside, now)?;
            (offset, buf) = (offset + n as u64, later);
        }
        Ok(())
    }
}

/// Lee desde `at` sin pasar de un trozo del reparto.
fn read_piece(
    members: &mut [Box<dyn BlockSource>],
    map: &Map,
    at: u64,
    buf: &mut [u8],
) -> io::Result<()> {
    match map {
        Map::Linear(m, from) => members[*m].read_at(from.saturating_add(at), buf),
        Map::Stripe(on, chunk) => {
            let (c, n) = (at / chunk, on.len() as u64);
            let (m, from) = on[(c % n) as usize];
            members[m].read_at(from.saturating_add(c / n * chunk + at % chunk), buf)
        }
        Map::Md {
            level,
            layout,
            chunk,
            slots,
        } => {
            let (c, within, n) = (at / chunk, at % chunk, slots.len() as u64);
            let mut read = |slot: u64, row: u64, buf: &mut [u8]| {
                let (m, from) = slots[slot as usize].ok_or(io::ErrorKind::NotFound)?;
                members[m].read_at(from.saturating_add(row), buf)
            };
            match level {
                1 => (0..n)
                    .find(|&s| read(s, at, buf).is_ok())
                    .map(drop)
                    .ok_or_else(|| io::ErrorKind::NotFound.into()),
                0 => read(c % n, c / n * chunk + within, buf),
                10 => {
                    let near = u64::from(layout & 0xFF);
                    let ok = (c * near..c * near + near)
                        .any(|p| read(p % n, p / n * chunk + within, buf).is_ok());
                    ok.then_some(())
                        .ok_or_else(|| io::ErrorKind::NotFound.into())
                }
                _ => {
                    let parity = if *level == 6 { 2 } else { 1 };
                    let data = n - parity;
                    let (stripe, d) = (c / data, c % data);
                    let row = stripe * chunk + within;
                    // Disco del trozo y, en RAID6, el de la segunda paridad.
                    let (disk, q) = if *level == 4 {
                        (d, None)
                    } else if *level == 6 {
                        let p = n - 1 - stripe % n;
                        ((p + 2 + d) % n, Some((p + 1) % n))
                    } else {
                        let p = match layout {
                            0 | 2 => n - 1 - stripe % n,
                            _ => stripe % n,
                        };
                        let disk = match layout {
                            0 | 1 => d + u64::from(d >= p),
                            _ => (p + 1 + d) % n,
                        };
                        (disk, None)
                    };
                    if read(disk, row, buf).is_ok() {
                        return Ok(());
                    }
                    // Falta: es la suma exclusiva de los demás datos y la paridad P.
                    let mut other = vec![0; buf.len()];
                    buf.fill(0);
                    for s in (0..n).filter(|&s| s != disk && Some(s) != q) {
                        read(s, row, &mut other)?;
                        buf.iter_mut().zip(&other).for_each(|(b, o)| *b ^= o);
                    }
                    Ok(())
                }
            }
        }
    }
}

/// Los volúmenes lógicos legibles desde este disco, y si son todos.
fn logical(src: &mut dyn BlockSource, v: &Volume) -> Option<(Vec<Volume>, bool)> {
    let (id, text) = metadata(src, v)?;
    let root = Node::Section(section(&mut words(&text).iter(), 0));
    let group = group(&root)?;
    let extent = group.number("extent_size")?.checked_mul(SECTOR)?;
    let Node::Section(physical) = group.get("physical_volumes")? else {
        return None;
    };
    let (our_name, ours) = physical
        .iter()
        .find(|(_, pv)| pv.text("id").is_some_and(|i| i.replace('-', "") == id))?;
    let data = ours.number("pe_start")?.checked_mul(SECTOR)?;
    let Node::Section(volumes) = group.get("logical_volumes")? else {
        return None;
    };
    let mut found = Vec::new();
    let mut complete = true;
    for lv in volumes.values() {
        // (primer extent físico, cuántos) si sus tramos van seguidos y en este disco.
        let run = (|| {
            let (mut first, mut count) = (None, 0u64);
            for n in 1..=lv.number("segment_count")? {
                let s = lv.get(&format!("segment{n}"))?;
                let Node::Value(stripes) = s.get("stripes")? else {
                    return None;
                };
                let [pv, start] = &stripes[..] else {
                    return None;
                };
                let start: u64 = start.parse().ok()?;
                let next = first.get_or_insert(start).checked_add(count)?;
                if s.text("type") != Some("striped") || pv != our_name || start != next {
                    return None;
                }
                count = count.checked_add(s.number("extent_count")?)?;
            }
            Some((first?, count))
        })();
        let place = run.and_then(|(first, count)| {
            let from = first.checked_mul(extent)?.checked_add(data)?;
            let size = count.checked_mul(extent)?;
            (from.checked_add(size)? <= v.size).then_some((v.offset + from, size))
        });
        match place {
            Some((at, size)) => found.push(partition(src, at, size)),
            None => complete = false,
        }
    }
    found.sort_by_key(|v| v.offset);
    Some((found, complete))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);
    impl BlockSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            buf.copy_from_slice(&self.0[offset as usize..][..buf.len()]);
            Ok(())
        }
    }

    fn put(img: &mut [u8], at: usize, data: &[u8]) {
        img[at..at + data.len()].copy_from_slice(data);
    }

    fn whole(img: &Mem, fs: FsKind) -> Volume {
        Volume {
            offset: 0,
            size: img.len(),
            fs,
            cluster_size: None,
        }
    }

    /// Miembro de un RAID5 de 3 discos, trozo de 512 y datos a partir del sector 16.
    fn member(role: u16, data: &[u8]) -> Box<dyn BlockSource> {
        let mut img = vec![0; 16 * 512 + data.len()];
        put(&mut img, 4096, &[0xFC, 0x4E, 0x2B, 0xA9]);
        for (at, v) in [(72, 5u32), (76, 2), (88, 1), (92, 3), (160, role.into())] {
            put(&mut img, 4096 + at, &v.to_le_bytes());
        }
        for (at, v) in [(128, 16u64), (136, data.len() as u64 / 512)] {
            put(&mut img, 4096 + at, &v.to_le_bytes());
        }
        put(
            &mut img,
            4096 + 256 + 2 * usize::from(role),
            &role.to_le_bytes(),
        );
        put(&mut img, 16 * 512, data);
        Box::new(Mem(img))
    }

    #[test]
    fn raid5_reads_in_order_even_with_a_disk_missing() {
        // Izquierda simétrica: franja 0 = [d0 d1 P], franja 1 = [d3 P d2].
        let block = |v: u8| vec![v; 512];
        let disks = [
            [block(1), block(4)].concat(),
            [block(2), block(3 ^ 4)].concat(),
            [block(1 ^ 2), block(3)].concat(),
        ];
        let expected: Vec<u8> = [1, 2, 3, 4].into_iter().flat_map(block).collect();
        for missing in [None, Some(0), Some(1), Some(2)] {
            let members = (0..3u16)
                .filter(|&r| Some(r) != missing)
                .map(|r| member(r, &disks[usize::from(r)]))
                .collect();
            let mut set = Set::assemble(members).unwrap();
            let mut out = vec![0; set.len() as usize];
            set.read_at(0, &mut out).unwrap();
            assert_eq!(out, expected, "sin el disco {missing:?}");
        }
    }

    #[test]
    fn a_mirror_member_holds_its_volume_after_the_superblock() {
        let mut img = Mem(vec![0; 64 * 512]);
        put(&mut img.0, 4096 + 72, &1u32.to_le_bytes());
        put(&mut img.0, 4096 + 128, &16u64.to_le_bytes());
        put(&mut img.0, 4096 + 136, &32u64.to_le_bytes());
        put(&mut img.0, 16 * 512 + 3, b"NTFS    ");
        let v = whole(&img, FsKind::Raid);
        let inner = open(&mut img, v);
        assert_eq!(
            (inner[0].offset, inner[0].size, inner[0].fs),
            (16 * 512, 32 * 512, FsKind::Ntfs)
        );
    }

    #[test]
    fn logical_volumes_of_one_stretch_are_opened_and_the_rest_reported() {
        let mut img = Mem(vec![0; 256 * 512]);
        put(&mut img.0, 512, b"LABELONE");
        put(&mut img.0, 512 + 20, &32u32.to_le_bytes());
        put(&mut img.0, 544, &[b'A'; 32]);
        // Una zona de datos, cero, la zona de metadatos (en 4096) y cero.
        put(&mut img.0, 584, &1u64.to_le_bytes());
        put(&mut img.0, 616, &4096u64.to_le_bytes());
        put(&mut img.0, 624, &4096u64.to_le_bytes());
        let text = format!(
            r#"vg {{ extent_size = 8 # sectores
            physical_volumes {{ pv0 {{ id = "{}" pe_start = 64 }} }}
            logical_volumes {{
              one {{ segment_count = 1 segment1 {{ extent_count = 2 type = "striped" stripes = [ "pv0", 3 ] }} }}
              raid {{ segment_count = 1 segment1 {{ extent_count = 1 type = "raid5" }} }} }} }}"#,
            "A".repeat(32)
        );
        put(&mut img.0, 4096 + 4, b" LVM2 x[5A%r0N*>");
        put(&mut img.0, 4096 + 40, &512u64.to_le_bytes());
        put(&mut img.0, 4096 + 48, &(text.len() as u64).to_le_bytes());
        put(&mut img.0, 4096 + 512, text.as_bytes());
        put(&mut img.0, (64 + 24) * 512 + 3, b"NTFS    ");
        let v = whole(&img, FsKind::Lvm);
        let inner = open(&mut img, v);
        assert_eq!(
            (inner[0].offset, inner[0].size, inner[0].fs),
            (88 * 512, 16 * 512, FsKind::Ntfs)
        );
        assert_eq!(inner[1].fs, FsKind::Lvm);
    }
}
