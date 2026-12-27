<p align="center">
  <img src="assets/logo/blueless-logo.png" alt="Pingüino detective con una lupa" width="180">
</p>

<h1 align="center">Blueless</h1>

<p align="center">Recuperador de archivos borrados, libre y gratuito, para Windows.<br>
Sin muro de pago: lo que encuentra, lo puedes recuperar.</p>

> [!WARNING]
> **Versión inicial (0.0.1), poco probada en discos reales.** No la uses como única esperanza para datos que no puedes perder. Recupera siempre a **otro disco**.

## Qué hace

- **Recupera de NTFS, exFAT y FAT12/16/32**, con sus carpetas y nombres. En NTFS también los archivos comprimidos, y devuelve su nombre a lo que pasó por la papelera.
- **Busca por contenido** lo que ya no tiene nombre, por ejemplo tras un formateo: JPEG, PNG, PDF, ZIP, Word, Excel y PowerPoint (antiguos y nuevos), MP3, WAV, AVI, MP4 y MOV. Los vídeos pueden pasar de 64 MiB; el resto no.
- **Rearma** Office, ZIP y PNG partidos o entremezclados con música, solo si las sumas de control lo confirman.
- **Revisa cada archivo por dentro** para que no salgan dos pegados, y deja un informe con estado y SHA-256.
- **Clona discos a imagen**, reanudable y con SHA-256: completa (forense) o solo los datos en uso.
- **Nunca escribe en el disco que se está recuperando.**

## Cómo se usa

1. **Origen:** elige la unidad, el disco o una imagen. Para leer una unidad o un disco, pulsa «Reabrir como administrador».
2. **Objetivo:** qué tipo de archivos buscas. La **búsqueda profunda** sirve para discos formateados.
3. **Resultados:** van apareciendo mientras busca. Puedes pausar o detener, recorrerlos por carpeta o por tipo y ver una vista previa.
4. **Recuperar:** marca lo que quieras y elige una carpeta en otro disco.

La búsqueda profunda muestra primero lo más rápido: la tabla de archivos, la zona de la tabla anterior, los archivos por contenido y, al final, el recorrido completo. En un disco grande son horas, porque lo lee dos veces.

Vista previa dentro del programa: imágenes, primera página de PDF y texto de documentos. Los vídeos y lo demás se abren con tu reproductor mediante una copia temporal.

### Si acabas de perder datos

- Deja de usar ese disco: cada escritura puede pisar lo borrado. No instales nada en él, tampoco programas de recuperación.
- No lo formatees ni ejecutes `chkdsk`.
- Si el disco hace ruidos o tiene sectores malos, clónalo primero a una imagen y trabaja sobre la copia.

## Instalación

El instalador y el zip portable de cada versión están en *Releases*, con sus huellas en `SHA256.txt`. Aún no van firmados, así que Windows puede avisar al abrirlos.

Desde el código, con [Rust](https://rustup.rs) 1.92 o posterior:

```
cargo build --release
```

En `target\release` quedan la ventana (`blueless-gui`), la consola (`blueless`) y el borrado de discos (`blueless-disk`).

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

`<origen>` es una imagen, una unidad como `\\.\E:` o un disco como `\\.\PhysicalDrive1` (como administrador). `--rapido` mira solo la tabla de archivos.

**Clonado:** `image` lee lo sano, al final rescata lo dañado y deja un mapa (`<destino.img>.map`) que debe quedarse junto a la imagen. Si se corta, repite la orden y continúa. Con `--solo-datos` ocupa menos, pero **no copia lo borrado ni lo formateado**.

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

- No recupera de ext2/3/4, APFS, HFS+, ReFS, RAID ni LVM: los detecta y avisa. BitLocker, solo desbloqueado.
- Por contenido solo salen archivos guardados en un único tramo.
- En SSD con TRIM, lo borrado normalmente ya no existe.
- No guarda la sesión: al cerrar la ventana se pierden los resultados.
- No conserva las fechas originales y solo está en español.

## Borrar discos

`blueless-disk` es un programa aparte para destruir datos. Necesita administrador, muestra el disco, exige teclear su número de serie y se niega sobre el disco de Windows.

```
blueless-disk rapido E:    formato rápido: lo borrado se puede recuperar
blueless-disk seguro E:    ceros en todo el volumen y formato
blueless-disk ceros  2     ceros en todo el disco 2, con verificación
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
| `docs/` | Plan e investigación |

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
python pruebas/dftt_ntfs.py   # imagen forense pública: 9 borrados deben salir idénticos
python pruebas/fat_real.py    # Linux: crea volúmenes FAT y exFAT y borra archivos
```

**Versiones:** cada subida de código a `main` corre las pruebas y, si pasan, publica sola una versión nueva. Los cambios que solo tocan documentación (`*.md`, `docs/`) no generan versión. El parche sube solo; para cambiar de serie (0.1, 1.0) se edita `version` en `Cargo.toml`.

[Plan](docs/PLAN.md) · [Especificación](SPEC.md) · [Documentación](docs/README.md)

## Licencia

[MIT](LICENSE-MIT) o [Apache-2.0](LICENSE-APACHE), a tu elección. Las ideas tomadas de proyectos GPL se reimplementan: no se copia su código.
