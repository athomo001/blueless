<p align="center">
  <img src="assets/logo/blueless-logo.png" alt="Pingüino detective con una lupa" width="180">
</p>

<h1 align="center">Blueless</h1>

<p align="center"><b>Español</b> · <a href="README.en.md">English</a></p>

<p align="center">Recuperador de archivos borrados, libre y gratuito, para Windows y Linux.<br>
Sin muro de pago: lo que encuentra, lo puedes recuperar.</p>

<p align="center">
  <a href="https://github.com/athomo001/blueless/releases/latest"><img src="https://img.shields.io/github/v/release/athomo001/blueless?label=versi%C3%B3n&color=0552ff" alt="Última versión"></a>
  <a href="https://github.com/athomo001/blueless/actions/workflows/release.yml"><img src="https://github.com/athomo001/blueless/actions/workflows/release.yml/badge.svg" alt="Estado de la publicación"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6" alt="Windows 10 y 11">
  <img src="https://img.shields.io/badge/Linux-x86__64-FCC624?logo=linux&logoColor=black" alt="Linux de 64 bits">
  <a href="#licencia"><img src="https://img.shields.io/badge/licencia-MIT%20o%20Apache--2.0-blue" alt="Licencia MIT o Apache 2.0"></a>
</p>

<p align="center">
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-2024-000000?logo=rust&logoColor=white" alt="Hecho con Rust"></a>
  <a href="https://github.com/emilk/egui"><img src="https://img.shields.io/badge/interfaz-egui-1f6feb" alt="Interfaz hecha con egui"></a>
  <a href="https://github.com/linebender/resvg"><img src="https://img.shields.io/badge/mascota-SVG%20%2B%20resvg-ffb13b?logo=svg&logoColor=white" alt="Mascota en SVG dibujada con resvg"></a>
  <a href="https://github.com/LaurenzV/hayro"><img src="https://img.shields.io/badge/PDF-hayro-b31b1b" alt="Vista de PDF con hayro"></a>
  <a href="https://jrsoftware.org/isinfo.php"><img src="https://img.shields.io/badge/instalador-Inno%20Setup-264b99" alt="Instalador con Inno Setup"></a>
</p>

<p align="center">
  <a href="https://github.com/sponsors/athomo001"><img src="https://img.shields.io/badge/%E2%99%A5%20Patrocinar-GitHub%20Sponsors-d62f86?style=for-the-badge&logo=githubsponsors&logoColor=white" alt="Patrocinar en GitHub Sponsors"></a>
</p>

> [!WARNING]
> **Versión poco probada en discos reales.** No la uses como única esperanza para datos que no puedes perder. Recupera siempre a **otro disco**.

**Plataforma:** Windows 10 y 11, y Linux de 64 bits (recién añadido: falta probarlo en equipos reales).

## Qué hace

- **Recupera de NTFS, exFAT, FAT12/16/32 y ext2/3/4**, con sus carpetas y nombres (en ext, cuando el journal todavía los guarda). En NTFS también los archivos comprimidos, y devuelve su nombre a lo que pasó por la papelera.
- **Busca por contenido** lo que ya no tiene nombre, por ejemplo tras un formateo: fotos (JPEG, PNG, GIF, BMP, HEIC, TIFF, CR2, CR3, NEF), documentos (PDF, Word, Excel y PowerPoint antiguos y nuevos, OpenDocument, EPUB), audio (MP3, WAV, M4A, OGG, Opus, WMA), vídeo (MP4, MOV, 3GP, AVI, MKV, WebM, WMV), ZIP, 7z y bases SQLite. Vídeos, 7z y SQLite pueden pasar de 64 MiB; el resto no. Si el archivo guarda dentro su título (PDF, Office, OpenDocument, MP3) o la fecha de la foto (JPEG), sale con ese nombre.
- **Rearma** Office, ZIP y PNG partidos o entremezclados con música, solo si las sumas de control lo confirman.
- **Revisa cada archivo por dentro** para que no salgan dos pegados, y deja un informe con estado y SHA-256.
- **Clona discos a imagen**, reanudable y con SHA-256: completa (forense) o solo los datos en uso.
- **Nunca escribe en el disco que se está recuperando.**

## Cómo se usa

1. **Origen:** elige la unidad, el disco o una imagen. Para leer una unidad o un disco, pulsa «Reabrir como administrador».
2. **Objetivo:** qué tipo de archivos buscas. La **búsqueda profunda** sirve para discos formateados.
3. **Resultados:** van apareciendo mientras busca. Puedes pausar o detener, recorrerlos por carpeta o por tipo y ver una vista previa.
4. **Recuperar:** marca lo que quieras y elige una carpeta en otro disco. Los archivos con nombre conservan sus fechas.

