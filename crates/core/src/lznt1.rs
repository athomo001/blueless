//! Descompresión LZNT1 (MS-XCA §2.5), la compresión de archivos de NTFS.

/// Descomprime una unidad de compresión sin pasar de `max`. `None` si está dañada.
pub(crate) fn decompress(mut data: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let [a, b, rest @ ..] = data {
        let head = u16::from_le_bytes([*a, *b]);
        if head == 0 {
            break;
        }
        let len = usize::from(head & 0x0FFF) + 1;
        let chunk = rest.get(..len)?;
        data = &rest[len..];
        let start = out.len();
        if head & 0x8000 == 0 {
            out.extend_from_slice(chunk);
        } else {
            let mut i = 0;
            while i < chunk.len() {
                let flags = chunk[i];
                i += 1;
                for bit in 0..8 {
                    if i >= chunk.len() {
                        break;
                    }
                    if flags & (1 << bit) == 0 {
                        out.push(chunk[i]);
                        i += 1;
                        continue;
                    }
                    let word = u16::from_le_bytes([chunk[i], *chunk.get(i + 1)?]);
                    i += 2;
                    // El reparto entre distancia y largo depende de cuánto se lleva.
                    let (mut mask, mut shift) = (0x0FFFu16, 12);
                    let mut seen = (out.len() - start).checked_sub(1)?;
                    while seen >= 0x10 {
                        (mask, shift, seen) = (mask >> 1, shift - 1, seen >> 1);
                    }
                    let back = usize::from(word >> shift) + 1;
                    let count = usize::from(word & mask) + 3;
                    if back > out.len() - start || out.len() - start + count > 4096 {
                        return None;
                    }
                    for _ in 0..count {
                        out.push(out[out.len() - back]);
                    }
                }
            }
        }
        if out.len() > max {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_back_references() {
        let packed = [0x05, 0xB0, 0x08, b'a', b'b', b'c', 0x03, 0x20, 0, 0];
        assert_eq!(decompress(&packed, 4096).unwrap(), b"abcabcabc");
        assert_eq!(decompress(&packed, 4), None);
        // Referencia a algo que no existe, y basura.
        assert_eq!(decompress(&[0x02, 0xB0, 0x01, 0, 0], 4096), None);
        for fill in [0x00, 0x55, 0xFF] {
            let _ = decompress(&[fill; 9000], 65536);
        }
    }
}
