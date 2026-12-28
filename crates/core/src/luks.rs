//! Lee un volumen LUKS1 o LUKS2 con su contraseña, sin abrirlo en el sistema. Se
//! descifra al leer; en el origen no se escribe nada.
// shortcut: solo aes-xts-plain64, sin integridad ni reencriptado a medias.

use std::io;
use std::sync::Mutex;

use aes::cipher::consts::U16;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, BlockSizeUser, KeyInit};
use aes::{Aes128, Aes256, Block};
use sha2::{Digest, Sha256, Sha512};

use crate::{BlockSource, FsKind, tr};

const MAGIC: &[u8] = b"LUKS\xBA\xBE";

static PASSPHRASE: Mutex<String> = Mutex::new(String::new());

/// La contraseña con la que se abrirán los orígenes `luks:`. No se guarda en disco.
pub fn set_passphrase(text: &str) {
    if let Ok(mut held) = PASSPHRASE.lock() {
        *held = text.into();
    }
}

fn fail(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

fn unsupported() -> io::Error {
    fail(tr!(
        "este cifrado LUKS no está soportado (solo aes-xts-plain64)",
        "this LUKS encryption is not supported (only aes-xts-plain64)"
    ))
}

enum Key {
    Short(Box<Aes128>, Box<Aes128>),
    Long(Box<Aes256>, Box<Aes256>),
}

/// AES-XTS con el número de sector como ajuste (`plain64`).
struct Xts(Key);

fn encrypt<C>(c: &C, data: [u8; 16]) -> [u8; 16]
where
    C: BlockCipherEncrypt + BlockSizeUser<BlockSize = U16>,
{
    let mut block = Block::from(data);
    c.encrypt_block(&mut block);
    block.into()
}

fn decrypt<C>(c: &C, data: [u8; 16]) -> [u8; 16]
where
    C: BlockCipherDecrypt + BlockSizeUser<BlockSize = U16>,
{
    let mut block = Block::from(data);
    c.decrypt_block(&mut block);
    block.into()
}

impl Xts {
    fn new(key: &[u8]) -> io::Result<Self> {
        let (a, b) = key.split_at(key.len() / 2);
        let bad = |_| unsupported();
        match key.len() {
            32 => Ok(Self(Key::Short(
                Box::new(Aes128::new_from_slice(a).map_err(bad)?),
                Box::new(Aes128::new_from_slice(b).map_err(bad)?),
            ))),
            64 => Ok(Self(Key::Long(
                Box::new(Aes256::new_from_slice(a).map_err(bad)?),
                Box::new(Aes256::new_from_slice(b).map_err(bad)?),
            ))),
            _ => Err(unsupported()),
        }
    }

    /// Descifra un sector entero (múltiplo de 16 bytes).
    fn open(&self, sector: u64, data: &mut [u8]) {
        let number = u128::from(sector).to_le_bytes();
        let mut tweak = u128::from_le_bytes(match &self.0 {
            Key::Short(_, t) => encrypt(t.as_ref(), number),
            Key::Long(_, t) => encrypt(t.as_ref(), number),
        });
        for chunk in data.as_chunks_mut::<16>().0 {
            let mixed = (u128::from_le_bytes(*chunk) ^ tweak).to_le_bytes();
            let plain = match &self.0 {
                Key::Short(k, _) => decrypt(k.as_ref(), mixed),
                Key::Long(k, _) => decrypt(k.as_ref(), mixed),
            };
            *chunk = (u128::from_le_bytes(plain) ^ tweak).to_le_bytes();
            // Multiplicar por x en GF(2^128).
            tweak = (tweak << 1) ^ (0x87 * (tweak >> 127));
        }
    }
}

#[derive(Clone, Copy)]
enum Hash {
    Sha1,
    Sha256,
    Sha512,
}

impl Hash {
    fn parse(name: &str) -> io::Result<Self> {
        match name.trim_end_matches('\0') {
            "sha1" => Ok(Self::Sha1),
            "sha256" => Ok(Self::Sha256),
            "sha512" => Ok(Self::Sha512),
            _ => Err(unsupported()),
        }
    }

    fn pbkdf2(self, password: &[u8], salt: &[u8], rounds: u32, out: &mut [u8]) {
        match self {
            Self::Sha1 => pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, salt, rounds, out),
            Self::Sha256 => pbkdf2::pbkdf2_hmac::<Sha256>(password, salt, rounds, out),
            Self::Sha512 => pbkdf2::pbkdf2_hmac::<Sha512>(password, salt, rounds, out),
        }
    }

    fn digest(self, parts: [&[u8]; 2]) -> Vec<u8> {
        fn run<D: Digest>(parts: [&[u8]; 2]) -> Vec<u8> {
            let mut d = D::new();
            parts.iter().for_each(|p| d.update(p));
            d.finalize().to_vec()
        }
        match self {
            Self::Sha1 => run::<sha1::Sha1>(parts),
            Self::Sha256 => run::<Sha256>(parts),
            Self::Sha512 => run::<Sha512>(parts),
        }
    }

    /// Junta las franjas «antiforenses» en la clave que escondían.
    fn merge(self, material: &[u8], key_len: usize) -> Vec<u8> {
        let mut key = vec![0; key_len];
        let stripes = material.len() / key_len;
        for (n, stripe) in material.chunks_exact(key_len).enumerate() {
            key.iter_mut().zip(stripe).for_each(|(k, s)| *k ^= s);
            if n + 1 == stripes {
                break;
            }
            let size = self.digest([&[], &[]]).len();
            for (i, part) in key.chunks_mut(size).enumerate() {
                let hashed = self.digest([&(i as u32).to_be_bytes(), part]);
                part.copy_from_slice(&hashed[..part.len()]);
            }
        }
        key
    }
}

