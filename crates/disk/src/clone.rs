//! Clonado de disco a disco. Está aquí porque sobrescribe el destino entero.

use blueless_core::{tr, trf};
use std::fs::OpenOptions;
use std::io::{self, Seek, Write};
use std::process::Command;

use blueless_core::{BlockSource, ImageFile, image};

use super::{confirm, disk, linux, powershell, run_tool};

/// Deja para el final el primer MiB: sin la tabla de particiones, el sistema no
/// monta el destino a medio copiar ni bloquea sus sectores.
struct Span<'a> {
    src: &'a mut dyn BlockSource,
    len: u64,
}

impl BlockSource for Span<'_> {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.src.read_at(offset, buf)
    }
}

const HEAD: u64 = 1 << 20;

fn transfer<W: Write + Seek>(src: &mut dyn BlockSource, out: &mut W) -> io::Result<u64> {
    let len = src.len();
    let mut src = Span { src, len };
    let head = HEAD.min(len);
    let mut lost = 0;
    let mut shown = u64::MAX;
    for todo in [(head, len - head), (0, head)] {
        // `zeroed = false`: el destino tiene restos y hay que escribir también los ceros.
        let bad = image::copy(&mut src, out, &[todo], false, &mut |phase, done, _| {
            let percent = done * 100 / len.max(1);
            if todo.0 > 0 && percent != shown {
                shown = percent;
                eprint!("\r{phase}: {percent}%   ");
            }
            Ok(())
        })?;
        lost += bad.iter().map(|b| b.1).sum::<u64>();
    }
    eprintln!();
    Ok(lost)
}

pub fn clone(source: &str, target: &str) -> io::Result<()> {
    let mut src = ImageFile::open(source.as_ref())?;
    let what = trf!(
        "Se copiará {source} ENCIMA de este disco. Todo lo que tiene se pierde.",
        "{source} will be copied ON TOP of this disk. Everything on it is lost."
    );
    let device = if cfg!(windows) {
        let number: u32 = target.parse().map_err(|_| {
            io::Error::other(tr!(
                "el destino es el número de un disco",
                "the target is a disk number"
            ))
        })?;
        let onto = disk(number)?;
        // Por número de disco, no por texto: una letra del destino también es él.
        let from = source_disk(source)?;
        if from == Some(number) {
            return Err(io::Error::other(tr!(
                "el origen y el destino son el mismo disco",
                "source and target are the same disk"
            )));
        }
        fits(src.len(), onto.size)?;
        confirm(&onto, &what)?;
        // Sin particiones no queda ningún volumen que bloquee la escritura.
        powershell(&format!(
            "Set-Disk -Number {number} -IsReadOnly $false; Clear-Disk -Number {number} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue; exit 0"
        ))?;
        format!(r"\\.\PhysicalDrive{number}")
    } else {
        let real = std::path::Path::new(source).canonicalize()?;
        let onto = std::path::Path::new(target).canonicalize()?;
        if real.starts_with(&onto) || real.to_string_lossy().starts_with(&*onto.to_string_lossy()) {
            return Err(io::Error::other(tr!(
                "el origen está en el disco de destino",
                "the source is on the target disk"
            )));
        }
        let onto = onto.to_string_lossy();
        let size = ImageFile::open(onto.as_ref().as_ref())?.len();
        fits(src.len(), size)?;
        linux::confirm(&onto, true, &what)?
    };
    let mut out = OpenOptions::new().write(true).open(&device)?;
    let lost = transfer(&mut src, &mut out)?;
    out.sync_all()?;
    drop(out);
    if !cfg!(windows) {
        run_tool(Command::new("blockdev").arg("--flushbufs").arg(&device))?;
    }
    println!(
        "{}",
        tr!("Verificando por lectura…", "Verifying by reading back…")
    );
    let result = compare(&mut src, &mut ImageFile::open(device.as_ref())?, lost);
    if cfg!(windows) {
        powershell("Update-HostStorageCache")?;
    }
    result
}

fn fits(source: u64, target: u64) -> io::Result<()> {
    if target < source {
        return Err(io::Error::other(tr!(
            "el destino es más pequeño que el origen",
            "the target is smaller than the source"
        )));
    }
    Ok(())
}

/// Disco del origen en Windows; `None` si es un archivo de imagen en otro sitio.
fn source_disk(source: &str) -> io::Result<Option<u32>> {
    let device = source.strip_prefix(r"\\.\");
    if let Some(n) = device.and_then(|d| d.strip_prefix("PhysicalDrive")) {
        return n
            .parse()
            .map(Some)
            .map_err(|_| io::Error::other(tr!("origen no válido", "invalid source")));
    }
    let path = device.map_or_else(|| std::path::absolute(source), |d| Ok(d.into()))?;
    let letter = path.to_string_lossy().chars().next().unwrap_or(' ');
    // Sin saber dónde está el origen no se escribe nada.
    super::disk_of(letter).map(Some)
}

/// Relee origen y destino. Lo que no se pudo leer del origen no se compara.
fn compare(src: &mut dyn BlockSource, dst: &mut dyn BlockSource, lost: u64) -> io::Result<()> {
    let (mut a, mut b) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    let (mut at, mut different) = (0, 0u64);
    while at < src.len() {
        let n = (src.len() - at).min(a.len() as u64) as usize;
        if src.read_at(at, &mut a[..n]).is_ok()
            && (dst.read_at(at, &mut b[..n]).is_err() || a[..n] != b[..n])
        {
            different += n as u64;
        }
        at += n as u64;
    }
    if different > 0 {
        return Err(io::Error::other(trf!(
            "la copia NO coincide en {different} bytes",
            "the copy does NOT match in {different} bytes"
        )));
    }
    if lost > 0 {
        return Err(io::Error::other(trf!(
            "copiado, pero {lost} bytes del origen no se pudieron leer",
            "copied, but {lost} bytes of the source could not be read"
        )));
    }
    println!("{}", tr!("Clonado y verificado.", "Cloned and verified."));
    Ok(())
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

    #[test]
    fn the_copy_overwrites_leftovers_with_zeros_too() {
        let mut src = Mem(vec![0; 3 << 20]);
        src.0[5] = 7;
        src.0[2 << 20] = 9;
        let mut out = io::Cursor::new(vec![0xFF; 4 << 20]);
        assert_eq!(transfer(&mut src, &mut out).unwrap(), 0);
        let mut out = Mem(out.into_inner());
        compare(&mut src, &mut out, 0).unwrap();
        assert!(fits(2, 1).is_err());
        out.0[2 << 20] = 0;
        assert!(compare(&mut src, &mut out, 0).is_err());
    }
}
