//! Un disco hostil: particiones, sistemas de archivos, búsqueda por contenido y mapa.
#![no_main]

use blueless_core::session::{self, Options};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let path = std::env::temp_dir().join(format!("blueless-fuzz-{}", std::process::id()));
    std::fs::write(&path, data).unwrap();
    let options = Options {
        dest: None,
        deep: true,
        only: &[],
    };
    let _ = session::recover(&path, options, &mut |_| {});
    let _ = blueless_core::image::unread(&String::from_utf8_lossy(data));
});
