//! Registro de auditoría (FO-05): solo se añade, y cada línea lleva la huella de la
//! anterior, así que cambiar o quitar una rompe la cadena.

use crate::trf;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

fn link(previous: &str, entry: &str) -> String {
    Sha256::digest(format!("{previous}\t{entry}"))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Fecha y hora UTC (RFC 3339) desde segundos de 1970.
fn utc(secs: u64) -> String {
    let (days, s) = (secs / 86_400, secs % 86_400);
    // Algoritmo civil de H. Hinnant: años que empiezan en marzo.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// Comprueba la cadena y devuelve la última huella (vacía si no hay líneas).
pub fn check(log: &str) -> io::Result<String> {
    let mut last = String::new();
    for (i, line) in log.lines().enumerate() {
        let ok = line
            .rsplit_once('\t')
            .filter(|(entry, hash)| link(&last, entry) == *hash);
        let Some((_, hash)) = ok else {
            let text = trf!(
                "el registro de auditoría se alteró en la línea {}",
                "the audit log was altered at line {}",
                i + 1
            );
            return Err(io::Error::other(text));
        };
        last = hash.into();
    }
    Ok(last)
}

/// Añade una línea y devuelve su huella, que conviene anotar fuera.
pub fn append(path: &Path, event: &str) -> io::Result<String> {
    let previous = match fs::read_to_string(path) {
        Ok(log) => check(&log)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let clean = event.replace(['\t', '\r', '\n'], " ");
    let entry = format!("{}\t{clean}", utc(now));
    let hash = link(&previous, &entry);
    let mut file = OpenOptions::new().append(true).create(true).open(path)?;
    writeln!(file, "{entry}\t{hash}")?;
    file.sync_data()?;
    crate::linux::give_back(path);
    Ok(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_or_missing_line_breaks_the_chain() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_827_696), "2000-02-29T12:34:56Z");
        let path = std::env::temp_dir().join(format!("blueless-audit-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        append(&path, "uno").unwrap();
        let last = append(&path, "dos\ttres").unwrap();
        let log = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(check(&log).unwrap(), last);
        assert!(check(&log.replace("uno", "UNO")).is_err());
        assert!(check(log.split_once('\n').unwrap().1).is_err());
    }
}
