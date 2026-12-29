//! Borrado en Linux: consulta con `lsblk`, escribe los ceros él mismo y formatea
//! con las herramientas `mkfs`.

use blueless_core::{tr, trf};
use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::Command;

use blueless_core::linux::{chain, is_block, lines, mount_of};

use super::{Disk, ask, refusal, run_tool, verify};

/// Montajes sin los que el sistema no funciona.
const SYSTEM: [&str; 7] = ["/", "/boot", "/boot/efi", "/usr", "/var", "/home", "[SWAP]"];

/// Los discos físicos que hay por debajo de un dispositivo.
fn disks_under(device: &str) -> Vec<String> {
    chain(device)
        .into_iter()
        .filter(|(_, kind)| kind == "disk" || kind == "loop")
        .map(|(name, _)| name)
        .collect()
}

/// `None` si no se puede saber: entonces no se borra nada.
fn running_from() -> Option<Vec<String>> {
    let (fs, device) = mount_of(&std::env::current_exe().ok()?)?;
    if ["tmpfs", "ramfs", "nfs", "nfs4", "cifs"].contains(&fs.as_str()) {
        return Some(Vec::new());
    }
    Some(disks_under(&device)).filter(|d| !d.is_empty())
}

fn mounts(device: &str) -> Vec<String> {
    lines("lsblk", &["-nlo", "MOUNTPOINT", device])
}

fn property(column: &str, device: &str) -> String {
    lines("lsblk", &["-dnbo", column, device]).join(" ")
}

/// Ruta real de lo que se va a borrar y, tras preguntar, permiso para hacerlo.
pub fn confirm(target: &str, whole_disk: bool, what: &str) -> io::Result<String> {
    let real = Path::new(target).canonicalize()?;
    if !is_block(&real) {
        return Err(io::Error::other(tr!(
            "indica un dispositivo, como /dev/sdb1 (míralo con lsblk)",
            "give a device, like /dev/sdb1 (check with lsblk)"
        )));
    }
    let real = real.to_string_lossy().into_owned();
    let under = disks_under(&real);
    let [name] = &under[..] else {
        return Err(io::Error::other(tr!(
            "no se sabe en qué disco está",
            "it is not known which disk it is on"
        )));
    };
    if whole_disk && *name != real {
        return Err(io::Error::other(tr!(
            "«ceros» pide un disco entero, como /dev/sdb",
            "«ceros» needs a whole disk, like /dev/sdb"
        )));
    }
    let disk = Disk {
        name: name.clone(),
        serial: property("SERIAL", name),
        model: property("MODEL", name),
        size: property("SIZE", name).parse().unwrap_or(0),
        system: mounts(name).iter().any(|m| SYSTEM.contains(&m.as_str())),
    };
    if let Some(why) = refusal(&disk, running_from().as_deref()) {
        return Err(io::Error::other(trf!(
            "prohibido: {why}",
            "forbidden: {why}"
        )));
    }
    if let Some(mounted) = mounts(&real).first() {
        return Err(io::Error::other(trf!(
            "está montado en {mounted}: desmóntalo antes (umount)",
            "it is mounted on {mounted}: unmount it first (umount)"
        )));
    }
    let listing = lines("lsblk", &["-no", "NAME,FSTYPE,LABEL,SIZE", name]);
    ask(&disk, &listing, what)?;
    Ok(real)
}

/// Escribe ceros de principio a fin. O_EXCL: el núcleo lo niega si está en uso.
fn write_zeros(device: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, 0o200);
    let mut out = options.open(device)?;
    let len = File::open(device)?.seek(SeekFrom::End(0))?;
    let zeros = vec![0; 1 << 20];
    let (mut at, mut shown) = (0, u64::MAX);
    while at < len {
        let n = (len - at).min(zeros.len() as u64) as usize;
        out.write_all(&zeros[..n])?;
        at += n as u64;
        let percent = at * 100 / len;
        if percent != shown {
            shown = percent;
            let label = tr!("Escribiendo ceros", "Writing zeros");
            eprint!("\r{label}: {percent}%   ");
        }
    }
    eprintln!();
    out.sync_all()?;
    drop(out);
    // Sin vaciar la caché, la verificación leería la memoria y no el disco.
    run_tool(Command::new("blockdev").arg("--flushbufs").arg(device))
}

/// La orden que deja un sistema de archivos como el que había.
fn mkfs(fs: &str, whole_disk: bool) -> Option<(&'static str, Vec<&'static str>)> {
    let (program, mut args) = match fs {
        "ntfs" => ("mkfs.ntfs", vec!["-Q", "-F"]),
        "exfat" => ("mkfs.exfat", vec![]),
        "vfat" => ("mkfs.vfat", vec!["-F", "32"]),
        "ext2" => ("mkfs.ext2", vec!["-F", "-q"]),
        "ext3" => ("mkfs.ext3", vec!["-F", "-q"]),
        "ext4" => ("mkfs.ext4", vec!["-F", "-q"]),
        _ => return None,
    };
    if fs == "vfat" && whole_disk {
        args.push("-I");
    }
    Some((program, args))
}

pub fn format_volume(target: &str, secure: bool) -> io::Result<()> {
    let fs = property("FSTYPE", target);
    let whole_disk = property("TYPE", target) != "part";
    let (program, args) = mkfs(&fs, whole_disk).ok_or_else(|| {
        io::Error::other(tr!(
            "no hay un sistema de archivos que rehacer: usa «ceros» con el disco",
            "there is no file system to recreate: use «ceros» on the disk"
        ))
    })?;
    let what = if secure {
        trf!(
            "Se escribirán ceros en TODO {target} y quedará vacío.",
            "Zeros will be written over ALL of {target} and it will be left empty."
        )
    } else {
        trf!(
            "Formato rápido de {target}. Los datos anteriores SE PUEDEN RECUPERAR.",
            "Quick format of {target}. The previous data CAN BE RECOVERED."
        )
    };
    let real = confirm(target, false, &what)?;
    if secure {
        write_zeros(&real)?;
        verify(&real)?;
    }
    run_tool(Command::new(program).args(args).arg(&real))
}

pub fn zero(target: &str) -> io::Result<()> {
    let real = confirm(
        target,
        true,
        tr!(
            "Se escribirán ceros en TODO el disco, incluidas las particiones. No hay vuelta atrás.",
            "Zeros will be written over the WHOLE disk, partitions included. There is no going back."
        ),
    )?;
    write_zeros(&real)?;
    verify(&real)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remakes_only_known_filesystems() {
        assert_eq!(mkfs("vfat", true).unwrap().1, ["-F", "32", "-I"]);
        assert!(mkfs("crypto_LUKS", false).is_none());
        assert!(mkfs("", false).is_none());
    }
}
