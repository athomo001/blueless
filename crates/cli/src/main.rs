use blueless_core::{tr, trf};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use blueless_core::lang;
use blueless_core::session::{self, CopyMode, Event, Item, Options};
use blueless_core::validate::{self, Verdict};
use blueless_core::{FsKind, ImageFile, diagnose, drive, image, luks, mp4fix, refs, shadow, usn};

const USAGE: &str = r#"Uso:
  blueless list                              (unidades y discos)
  blueless diagnose <origen>
  blueless image    <origen> <destino.img> [--compacta | --solo-datos] [--caso "texto"]
                                             (copiar primero un disco que falla; reanudable)
                                             (destino .E01: comprimida)
  blueless hash     <archivo>                (SHA-256)
  blueless verify   <destino.img>            (¿sigue igual que al copiarla?)
  blueless scan     <origen> [--rapido] [--tipos jpg,pdf] [--sesion <sesion>] [--json]
  blueless recover  <origen> <carpeta> [--rapido]
  blueless show     <sesion> [texto] [--state probable,dudoso] [--json]
  blueless restore  <sesion> <carpeta> [texto] [--state ...]  (lo recupera sin volver a buscar)
  blueless versiones E: <carpeta>            (Windows: desde las instantáneas; administrador)
  blueless unidad   <sesion> [puerto]        (verlo como unidad de solo lectura, sin recuperar aún)
  blueless catalogo <origen>                 (NTFS: qué se borró y cuándo; ReFS: nombres que hubo)
  blueless reparar  <roto.mp4> <sano.mp4> <nuevo.mp4>  (vídeo cortado; el sano, de la misma cámara)
  blueless check    <archivo>                (¿está íntegro o mezclado?)
El origen es una imagen (.img/.dd/.E01/.vhd/.vhdx/.vmdk/.qcow2/.vdi), una unidad o un disco: en Windows \\.\E: o
\\.\PhysicalDrive1 (como administrador); en Linux /dev/sdb1 o /dev/sdb (con sudo).
Varios discos de un RAID o LVM de Linux: conjunto:a.img,b.img,c.img
Cifrado LUKS: luks:<origen> (pide la contraseña)
image admite --reintentos <n> y --lenta <segundos> para discos dañados.
--rapido mira solo la tabla de archivos; sin él ya se busca tras un formato."#;

/// Como `println!`, pero cerrar la tubería no corta una recuperación a medias.
const USAGE_EN: &str = r#"Usage:
  blueless list                              (drives and disks)
  blueless diagnose <source>
  blueless image    <source> <target.img> [--compacta | --solo-datos] [--caso "text"]
                                             (copy a failing disk first; resumable)
                                             (a .E01 target is compressed)
  blueless hash     <file>                   (SHA-256)
  blueless verify   <target.img>             (is it still as copied?)
  blueless scan     <source> [--rapido] [--types jpg,pdf] [--session <session>] [--json]
  blueless recover  <source> <folder> [--rapido]
  blueless show     <session> [text] [--state probable,doubtful] [--json]
  blueless restore  <session> <folder> [text] [--state ...]  (recovers without searching again)
  blueless versiones E: <folder>             (Windows: from snapshots; administrator)
  blueless unidad   <session> [port]         (browse it as a read-only drive before recovering)
  blueless catalogo <source>                 (NTFS: what was deleted and when; ReFS: names it had)
  blueless reparar  <broken.mp4> <good.mp4> <new.mp4>  (cut video; the good one, same camera)
  blueless check    <file>                   (is it intact or mixed?)
The source is an image (.img/.dd/.E01/.vhd/.vhdx/.vmdk/.qcow2/.vdi), a drive or a disk: on Windows \\.\E: or
\\.\PhysicalDrive1 (as administrator); on Linux /dev/sdb1 or /dev/sdb (with sudo).
Several disks of a Linux RAID or LVM: conjunto:a.img,b.img,c.img
LUKS encryption: luks:<source> (asks for the passphrase)
--compacta: zero areas take no space. --solo-datos: data in use only.
--caso: case details for the audit log. --rapido: file table only (without it,
formatted volumes are searched too). image takes --reintentos <n> and --lenta <seconds>."#;

macro_rules! say {
    ($($t:tt)*) => {{ let _ = writeln!(io::stdout(), $($t)*); }};
}

