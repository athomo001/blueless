//! Versiones anteriores (RF-14): las instantáneas de Windows se leen como carpetas y
//! de ellas se copia lo que ya no está, o está distinto, en la unidad.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use crate::{session, tr, trf};

/// (dispositivo, fecha) de cada instantánea de la unidad, la más nueva primero.
fn snapshots(letter: char) -> Vec<(String, String)> {
    let script = format!(
        r#"$v = (Get-CimInstance Win32_Volume -Filter "DriveLetter='{letter}:'").DeviceID; Get-CimInstance Win32_ShadowCopy | Where-Object VolumeName -eq $v | Sort-Object InstallDate -Descending | ForEach-Object {{ "$($_.DeviceObject)`t$($_.InstallDate.ToString('yyyy-MM-dd_HH-mm-ss'))" }}"#
    );
    session::powershell(&script)
        .iter()
        .filter_map(|l| l.split_once('\t'))
        .map(|(device, date)| (device.into(), date.into()))
        .collect()
}

#[derive(Default)]
struct Tally {
    copied: usize,
    failed: usize,
    /// Versiones ya guardadas desde una instantánea más nueva.
    seen: HashSet<(OsString, u64, Option<SystemTime>)>,
}

/// Copia a `dest` lo que hay en `old` y falta o difiere en `now`. No sigue enlaces
/// ni sobrescribe nada del destino.
fn copy_changed(old: &Path, now: &Path, dest: &Path, tally: &mut Tally) -> io::Result<()> {
    let mut pending = vec![std::path::PathBuf::new()];
    while let Some(folder) = pending.pop() {
        if crate::halted() {
            break;
        }
        let Ok(entries) = fs::read_dir(old.join(&folder)) else {
            tally.failed += 1;
            continue;
        };
        for entry in entries.flatten() {
            let relative = folder.join(entry.file_name());
            let Ok(kind) = entry.file_type() else {
                tally.failed += 1;
                continue;
            };
            if kind.is_dir() {
                pending.push(relative);
                continue;
            }
            let Ok(before) = entry.metadata() else {
                tally.failed += 1;
                continue;
            };
            let changed = fs::metadata(now.join(&relative)).map_or(true, |today| {
                today.len() != before.len() || today.modified().ok() != before.modified().ok()
            });
            let version = (
                relative.clone().into_os_string(),
                before.len(),
                before.modified().ok(),
            );
            if !kind.is_file() || !changed || !tally.seen.insert(version) {
                continue;
            }
            let target = dest.join(&relative);
            if target.exists() {
                continue;
            }
            let copied = target
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::copy(entry.path(), &target));
            match copied {
                Ok(_) => tally.copied += 1,
                // Sin sitio no sirve seguir intentando.
                Err(e) if e.kind() == io::ErrorKind::StorageFull => return Err(e),
                Err(_) => tally.failed += 1,
            }
        }
    }
    Ok(())
}

/// Recupera de las instantáneas de `E:` en `dest`, una carpeta por fecha.
/// Devuelve (archivos copiados, elementos que no se pudieron leer o copiar).
pub fn recover(
    drive: &str,
    dest: &Path,
    report: &mut dyn FnMut(&str),
) -> io::Result<(usize, usize)> {
    let mut chars = drive.strip_prefix(r"\\.\").unwrap_or(drive).chars();
    let (Some(letter @ ('a'..='z' | 'A'..='Z')), Some(':'), None) =
        (chars.next(), chars.next(), chars.next())
    else {
        return Err(io::Error::other(tr!(
            "indica una unidad, como E:",
            "give a drive, like E:"
        )));
    };
    if session::unsafe_destination(Path::new(&format!(r"\\.\{letter}:")), dest) {
        return Err(io::Error::other(tr!(
            "destino inseguro: está en lo que se está recuperando",
            "unsafe target: it is inside what is being recovered"
        )));
    }
    let found = snapshots(letter);
    if found.is_empty() {
        return Err(io::Error::other(tr!(
            "no hay instantáneas de esa unidad, o falta ejecutar como administrador",
            "there are no snapshots of that drive, or it must run as administrator"
        )));
    }
    let now = format!(r"{letter}:\");
    let mut tally = Tally::default();
    for (device, date) in found {
        report(&trf!("Instantánea del {date}", "Snapshot from {date}"));
        let old = format!(r"{device}\");
        copy_changed(
            Path::new(&old),
            Path::new(&now),
            &dest.join(date),
            &mut tally,
        )?;
    }
    Ok((tally.copied, tally.failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_gone_or_different_and_only_once() {
        let root = std::env::temp_dir().join(format!("blueless-shadow-{}", std::process::id()));
        let (old, now, dest) = (root.join("old"), root.join("now"), root.join("dest"));
        for folder in [old.join("a"), now.join("a")] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(old.join("a/gone.txt"), "1").unwrap();
        fs::write(old.join("a/changed.txt"), "before").unwrap();
        fs::write(now.join("a/changed.txt"), "after!!").unwrap();
        fs::write(old.join("same.txt"), "same").unwrap();
        fs::copy(old.join("same.txt"), now.join("same.txt")).unwrap();
        // Fuera de Windows `copy` no conserva la fecha.
        let when = fs::metadata(old.join("same.txt"))
            .unwrap()
            .modified()
            .unwrap();
        fs::File::options()
            .write(true)
            .open(now.join("same.txt"))
            .unwrap()
            .set_modified(when)
            .unwrap();

        let mut tally = Tally::default();
        copy_changed(&old, &now, &dest.join("1"), &mut tally).unwrap();
        copy_changed(&old, &now, &dest.join("2"), &mut tally).unwrap();
        assert_eq!((tally.copied, tally.failed), (2, 0));
        assert_eq!(fs::read(dest.join("1/a/changed.txt")).unwrap(), b"before");
        assert!(!dest.join("1/same.txt").exists() && !dest.join("2").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
