//! Borrado de discos (SPEC §5c). Programa aparte: el recuperador no contiene
//! código que borre (BO-01). Borra con las herramientas de cada sistema.

mod clone;
mod linux;
mod repair;

use blueless_core::{tr, trf};
use std::io::{self, BufRead, Write};
use std::process::{Command, ExitCode, Stdio};

use blueless_core::{BlockSource, ImageFile};

const USAGE: &str = r"Uso (como administrador):
  blueless-disk rapido E:    formato rápido: LO BORRADO SE PUEDE RECUPERAR
  blueless-disk seguro E:    escribe ceros en todo el volumen y lo formatea
  blueless-disk ceros  2     escribe ceros en todo el disco número 2, tablas incluidas
  blueless-disk clonar \\.\PhysicalDrive1 2   copia un disco encima del disco número 2
  blueless-disk arranque \\.\E: D:\diario   repone el arranque dañado desde su copia
  blueless-disk deshacer \\.\E: D:\diario   lo deja como estaba
En SSD, pendrives y tarjetas, sobrescribir no garantiza el borrado: el controlador
guarda bloques que el sistema no alcanza.";

const USAGE_LINUX: &str = "Uso (con sudo; mira los nombres con lsblk):
  blueless-disk rapido /dev/sdb1    formato rápido: LO BORRADO SE PUEDE RECUPERAR
  blueless-disk seguro /dev/sdb1    escribe ceros en toda la partición y la formatea
  blueless-disk ceros  /dev/sdb     escribe ceros en todo el disco, tablas incluidas
  blueless-disk clonar /dev/sdb /dev/sdc   copia un disco encima de otro
  blueless-disk arranque /dev/sdb1 diario  repone desde su copia el arranque o la GPT
  blueless-disk deshacer /dev/sdb1 diario  lo deja como estaba
En SSD, pendrives y tarjetas, sobrescribir no garantiza el borrado: el controlador
guarda bloques que el sistema no alcanza.";

const USAGE_EN: &str = r"Usage (as administrator):
  blueless-disk rapido E:    quick format: DELETED DATA CAN BE RECOVERED
  blueless-disk seguro E:    writes zeros over the whole volume and formats it
  blueless-disk ceros  2     writes zeros over the whole disk number 2, tables included
  blueless-disk clonar \\.\PhysicalDrive1 2   copies a disk over disk number 2
  blueless-disk arranque \\.\E: D:\journal  restores a damaged boot sector from its copy
  blueless-disk deshacer \\.\E: D:\journal  puts it back as it was
On SSDs, flash drives and cards, overwriting does not guarantee erasure: the
controller keeps blocks the system cannot reach.";

const USAGE_LINUX_EN: &str = "Usage (with sudo; see the names with lsblk):
  blueless-disk rapido /dev/sdb1    quick format: DELETED DATA CAN BE RECOVERED
  blueless-disk seguro /dev/sdb1    writes zeros over the whole partition and formats it
  blueless-disk ceros  /dev/sdb     writes zeros over the whole disk, tables included
  blueless-disk clonar /dev/sdb /dev/sdc   copies a disk over another
  blueless-disk arranque /dev/sdb1 journal  restores a boot sector or GPT from its copy
  blueless-disk deshacer /dev/sdb1 journal  puts it back as it was
On SSDs, flash drives and cards, overwriting does not guarantee erasure: the
controller keeps blocks the system cannot reach.";

#[derive(Debug, Clone, Default)]
struct Disk {
    /// El número en Windows; la ruta en Linux.
    name: String,
    serial: String,
    model: String,
    size: u64,
    system: bool,
}

/// BO-02: ni el disco de Windows ni el que ejecuta Blueless.
fn refusal(disk: &Disk, running_from: Option<&[String]>) -> Option<&'static str> {
    if disk.system {
        return Some(tr!(
            "es el disco del sistema operativo",
            "it is the operating system disk"
        ));
    }
    match running_from {
        None => Some(tr!(
            "no se puede saber desde qué disco se ejecuta Blueless",
            "it cannot be told which disk Blueless runs from"
        )),
        Some(used) if used.contains(&disk.name) => Some(tr!(
            "Blueless se está ejecutando desde ese disco",
            "Blueless is running from that disk"
        )),
        Some(_) => None,
    }
}

/// Lo que hay que teclear para confirmar (BO-03).
fn phrase(disk: &Disk) -> String {
    match disk.serial.trim() {
        "" => format!("{} {}", tr!("DISCO", "DISK"), disk.name),
        serial => serial.into(),
    }
}

fn powershell(script: &str) -> io::Result<Vec<String>> {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("$ErrorActionPreference='Stop'; {script}"))
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .collect())
}

