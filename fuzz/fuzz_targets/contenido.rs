//! Un archivo hostil: validadores, vista de texto, sesión guardada y auditoría.
#![no_main]

use blueless_core::{audit, session, validate};
use libfuzzer_sys::fuzz_target;

const TYPES: [&str; 14] = [
    "jpg", "png", "gif", "pdf", "zip", "docx", "mp4", "mp3", "wav", "ogg", "flac", "sqlite",
    "bmp", "mkv",
];

fuzz_target!(|data: &[u8]| {
    let Some((&kind, data)) = data.split_first() else {
        return;
    };
    let name = format!("a.{}", TYPES[usize::from(kind) % TYPES.len()]);
    let _ = validate::check(&name, data);
    let _ = session::text_of(&name, data);
    let _ = audit::check(&String::from_utf8_lossy(data));
    let path = std::env::temp_dir().join(format!("blueless-fuzz-{}", std::process::id()));
    std::fs::write(&path, data).unwrap();
    let _ = session::load_session(&path);
});
