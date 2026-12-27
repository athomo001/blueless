//! Borrado de discos (SPEC §5c). Programa aparte: el recuperador no contiene
//! código que borre (BO-01). Borra con las herramientas de Windows.

use std::io::{self, BufRead, Write};
use std::process::{Command, ExitCode, Stdio};

use blueless_core::{BlockSource, ImageFile};

const USAGE: &str = r"Uso (como administrador):
  blueless-disk rapido E:    formato rápido: LO BORRADO SE PUEDE RECUPERAR
  blueless-disk seguro E:    escribe ceros en todo el volumen y lo formatea
  blueless-disk ceros  2     escribe ceros en todo el disco número 2, tablas incluidas
En SSD, pendrives y tarjetas, sobrescribir no garantiza el borrado: el controlador
guarda bloques que el sistema no alcanza.";

#[derive(Debug, Clone, Default)]
struct Disk {
    number: u32,
    serial: String,
    model: String,
    size: u64,
    system: bool,
}

/// BO-02: ni el disco de Windows ni el que ejecuta Blueless.
fn refusal(disk: &Disk, running_from: Option<u32>) -> Option<&'static str> {
    if disk.system {
        Some("es el disco de Windows")
    } else if running_from.is_none() {
        Some("no se puede saber desde qué disco se ejecuta Blueless")
    } else if running_from == Some(disk.number) {
        Some("Blueless se está ejecutando desde ese disco")
    } else {
        None
    }
}

/// Lo que hay que teclear para confirmar (BO-03).
fn phrase(disk: &Disk) -> String {
    match disk.serial.trim() {
        "" => format!("DISCO {}", disk.number),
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
        .ok_or_else(|| io::Error::other("no se sabe en qué disco está esa unidad"))
}

fn disk(number: u32) -> io::Result<Disk> {
    let script = format!(
        "$d = Get-Disk -Number {number}; $d.SerialNumber; $d.FriendlyName; $d.Size; $d.IsBoot -or $d.IsSystem"
    );
    match &powershell(&script)?[..] {
        [serial, model, size, system] => Ok(Disk {
            number,
            serial: serial.clone(),
            model: model.clone(),
            size: size.parse().unwrap_or(0),
            // Ante cualquier respuesta que no sea un "no" claro, es del sistema.
            system: system != "False",
        }),
        _ => Err(io::Error::other("no se pudo leer la información del disco")),
    }
}

fn confirm(disk: &Disk, what: &str) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let running_from = exe
        .to_string_lossy()
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)
        .and_then(|letter| disk_of(letter).ok());
    if let Some(why) = refusal(disk, running_from) {
        return Err(io::Error::other(format!("prohibido: {why}")));
    }
    println!(
        "Disco {}: {} ({:.1} GB), serie {}",
        disk.number,
        disk.model,
        disk.size as f64 / 1e9,
        disk.serial
    );
    let script = format!(
        "Get-Partition -DiskNumber {} | Get-Volume | ForEach-Object {{ \"  $($_.DriveLetter): $($_.FileSystemLabel) $($_.FileSystemType), usados $([math]::Round(($_.Size - $_.SizeRemaining)/1GB,1)) GB\" }}",
        disk.number
    );
    for line in powershell(&script).unwrap_or_default() {
        println!("  {line}");
    }
    println!("{what}");
    print!("Para confirmar escribe exactamente «{}»: ", phrase(disk));
    io::stdout().flush()?;
    let mut typed = String::new();
    io::stdin().lock().read_line(&mut typed)?;
    if typed.trim() == phrase(disk) {
        Ok(())
    } else {
        Err(io::Error::other("cancelado: no coincide"))
    }
}

fn run_tool(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("la herramienta falló: {status}")))
    }
}

fn format_volume(target: &str, secure: bool) -> io::Result<()> {
    let mut chars = target.chars();
    let (Some(letter), Some(':'), None) = (chars.next(), chars.next(), chars.next()) else {
        return Err(io::Error::other("indica una unidad, como E:"));
    };
    if !letter.is_ascii_alphabetic() {
        return Err(io::Error::other("indica una unidad, como E:"));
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
            format!("Se escribirán ceros en TODA la unidad {target} y quedará vacía.")
        } else {
            format!("Formato rápido de {target}. Los datos anteriores SE PUEDEN RECUPERAR.")
        },
    )?;
    let mut command = Command::new("format.com");
    command.arg(target).arg(format!("/FS:{fs}"));
    command.arg(if secure { "/P:1" } else { "/Q" });
    run_tool(&mut command)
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
        "Se escribirán ceros en TODO el disco, incluidas las particiones. No hay vuelta atrás.",
    )?;
    let mut child = Command::new("diskpart").stdin(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "select disk {number}\nclean all\nexit")?;
    }
    if !child.wait()?.success() {
        return Err(io::Error::other("diskpart falló"));
    }
    println!("Verificando por lectura…");
    let path = format!(r"\\.\PhysicalDrive{number}");
    let (dirty, unreadable) = verify_zeros(&mut ImageFile::open(path.as_ref())?);
    if dirty == 0 && unreadable == 0 {
        println!("Verificado: todo el disco lee ceros.");
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "NO borrado del todo: {dirty} bytes distintos de cero y {unreadable} ilegibles"
        )))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["rapido", target] => format_volume(target, false),
        ["seguro", target] => format_volume(target, true),
        ["ceros", number] if number.parse::<u32>().is_ok() => {
            zero(number.parse().expect("comprobado"))
        }
        _ => {
            eprintln!("{USAGE}");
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
            number: 2,
            serial: " ABC ".into(),
            ..Disk::default()
        };
        assert_eq!(refusal(&disk, Some(0)), None);
        assert!(refusal(&disk, Some(2)).is_some());
        assert!(refusal(&disk, None).is_some());
        let system = Disk {
            system: true,
            ..disk.clone()
        };
        assert!(refusal(&system, Some(0)).is_some());
        assert_eq!(phrase(&disk), "ABC");
        assert_eq!(phrase(&Disk::default()), "DISCO 0");
    }
}
