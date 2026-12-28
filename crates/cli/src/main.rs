use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use blueless_core::session::{self, CopyMode, Event, Options};
use blueless_core::validate::{self, Verdict};
use blueless_core::{ImageFile, diagnose};

const USAGE: &str = r"Uso:
  blueless list                              (unidades y discos)
  blueless diagnose <origen>
  blueless image    <origen> <destino.img> [--compacta | --solo-datos]
                                             (copiar primero un disco que falla; reanudable)
  blueless hash     <archivo>                (SHA-256)
  blueless verify   <destino.img>            (¿sigue igual que al copiarla?)
  blueless scan     <origen> [--rapido]
  blueless recover  <origen> <carpeta> [--rapido]
  blueless check    <archivo>                (¿está íntegro o mezclado?)
El origen es una imagen (.img/.dd), una unidad o un disco: en Windows \\.\E: o
\\.\PhysicalDrive1 (como administrador); en Linux /dev/sdb1 o /dev/sdb (con sudo).
--rapido mira solo la tabla de archivos.";

/// Como `println!`, pero cerrar la tubería no corta una recuperación a medias.
macro_rules! say {
    ($($t:tt)*) => {{ let _ = writeln!(io::stdout(), $($t)*); }};
}

fn main() -> ExitCode {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let quick = args.iter().any(|a| a == "--rapido");
    let mode = if args.iter().any(|a| a == "--solo-datos") {
        CopyMode::UsedOnly
    } else if args.iter().any(|a| a == "--compacta") {
        CopyMode::Compact
    } else {
        CopyMode::Full
    };
    args.retain(|a| a != "--rapido" && a != "--solo-datos" && a != "--compacta");
    let path = |i: usize| Path::new(&args[i]);
    let result = match args
        .iter()
        .map(|a| a.to_str())
        .collect::<Vec<_>>()
        .as_slice()
    {
        [Some("list")] => {
            for (path, label) in session::sources() {
                say!("{path:<22} {label}");
            }
            Ok(0)
        }
        [Some("diagnose"), _] => show_layout(path(1)),
        [Some("scan"), _] => run(path(1), None, !quick),
        [Some("check"), _] => check_file(path(1)),
        [Some("hash"), _] => session::sha256(path(1)).map(|h| {
            say!("{h}");
            0
        }),
        [Some("verify"), _] => session::verify_image(path(1)).map(|h| {
            say!("Coincide. SHA-256: {h}");
            0
        }),
        [Some(command @ ("recover" | "image")), _, _] => {
            let (source, dest) = (path(1), path(2));
            if session::unsafe_destination(source, dest) {
                eprintln!("Destino inseguro: no se puede guardar en lo que se está recuperando.");
                return ExitCode::from(4);
            }
            if *command == "image" {
                make_image(source, dest, mode)
            } else {
                run(source, Some(dest), !quick)
            }
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(0) => ExitCode::SUCCESS,
        Ok(failed) => {
            eprintln!("Terminado con daños: {failed} elementos incompletos.");
            ExitCode::from(5)
        }
        Err(e) => {
            eprintln!("Error: {e}");
            if e.kind() == io::ErrorKind::PermissionDenied {
                eprintln!(
                    "Para leer una unidad hay que ejecutar como administrador (Linux: sudo)."
                );
                return ExitCode::from(3);
            }
            ExitCode::FAILURE
        }
    }
}

/// Los nombres vienen del disco: sin secuencias de control hacia la consola.
fn printable(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn check_file(path: &Path) -> io::Result<usize> {
    let verdict = validate::check(&path.to_string_lossy(), &fs::read(path)?);
    match verdict {
        Verdict::Verified => say!("comprobado: contenido íntegro"),
        Verdict::Consistent => {
            say!("la estructura es correcta (el formato no tiene sumas de control)")
        }
        Verdict::Unknown => say!("no se sabe comprobar este tipo"),
        Verdict::Broken(why) => say!("dañado: {why}"),
    }
    Ok(usize::from(matches!(verdict, Verdict::Broken(_))))
}

fn show_layout(path: &Path) -> io::Result<usize> {
    let l = diagnose(&mut ImageFile::open(path)?)?;
    say!(
        "Tabla de particiones: {} (sector de {} bytes)",
        l.table,
        l.sector_size
    );
    for (i, v) in l.volumes.iter().enumerate() {
        let cluster = v.cluster_size.map_or("?".into(), |c| c.to_string());
        say!(
            "{}. {:?}  inicio {}  tamaño {}  cluster {}",
            i + 1,
            v.fs,
            v.offset,
            v.size,
            cluster
        );
    }
    Ok(0)
}

fn run(source: &Path, dest: Option<&Path>, carve: bool) -> io::Result<usize> {
    let mut shown = false;
    let mut count = 0;
    let options = Options {
        dest,
        deep: carve,
        only: &[],
    };
    let failed = session::recover(source, options, &mut |event| {
        if shown && !matches!(event, Event::Progress { .. }) {
            eprintln!();
            shown = false;
        }
        match event {
            Event::Progress { label, done, total } => {
                eprint!("\r{label}: {}%   ", done * 100 / total.max(1));
                shown = true;
            }
            Event::Warning(text) => eprintln!("AVISO: {text}"),
            Event::File(f) => {
                count += 1;
                say!("{:<14}{:>12}  {}", f.state, f.size, printable(&f.path));
                if !f.note.is_empty() {
                    say!("              {}", printable(&f.note));
                }
            }
        }
    })?;
    if shown {
        eprintln!();
    }
    say!("{count} archivos");
    Ok(failed)
}

fn make_image(source: &Path, dest: &Path, mode: CopyMode) -> io::Result<usize> {
    if mode == CopyMode::UsedOnly {
        eprintln!("AVISO: solo datos en uso. Lo borrado o formateado NO se copia.");
    }
    let copied = session::make_image(source, dest, mode, &mut |phase, done, total| {
        eprint!("\r{phase}: {}%   ", done * 100 / total.max(1));
    })?;
    eprintln!();
    say!("Imagen creada. Ilegible: {} bytes.", copied.lost);
    say!("SHA-256: {}", copied.sha256);
    say!(
        "Huella final de la auditoría (anótala aparte): {}",
        copied.audit
    );
    Ok(usize::from(copied.lost > 0))
}