Con «Guardar sesión…» (en otro disco) puedes cerrar y recuperar otro día desde «Abrir sesión guardada…», sin volver a escanear. Una búsqueda cortada a medias no se continúa: la sesión guarda lo encontrado hasta ahí.

La búsqueda profunda muestra primero lo más rápido: la tabla de archivos, la zona de la tabla anterior, los archivos por contenido y, al final, el recorrido completo. En un disco grande son horas, porque lo lee dos veces.

Vista previa dentro del programa: imágenes, primera página de PDF y texto de documentos. Los vídeos y lo demás se abren con tu reproductor mediante una copia temporal.

### Si acabas de perder datos

- Deja de usar ese disco: cada escritura puede pisar lo borrado. No instales nada en él, tampoco programas de recuperación.
- No lo formatees ni ejecutes `chkdsk`.
- Si el disco hace ruidos o tiene sectores malos, clónalo primero a una imagen y trabaja sobre la copia.

## Instalación

En Windows, el instalador y el zip portable de cada versión están en *Releases*, con sus huellas en `SHA256.txt`. Aún no van firmados, así que Windows puede avisar al abrirlos.

En Linux hay tres paquetes, que se publican junto a los de Windows:

```
sudo apt install ./blueless_*.deb        # Debian, Ubuntu, Mint
sudo dnf install ./blueless-*.rpm        # Fedora y parecidas
chmod +x blueless-*.AppImage && ./blueless-*.AppImage            # cualquiera, sin instalar
./blueless-*.AppImage --consola list     # la consola desde el AppImage
```

Para leer un disco hacen falta permisos: en la ventana, «Reabrir como administrador»; en la consola, `sudo`. El AppImage no trae el borrado de discos; necesita FUSE (o `--appimage-extract-and-run`) y, como administrador, `zenity` para elegir archivos.

