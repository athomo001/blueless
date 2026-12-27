# 16. Medios y escenarios que faltaban

Investigado en la web el 2026-12-26. No se probó nada en hardware. Marcas: **[resumen]** = solo se vio el resumen que devolvió el buscador, no la página; **[sin verificar]** = sin fuente, es conocimiento general o inferencia; **[propuesta]** = idea de diseño.

No repite ext, APFS/HFS+, Btrfs/XFS/ZFS ni RAID/ReFS/cifrado (docs 12–15).

## 0. Resumen y prioridades

Prioridad: **P0** = afecta a la 0.1 (diagnóstico o corrección); **P1** = 0.2–0.3, mucha gente y factible; **P2** = después; **P3** = nicho; **Aviso** = solo detectar y explicar.

| Tema | Factibilidad | Prioridad |
|---|---|---|
| Detectar teléfono por MTP y explicarlo | Trivial; recuperar, no | P0 (Aviso) |
| SD de teléfono y cámara | Alta: FAT/exFAT ya cubiertos | P0 |
| Tarjeta o pendrive de capacidad falsa | Detección parcial sin escribir; lo perdido no vuelve | P0 (Aviso) |
| Sector 4096 (4Kn y cajas USB) | Alta; **hay un fallo en el código** (§9) | P0 |
| Ransomware | Parcial y según la familia | P1 (guía + lo que ya hace el motor) |
| Clonación al revés, sobrescritura parcial | Lo no pisado, sí | P1 |
| Corrupción por corte de luz | Sistema de archivos: alta; firmware SSD: no | P1 (+ Aviso) |
| Papeleras, instantáneas de NAS, nube | Alta si está en plazo; es guía, no código | P1 |
| Discos virtuales (VHD/VHDX/VMDK/QCOW2/VDI) | Alta | P1 VHD(X), P2 el resto |
| Vídeo de cámara truncado o fragmentado | Parcial | P1 (truncado), P2 (fragmentado) |
| CD/DVD/BD (ISO 9660, UDF) | Alta si el disco se lee | P2 |
| DVR/NVR (Hikvision, Dahua) | Media; formatos propietarios | P2 |
| F2FS | Media; solo con acceso al bloque y sin cifrar | P3 |
| Disquetes USB | Alta con FAT12 ya previsto | P3 (casi gratis) |
| Disquetes raros, Zip, cintas, MiniDisc | Requiere hardware específico | P3 / fuera |
| Consolas | Externos FAT/exFAT sí; internos, no | P3 (Aviso) |

## 1. Android y teléfonos

**Qué es.** El caso "borré fotos del móvil".

