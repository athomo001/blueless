# Otros sistemas de archivos y volúmenes compuestos

Fecha de consulta: 2026-12-26. Complementa `SPEC.md` (v0.1 cubre NTFS, exFAT y FAT32; todo lo de aquí es posterior).

**Cómo leer las citas.** Cada afirmación lleva su URL. "[sin verificar]" = viene de memoria o es inferencia. "(resumen de búsqueda)" = solo se vio el extracto del buscador, no la página. Las prioridades, dificultades y propuestas de diseño son juicio propio, no hechos.

**Licencias.** ext4magic, extundelete ([copyright Debian](https://sources.debian.org/copyright/license/ext4magic/0.3.2-12), [copyright](https://sources.debian.org/src/extundelete/0.2.4-3/debian/copyright)), [xfs_undelete](https://github.com/ianka/xfs_undelete) y [exhume_lvm](https://docs.rs/exhume_lvm/latest/exhume_lvm/) (resumen de búsqueda) son GPL: sirven para entender qué es posible y como comparación externa, no para copiar código. Las bibliotecas libyal son LGPL ([libfsrefs](https://github.com/libyal/libfsrefs)): tampoco se portan.

## Resumen y prioridad

| Sistema | Qué sobrevive a un borrado | Dificultad | Prioridad sugerida |
|---|---|---|---|
| ext2/3/4 | Datos; los punteros se borran; copias en el journal | Media-alta | P1 |
| Volúmenes (mdraid, LVM lineal) | No aplica: es una capa de traducción | Media | P1 (prerrequisito de NAS y Linux) |
| Btrfs | Versiones anteriores de los árboles (CoW) | Alta | P2 |
| XFS | Extensiones en el inodo libre; se pierde nombre y tamaño | Media | P2 |
| APFS | Checkpoints y snapshots | Alta (más cifrado) | P2 |
| HFS+ | Poco: el catálogo se reescribe; journal pequeño | Media | P3 |
| ReFS | Páginas antiguas del árbol (CoW) | Muy alta | P3 |
| Storage Spaces | Formato propietario | Muy alta | P4 (con Windows montándolo, gratis) |

## 1. ext2 / ext3 / ext4

**Estructuras.** Superbloque, grupos de bloques, mapas de bits, tablas de inodos, árbol de extensiones o punteros directos/indirectos en `i_block`, entradas de directorio ([índice de estructuras dinámicas](https://kernel.org/doc/html/latest/filesystems/ext4/dynamic.html)). Superbloque en el byte 1024 con magia `0xEF53` y copias en otros grupos [sin verificar].

**Journal (jbd2).** Superbloque + transacciones (descriptor/revocación, bloques, commit); campos big-endian; por defecto `data=ordered`, que solo registra metadatos; `data=journal` registra también datos; existen *fast commits* ([documentación del kernel](https://kernel.org/doc/html/latest/filesystems/ext4/journal.html)).

**Qué pasa al borrar.**
- Los bloques de datos no se limpian. En el inodo, el tamaño pasa a 0, el número de extensiones a 0 y la extensión se borra ([Pomeranz, parte 1](https://righteousit.com/wp-content/uploads/2024/04/understanding-ext4-part-1-extents.pdf)).
- ext3 y ext4 ponen a NULL los punteros de bloque ([ext4magic](https://ext4magic.sourceforge.net/ext4magic_en.html)).
- En árboles con profundidad, los bloques índice pueden no borrarse, lo que deja cabeceras de extensión aprovechables (diapositivas de Pomeranz vistas solo en un extracto del buscador, URL exacta no identificada [sin verificar]; confirmar con imágenes).
- Un inodo libre con `i_dtime` distinto de cero identifica borrados cuyo inodo no se ha reutilizado ([curso PSU](https://web.cecs.pdx.edu/~dmcgrath/courses/Su26/forensics/ext.html), resumen de búsqueda).
- La entrada de directorio se quita ampliando el `rec_len` de la anterior, así que el nombre suele quedar en el hueco [sin verificar].

**Técnicas.**
1. Buscar en el journal copias antiguas del bloque de la tabla de inodos y recuperar de ahí las extensiones ([extundelete](https://dyn.manpages.debian.org/trixie/extundelete/extundelete.1.en.html), [ext4magic](https://ext4magic.sourceforge.net/ext4magic_en.html)). Cualquier actividad posterior puede pisar el journal (misma fuente).
2. Carving de bloques índice de extensiones huérfanos (magia `0xF30A` [sin verificar]); ver [AFEIC, carving de inodos ext4](https://dfrws.org/presentation/afeic-advanced-forensic-ext4-inode-carving/) (resumen de búsqueda).
3. Carving por firmas guiado por el mapa de bloques libres.

Nota: el proyecto ext4magic advierte que ya no procesa bien los ext4 actuales ([sitio](https://ext4magic.sourceforge.net), resumen de búsqueda). Hay hueco para una herramienta mejor.

**Formateado.** `mkfs.ext4` sobre ext4 con la misma geometría pisa superbloques y tablas en las mismas posiciones, y suele lanzar `discard` en SSD [sin verificar]. Los bloques de directorio y de extensiones fuera de esas zonas pueden sobrevivir [sin verificar].

**Crates.**
- [`ext4-view`](https://docs.rs/crate/ext4-view/latest) 1.0.0, MIT o Apache-2.0, solo lectura, ext2/3/4. API tipo `std::fs`; no documenta acceso a inodos borrados. Útil como referencia y para validar; el motor de borrados habrá que escribirlo.

## 2. APFS

**Estructuras** ([Apple File System Reference](https://developer.apple.com/support/downloads/Apple-File-System-Reference.pdf), edición 2020; [ERNW WP65](https://static.ernw.de/whitepaper/ERNW_Whitepaper65_APFS-forensics_signed.pdf)): superbloque de contenedor `nx_superblock_t` (copia en el bloque 0), área de descriptores de checkpoint (anillo), área de datos de checkpoint, *object map* (id virtual + transacción → bloque), superbloques de volumen, árbol B del sistema de archivos con registros `j_*`, *space manager* y *reaper*. Little-endian.

**Qué sobrevive.**
- El disco guarda varias copias del superbloque de contenedor con estados pasados; el montaje usa el checkpoint válido de mayor transacción y retrocede si está dañado ([referencia de Apple](https://developer.apple.com/support/downloads/Apple-File-System-Reference.pdf)).
- Los checkpoints dan buen potencial de recuperación según Hansen y Toolan (artículo en *Digital Investigation* visto solo en un extracto del buscador, URL no identificada [sin verificar]). Reiniciar macOS puede sobrescribir versiones y checkpoints ([informe OS3](https://www.os3.nl/_media/2019-2020/courses/rp1/p08_report.pdf), resumen de búsqueda).
- Un snapshot mantiene vivos los bloques que referencia ([Stellar](https://www.stellarinfo.com/article/apfs-snapshorts-help-and-hurt-recovery.php), fuente comercial, resumen de búsqueda). Time Machine crea snapshots locales [sin verificar].
- TRIM asíncrono puede purgar los bloques liberados ([newosxbook](https://newosxbook.com/files/apfs.pdf), resumen de búsqueda).

**Cifrado.** En Mac con Apple silicon, Data Protection cifra por hardware y usa por defecto una clave de volumen con raíz en el Secure Enclave ([Apple Platform Security](https://support.apple.com/guide/security/sece3bee0835), resumen de búsqueda). Consecuencia: leer el SSD interno fuera de ese Mac solo da texto cifrado [sin verificar, inferencia]. El caso viable es el volumen montado/desbloqueado en el propio equipo o discos externos sin cifrar.

**Técnicas.** (1) Recorrer snapshots; (2) recorrer checkpoints antiguos y comparar árboles; (3) barrer todo el contenedor buscando nodos de árbol B con suma Fletcher-64 válida; (4) carving. El mismo barrido sirve para contenedores formateados [sin verificar].

**Crates.**
- [`apfs`](https://docs.rs/crate/apfs/latest) 0.5.2, MIT, solo lectura. Verifica Fletcher-64 y busca el último checkpoint válido. No lee volúmenes cifrados, no navega snapshots, no resuelve clones ni extensiones comprimidas. No ofrece recuperación de borrados.

## 3. HFS+

**Estructuras** ([Apple TN1150](https://developer.apple.com/library/archive/technotes/tn/tn1150.html)): cabecera de volumen a 1024 bytes del inicio (`H+` / `HX`), **copia a 1024 bytes del final**; archivos especiales en árboles B (catálogo, *extents overflow*, atributos) y mapa de asignación. Big-endian. Las primeras 8 extensiones de cada *fork* están en el registro del catálogo.

**Journal** (misma fuente): *JournalInfoBlock* → cabecera (`start`, `end`) → búfer circular con listas de bloques (sector destino + contenido). Registra árboles B y mapa de asignación, no datos de archivo.

**Qué sobrevive.** El registro borrado se elimina y el árbol se reequilibra, por lo que se pisa pronto ([curso PSU](https://web.cecs.pdx.edu/~dmcgrath/courses/Su26/forensics/apple.html), resumen de búsqueda). Pueden quedar restos en el espacio libre de los nodos [sin verificar]. El journal es pequeño y circular (misma fuente).

**Técnicas.** Extraer nodos de catálogo antiguos del journal ([Burghardt y Feldman, DFRWS](https://dfrws.org/?p=896); solo se vio el título y los autores, el contenido es [sin verificar]); escanear nodos y espacio libre; para formateados, partir de la cabecera alternativa y del carving de nodos de catálogo [sin verificar].

**Crates.** [`hfsplus`](https://docs.rs/crate/hfsplus/latest) 0.6.1, MIT, solo lectura. [`hfsplus-forensic`](https://docs.rs/crate/hfsplus-forensic/0.1.0): existe; licencia y alcance no comprobados.

## 4. ReFS

**Estructuras.** Todo en árboles B+ (Minstore), superbloques, checkpoints, tabla de objetos, tabla de contenedores (traducción de direcciones) y asignadores; no hay documentación oficial del formato ([Prade, Groß y Dewald, resumen](https://cris.fau.de/publications/230337137?lang=en_GB); [informe técnico](https://doi.org/10.25593/issn.2191-5008/CS-2019-05)).

**Qué sobrevive.** Al ser *copy-on-write*, quedan copias antiguas ([Ontrack](https://www.ontrack.com/en-gb/blog/resilient-file-systems-refs-what-is-it-and-how-does-it-work), resumen de búsqueda). El *page carver* del estudio asigna páginas a tablas por su identificador y alcanza nodos que nada referencia; en su evaluación recuperó 139 de 613 archivos (22 %) a 4 KiB y 133 de 590 a 64 KiB ([diapositivas DFRWS 2020](https://dfrws.org/wp-content/uploads/2020/05/DFRWS-EU-2020-Forensic-Analysis-of-the-Resilient-File-System-ReFS-Version-3.4.pdf), resumen de búsqueda). Estudiado en 3.4; versiones posteriores cambian cosas [sin verificar].

**Referencia de Microsoft.** [`refsutil salvage`](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/refsutil-salvage) escanea el volumen y copia a otro disco; `-m` incluye borrados; solo Windows 10 Pro for Workstations+ y Server 2019+. Hay desajustes de versión entre `refsutil` y volúmenes nuevos ([foro](https://techcommunity.microsoft.com/discussions/windowsserverinsiders/b25951---refs-3-10-volume-became-raw-refsutil-not-compatible-with-v-3-10/3947990), resumen de búsqueda). Para Blueless v1 basta con **detectar ReFS y recomendarlo**.

**Formateado.** No se encontró literatura.

**Crates.** No se encontró ningún parser de ReFS en Rust. [libfsrefs](https://github.com/libyal/libfsrefs) (C, LGPL) solo lee ReFS 1.

## 5. Btrfs

**Estructuras** ([formato en disco](https://btrfs.readthedocs.io/en/latest/dev/On-disk-format.html), que avisa de estar incompleto): superbloque en 64 KiB con espejos en 64 MiB y 256 GiB; 4 `btrfs_root_backup`; árbol de *chunks* (lógico → físico, arranca desde `sys_chunk_array`); árbol de raíces; árboles *copy-on-write*.

**Qué sobrevive.** Árboles de generaciones anteriores mientras no se reutilicen sus bloques, y todo lo que retenga un snapshot [sin verificar lo segundo]. Desde Linux 6.2, `discard=async` es el valor por defecto ([Red Hat Bugzilla](https://bugzilla.redhat.com/show_bug.cgi?id=2182228), resumen de búsqueda), así que en SSD las raíces antiguas pueden recortarse pronto.

**Técnicas.** `btrfs-find-root` lista raíces antiguas y [`btrfs restore`](https://man7.org/linux/man-pages/man8/btrfs-restore.8.html) lee desde una (`-t`), usa espejos (`-u`) y simula (`-D`) sin modificar el origen. Blueless puede hacer lo mismo: recorrer los *backup roots*, barrer nodos hoja por todo el disco, agrupar por generación y comparar con el árbol actual. Reformateo: los nodos del sistema anterior se distinguen por el UUID [sin verificar].

**Crates.**

| Crate | Licencia | Notas |
|---|---|---|
| [`btrfs-core`](https://docs.rs/crate/btrfs-core/latest) 0.2.0 + `btrfs-forensic` | Apache-2.0 (según insignia) | Recupera borrados vía *backup roots*; validado con una sola imagen real |
| [`btrfs-disk`](https://docs.rs/crate/btrfs-disk/latest) 0.13.0 | MIT o Apache-2.0 | Estructuras en disco; **también escribe** |
| [`lambutter`](https://docs.rs/crate/lambutter/latest) 0.6.0 | MIT o Apache-2.0 | Solo lectura; sin snapshots; rechaza RAID0/5/6/10 |

## 6. XFS

**Estructuras.** Grupos de asignación, árboles B+ de inodos y de espacio libre, inodos con mapa de extensiones, log ([XFS Filesystem Structure](https://cdn.kernel.org/pub/linux/utils/fs/xfs/docs/xfs_filesystem_structure.pdf)). Big-endian [sin verificar].

**Qué sobrevive.** XFS no borra las extensiones del inodo liberado; se reconoce por `IN\0\0` (magia con modo 0). Se pierden nombre, ruta y tamaño (se rellena a bloque), y con inodos de 512 bytes no se recuperan archivos de más de 21 extensiones con ese método ([xfs_undelete](https://github.com/ianka/xfs_undelete), GPL-3). Al liberar una entrada de directorio se pisan sus primeros 4 bytes (parte del número de inodo) ([libxfs en Go](https://pkg.go.dev/github.com/aoiflux/libxfs), resumen de búsqueda), así que asociar nombres es posible solo parcialmente [sin verificar].

**Técnicas.** Recorrer los árboles de inodos buscando libres con extensiones; barrer bloques de inodos; buscar copias anteriores de inodos en el log [sin verificar]. Tamaño real: deducirlo con los validadores de formato de Blueless.

**Formateado.** `mkfs.xfs` reescribe las cabeceras de grupo y el log; inodos antiguos pueden quedar y se distinguen por UUID en v5 [sin verificar].

**Crates.** [`lamxfs`](https://docs.rs/crate/lamxfs/latest) 0.1.4, MIT o Apache-2.0, solo lectura, reaplica logs v5 en memoria; rechaza realtime, log externo y otros. No expone inodos libres.

## 7. Volúmenes compuestos

Aquí no se "recupera borrados": se reconstruye un `BlockSource` lógico y encima corre el parser de siempre.

### 7.1 RAID por software de Linux (mdraid)

- Metadatos: 0.90 al final (bloque alineado a 64 KiB); 1.0 al final, 1.1 al inicio, 1.2 a 4 KiB (por defecto desde mdadm 3.1.2); el campo `data_offset` indica dónde empiezan los datos ([wiki RAID](https://archive.kernel.org/oldwiki/raid.wiki.kernel.org/index.php/RAID_superblock_formats.html)).
- Niveles 0, 1, 4, 5, 6, 10 y lineal ([md(4)](https://man7.org/linux/man-pages/man4/md.4.html)). El orden de discos, *chunk* y rotación de paridad salen del superbloque [sin verificar].
- Dificultad: baja para 0/1/lineal, media para 5/10, alta para 6 degradado. Sin superbloques, deducir la geometría es un problema aparte [sin verificar].
- Crates: no se encontró parser de metadatos md en Rust. Definición de referencia: `mdp_superblock_s` en `md_p.h` de [mdadm](https://github.com/md-raid-utilities/mdadm) (GPL [sin verificar]: leer el formato, no copiar).

### 7.2 LVM2

- Etiqueta `LABELONE` en uno de los primeros 4 sectores (por defecto el segundo); metadatos en texto ASCII en un búfer circular ([Red Hat](https://docs.redhat.com/en/documentation/Red_Hat_Enterprise_Linux/7/html/logical_volume_manager_administration/lvm_metadata), resumen de búsqueda; [Kaitai](https://formats.kaitai.io/lvm2)).
- **Técnica valiosa:** al ser circular, pueden quedar versiones antiguas de los metadatos que describen un LV borrado [sin verificar, inferencia]. Además hay copias de respaldo y archivo en texto, restaurables con [`vgcfgrestore`](https://man7.org/linux/man-pages/man8/vgcfgrestore.8.html).
- Crates: [`lamlvm`](https://docs.rs/crate/lamlvm/latest) 0.2.0, MIT: lineal y RAID1; rechaza *striped*, RAID5/6 y *thin*. [`exhume_lvm`](https://docs.rs/exhume_lvm/latest/exhume_lvm/) es GPL: descartado.

### 7.3 Storage Spaces

- Pools, discos virtuales *simple*, *mirror* y *parity*, con aprovisionamiento fino ([Microsoft](https://learn.microsoft.com/en-us/windows-server/storage/storage-spaces/overview)).
- Formato de metadatos propietario; reparte *slabs* (256 MB por defecto) entre discos; la ingeniería inversa pública es parcial ([Rossmann](https://rossmanngroup.com/problems/windows-storage-spaces-recovery), [Gillware](https://www.gillware.com/windows-data-recovery/storage-spaces-data-recovery/), fuentes comerciales, resumen de búsqueda). Estudio académico: [Kim y Lee, 2022](https://onlinelibrary.wiley.com/doi/abs/10.1111/1556-4029.14992) (solo resumen de búsqueda).
- Crates: ninguno encontrado.
- v1: si Windows monta el espacio, Blueless lo lee como cualquier volumen [sin verificar que `\\.\` exponga todo lo necesario]. Reconstruir pools rotos: fuera.

## 8. TRIM (afecta a todos)

`fstrim` semanal se considera suficiente en la mayoría de equipos, y existe `mount -o discard` ([fstrim(8)](https://man7.org/linux/man-pages/man8/fstrim.8.html)). Muchas distribuciones activan `fstrim.timer` [sin verificar]. El diagnóstico de Blueless debe avisarlo en SSD, también en Linux y macOS.

## Implicaciones para la arquitectura de Blueless

1. **`BlockSource` componible.** Partición, LV, array RAID e imagen deben ser el mismo trait (`len`, `sector_size`, `read_at`), apilables: discos → md → LVM → sistema de archivos. Ya encaja con SPEC §6; falta permitir **varias fuentes por origen** y que la tabla `source` del modelo de datos lo refleje.
2. **Lecturas que pueden fallar por tramos.** En RAID degradado o pool incompleto, `read_at` debe devolver error por rango, no abortar. El estado del archivo lo recoge como motivo.
3. **Generaciones como concepto común.** CoW (Btrfs, APFS, ReFS) produce varias versiones del mismo archivo: `finding` necesita `object_id` y `generation`/`xid`, además del `volume.generation` actual (pensado para reformateos).
4. **Fuentes de evidencia, no un solo parser.** Cada FS aporta hallazgos desde: árbol vivo, restos borrados, journal/log, snapshots o raíces antiguas, barrido de nodos y carving. Guardar `origin` y deduplicar (RF-13 generalizado).
5. **`finding` tolerante.** Permitir nombre, ruta y tamaño ausentes (XFS) y extensiones que apunten dentro del journal.
6. **Validadores compartidos** para deducir tamaño real y descartar versiones rotas; son la pieza más reutilizable entre sistemas.
7. **Extensiones con transformación.** Prever cifrado (APFS, BitLocker, LUKS) y compresión (Btrfs, APFS, NTFS) como capas; no diseñarlas todavía, solo no asumir que `extent.offset` es siempre texto plano.
8. **Endianness por parser** (jbd2 y HFS+ big-endian; APFS little-endian).
9. **Crates existentes: para validar, no como motor.** Casi todos leen el árbol vivo; muchos son muy recientes. Parsers propios para borrados; usar esas crates como *oráculo* en pruebas. Excepción a evaluar: `btrfs-forensic`.
10. **No crear ahora abstracciones para estos sistemas.** v0.1 sigue como está; lo único barato de hacer ya es (1), (3) y (5) en el esquema.

**Orden sugerido tras v0.1:** ext4 → imágenes con LVM lineal y md 0/1 → md 5 → Btrfs → XFS → APFS → HFS+ → ReFS (antes solo detectar y remitir a `refsutil`) → Storage Spaces.

**Pruebas pendientes antes de programar** (resuelven los "[sin verificar]"): generar en Linux imágenes ext4, XFS y Btrfs con borrado y reformateo, con manifiesto de hashes, y observar qué queda realmente.

## Fuentes que fallaron

| Fuente | Fallo |
|---|---|
| [PDF del artículo ReFS en DFRWS (FSI)](https://dfrws.org/wp-content/uploads/2020/05/Forensic-Analysis-of-the-Resilient-File_2020_Forensic-Science-International-.pdf) | HTTP 403 |
| [open.fau.de, informe ReFS](https://open.fau.de/handle/openfau/12526) | Tiempo de espera agotado |
| [lore.kernel.org, discard async y *backup roots*](https://lore.kernel.org/all/20220727145640.GS13489@suse.cz/T/) | HTTP 403 |
| [Red Hat, metadatos LVM](https://docs.redhat.com/en/documentation/Red_Hat_Enterprise_Linux/7/html/logical_volume_manager_administration/lvm_metadata) | HTTP 403 (solo extracto del buscador) |
| [Wiley, Kim y Lee](https://onlinelibrary.wiley.com/doi/abs/10.1111/1556-4029.14992) | HTTP 403 (solo extracto del buscador) |
| [ext4, estructuras dinámicas](https://kernel.org/doc/html/latest/filesystems/ext4/dynamic.html) | Cargó, pero es solo un índice |

Tampoco se encontró: recuperación de ReFS formateado, especificación de Storage Spaces, ni crates en Rust para ReFS, mdraid o Storage Spaces.
