//! Lo que en Windows se pregunta a PowerShell, preguntado a las herramientas de
//! Linux (`lsblk`, `findmnt`, `df`). Compila en todas partes; solo se usa en Linux.

use std::path::Path;
use std::process::Command;

/// Líneas no vacías de una orden de solo lectura; nada si falla.
pub fn lines(program: &str, args: &[&str]) -> Vec<String> {
    match Command::new(program).args(args).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

pub fn is_block(path: &Path) -> bool {
    #[cfg(unix)]
    {
        std::fs::metadata(path)
            .is_ok_and(|m| std::os::unix::fs::FileTypeExt::is_block_device(&m.file_type()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// El dispositivo y todo lo que hay por debajo de él (partición, cifrado, RAID,
/// disco), como (ruta real, tipo).
pub fn chain(device: &str) -> Vec<(String, String)> {
    lines("lsblk", &["-nslpo", "NAME,TYPE", device])
        .iter()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .map(|(name, kind)| {
            let real = std::fs::canonicalize(name)
                .map_or_else(|_| name.into(), |p| p.to_string_lossy().into_owned());
            (real, kind.trim().into())
        })
        .collect()
}

/// (sistema de archivos, dispositivo) donde está o estaría `path`.
pub fn mount_of(path: &Path) -> Option<(String, String)> {
    let full = std::path::absolute(path).ok()?;
    let real = full.ancestors().find_map(|a| a.canonicalize().ok())?;
    let out = Command::new("findmnt")
        .args(["-rno", "FSTYPE,MAJ:MIN,SOURCE", "-T"])
        .arg(real)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut fields = text.lines().last()?.splitn(3, ' ');
    let (fs, number, source) = (fields.next()?, fields.next()?, fields.next()?);
    // El número de dispositivo vale más que el nombre: hay sistemas que llaman
    // `/dev/root` al disco raíz. btrfs no tiene número propio (0:x) y añade el
    // subvolumen al nombre: /dev/sda2[/home].
    let by_number = format!("/dev/block/{number}");
    let device = match Path::new(&by_number).canonicalize() {
        Ok(real) if !number.starts_with("0:") => real.to_string_lossy().into_owned(),
        _ => source.split('[').next().unwrap_or(source).into(),
    };
    Some((fs.into(), device))
}

/// Sistemas de archivos que no viven en un disco de este equipo.
fn off_disk(fs: &str) -> bool {
    [
        "tmpfs",
        "ramfs",
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "fuse.sshfs",
    ]
    .contains(&fs)
}

/// RS-02 en Linux. Ante la duda, es inseguro.
// shortcut: en btrfs de varios discos `findmnt` solo nombra uno.
pub fn unsafe_destination(source: &Path, dest: &Path) -> bool {
    if !is_block(source) {
        return false; // una imagen: nunca se sobrescribe un archivo existente
    }
    let (Ok(source), Some((fs, device))) = (source.canonicalize(), mount_of(dest)) else {
        return true;
    };
    if off_disk(&fs) {
        return false;
    }
    let below = chain(&device);
    below.is_empty() || below.iter().any(|(name, _)| Path::new(name) == source)
}

pub fn free_space(dir: &Path) -> Option<u64> {
    let full = std::path::absolute(dir).ok()?;
    let real = full.ancestors().find(|a| a.exists())?;
    let out = Command::new("df")
        .args(["-B1", "--output=avail"])
        .arg(real)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .last()?
        .trim()
        .parse()
        .ok()
}

/// Minutos al este de UTC.
pub fn utc_offset() -> i64 {
    lines("date", &["+%z"])
        .first()
        .and_then(|z| parse_offset(z))
        .unwrap_or(0)
}

/// `+0530` → 330.
fn parse_offset(zone: &str) -> Option<i64> {
    let number: i64 = zone.parse().ok()?;
    Some(number / 100 * 60 + number % 100)
}

/// Unidades y discos como (ruta que se abre, descripción).
pub fn sources() -> Vec<(String, String)> {
    let out = Command::new("lsblk")
        .args(["-J", "-l", "-b", "-o", "PATH,TYPE,SIZE,FSTYPE,LABEL,MODEL"])
        .output();
    match out {
        Ok(o) if o.status.success() => parse_sources(&o.stdout),
        _ => Vec::new(),
    }
}

/// Primero las unidades y después los discos enteros, como en Windows.
fn parse_sources(json: &[u8]) -> Vec<(String, String)> {
    let root: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
    let (mut volumes, mut disks) = (Vec::new(), Vec::new());
    for d in root["blockdevices"].as_array().into_iter().flatten() {
        let text = |key: &str| d[key].as_str().unwrap_or("").trim();
        let path = text("path");
        // Versiones viejas de lsblk dan los números como texto.
        let size = d["size"]
            .as_u64()
            .or_else(|| text("size").parse().ok())
            .unwrap_or(0);
        let fs = text("fstype");
        // Fuera lo que no guarda archivos de nadie: memoria y paquetes snap.
        let noise = path.starts_with("/dev/ram") || path.starts_with("/dev/zram");
        if path.is_empty() || size == 0 || noise || fs == "squashfs" {
            continue;
        }
        let gb = (size as f64 / f64::from(1 << 30) * 10.0).round() / 10.0;
        if text("type") == "disk" {
            let label = format!("Disco {path}: {} ({gb} GB)", text("model"));
            disks.push((path.to_string(), self::label(&label)));
        } else {
            let fs = if fs.is_empty() { "sin formato" } else { fs };
            let label = format!("Unidad {path}: {} ({fs}, {gb} GB)", text("label"));
            volumes.push((path.to_string(), self::label(&label)));
        }
    }
    volumes.append(&mut disks);
    volumes.dedup();
    volumes
}

/// Las listas se arman en español; aquí se traduce la primera palabra.
pub fn label(text: &str) -> String {
    if !crate::lang::english() {
        return text.into();
    }
    let drive = text
        .strip_prefix("Unidad ")
        .map(|rest| format!("Drive {rest}"));
    let disk = || {
        text.strip_prefix("Disco ")
            .map(|rest| format!("Disk {rest}"))
    };
    drive.or_else(disk).unwrap_or_else(|| text.into())
}

/// Lo creado con `sudo` o `pkexec` se devuelve a quien lo pidió.
pub fn give_back(path: &Path) {
    #[cfg(unix)]
    if let Some(uid) = caller() {
        let _ = std::os::unix::fs::lchown(path, Some(uid), None);
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Quién pidió los permisos, si se está ejecutando con permisos prestados.
pub fn caller() -> Option<u32> {
    if cfg!(windows) {
        return None;
    }
    ["SUDO_UID", "PKEXEC_UID"]
        .iter()
        .find_map(|v| std::env::var(v).ok()?.parse().ok())
        .filter(|&uid| uid != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_tools_say() {
        assert_eq!(parse_offset("+0530"), Some(330));
        assert_eq!(parse_offset("-0300"), Some(-180));
        let json = br#"{"blockdevices":[
            {"path":"/dev/sda","type":"disk","size":2147483648,"fstype":null,"label":null,"model":"Disco X "},
            {"path":"/dev/sda1","type":"part","size":"1073741824","fstype":"ext4","label":"datos","model":null},
            {"path":"/dev/loop0","type":"loop","size":4096,"fstype":"squashfs","label":null,"model":null},
            {"path":"/dev/sr0","type":"rom","size":0,"fstype":null,"label":null,"model":null}]}"#;
        assert_eq!(
            parse_sources(json),
            [
                (
                    "/dev/sda1".into(),
                    "Unidad /dev/sda1: datos (ext4, 1 GB)".into()
                ),
                ("/dev/sda".into(), "Disco /dev/sda: Disco X (2 GB)".into()),
            ]
        );
    }
}