fn disk_of(letter: char) -> io::Result<u32> {
    powershell(&format!("(Get-Partition -DriveLetter {letter}).DiskNumber"))?
        .first()
        .and_then(|l| l.parse().ok())
        .ok_or_else(|| {
            io::Error::other(tr!(
                "no se sabe en qué disco está esa unidad",
                "it is not known which disk that drive is on"
            ))
        })
}

fn disk(number: u32) -> io::Result<Disk> {
    // Entre comillas: un disco sin serie debe dar una línea vacía, no una de menos.
    let script = format!(
        "$d = Get-Disk -Number {number}; \"$($d.SerialNumber)\"; \"$($d.FriendlyName)\"; $d.Size; $d.IsBoot -or $d.IsSystem"
    );
    match &powershell(&script)?[..] {
        [serial, model, size, system] => Ok(Disk {
            name: number.to_string(),
            serial: serial.clone(),
            model: model.clone(),
            size: size.parse().unwrap_or(0),
            // Ante cualquier respuesta que no sea un "no" claro, es del sistema.
            system: system != "False",
        }),
        _ => Err(io::Error::other(tr!(
            "no se pudo leer la información del disco",
            "the disk information could not be read"
        ))),
    }
}

fn confirm(disk: &Disk, what: &str) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let running_from = exe
        .to_string_lossy()
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)
        .and_then(|letter| disk_of(letter).ok())
        .map(|n| [n.to_string()]);
    if let Some(why) = refusal(disk, running_from.as_ref().map(<[String; 1]>::as_slice)) {
        return Err(io::Error::other(trf!(
            "prohibido: {why}",
            "forbidden: {why}"
        )));
    }
    let script = format!(
        "Get-Partition -DiskNumber {} | Get-Volume | ForEach-Object {{ \"  $($_.DriveLetter): $($_.FileSystemLabel) $($_.FileSystemType), usados $([math]::Round(($_.Size - $_.SizeRemaining)/1GB,1)) GB\" }}",
        disk.name
    );
    ask(disk, &powershell(&script).unwrap_or_default(), what)
}

/// BO-04: no se borra un disco con una búsqueda abierta.
fn claim(name: &str) -> io::Result<()> {
    let lock = blueless_core::session::disk_lock(name)?;
    lock.try_lock().map_err(|_| {
        io::Error::other(tr!(
            "prohibido: hay una búsqueda abierta sobre ese disco; ciérrala antes",
            "forbidden: there is an open search on that disk; close it first"
        ))
    })?;
    // Hasta que acabe el programa: que no empiece otra mientras se borra.
    std::mem::forget(lock);
    Ok(())
}

/// Enseña el disco y lo que tiene, y exige teclear su serie.
fn ask(disk: &Disk, contents: &[String], what: &str) -> io::Result<()> {
    let gigabytes = disk.size as f64 / 1e9;
    println!(
        "{}",
        trf!(
            "Disco {}: {} ({:.1} GB), serie {}",
            "Disk {}: {} ({:.1} GB), serial {}",
            disk.name,
            disk.model,
            gigabytes,
            disk.serial
        )
    );
    for line in contents {
        println!("  {line}");
    }
    println!("{what}");
    let expected = phrase(disk);
    print!(
        "{}",
        trf!(
            "Para confirmar escribe exactamente «{expected}»: ",
            "To confirm, type exactly «{expected}»: "
        )
    );
    io::stdout().flush()?;
    let mut typed = String::new();
    io::stdin().lock().read_line(&mut typed)?;
    if typed.trim() == phrase(disk) {
        claim(&disk.name)
    } else {
        Err(io::Error::other(tr!(
            "cancelado: no coincide",
            "cancelled: it does not match"
        )))
    }
}

fn run_tool(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(trf!(
            "la herramienta falló: {status}",
            "the tool failed: {status}"
        )))
    }
}

