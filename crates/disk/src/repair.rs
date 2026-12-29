//! Reponer el arranque de un volumen, con un diario para deshacerlo (RF-19, RS-07).

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::Path;

use blueless_core::linux::{is_block, lines};
use blueless_core::{BlockSource, ImageFile, boot, session, tr, trf};

const MAGIC: &[u8] = b"BLUEUNDO1\n";

fn fail<T>(why: &str) -> io::Result<T> {
    Err(io::Error::other(why.to_string()))
}

/// Ni el sistema, ni algo montado, ni un disco entero por su número.
fn allowed(target: &str) -> io::Result<()> {
    let path = Path::new(target);
    if cfg!(windows) {
        if let Some(drive) = target.strip_prefix(r"\\.\") {
            let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            let own = std::env::current_exe()?;
            let own = own.to_string_lossy();
            let same = |other: &str| {
                other.len() >= 2
                    && drive.len() == 2
                    && other.is_char_boundary(2)
                    && other[..2].eq_ignore_ascii_case(drive)
            };
            if drive.len() != 2 || !drive.ends_with(':') || same(&system) || same(&own) {
                return fail(tr!(
                    "ahí no: indica una unidad que no sea la de Windows ni la de Blueless",
                    "not there: give a drive that is neither Windows' nor Blueless'"
                ));
            }
            return Ok(());
        }
    } else if is_block(path) {
        if !lines("lsblk", &["-nlo", "MOUNTPOINT", target])
            .join("")
            .trim()
            .is_empty()
        {
            return fail(tr!(
                "está montado: desmóntalo antes",
                "it is mounted: unmount it first"
            ));
        }
        return Ok(());
    }
    if !fs::metadata(path)?.is_file() {
        return fail(tr!(
            "indica un volumen o su imagen",
            "give a volume or its image"
        ));
    }
    Ok(())
}

fn confirm(word: &str) -> io::Result<()> {
    print!(
        "{}",
        trf!(
            "Para confirmar escribe «{word}»: ",
            "To confirm, type «{word}»: "
        )
    );
    io::stdout().flush()?;
    let mut typed = String::new();
    io::stdin().lock().read_line(&mut typed)?;
    if typed.trim() == word {
        Ok(())
    } else {
        fail(tr!(
            "cancelado: no coincide",
            "cancelled: it does not match"
        ))
    }
}

/// Escribe al principio de `target` y lo relee.
fn write_start(target: &str, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).open(target)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    let mut back = vec![0; bytes.len()];
    ImageFile::open(Path::new(target))?.read_at(0, &mut back)?;
    if back != bytes {
        return fail(tr!(
            "lo escrito no se lee igual: usa «deshacer»",
            "what was written reads differently: use «deshacer»"
        ));
    }
    Ok(())
}

pub fn repair(target: &str, journal: &str) -> io::Result<()> {
    allowed(target)?;
    if session::unsafe_destination(Path::new(target), Path::new(journal)) {
        return fail(tr!(
            "el diario tiene que ir en otro disco",
            "the journal must be on another disk"
        ));
    }
    let _hold = session::hold(Path::new(target));
    let mut src = ImageFile::open(Path::new(target))?;
    let Some(plan) = boot::plan(&mut src)? else {
        println!(
            "{}",
            tr!(
                "El arranque está bien: no se toca nada.",
                "The boot sector is fine: nothing is changed."
            )
        );
        return Ok(());
    };
    let mut before = vec![0; plan.bytes.len()];
    src.read_at(0, &mut before)?;
    drop(src);
    println!(
        "{}",
        trf!(
            "Se repondrá el arranque {} desde la copia en el byte {} ({} bytes).",
            "The {} boot sector will be restored from the copy at byte {} ({} bytes).",
            plan.fs,
            plan.from,
            plan.bytes.len()
        )
    );
    confirm(tr!("REPARAR", "REPAIR"))?;
    // El diario queda en disco antes de tocar nada.
    let mut log = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(journal)?;
    log.write_all(MAGIC)?;
    log.write_all(&before)?;
    log.sync_all()?;
    write_start(target, &plan.bytes)?;
    println!(
        "{}",
        trf!(
            "Hecho. Para volver atrás: blueless-disk deshacer {target} {journal}",
            "Done. To go back: blueless-disk deshacer {target} {journal}"
        )
    );
    Ok(())
}

pub fn undo(target: &str, journal: &str) -> io::Result<()> {
    allowed(target)?;
    let mut saved = Vec::new();
    File::open(journal)?.take(1 << 20).read_to_end(&mut saved)?;
    let Some(before) = saved
        .strip_prefix(MAGIC)
        .filter(|b| !b.is_empty() && b.len() % 512 == 0)
    else {
        return fail(tr!(
            "eso no es un diario de Blueless",
            "that is not a Blueless journal"
        ));
    };
    confirm(tr!("DESHACER", "UNDO"))?;
    write_start(target, before)?;
    println!("{}", tr!("Deshecho.", "Undone."));
    Ok(())
}
