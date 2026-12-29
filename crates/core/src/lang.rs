//! Español e inglés. Los textos van juntos donde se usan: `tr!("Hola", "Hello")`.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn english() -> bool {
    ENGLISH.load(Relaxed)
}

pub fn set_english(on: bool) {
    ENGLISH.store(on, Relaxed);
}

/// Para pasar el idioma a los programas que se lancen.
pub fn code() -> &'static str {
    if english() { "en" } else { "es" }
}

/// `BLUELESS_LANG` manda; si no, el idioma del sistema. Sin saberlo, español.
pub fn detect() {
    let variable = ["BLUELESS_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|v| !v.is_empty());
    let system = variable.or_else(windows_locale).unwrap_or_default();
    set_english(is_english(&system));
}

/// Cualquier idioma que no sea español se atiende en inglés.
fn is_english(locale: &str) -> bool {
    let locale = locale.to_ascii_lowercase();
    !(locale.is_empty()
        || locale.starts_with("es")
        || locale.starts_with("c.")
        || locale == "c"
        || locale == "posix")
}

fn windows_locale() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let mut command = Command::new("reg");
    command.args([
        "query",
        r"HKCU\Control Panel\International",
        "/v",
        "LocaleName",
    ]);
    // Sin ventana negra al arrancar la interfaz.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let out = command.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.split_whitespace().last().map(Into::into)
}

/// El estado de un hallazgo tal como se enseña; por dentro siempre va en español.
pub fn state_label(state: &str) -> &str {
    if english() {
        state_english(state)
    } else {
        state
    }
}

/// El nombre en inglés, que la consola acepta en `--state` con cualquier idioma.
pub fn state_english(state: &str) -> &str {
    match state {
        "comprobado" => "verified",
        "probable" => "probable",
        "sin comprobar" => "unchecked",
        "dudoso" => "doubtful",
        "parcial" => "partial",
        "dañado" => "damaged",
        "sobrescrito" => "overwritten",
        "incompleto" => "incomplete",
        "no soportado" => "unsupported",
        other => other,
    }
}

#[macro_export]
macro_rules! tr {
    ($es:expr, $en:expr $(,)?) => {
        if $crate::lang::english() { $en } else { $es }
    };
}

/// Como `format!`, con un texto por idioma.
#[macro_export]
macro_rules! trf {
    ($es:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $arg)*) } else { format!($es $(, $arg)*) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spanish_and_unknown_locales_stay_in_spanish() {
        for spanish in ["", "es", "es_CL.UTF-8", "es-ES", "C", "C.UTF-8", "POSIX"] {
            assert!(!is_english(spanish), "{spanish}");
        }
        for other in ["en", "en-US", "pt_BR.UTF-8", "de_DE"] {
            assert!(is_english(other), "{other}");
        }
    }
}