fn format_volume(target: &str, secure: bool) -> io::Result<()> {
    let mut chars = target.chars();
    let (Some(letter), Some(':'), None) = (chars.next(), chars.next(), chars.next()) else {
        return Err(io::Error::other(tr!(
            "indica una unidad, como E:",
            "give a drive, like E:"
        )));
    };
    if !letter.is_ascii_alphabetic() {
        return Err(io::Error::other(tr!(
            "indica una unidad, como E:",
            "give a drive, like E:"
        )));
    }
    let current = powershell(&format!(
        "(Get-Volume -DriveLetter {letter}).FileSystemType"
    ))?;
    let fs = match current.first().map(String::as_str) {
        Some("exFAT") => "exFAT",
        Some("FAT32" | "FAT") => "FAT32",
        _ => "NTFS",
    };
    confirm(
        &disk(disk_of(letter)?)?,
        &if secure {
            trf!(
                "Se escribirán ceros en TODA la unidad {target} y quedará vacía.",
                "Zeros will be written over the WHOLE drive {target} and it will be left empty."
            )
        } else {
            trf!(
                "Formato rápido de {target}. Los datos anteriores SE PUEDEN RECUPERAR.",
                "Quick format of {target}. The previous data CAN BE RECOVERED."
            )
        },
    )?;
    let mut command = Command::new("format.com");
    command.arg(target).arg(format!("/FS:{fs}"));
    command.arg(if secure { "/P:1" } else { "/Q" });
    // Ya se confirmó arriba: que `format` no vuelva a preguntar (etiqueta, desmontar).
    command.args(["/V:BLUELESS", "/X", "/Y"]);
    run_tool(&mut command).map_err(|e| {
        if !secure {
            return e;
        }
        // Windows no hace el formato completo en discos de aprovisionamiento delgado.
        io::Error::other(trf!(
            "{e}. Si Windows dice que el volumen tiene aprovisionamiento delgado, usa «ceros» sobre el disco entero.",
            "{e}. If Windows says the volume is thinly provisioned, use «ceros» on the whole disk."
        ))
    })
}

/// BO-05: se relee todo y se informa de lo que no quedó a cero.
fn verify_zeros(src: &mut dyn BlockSource) -> (u64, u64) {
    let mut buf = vec![0; 1 << 20];
    let (mut dirty, mut unreadable, mut at) = (0, 0, 0);
    while at < src.len() {
        let n = (src.len() - at).min(buf.len() as u64) as usize;
        if src.read_at(at, &mut buf[..n]).is_ok() {
            dirty += buf[..n].iter().filter(|&&b| b != 0).count() as u64;
        } else {
            unreadable += n as u64;
        }
        at += n as u64;
    }
    (dirty, unreadable)
}

fn zero(number: u32) -> io::Result<()> {
    confirm(
        &disk(number)?,
        tr!(
            "Se escribirán ceros en TODO el disco, incluidas las particiones. No hay vuelta atrás.",
            "Zeros will be written over the WHOLE disk, partitions included. There is no going back."
        ),
    )?;
    let mut child = Command::new("diskpart").stdin(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "select disk {number}\nclean all\nexit")?;
    }
    if !child.wait()?.success() {
        return Err(io::Error::other(tr!("diskpart falló", "diskpart failed")));
    }
    verify(&format!(r"\\.\PhysicalDrive{number}"))
}

fn verify(path: &str) -> io::Result<()> {
    println!(
        "{}",
        tr!("Verificando por lectura…", "Verifying by reading back…")
    );
    let (dirty, unreadable) = verify_zeros(&mut ImageFile::open(path.as_ref())?);
    if dirty == 0 && unreadable == 0 {
        println!(
            "{}",
            tr!(
                "Verificado: se leen ceros de principio a fin.",
                "Verified: it reads as zeros from start to end."
            )
        );
        Ok(())
    } else {
        Err(io::Error::other(trf!(
            "NO borrado del todo: {dirty} bytes distintos de cero y {unreadable} ilegibles",
            "NOT fully erased: {dirty} non-zero bytes and {unreadable} unreadable"
        )))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let windows = cfg!(windows);
    blueless_core::lang::detect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["clonar", source, target] => clone::clone(source, target),
        ["arranque", target, journal] => repair::repair(target, journal),
        ["deshacer", target, journal] => repair::undo(target, journal),
        ["rapido", target] if windows => format_volume(target, false),
        ["seguro", target] if windows => format_volume(target, true),
        ["ceros", number] if windows && number.parse::<u32>().is_ok() => {
            zero(number.parse().expect("comprobado"))
        }
        ["rapido", target] if !windows => linux::format_volume(target, false),
        ["seguro", target] if !windows => linux::format_volume(target, true),
        ["ceros", target] if !windows => linux::zero(target),
        _ => {
            let (es, en) = if windows {
                (USAGE, USAGE_EN)
            } else {
                (USAGE_LINUX, USAGE_LINUX_EN)
            };
            eprintln!("{}", tr!(es, en));
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_the_windows_disk_or_our_own() {
        let disk = Disk {
            name: "2".into(),
            serial: " ABC ".into(),
            ..Disk::default()
        };
        let other = ["0".to_string()];
        let same = ["2".to_string()];
        assert_eq!(refusal(&disk, Some(&other)), None);
        assert!(refusal(&disk, Some(&same)).is_some());
        assert!(refusal(&disk, None).is_some());
        let system = Disk {
            system: true,
            ..disk.clone()
        };
        assert!(refusal(&system, Some(&other)).is_some());
        assert_eq!(phrase(&disk), "ABC");
        assert_eq!(phrase(&Disk::default()), "DISCO ");
    }
}