Desde el código, con [Rust](https://rustup.rs) 1.92 o posterior:

```
cargo build --release
```

En Linux hacen falta además las bibliotecas de desarrollo (en Debian y Ubuntu: `libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev`).

En `target/release` quedan la ventana (`blueless-gui`), la consola (`blueless`) y el borrado de discos (`blueless-disk`).

## Consola

```
blueless list
blueless diagnose <origen>
blueless scan     <origen> [--rapido]
blueless recover  <origen> <carpeta-en-otro-disco> [--rapido]
blueless image    <origen> <destino.img> [--solo-datos]
blueless hash     <archivo>
blueless check    <archivo>
```

`<origen>` es una imagen, una unidad como `\\.\E:` o un disco como `\\.\PhysicalDrive1` (como administrador). En Linux, `/dev/sdb1` o `/dev/sdb` (con `sudo`). `--rapido` mira solo la tabla de archivos.

**Clonado:** `image` lee lo sano, al final rescata lo dañado y deja un mapa (`<destino.img>.map`) que debe quedarse junto a la imagen. Si se corta, repite la orden y continúa. Al recuperar, en la carpeta de destino quedan un informe (`blueless-reporte.html` y `.csv`) y un registro de auditoría. Junto a la imagen quedan su SHA-256 y un registro de auditoría encadenado; `blueless verify <destino.img>` los comprueba, y con `--caso "…"` los datos del caso quedan en el registro. Con `--compacta` las zonas a ceros no ocupan sitio. Con `--solo-datos` ocupa menos, pero **no copia lo borrado ni lo formateado**.

## Estado de cada archivo

| Estado | Significa |
|---|---|
| comprobado | Las sumas de control del formato cuadran |
| probable | El espacio está libre, pero el contenido no se ha comprobado |
| sin comprobar | No se pudo leer el mapa de espacio libre |
| dudoso | Hay fragmentos que se contradicen |
| parcial | Parte no se pudo leer y quedó a ceros |
| dañado | No pasa la revisión de su formato |
| sobrescrito | Otro archivo ocupa su sitio: no se guarda |
| incompleto | Faltan fragmentos: no se guarda |
| no soportado | Cifrado, CompactOS o en la nube: no se guarda |

Las sumas de control (Office moderno, ZIP, PNG) dan certeza. En MP3, JPEG, PDF y MP4 solo se revisa la estructura, que detecta la mayoría de las mezclas, no todas.

## Límites conocidos

- Por contenido solo salen archivos guardados en un único tramo.
- En SSD con TRIM, lo borrado normalmente ya no existe.
- BitLocker, solo desbloqueado.

## Lo que falta

Nada de esto está hecho todavía.

**Uso**

- Interfaz en inglés.
- Miniaturas de vídeo y vista previa de `.doc` y `.xls` antiguos.

**Recuperación**

- Buscar por contenido FLAC, RAR, MPG y los RAW que no son CR2, CR3 ni NEF (por nombre ya salen).
- APFS, HFS+, ReFS, RAID y LVM: hoy se detectan y se avisa.
- En ext4: *fast commits*, archivos diminutos guardados en el inodo y volúmenes con `meta_bg`.
- Rearmar archivos partidos en varios trozos; hoy solo algunos casos de dos.
- Separar varias generaciones de formatos anteriores y deducir su geometría.
- Recuperar desde copias de sombra de Windows.
- Búsqueda profunda más rápida: hoy lee el disco dos veces.

**Discos dañados**

- En el clonado, recortar y raspar las zonas malas y dejar las lentas para el final.

**Calidad y distribución**

- Pruebas en discos realmente dañados, volúmenes creados desde Windows y archivos de cámaras y móviles.
- *Fuzzing* de los lectores de disco.
- Comparación pública con los casos de NIST.
- Firma del instalador y de los ejecutables.
- Probar la versión de Linux en equipos y discos reales.

## Borrar discos

El programa está en español e inglés: sigue al sistema, se cambia en la primera pantalla y `BLUELESS_LANG=en` lo fuerza.

En la ventana: pestaña **Borrar**. Llama a este mismo programa, así que pide las mismas confirmaciones. Clonar tiene su propia pestaña.

Clonar de disco a disco, con verificación por lectura (**el destino se sobrescribe entero**):

```
blueless-disk clonar \\.\PhysicalDrive1 2    Windows: origen y número del disco de destino
sudo blueless-disk clonar /dev/sdb /dev/sdc
```

`blueless-disk` es un programa aparte para destruir datos. Necesita administrador, muestra el disco, exige teclear su número de serie y se niega sobre el disco de Windows.

```
blueless-disk rapido E:    formato rápido: lo borrado se puede recuperar
blueless-disk seguro E:    ceros en todo el volumen y formato
blueless-disk ceros  2     ceros en todo el disco 2, con verificación
```

En Linux se indica el dispositivo (míralo con `lsblk`) y se niega sobre el disco del sistema y sobre lo que esté montado. El número de serie aparece en pantalla justo antes de pedirlo.

```
sudo blueless-disk rapido /dev/sdb1
sudo blueless-disk seguro /dev/sdb1
sudo blueless-disk ceros  /dev/sdb
```

> [!CAUTION]
> No tiene vuelta atrás. En SSD, pendrives y tarjetas, sobrescribir no garantiza el borrado.

## Patrocinar

Blueless funciona completo sin pagar. Si te sirvió, puedes [patrocinarlo en GitHub](https://github.com/sponsors/athomo001). En la ventana, «♥ Patrocinar» muestra el identificador de tu instalación: envíalo y recibirás un token que quita el botón. No desbloquea funciones, porque no hay ninguna bloqueada.

## Desarrollo

| Carpeta | Contenido |
|---|---|
| `crates/core` | Motor: sistemas de archivos, búsqueda por contenido, validación, clonado |
| `crates/gui` | Ventana |
| `crates/cli` | Consola |
| `crates/disk` | Borrado de discos |
| `pruebas/` | Pruebas de punta a punta |

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
python pruebas/dftt_ntfs.py   # imagen forense pública: 9 borrados deben salir idénticos
python pruebas/fat_real.py    # Linux: crea volúmenes FAT y exFAT y borra archivos
python pruebas/ext_real.py    # Linux: lo mismo con ext2, ext3 y ext4
python pruebas/linux_real.py  # Linux: lista de discos, destino seguro y borrado
```

**Versiones:** cada subida de código a `main` corre las pruebas y, si pasan, publica sola una versión nueva. Los cambios que solo tocan documentación (`*.md`, `docs/`) no generan versión. El parche sube solo; para cambiar de serie (0.1, 1.0) se edita `version` en `Cargo.toml`.

## Licencia

[MIT](LICENSE-MIT) o [Apache-2.0](LICENSE-APACHE), a tu elección. Las ideas tomadas de proyectos GPL se reimplementan: no se copia su código.