**Límites reales.**
- Por USB el teléfono se presenta como **MTP**, un protocolo de archivos sin acceso a bloques: no hay sectores que escanear ni unidad con letra. Ningún recuperador de escritorio puede deshacer un borrado por esa vía ([Wikipedia: MTP](https://en.wikipedia.org/wiki/Media_Transfer_Protocol), [foro CGSecurity](https://forum.cgsecurity.org/phpBB3/viewtopic.php?p=23531)) [resumen].
- El almacenamiento interno usa **cifrado por archivo**, obligatorio en dispositivos que salen con Android 10 o superior; el espacio CE solo está disponible tras desbloquear ([AOSP](https://source.android.com/docs/security/features/encryption/file-based), leído). Una imagen en bruto de un chip extraído no sirve sin las claves [sin verificar].
- Leer el bloque exige root; obtenerlo suele implicar desbloquear el cargador, que borra el teléfono ([online-tech-tips](https://www.online-tech-tips.com/?p=83134)) [resumen]. Además el descarte (TRIM) puede haber limpiado lo borrado ([relato con un Android 6](https://cweiske.de/tagebuch/android-file-recovery.htm)) [resumen].
- La SD extraíble sí se recupera en un lector. La SD "adoptada" como almacenamiento interno está cifrada ([AOSP](https://source.android.com/docs/security/features/encryption/file-based)).
- Lo que sí hay: papelera de la galería y copia en la nube (§7).

**iPhone.** Cifrado por hardware y sin acceso a bloques: mismo aviso [sin verificar].

**Decisión [propuesta].** No prometer "recuperación de Android". Detectar un dispositivo MTP (no aparecerá en la lista de discos) y mostrar una pantalla: saca la SD, mira la papelera de fotos y la copia en la nube, no instales apps de "recuperación" en el teléfono.

### F2FS

Sistema de Linux para flash, usado en la partición de datos de muchos Android [sin verificar]. Estructura documentada en el [kernel](https://www.kernel.org/doc/html/latest/filesystems/f2fs.html): NAT, SIT, checkpoint, resúmenes de segmento; al escribir fuera de sitio quedan versiones viejas hasta la limpieza. Hay un trabajo de recuperación de borrados (Oh y Hwang, DFRWS APAC 2025, [PDF](https://dfrws.org/wp-content/uploads/2025/10/Advanced-forensic-recovery-of-delete_2025_Forensic-Science-International-Di.pdf)): carving de metadatos y tabla de direcciones virtuales, con mejores resultados que las herramientas existentes según sus autores [resumen; la descarga dio 403]. En un teléfono cifrado no sirve. Útil solo para imágenes de dispositivos sin cifrar (drones, embebidos, forense): **P3**.

## 2. Ópticos: ISO 9660 y UDF

**Qué es.** CD, DVD, BD; también `.iso`. Sectores de 2048 bytes [sin verificar].

**Especificaciones, gratuitas:** [ECMA-119](https://www.ecma-international.org/publications-and-standards/standards/ecma-119) (ISO 9660), [ECMA-167](https://www.ecma-international.org/wp-content/uploads/ECMA-167_3rd_edition_june_1997.pdf) (base de UDF) [resumen].

**Factibilidad.**
- Disco rayado: primero imagen con reintentos (aquí sí, a diferencia de un HDD moribundo) y, si se puede, en otra lectora [sin verificar].
- Discos regrabables o grabados "arrastrar y soltar": UDF incremental; en un disco de una sola escritura las versiones antiguas quedan y se encuentran recorriendo todos los VAT ([CDRoller](https://cdroller.com/htm/udfread.html), [IsoBuster](https://www.isobuster.com/help/udf_file_system)) [resumen].
- Multisesión: las sesiones anteriores se pueden listar [sin verificar].
- Borrado completo de un RW: nada. Grabable degradado: solo lo que se lea.

**Carving** funciona ya sobre la `.iso`. **P2.** Ojo: `probe_len` busca el tamaño en bloques de 4096 y puede dejar fuera 2048 bytes finales.

## 3. Máquinas virtuales y contenedores

**Qué es.** El archivo perdido está dentro de un disco virtual, o el propio disco virtual se borró.

- Especificaciones públicas: [VHDX](https://learn.microsoft.com/openspecs/windows_protocols/ms-vhdx/), [QCOW2](https://qemu.readthedocs.io/en/master/interop/qcow2.html), [VMDK](https://github.com/libyal/libvmdk/blob/main/documentation/VMWare%20Virtual%20Disk%20Format%20(VMDK).asciidoc). VHD/VHDX/VMDK ya están en [05](05-discos-y-windows.md) §12; **faltan QCOW2 y VDI** (VirtualBox, Proxmox).
- Encaja como un `BlockSource` más. Cadenas diferenciales/instantáneas: resolver padre a hijo, con límite y sin ciclos; una capa hija puede contener lo que la padre ya no, y viceversa.
- Docker Desktop y WSL2 guardan todo en un `ext4.vhdx`: con VHDX (aquí) más ext4 (doc 12) queda cubierto; capas overlay2 y *whiteouts* [sin verificar]. Un contenedor eliminado puede haber devuelto espacio con TRIM al compactar [sin verificar].
- VM borrada en el anfitrión: es un archivo grande y a menudo fragmentado; sin metadatos, muy difícil. Mejor buscar sistemas de archivos *dentro* del espacio libre (lo que ya hace un barrido de registros NTFS).

**P1** VHD/VHDX, **P2** QCOW2/VDI/VMDK.

## 4. Cámaras, drones y DVR

**Cámaras/drones.** La tarjeta es FAT32/exFAT ([02](02-fat-exfat.md)). Lo específico es el vídeo: un apagón deja un MP4 sin índice; [untrunc](https://github.com/anthwlock/untrunc) lo reconstruye con un vídeo sano de la misma cámara y ajustes [resumen]. GoPro graba además un LRV de baja resolución que sirve de segunda copia ([EaseUS](https://www.easeus.com/video-repair-tips/repair-gopro-lrv-files.html)) [resumen]. Grabación intercalada y fragmentada: no se halló investigación publicada. **P1** reparar truncados (ya en 0.3), **P2** intercalados. Caso de prueba necesario: tarjetas grabadas por cámaras reales.

**DVR/NVR.** Hikvision y Dahua (DHFS) usan sistemas propios; hay método publicado ([MDPI Information 16/11/983](https://www.mdpi.com/2078-2489/16/11/983)), ya recogido en [04](04-carving.md) §3.9. Honeywell: [arXiv 2605.07430](https://arxiv.org/pdf/2605.07430) [resumen]. Factible el carving por trama con canal y hora; listar por el índice propietario requiere imágenes reales. La grabación circular pisa lo antiguo: avisar de apagar el grabador. **P2.**

## 5. Consolas

- Tarjetas y discos externos en FAT32/exFAT (capturas de PS4/PS5, SD de Switch): se recuperan como cualquier volumen ([guía](https://www.slashgear.com/1678295/playstation-format-as-exfat-meaning/)) [resumen].
- Switch: las partidas están en la memoria de la consola, no en la SD ([Nintendo](https://en-americas-support.nintendo.com/app/answers/detail/a_id/22481)) [resumen]. La carpeta `Nintendo` de la SD va cifrada por consola [sin verificar].
- Wii U formatea el USB con un sistema propio ligado a la consola [resumen]. Almacenamiento interno y discos de juegos de PS4/PS5/Xbox: cifrados o propietarios [sin verificar].

**P3, Aviso.** No investigado a fondo: FATX (Xbox antiguas), que sí es documentable.

## 6. Medios antiguos

- **Disquete en unidad USB:** FAT12, funciona con lo previsto; muchos sectores dañados, así que imagen primero [sin verificar].
- **Formatos no PC** (Apple, Amiga, 5,25"): necesitan capturar flujo magnético con [Greaseweazle](https://github.com/keirf/greaseweazle) o KryoFlux ([guía de formatos raros](https://zenodo.org/records/13828372)) [resumen]. Blueless podría abrir la imagen resultante; capturar queda fuera.
- **Zip, MO, discos IDE/SCSI:** si Windows los expone como disco, no hay nada especial [sin verificar]. **Cintas, MiniDisc, Jaz sin lectora:** fuera. **P3.**

## 7. Papeleras, instantáneas de red y versiones en la nube

Suele ser la recuperación más segura. Blueless no usa la red (RS-06): solo debe **preguntar y guiar** antes de escanear [propuesta].

| Sitio | Plazo | Fuente |
|---|---|---|
| Papelera de Windows | `$I`/`$R`, ver [01](01-ntfs.md) §8 | — |
| OneDrive personal / trabajo | 30 / 93 días; "Restaurar tus archivos" vuelve hasta 30 días atrás (con suscripción) | [Microsoft](https://support.microsoft.com/en-us/onedrive/restore-your-onedrive-files) |
| Google Drive | 30 días en papelera; vaciada, un administrador de Workspace tiene 25 días | [Usuario](https://support.google.com/drive/answer/2375102), [Admin](https://support.google.com/a/answer/6052340) |
| Dropbox | 30, 180 o 365 días según plan | [Dropbox](https://help.dropbox.com/account-settings/data-retention-policy) |
| Google Fotos | Fuentes en conflicto: 60 o 30 días para lo sincronizado; comprobar al publicar | [Google](https://support.google.com/photos/answer/6128858), [9to5Google](https://9to5google.com/2026/09/08/google-photos-trash-bin-now-deletes-media-after-30-days-down-from-60-days/) |
| NAS (Synology) | Papelera por carpeta compartida e instantáneas | [Synology](https://www.synology.com/en-global/knowledgebase/DSM/tutorial/Backup/How_do_I_restore_files_deleted_from_Synology_NAS) |

Plazos [resumen]; cambian, así que el texto de la interfaz debe decir "según tu plan".

Además: un borrado en una carpeta sincronizada puede propagarse a la nube; y los "archivos solo en línea" no tienen contenido en el disco: su registro NTFS está, los datos no (reparse point) [sin verificar] → estado propio, no "Sobrescrito".

### Almacenamiento en red (SMB, NAS)

No se puede escanear una carpeta compartida: SMB no da sectores [sin verificar]; y lo borrado por red normalmente no pasa por la papelera local ([Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/1306249/where-do-deleted-files-go-when-i-delete-a-file-fro)) [resumen]. Opciones: papelera o instantáneas del servidor; si no, apagar y leer los discos del NAS (mdadm/Btrfs/ext4: docs 12–15). Para iSCSI, que sí es bloque, sirve como cualquier disco [sin verificar]. **Aviso P1:** al elegir una unidad de red, explicar en vez de no mostrarla.

## 8. Tarjetas y pendrives de capacidad falsa

**Qué es.** Declaran más de lo que tienen; lo escrito más allá se pierde o da la vuelta y pisa lo anterior.

**Detectarlo** con certeza requiere escribir y releer ([F3](https://github.com/AltraMayor/f3), método de H2testw), lo que **destruye datos**; nunca sobre el origen. **Sin escribir** [propuesta, sin verificar]: sospechar si hay archivos con metadatos sanos cuyo contenido es todo `00`/`FF` a partir de un mismo desplazamiento, o bloques repetidos periódicamente con un periodo potencia de dos. Lo escrito fuera de la capacidad real no lo recupera nadie ([Rossmann](https://rossmanngroup.com/counterfeit-sd-cards)) [resumen].

**P0, Aviso:** es un diagnóstico que evita prometer. Probar la tarjeta solo después de recuperar, con F3, fuera de Blueless.

## 9. Sectores de 4 KiB

**Qué es.** Discos 4Kn, y cajas USB que presentan 4096 sobre un disco de 512 (o al revés): al cambiar de caja, la tabla de particiones "desaparece" ([foro CGSecurity](https://forum.cgsecurity.org/phpBB3/viewtopic.php?p=31331), [caso con puente USB](https://owenwalpole.mataroa.blog/blog/recovering-from-usb-bridge-sector-translation/)) [resumen]. Reinterpretar sin escribir lo resuelve.

**Incongruencias con lo hecho** (leído en `crates/core/src/lib.rs`):
1. RF-02 y [05](05-discos-y-windows.md) piden probar 512 y 4096; la rama **GPT lo hace, la MBR no**: multiplica LBA por 512 (línea 240) y reporta `sector_size: 512`. Un disco MBR 4Kn no se abre bien.
2. `probe_len` deduce el tamaño de un dispositivo buscando el último bloque legible: **un sector defectuoso puede recortar el disco en silencio**, contra "no leído ≠ fin". Usar `IOCTL_DISK_GET_LENGTH_INFO` (acceso de lectura [sin verificar]).

**P0.** Prueba: imagen MBR con sectores de 4096.

## 10. Ransomware

Solo vías legítimas; nada de romper cifrado.

1. **Identificar y buscar descifrador** en [No More Ransom](https://www.nomoreransom.org/) (gratuito; no cubre todas las familias). Guardar los cifrados y la nota: puede salir uno después [sin verificar].
2. **Originales borrados:** si la familia escribe una copia cifrada y borra el original, el original puede seguir en espacio libre; si cifra en el sitio, no. TRIM lo anula en SSD ([guía](https://www.cleverfiles.com/how/recover-from-ransomware.html)) [resumen]. El motor actual ya sirve.
3. **Cifrado parcial/intermitente:** muchas familias cifran solo trozos ([arXiv 2510.15133](https://arxiv.org/html/2510.15133v2)) [resumen]. En archivos grandes (discos virtuales, bases de datos) se salva mucho: montar, buscar el NTFS de dentro, o carving ([Sophos](https://www.sophos.com/en-us/blog/extract-data-from-encrypted-vms), leído; sin garantía). El mismo barrido de registros de Blueless aplica.
4. Instantáneas y copias fuera de línea; el ransomware suele borrar las shadow copies [sin verificar].

Reglas [propuesta]: avisar de desconectar de la red y trabajar sobre imagen desde un equipo limpio; detectar contenido de alta entropía donde el tipo no lo admite y dar estado **Cifrado**, nunca "Verificado". Hoy SPEC §7 limita "Cifrado" a "EFS o similar": ampliarlo. **P1.**

## 11. Otros escenarios de pérdida

**Clonación al revés / imagen sobre el disco equivocado.** Lo escrito se perdió; lo que quede fuera del tramo escrito sigue. El daño se concentra al principio (tabla, superbloque, a veces `$MFT`) y las copias de respaldo (GPT, arranque NTFS al final) y el carving salvan el resto ([caso](https://forum.cgsecurity.org/phpBB3/viewtopic.php?p=37722)) [resumen]. Lo que pide Blueless: **varias generaciones** y no dar por buena la tabla actual (ya en el diseño), más un caso de prueba: clonar un disco pequeño sobre otro grande. Los archivos del donante aparecerán mezclados: etiquetar por generación. **P1.**

**Sobrescritura parcial** (reinstalar, copiar encima, formatear y usar). Ya está el estado "Sobrescrito"; falta el caso inverso: archivo **medio** pisado → entregar el tramo válido con mapa de huecos (estado "Parcial", que SPEC §7 define solo como "válido hasta cierto byte o con sectores ilegibles": ampliar a huecos en medio). Entropía/validador deciden qué tramo sirve. **P1.**

**Corte de luz.**
- NTFS dañado, archivos a ceros del tamaño correcto (datos en caché no volcados) [sin verificar]: recuperables solo si hay copia anterior (VSS, temporales). Estado "Sin datos" con motivo. **No ejecutar `chkdsk` antes de imaginar** [sin verificar].
- SSD que aparece con 0 bytes o como `SATAFIRM S11`: la tabla interna del controlador está rota; no hay solución por software, no reiniciar repetidamente ni inicializar ([Rossmann](https://rossmanngroup.com/technical-reference/why-ssd-reports-zero-bytes)) [resumen]. **Aviso P0/P1:** detectar capacidad 0 o nombre de reserva.
- Escritura rasgada: registros MFT con *fixups* inválidos; rescatar lo parcial en vez de descartar el registro [propuesta].

**Disco "no inicializado" y el usuario acepta inicializar o formatear:** cubierto por geometría; añadir aviso en la primera pantalla [propuesta].

**Aún sin mirar:** archivo guardado encima de sí mismo (autorrecuperación de Office, temporales; ver [08](08-fuentes-no-convencionales.md)); deduplicación de Windows Server; discos de Windows Backup/File History como origen.

## 12. Qué cambiar en SPEC (para las conclusiones)

1. §2: filas para teléfono (MTP), unidad de red, capacidad falsa, ransomware, clonación al revés, ópticos.
2. §4 Objetivo: antes de escanear, preguntar "¿mirase papelera/nube/instantáneas?".
3. §5: RF-17 añadir QCOW2 y VDI.
4. §7: ampliar "Cifrado" y "Parcial"; estado para "solo en la nube".
5. Fallos del §9 (código) para el hito 1.
6. Errata menor: [04](04-carving.md) cita "SPEC §10" para la geometría como parámetro; es el §6.