fn read(src: &mut dyn BlockSource, at: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut out = vec![0; len];
    src.read_at(at, &mut out)?;
    Ok(out)
}

/// Descifra el material de una ranura: sectores de 512 contados desde cero.
fn material(
    src: &mut dyn BlockSource,
    at: u64,
    slot_key: &[u8],
    len: usize,
) -> io::Result<Vec<u8>> {
    let cipher = Xts::new(slot_key)?;
    let mut data = read(src, at, len.next_multiple_of(512))?;
    for (n, sector) in data.chunks_mut(512).enumerate() {
        cipher.open(n as u64, sector);
    }
    data.truncate(len);
    Ok(data)
}

/// Dónde están los datos cifrados y con qué se descifran.
struct Segment {
    key: Vec<u8>,
    offset: u64,
    size: Option<u64>,
    sector: u64,
    tweak: u64,
}

fn be32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').into()
}

fn version1(src: &mut dyn BlockSource, base: u64, password: &[u8]) -> io::Result<Option<Segment>> {
    let h = read(src, base, 592)?;
    if text(&h[8..40]) != "aes" || text(&h[40..72]) != "xts-plain64" {
        return Err(unsupported());
    }
    let hash = Hash::parse(&text(&h[72..104]))?;
    let key_len = be32(&h, 108) as usize;
    if ![32, 64].contains(&key_len) {
        return Err(unsupported());
    }
    for slot in h[208..592].as_chunks::<48>().0 {
        let stripes = be32(slot, 44) as usize;
        if be32(slot, 0) != 0x00AC_71F3 || !(1..=8192).contains(&stripes) {
            continue;
        }
        let mut derived = vec![0; key_len];
        hash.pbkdf2(password, &slot[8..40], be32(slot, 4), &mut derived);
        let at = base.saturating_add(u64::from(be32(slot, 40)) * 512);
        let split = material(src, at, &derived, key_len * stripes)?;
        let key = hash.merge(&split, key_len);
        let mut check = [0; 20];
        hash.pbkdf2(&key, &h[132..164], be32(&h, 164), &mut check);
        if check[..] == h[112..132] {
            return Ok(Some(Segment {
                key,
                offset: u64::from(be32(&h, 104)) * 512,
                size: None,
                sector: 512,
                tweak: 0,
            }));
        }
    }
    Ok(None)
}

