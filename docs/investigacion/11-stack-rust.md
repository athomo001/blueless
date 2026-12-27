# 11 · Stack de Rust, pruebas, build y firma

Consultado el 2026-12-26. Marcas: **[sin verificar]** = de memoria; **[propuesta]** = decisión sugerida, no probada. Nada de esto se ha compilado todavía.

## 1. Toolchain

- Estable actual: **Rust 1.101.0** (2026-12-22) ([canal estable](https://static.rust-lang.org/dist/channel-rust-stable.toml)). La máquina de desarrollo tiene 1.99.0 (`rustc -V`), suficiente.
- El mínimo lo fija `eframe`/`egui`: **1.95** ([crates.io](https://crates.io/crates/eframe)). Se propone `rust-version = "1.95"` y edición 2024.

## 2. Crates

Versión y licencia leídas de la API de crates.io; el enlace es la página de cada crate.

### Necesarias en v0.1

| Crate | Versión | Licencia | Dónde / para qué |
|---|---|---|---|
| [windows-sys](https://crates.io/crates/windows-sys) | 0.101.0 | MIT OR Apache-2.0 | core: discos, IOCTL, elevación |
| [eframe](https://crates.io/crates/eframe) / [egui](https://crates.io/crates/egui) | 0.38.1 | MIT OR Apache-2.0 | gui |
| [egui_extras](https://crates.io/crates/egui_extras) | 0.38.1 | MIT OR Apache-2.0 | gui: tabla virtualizada **[sin verificar: `TableBuilder`]** |
| [resvg](https://crates.io/crates/resvg) | 0.51.0 | Apache-2.0 OR MIT | gui: rasterizar las piezas SVG |
| [rfd](https://crates.io/crates/rfd) | 0.18.0 | MIT | gui: diálogos de abrir y carpeta |
| [rusqlite](https://crates.io/crates/rusqlite) | 0.44.0 | MIT | core: sesión |
| [clap](https://crates.io/crates/clap) | 4.6.10 | MIT OR Apache-2.0 | cli |
| [serde](https://crates.io/crates/serde) / [serde_json](https://crates.io/crates/serde_json) | 1.0.230 / 1.0.157 | MIT OR Apache-2.0 | reporte JSON |
| [sha2](https://crates.io/crates/sha2) | 0.11.3 | MIT OR Apache-2.0 | SHA-256 (SPEC §10) |
| [thiserror](https://crates.io/crates/thiserror) | 2.0.24 | MIT OR Apache-2.0 | errores de core |
| [tracing](https://crates.io/crates/tracing) / [tracing-subscriber](https://crates.io/crates/tracing-subscriber) | 0.1.45 / 0.3.24 | MIT | diagnóstico |
| [winresource](https://crates.io/crates/winresource) | 0.1.34 | MIT | build.rs: icono y manifiesto |

### Pruebas y herramientas

| Crate | Versión | Licencia | Uso |
|---|---|---|---|
| [proptest](https://crates.io/crates/proptest) | 1.12.0 | MIT OR Apache-2.0 | propiedades de parsers |
| [insta](https://crates.io/crates/insta) | 1.49.0 | Apache-2.0 | instantáneas del reporte |
| [criterion](https://crates.io/crates/criterion) | 0.8.2 | Apache-2.0 OR MIT | benchmarks; añadir cuando haya barrido |
| [fatfs](https://crates.io/crates/fatfs) | 0.3.6 (2023) | MIT | imágenes FAT sin administrador |
| [ntfs](https://crates.io/crates/ntfs) | 0.4.0 (2023) | MIT OR Apache-2.0 | oráculo NTFS |
| [exfat](https://crates.io/crates/exfat) | 0.1.0 (2023) | MIT | posible oráculo exFAT; madurez no evaluada |
| [cargo-fuzz](https://crates.io/crates/cargo-fuzz) | 0.13.2 | MIT OR Apache-2.0 | fuzzing |
| [libfuzzer-sys](https://crates.io/crates/libfuzzer-sys) | 0.4.13 | (MIT OR Apache-2.0) AND NCSA | objetivos de fuzz |
| [cargo-deny](https://crates.io/crates/cargo-deny) | 0.22.3 | MIT OR Apache-2.0 | licencias, avisos, duplicados |

`cargo-audit` (0.23.0) sobra: `cargo-deny check advisories` cubre lo mismo ([repo](https://github.com/EmbarkStudios/cargo-deny)).

### Descartadas o aplazadas

- **`anyhow`, `tracing-appender`, `uuid`, `rayon`**: no hacen falta aún; `std::thread` y `std::sync::mpsc::sync_channel` dan las colas acotadas de SPEC §6.
- **[blake3](https://crates.io/crates/blake3)** 1.8.9 (CC0-1.0 OR Apache-2.0): el SPEC exige SHA-256; un segundo hash solo si el perfilado lo pide.
- **[windows](https://crates.io/crates/windows)** 0.101.0: envoltorios más cómodos; reconsiderar en 0.2 para VSS (COM). **[propuesta]**
- **[embed-manifest](https://crates.io/crates/embed-manifest)** 1.5.1 (MIT): válido, pero `winresource` ya cubre icono y manifiesto.
- **[mbrman](https://crates.io/crates/mbrman)** 0.7.0, **[gpt](https://crates.io/crates/gpt)** 4.1.0: el SPEC pide tolerar tablas corruptas; parser propio y estas como oráculo. **[propuesta]**
- **Validadores** (fase F6): [zune-jpeg](https://crates.io/crates/zune-jpeg) 0.5.19, [png](https://crates.io/crates/png) 0.18.1, [crc32fast](https://crates.io/crates/crc32fast) 1.5.6, [memchr](https://crates.io/crates/memchr) 2.8.4, [aho-corasick](https://crates.io/crates/aho-corasick) 1.1.5 (todas permisivas). Falta comprobar que cumplan la interfaz incremental de SPEC §6.
- **i18n** (es/en): con dos idiomas, un `enum` y un `match` bastan. **[propuesta]** Si crece: [rust-i18n](https://crates.io/crates/rust-i18n) 4.2.4 o [fluent-bundle](https://crates.io/crates/fluent-bundle) 0.16.0.

### Notas de uso

- `rusqlite`: activar `bundled` para compilar SQLite dentro del `.exe` ([features](https://crates.io/crates/rusqlite/0.44.0)). Necesita compilador C (MSVC) **[sin verificar]**.
- `eframe` por defecto trae `accesskit`, `default_fonts`, `system_fonts`, `wgpu`, `wayland`, `x11`; `glow` reduce bastante el binario ([Cargo.toml 0.38.1](https://github.com/emilk/egui/blob/0.38.1/crates/eframe/Cargo.toml)). Se propone `glow`, sin Wayland/X11 hasta portar. **[propuesta: medir tamaño y probar en GPU antigua y escritorio remoto]**
- `eframe` 0.38: el método obligatorio es `App::ui(&mut self, ui: &mut Ui, frame)`; `logic()` corre también con la ventana oculta ([trait App](https://docs.rs/eframe/latest/eframe/trait.App.html)). Los ejemplos antiguos con `update()` no sirven: los obsoletos se eliminaron en 0.35 ([CHANGELOG](https://github.com/emilk/egui/blob/main/CHANGELOG.md)).
- RS-03: `#![forbid(unsafe_code)]` en los módulos `part`, `fs`, `carve`, `validate`; el FFI queda solo en `io`. **[propuesta]**

## 3. Animar el pingüino en egui

El prototipo `assets/animacion/pinguino.html` es SVG: un `<path>` por pieza y `translate`/`rotate` por articulación.

**Qué ofrece egui**

- `Shape` tiene `convex_polygon`, `ellipse`, `mesh`, curvas; `Shape::transform` usa `TSTransform` (escala y traslación), no una rotación general ([Shape](https://docs.rs/epaint/latest/epaint/enum.Shape.html)).
- `Mesh::rotate(rot: Rot2, origin: Pos2)`, `Mesh::with_texture`, `add_rect_with_uv` ([Mesh](https://docs.rs/epaint/latest/epaint/struct.Mesh.html)).
- `Image::rotate(angle, origin)` con origen normalizado; positivo = horario; no combina con esquinas redondeadas ([Image](https://docs.rs/egui/latest/egui/widgets/struct.Image.html)).

**Recomendación: textura por pieza + `Mesh`** **[propuesta, sin probar]**

1. Separar el prototipo en un SVG por pieza (torso, cabeza, aleta, pata, pico, ceja, lupa), con el pivote anotado.
2. Rasterizar con `resvg` al arrancar y al cambiar `pixels_per_point`; subir con `Context::load_texture` ([Context](https://docs.rs/egui/latest/egui/struct.Context.html)).
3. Cada cuadro, componer la jerarquía: `pivote_hijo = pivote_padre + Rot2(ángulo_padre) * offset`, `ángulo_hijo = ángulo_padre + propio`.
4. Por pieza: `Mesh::with_texture`, `add_rect_with_uv` colocando el pivote en su sitio, `rotate`, y `painter.add(Shape::mesh(..))`.

Frente a redibujar con primitivas: conserva el arte exacto y las curvas cóncavas (los rellenos de egui asumen polígonos convexos **[sin verificar]**), y el ilustrador puede entregar SVG sin tocar código. No usar el cargador SVG de `egui_extras` ([feature `svg`](https://crates.io/crates/egui_extras/0.38.1)): basta `resvg` directo.

**Ritmo y accesibilidad**

- `ctx.request_repaint_after(...)` (p. ej. 33 ms) solo mientras haya animación ([Context](https://docs.rs/egui/latest/egui/struct.Context.html)).
- Minimizada: `ViewportInfo::minimized` / `visible()` ([ViewportInfo](https://docs.rs/egui/latest/egui/struct.ViewportInfo.html)).
- "Reducir movimiento": no se encontró un ajuste en la documentación de `Context` (leída en parte). Leerlo de Windows con `SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION)` ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow)).

## 4. Manifiesto y administrador

Niveles: `asInvoker`, `highestAvailable`, `requireAdministrator` ([manifiestos](https://learn.microsoft.com/en-us/windows/win32/sbscs/application-manifests)).

**[propuesta]** `asInvoker` en GUI y CLI, y relanzar elevado (`ShellExecuteW` con verbo `runas` **[sin verificar]**) solo al elegir un disco físico o volumen. Abrir imágenes no necesita permisos, las pruebas corren sin UAC y coincide con F5 del [plan](../PLAN.md). La CLI devuelve 3 (permisos) sin autoelevarse.

El mismo manifiesto declara `longPathAware` (Windows 10 1607+; además requiere la clave de registro del sistema **[sin verificar]**), `dpiAwareness = PerMonitorV2` y `supportedOS` de Windows 10/11 ([manifiestos](https://learn.microsoft.com/en-us/windows/win32/sbscs/application-manifests)). Se incrusta desde `build.rs` con `set_manifest_file` y `set_icon("assets/logo/blueless.ico")` ([winresource](https://docs.rs/winresource/latest/winresource/struct.WindowsResource.html)). La ruta es relativa a la raíz del paquete: desde `blueless-gui` será `../assets/...`.

## 5. Binario estático

`x86_64-pc-windows-msvc` enlaza la CRT dinámicamente por defecto; `+crt-static` la enlaza dentro ([referencia](https://doc.rust-lang.org/reference/linkage.html)). En `.cargo/config.toml`:

```toml
[target.x86_64-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]
```

Verificar el resultado con `dumpbin /dependents blueless-gui.exe`: no debe aparecer `VCRUNTIME140.dll` **[sin verificar: comando y nombre]**. "Un `.exe` portable" (SPEC §6) son en realidad dos: CLI y GUI.

## 6. Imágenes de prueba

| Método | Administrador | Sistemas | Sirve para |
|---|---|---|---|
| `New-VHD` | sí **[sin verificar]** | los de Windows | requiere el [módulo Hyper-V](https://learn.microsoft.com/en-us/powershell/module/hyper-v/new-vhd) (no está en Home **[sin verificar]**) |
| **`diskpart`** | sí ([Microsoft](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/diskpart)) | NTFS, exFAT, FAT | **hito 0 y E1–E6** |
| `fatfs` sobre un archivo | no | FAT12/16/32 ([README](https://github.com/rafalh/rust-fatfs)) | pruebas unitarias |
| [hadris-fat](https://docs.rs/hadris-fat/latest/hadris_fat/) 2.5.0 | no | FAT; exFAT solo preview `unstable-exfat` | no fiarse para exFAT |
| `mkfs.ntfs` / `mkfs.exfat` en Linux **[sin verificar]** | root no necesario sobre archivo **[sin verificar]** | NTFS, exFAT | variedad extra; **no** sustituye formatos de Windows |

`diskpart` acepta VHD dinámicos ([create vdisk](https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2008-R2-and-2008/gg252579(v=ws.10)); documento archivado de Windows 7) y se guioniza con `diskpart /s` **[sin verificar]**:

```
create vdisk file="C:\pruebas\ntfs.vhd" maximum=512 type=expandable
attach vdisk
create partition primary
format fs=ntfs quick label=BLTEST
assign letter=T
```

Después: copiar archivos, anotar SHA-256 (`Get-FileHash`), borrar o formatear y `detach vdisk`.

- Usar `type=fixed` para las imágenes que lea Blueless v0.1: un VHD fijo son los datos en crudo más un pie de 512 bytes **[sin verificar]**, así que sirve como `.img`; el dinámico no (RF-17 es 0.2+).
- Seguridad: el script solo actúa sobre el VHD que acaba de crear; nunca `select disk N` por número ni `clean`. Comprobar que la letra esté libre.
- CI: los runners Windows de GitHub corren como administrador sin UAC ([GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)), así que el script puede ejecutarse allí **[sin verificar: que `attach vdisk` funcione en el runner]**.
- Para pruebas rápidas, generar las imágenes una vez y versionar solo muestras pequeñas comprimidas con su manifiesto. **[propuesta]**

## 7. Pruebas

**Fuzzing en Windows: fuentes contradictorias.** El [README de cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) dice que no funciona en Windows, solo en sistemas tipo Unix, y exige nightly. El [libro de rust-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz/windows/setup.html) documenta una instalación en Windows con Visual Studio y "C++ AddressSanitizer" (con la DLL de ASan en el PATH).

**[propuesta]** Fuzzing en Linux (CI o WSL) como vía oficial: exige que `part`, `fs`, `carve` y `validate` compilen en Linux, con el código Windows tras `cfg(windows)` en `io`. Probar la vía Windows en local si interesa. CA-05 (24 h) no cabe en un solo job alojado (límite de 6 h **[sin verificar]**): acumular corpus entre ejecuciones o correrlo en máquina propia.

`proptest` corre en Windows estable y cubre lo básico mientras tanto. `insta`: redactar rutas y fechas para que el reporte sea determinista. `criterion`: no usar umbrales en runners compartidos **[propuesta]**.

## 8. CI (GitHub Actions)

Gratis e ilimitado en repos públicos; `windows-latest` es Windows Server 2025 ([GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)) y la imagen trae Rust ([readme](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md)).

Acciones, última release: [checkout v7](https://github.com/actions/checkout/releases), [rust-cache v2](https://github.com/Swatinem/rust-cache/releases), [cargo-deny-action v2](https://github.com/EmbarkStudios/cargo-deny-action/releases), [upload-artifact v7](https://github.com/actions/upload-artifact/releases). Esqueleto **[propuesta, sin ejecutar]**:

```yaml
name: ci
on: [push, pull_request]
permissions: { contents: read }
jobs:
  windows:
    runs-on: windows-latest
    steps:
      - uses: actions/checkout@v7
      - run: rustup toolchain install stable --profile minimal -c clippy -c rustfmt
      - uses: Swatinem/rust-cache@v2
      - run: cargo fmt --all --check
      - run: cargo clippy --workspace --all-targets --locked -- -D warnings
      - run: cargo test --workspace --locked
  linux-core:   # asegura que los parsers sigan siendo fuzzeables
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - run: cargo test -p blueless-core --locked
  deny:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: EmbarkStudios/cargo-deny-action@v2
```

`deny.toml`: permitir MIT, Apache-2.0, BSD, Zlib, Unicode-3.0, y revisar lo que rechace la primera ejecución **[sin verificar: lista completa]**. `epaint_default_fonts` es `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` ([crates.io](https://crates.io/crates/epaint_default_fonts)): hay que añadir OFL-1.1 y Ubuntu-font-1.0 e incluir sus avisos en la distribución.

## 9. Firma

- Ni siquiera un certificado EV evita ya el primer aviso de SmartScreen; la reputación se acumula con descargas ([Microsoft](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)). Smart App Control puede bloquear ejecutables sin firma y sin reputación (misma fuente).
- **Azure Artifact Signing**: desde 9,99 USD/mes (misma fuente). Organizaciones de EE. UU., Canadá, UE, Reino Unido y otros; **particulares solo en EE. UU. y Canadá** ([quickstart](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart)).
- **SignPath Foundation**: gratis; exige licencia OSI sin doble licencia comercial y proyecto **ya publicado**, y excluye herramientas de seguridad que busquen o exploten vulnerabilidades ([términos, marcados como borrador](https://signpath.org/terms)). El editor que figura es SignPath Foundation. Un recuperador de datos no parece entrar en la exclusión, pero presentarlo como "forense" podría generar dudas: preguntar antes **[propuesta]**.
- **Microsoft Store**: sin aviso de SmartScreen ([Microsoft](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)); encaje de una app que pide elevación sin evaluar.
- **[propuesta]** Primeras versiones sin firma, con SHA-256 publicado; solicitar SignPath tras la primera publicación.

## 10. `Cargo.toml` de workspace propuesto

```toml
[workspace]
resolver = "3"
members = ["blueless-core", "blueless-cli", "blueless-gui"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.95"
license = "MIT OR Apache-2.0"

[workspace.dependencies]
blueless-core = { path = "blueless-core" }

# núcleo
rusqlite = { version = "0.44", default-features = false, features = ["bundled", "cache"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
sha2 = "0.11"
thiserror = "2"
tracing = "0.1"
tracing-subscriber = "0.3"
windows-sys = { version = "0.101", features = [
    "Win32_Foundation",
    "Win32_Security",
    "Win32_Storage_FileSystem",
    "Win32_System_IO",
    "Win32_System_Ioctl",
    "Win32_UI_Shell",
    "Win32_UI_WindowsAndMessaging",
] }

# cli
clap = { version = "4.6", features = ["derive"] }

# gui
eframe = { version = "0.38", default-features = false, features = [
    "accesskit", "clipboard", "default_fonts", "system_fonts", "glow",
] }
egui_extras = "0.38"
resvg = { version = "0.51", default-features = false }
rfd = "0.18"

# build
winresource = "0.1"

# pruebas
fatfs = "0.3"
insta = { version = "1", features = ["json"] }
ntfs = "0.4"
proptest = "1"

[workspace.lints.clippy]
undocumented_unsafe_blocks = "deny"

[profile.release]
lto = true
codegen-units = 1
strip = true
overflow-checks = true   # datos hostiles: preferir panic a desbordamiento silencioso
```

En `windows-sys`, las features de cada función concreta se ajustan al escribir `io`. Cada paquete declara `[lints] workspace = true`; `blueless-core` pone `windows-sys` bajo `[target.'cfg(windows)'.dependencies]`. Versionar `Cargo.lock`.

## 11. Por comprobar en F1

1. Que el workspace compile (features de `resvg`, `eframe` sin las de por defecto).
2. Tamaño y arranque `glow` frente a `wgpu`.
3. Prototipo de dos piezas rotando en `egui`.
4. Script `diskpart` en local y en el runner.