fn main() -> ExitCode {
    lang::detect();
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let quick = args.iter().any(|a| a == "--rapido");
    let mode = if args.iter().any(|a| a == "--solo-datos") {
        CopyMode::UsedOnly
    } else if args.iter().any(|a| a == "--compacta") {
        CopyMode::Compact
    } else {
        CopyMode::Full
    };
    let json = args.iter().any(|a| a == "--json");
    // `--formatted` y `--deep` se aceptan: es lo que ya se hace sin `--rapido`.
    args.retain(|a| {
        ![
            "--rapido",
            "--solo-datos",
            "--compacta",
            "--json",
            "--formatted",
            "--deep",
        ]
        .iter()
        .any(|flag| a == flag)
    });
    // Las opciones con valor se sacan con él antes de mirar lo demás.
    let mut option = |names: &[&str]| {
        let at = args.iter().position(|a| names.iter().any(|n| a == n))?;
        (at + 1 < args.len()).then(|| {
            let value = args.remove(at + 1);
            args.remove(at);
            value
        })
    };
    let text =
        |value: Option<OsString>| value.map_or(String::new(), |v| v.to_string_lossy().into_owned());
    let case = text(option(&["--caso"]));
    let types = text(option(&["--tipos", "--types"])).to_ascii_lowercase();
    let states = text(option(&["--state"])).to_ascii_lowercase();
    let session_file = option(&["--sesion", "--session"]);
    let number = |value: Option<OsString>, default| {
        value.map_or(Some(default), |v| v.to_str()?.parse::<u64>().ok())
    };
    let retries = number(option(&["--reintentos"]), 0);
    let slow = number(option(&["--lenta"]), 5);
    let (Some(retries), Some(slow)) = (retries, slow) else {
        eprintln!("{}", tr!(USAGE, USAGE_EN));
        return ExitCode::from(2);
    };
    image::set_rescue(retries, slow);
    let types: Vec<&str> = types.split(',').filter(|t| !t.is_empty()).collect();
    // Por la entrada estándar y no como argumento: que no quede en la lista de procesos.
    if args
        .iter()
        .any(|a| a.to_string_lossy().starts_with("luks:"))
    {
        ask_passphrase();
    }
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
        [Some("scan"), _] => {
            let mut items = Vec::new();
            run(path(1), None, !quick, &types, json, &mut items).and_then(|failed| {
                if let Some(file) = &session_file {
                    session::save_session(Path::new(file), path(1), &items)?;
                }
                Ok(failed)
            })
        }
        [Some("show"), _] => show_session(path(1), "", &states, json),
        [Some("show"), _, Some(text)] => show_session(path(1), text, &states, json),
        [Some("restore"), _, _] => restore(path(1), path(2), "", &states),
        [Some("restore"), _, _, Some(text)] => restore(path(1), path(2), text, &states),
        [Some("unidad"), _] => serve(path(1), 0, &states),
        [Some("unidad"), _, Some(port)] if port.parse::<u16>().is_ok() => {
            serve(path(1), port.parse().unwrap_or(0), &states)
        }
        [Some("versiones"), Some(drive), _] => {
            shadow::recover(drive, path(2), &mut |line| say!("{line}")).map(|(copied, failed)| {
                say!("{}", trf!("{copied} archivos", "{copied} files"));
                failed
            })
        }
        [Some("check"), _] => check_file(path(1)),
        [Some("catalogo"), _] => show_catalog(path(1)),
        [Some("reparar"), _, _, _] => mp4fix::repair(path(1), path(2), path(3)).map(|frames| {
            say!(
                "{}",
                trf!(
                    "Vídeo reconstruido: {frames} fotogramas, sin audio.",
                    "Video rebuilt: {frames} frames, no audio."
                )
            );
            0
        }),
        [Some("hash"), _] => session::sha256(path(1)).map(|h| {
            say!("{h}");
            0
        }),
        [Some("verify"), _] => session::verify_image(path(1)).map(|h| {
            say!("{}", trf!("Coincide. SHA-256: {h}", "Match. SHA-256: {h}"));
            0
        }),
        [Some(command @ ("recover" | "image")), _, _] => {
            let (source, dest) = (path(1), path(2));
            if session::unsafe_destination(source, dest) {
                eprintln!(
                    "{}",
                    tr!(
                        "Destino inseguro: no se puede guardar en lo que se está recuperando.",
                        "Unsafe target: you cannot save inside what is being recovered."
                    )
                );
                return ExitCode::from(4);
            }
            if *command == "image" {
                make_image(source, dest, mode, &case)
            } else {
                run(source, Some(dest), !quick, &types, false, &mut Vec::new())
            }
        }
        _ => {
            eprintln!("{}", tr!(USAGE, USAGE_EN));
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(0) => ExitCode::SUCCESS,
        Ok(failed) => {
            eprintln!(
                "{}",
                trf!(
                    "Terminado con daños: {failed} elementos incompletos.",
                    "Finished with damage: {failed} incomplete items."
                )
            );
            ExitCode::from(5)
        }
        Err(e) => {
            eprintln!("Error: {e}");
            if e.kind() == io::ErrorKind::PermissionDenied {
                eprintln!(
                    "{}",
                    tr!(
                        "Para leer una unidad hay que ejecutar como administrador (Linux: sudo).",
                        "Reading a drive requires running as administrator (Linux: sudo)."
                    )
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
        Verdict::Verified => say!(
            "{}",
            tr!("comprobado: contenido íntegro", "verified: intact content")
        ),
        Verdict::Consistent => {
            say!(
                "{}",
                tr!(
                    "la estructura es correcta (el formato no tiene sumas de control)",
                    "the structure is correct (the format has no checksums)"
                )
            )
        }
        Verdict::Unknown => say!(
            "{}",
            tr!(
                "no se sabe comprobar este tipo",
                "this type cannot be checked"
            )
        ),
        Verdict::Broken(why) => say!("{}", trf!("dañado: {why}", "damaged: {why}")),
    }
    Ok(usize::from(matches!(verdict, Verdict::Broken(_))))
}

/// Fecha UTC a partir de segundos desde 1970.
fn date(seconds: u64) -> String {
    let (day, rest) = (seconds / 86_400, seconds % 86_400);
    // Calendario gregoriano con el año empezando en marzo.
    let z = day + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let d = doy - (153 * mp + 2) / 5 + 1;
    format!(
        "{year:04}-{month:02}-{d:02} {:02}:{:02}",
        rest / 3600,
        rest / 60 % 60
    )
}

fn show_catalog(source: &Path) -> io::Result<usize> {
    let mut progress = |done: u64, total: u64| eprint!("\r{}%   ", done * 100 / total.max(1));
    let layout = diagnose(&mut ImageFile::open(source)?)?;
    if layout.volumes.iter().any(|v| v.fs == FsKind::Refs) {
        let found = refs::names(source, &mut progress)?;
        eprintln!();
        for entry in &found {
            let mark = if entry.folder { "/" } else { "" };
            say!("{}{mark}", printable(&entry.name));
        }
        let count = found.len();
        say!(
            "{}",
            trf!(
                "{count} nombres, de ahora y de antes; sin ruta ni fecha",
                "{count} names, current and old; without path or date"
            )
        );
        return Ok(0);
    }
    let found = usn::catalog(source, &mut progress)?;
    eprintln!();
    for gone in &found {
        say!("{}  {}", date(gone.when), printable(&gone.path));
    }
    let count = found.len();
    say!(
        "{}",
        trf!("{count} borrados anotados", "{count} recorded deletions")
    );
    Ok(0)
}

fn show_layout(path: &Path) -> io::Result<usize> {
    let l = diagnose(&mut ImageFile::open(path)?)?;
    say!(
        "{}",
        trf!(
            "Tabla de particiones: {} (sector de {} bytes)",
            "Partition table: {} ({}-byte sector)",
            l.table,
            l.sector_size
        )
    );
    for (i, v) in l.volumes.iter().enumerate() {
        let cluster = v.cluster_size.map_or("?".into(), |c| c.to_string());
        say!(
            "{}",
            trf!(
                "{}. {:?}  inicio {}  tamaño {}  cluster {}",
                "{}. {:?}  start {}  size {}  cluster {}",
                i + 1,
                v.fs,
                v.offset,
                v.size,
                cluster
            )
        );
    }
    Ok(0)
}

fn line(f: &Item) {
    let state = lang::state_label(f.state);
    say!("{state:<14}{:>12}  {}", f.size, printable(&f.path));
    if !f.note.is_empty() {
        say!("              {}", printable(&f.note));
    }
}

fn ask_passphrase() {
    eprintln!(
        "{}",
        tr!(
            "Contraseña (se verá al escribirla):",
            "Passphrase (it will show as you type):"
        )
    );
    let mut line = String::new();
    if io::stdin().read_line(&mut line).is_ok() {
        luks::set_passphrase(line.trim_end_matches(['\r', '\n']));
    }
}

/// El origen de la sesión y lo que en ella contiene `text` en su ruta y está en
/// alguno de los `states` (vacío: todos).
fn session_items(
    file: &Path,
    text: &str,
    states: &str,
) -> io::Result<(std::path::PathBuf, Vec<Item>)> {
    let (source, mut items) = session::load_session(file)?;
    let text = text.to_lowercase();
    items.retain(|i| {
        let wanted = states.is_empty()
            || states
                .split(',')
                .any(|s| s == i.state || s == lang::state_english(i.state));
        wanted && i.path.to_lowercase().contains(&text)
    });
    Ok((source, items))
}

fn show_session(file: &Path, text: &str, states: &str, json: bool) -> io::Result<usize> {
    let (_, items) = session_items(file, text, states)?;
    if json {
        say!("{}", session::to_json(&items));
        return Ok(0);
    }
    items.iter().for_each(line);
    let count = items.len();
    say!("{}", trf!("{count} archivos", "{count} files"));
    Ok(0)
}

fn restore(file: &Path, dest: &Path, text: &str, states: &str) -> io::Result<usize> {
    let (source, items) = session_items(file, text, states)?;
    if source.to_string_lossy().starts_with("luks:") {
        ask_passphrase();
    }
    session::restore(&source, &items, dest, &mut |event| match event {
        Event::File(f) => line(&f),
        Event::Warning(text) => eprintln!("{}: {text}", tr!("AVISO", "WARNING")),
        Event::Progress { .. } => {}
    })
}

fn serve(file: &Path, port: u16, states: &str) -> io::Result<usize> {
    let (source, items) = session_items(file, "", states)?;
    if source.to_string_lossy().starts_with("luks:") {
        ask_passphrase();
    }
    let mut drive = drive::Drive::new(&source, items)?;
    // Solo este equipo: los hallazgos no salen a la red.
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))?;
    let url = format!("http://{}{}", listener.local_addr()?, drive.path());
    say!("{url}");
    let how = if cfg!(windows) {
        format!("net use * {url}")
    } else {
        format!("sudo mount -t davfs {url} /mnt")
    };
    eprintln!(
        "{}",
        trf!(
            "Unidad de solo lectura. Para conectarla: {how}. Ctrl+C la cierra.",
            "Read-only drive. To connect it: {how}. Ctrl+C closes it."
        )
    );
    drive.serve(&listener, &source)?;
    Ok(0)
}

fn run(
    source: &Path,
    dest: Option<&Path>,
    carve: bool,
    only: &[&str],
    json: bool,
    items: &mut Vec<Item>,
) -> io::Result<usize> {
    let mut shown = false;
    let options = Options {
        dest,
        deep: carve,
        only,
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
            Event::Warning(text) => eprintln!("{}: {text}", tr!("AVISO", "WARNING")),
            Event::File(f) => {
                if !json {
                    line(&f);
                }
                items.push(f);
            }
        }
    })?;
    if shown {
        eprintln!();
    }
    if json {
        say!("{}", session::to_json(items));
    } else {
        let count = items.len();
        say!("{}", trf!("{count} archivos", "{count} files"));
    }
    Ok(failed)
}

fn make_image(source: &Path, dest: &Path, mode: CopyMode, case: &str) -> io::Result<usize> {
    if mode == CopyMode::UsedOnly {
        eprintln!(
            "{}",
            tr!(
                "AVISO: solo datos en uso. Lo borrado o formateado NO se copia.",
                "WARNING: data in use only. Deleted or formatted data is NOT copied."
            )
        );
    }
    let copied = session::make_image(source, dest, mode, case, &mut |phase, done, total| {
        eprint!("\r{phase}: {}%   ", done * 100 / total.max(1));
    })?;
    eprintln!();
    say!(
        "{}",
        trf!(
            "Imagen creada. Ilegible: {} bytes.",
            "Image created. Unreadable: {} bytes.",
            copied.lost
        )
    );
    say!("SHA-256: {}", copied.sha256);
    say!(
        "{}",
        trf!(
            "Huella final de la auditoría (anótala aparte): {}",
            "Final audit hash (write it down elsewhere): {}",
            copied.audit
        )
    );
    Ok(usize::from(copied.lost > 0))
}
