# Documentación de Blueless

Leer antes de diseñar o programar. [SPEC.md](../SPEC.md) recoge **las decisiones**; `investigacion/` recoge **cómo funcionan las cosas**, con fuentes.

| Necesito saber sobre… | Documento |
|---|---|
| Herramientas existentes y sus licencias | [00](investigacion/00-herramientas-open-source.md) |
| NTFS: estructuras, borrado, formato, geometría, VSS, compresión | [01](investigacion/01-ntfs.md) |
| FAT12/16/32, exFAT, tarjetas SD | [02](investigacion/02-fat-exfat.md) |
| ext4, APFS, HFS+, ReFS, Btrfs, XFS, RAID, LVM | [03](investigacion/03-otros-sistemas.md) |
| Carving, fragmentos, validadores por formato, datasets | [04](investigacion/04-carving.md) |
| Acceso a discos en Windows, TRIM, SMART, BitLocker, discos dañados, particiones, firma | [05](investigacion/05-discos-y-windows.md) |
| Competencia, quejas de usuarios, evaluación | [06](investigacion/06-competencia.md) |
| Investigación experimental y académica | [07](investigacion/07-experimental.md) |
| Fuentes no convencionales (miniaturas, journals, cachés) | [08](investigacion/08-fuentes-no-convencionales.md) |
| Reconstrucción en el sitio y unidad virtual | [09](investigacion/09-reconstruccion-in-situ.md) |
| Requisitos forenses y límites del hardware | [10](investigacion/10-forense.md) |
| Ideas propias de Blueless | [inventos.md](inventos.md) |
| Logo, colores, pantallas y animación del pingüino | [diseno-visual.md](diseno-visual.md) |
| Crates, herramientas y pruebas en Rust | [11](investigacion/11-stack-rust.md) |
| ext2/3/4 a fondo: estructuras, journal, algoritmo, pruebas | [12](investigacion/12-ext.md) |
| Btrfs, XFS y ZFS: estructuras, algoritmo y casos de prueba | [14](investigacion/14-btrfs-xfs-zfs.md) |
| APFS y HFS+ a fondo: estructuras, FileVault, T2, algoritmo, pruebas | [13](investigacion/13-apple.md) |
| RAID, LVM, NAS, Storage Spaces, ReFS y cifrado | [15](investigacion/15-volumenes.md) |
| Teléfonos, ópticos, máquinas virtuales, cámaras, ransomware y otros escenarios | [16](investigacion/16-lo-que-faltaba.md) |
| Auditoría de código y documentos | [17](investigacion/17-auditoria.md) |

## Cómo mantenerla

- Todo hallazgo nuevo se escribe en su documento, con URL o con el experimento que lo demuestra.
- Las marcas `[sin verificar]`, `[resumen]`, `[vía buscador]`, `[derivado]` y `[propuesta]` significan **no dar por cierto**. Al comprobarlo, se quita la marca y se anota la prueba.
- Si la investigación contradice el spec, se corrige el spec.