fn base64(text: &str) -> Vec<u8> {
    let (mut bits, mut held, mut out) = (0u32, 0, Vec::new());
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    out
}

/// LUKS2 escribe algunos números como texto.
fn number(v: &serde_json::Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn version2(src: &mut dyn BlockSource, base: u64, password: &[u8]) -> io::Result<Option<Segment>> {
    let h = read(src, base, 16)?;
    let header = u64::from(be32(&h, 8)) << 32 | u64::from(be32(&h, 12));
    if !(16384..=4 << 20).contains(&header) {
        return Err(unsupported());
    }
    let json = read(src, base + 4096, header as usize - 4096)?;
    let end = json.iter().position(|&b| b == 0).unwrap_or(json.len());
    let meta: serde_json::Value = serde_json::from_slice(&json[..end])?;
    let segment = &meta["segments"]["0"];
    let encryption = segment["encryption"].as_str().unwrap_or_default();
    let sector = number(&segment["sector_size"]).unwrap_or(512);
    if encryption != "aes-xts-plain64" || ![512, 1024, 2048, 4096].contains(&sector) {
        return Err(unsupported());
    }
    let slots = meta["keyslots"].as_object().ok_or_else(unsupported)?;
    for (id, slot) in slots {
        let area = &slot["area"];
        let kdf = &slot["kdf"];
        let (Some(key_len), Some(area_key), Some(at), Some(stripes)) = (
            number(&slot["key_size"]).filter(|n| [32, 64].contains(n)),
            number(&area["key_size"]).filter(|n| [32, 64].contains(n)),
            number(&area["offset"]),
            number(&slot["af"]["stripes"]).filter(|n| (1..=8192).contains(n)),
        ) else {
            continue;
        };
        if area["encryption"].as_str() != Some("aes-xts-plain64") {
            continue;
        }
        let salt = base64(kdf["salt"].as_str().unwrap_or_default());
        let mut derived = vec![0; area_key as usize];
        match kdf["type"].as_str() {
            Some("pbkdf2") => {
                let hash = Hash::parse(kdf["hash"].as_str().unwrap_or_default())?;
                let rounds = number(&kdf["iterations"]).unwrap_or(0) as u32;
                hash.pbkdf2(password, &salt, rounds, &mut derived);
            }
            Some(kind @ ("argon2i" | "argon2id")) => {
                let algorithm = match kind {
                    "argon2i" => argon2::Algorithm::Argon2i,
                    _ => argon2::Algorithm::Argon2id,
                };
                let ask = |name: &str| number(&kdf[name]).unwrap_or(0) as u32;
                // La memoria la dice el disco: con tope, para que no agote la máquina.
                let memory = ask("memory").min(4 << 20);
                let params =
                    argon2::Params::new(memory, ask("time"), ask("cpus"), Some(derived.len()))
                        .map_err(|_| unsupported())?;
                argon2::Argon2::new(algorithm, argon2::Version::V0x13, params)
                    .hash_password_into(password, &salt, &mut derived)
                    .map_err(|_| unsupported())?;
            }
            _ => continue,
        }
        let split = material(
            src,
            base.saturating_add(at),
            &derived,
            (key_len * stripes) as usize,
        )?;
        let hash = Hash::parse(slot["af"]["hash"].as_str().unwrap_or_default())?;
        let key = hash.merge(&split, key_len as usize);
        // La clave es buena si cuadra con el resumen que la nombra.
        let confirmed = meta["digests"].as_object().is_some_and(|all| {
            all.values().any(|d| {
                let names = d["keyslots"].as_array();
                let ours = names.is_some_and(|k| k.iter().any(|n| n.as_str() == Some(id)));
                let Ok(hash) = Hash::parse(d["hash"].as_str().unwrap_or_default()) else {
                    return false;
                };
                let expected = base64(d["digest"].as_str().unwrap_or_default());
                let salt = base64(d["salt"].as_str().unwrap_or_default());
                let rounds = number(&d["iterations"]).unwrap_or(0) as u32;
                let mut check = vec![0; expected.len()];
                hash.pbkdf2(&key, &salt, rounds, &mut check);
                ours && !expected.is_empty() && check == expected
            })
        });
        if confirmed {
            return Ok(Some(Segment {
                key,
                offset: number(&segment["offset"]).ok_or_else(unsupported)?,
                size: number(&segment["size"]),
                sector,
                tweak: number(&segment["iv_tweak"]).unwrap_or(0),
            }));
        }
    }
    Ok(None)
}

/// El volumen ya abierto: se lee como uno sin cifrar.
pub(crate) struct Opened {
    inner: Box<dyn BlockSource>,
    cipher: Xts,
    from: u64,
    len: u64,
    sector: u64,
    tweak: u64,
}

pub(crate) fn has_header(src: &mut dyn BlockSource, at: u64) -> bool {
    at.saturating_add(512) <= src.len() && read(src, at, 6).is_ok_and(|b| b == MAGIC)
}

impl Opened {
    pub(crate) fn new(mut inner: Box<dyn BlockSource>) -> io::Result<Self> {
        let base = if has_header(inner.as_mut(), 0) {
            0
        } else {
            // En un disco entero: la primera partición cifrada.
            crate::partitions(inner.as_mut())?
                .volumes
                .iter()
                .find(|v| v.fs == FsKind::Luks)
                .map(|v| v.offset)
                .ok_or_else(|| fail(tr!("no hay ningún volumen LUKS", "there is no LUKS volume")))?
        };
        let version = read(inner.as_mut(), base, 8)?;
        let password = PASSPHRASE.lock().map(|p| p.clone()).unwrap_or_default();
        let segment = match version[7] {
            1 => version1(inner.as_mut(), base, password.as_bytes())?,
            2 => version2(inner.as_mut(), base, password.as_bytes())?,
            _ => return Err(unsupported()),
        };
        let s = segment.ok_or_else(|| {
            io::Error::new(
                // No `PermissionDenied`: eso se explica como «hazlo como administrador».
                io::ErrorKind::InvalidInput,
                tr!("contraseña LUKS incorrecta", "wrong LUKS passphrase"),
            )
        })?;
        let from = base.saturating_add(s.offset);
        let rest = inner.len().saturating_sub(from);
        let len = s.size.map_or(rest, |n| n.min(rest));
        Ok(Self {
            cipher: Xts::new(&s.key)?,
            inner,
            from,
            len: len - len % s.sector,
            sector: s.sector,
            tweak: s.tweak,
        })
    }
}

impl BlockSource for Opened {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = offset
            .checked_add(buf.len() as u64)
            .filter(|&e| e <= self.len)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        let first = offset - offset % self.sector;
        let mut wide = vec![0; (end.next_multiple_of(self.sector) - first) as usize];
        self.inner.read_at(self.from + first, &mut wide)?;
        for (n, sector) in wide.chunks_mut(self.sector as usize).enumerate() {
            // El ajuste cuenta en unidades de 512 aunque el sector sea mayor.
            let number = (first + n as u64 * self.sector) / 512;
            self.cipher.open(self.tweak.wrapping_add(number), sector);
        }
        buf.copy_from_slice(&wide[(offset - first) as usize..][..buf.len()]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_xts_vector() {
        // IEEE 1619, vector 1: claves, sector y texto a cero.
        let mut data = [
            0x91, 0x7c, 0xf6, 0x9e, 0xbd, 0x68, 0xb2, 0xec, 0x9b, 0x9f, 0xe9, 0xa3, 0xea, 0xdd,
            0xa6, 0x92, 0xcd, 0x43, 0xd2, 0xf5, 0x95, 0x98, 0xed, 0x85, 0x8c, 0x02, 0xc2, 0x65,
            0x2f, 0xbf, 0x92, 0x2e,
        ];
        Xts::new(&[0; 32]).unwrap().open(0, &mut data);
        assert_eq!(data, [0; 32]);
        assert_eq!(base64("aG9sYQ=="), b"hola");
    }
}
