//! En Windows, el icono va dentro del ejecutable: de ahí lo sacan el
//! Explorador y los accesos directos.

fn main() {
    let icon = "../../assets/logo/blueless.ico";
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon(icon)
            .compile()
            .expect("no se pudo meter el icono en el ejecutable");
    }
}
