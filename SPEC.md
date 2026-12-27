# Blueless — Especificación (borrador 4)

Este documento recoge decisiones. El detalle técnico y las fuentes están en [docs/](docs/README.md).

## 1. Visión

Recuperador de datos open source, gratuito y de nivel profesional, tan fácil como Recuva, para **cualquier escenario de pérdida**: recupera lo que sea físicamente posible y explica lo que no.

Principios:
1. **Diagnóstico honesto** antes de gastar el tiempo del usuario.
2. **Listar no es recuperar:** se lee y valida el contenido antes de darlo por disponible.
3. **El origen no se toca al recuperar** (borrar es una función aparte, §5c). Escribir en él solo es posible como paso aparte, explícito, simulado y reversible (ver [inventos](docs/inventos.md) I-1 e I-2).
4. **Sin límites, cuentas, telemetría ni red.**

Ser open source y en Rust no diferencia: ya hay clones así ([06](docs/investigacion/06-competencia.md) §6). La diferencia serán resultados publicados, reconstrucción tras formato y facilidad de uso.

## 2. Escenarios

| Escenario | Qué se puede lograr | Versión |
|---|---|---|
| Borrado, papelera vaciada | Alto si no se sobrescribió | 0.1 |
| Formato rápido | Bueno en HDD sin uso posterior | 0.1 |
| Reinstalación de Windows | Parcial: se pierde lo que el sistema nuevo pisó | 0.1 |
| Arranque dañado, unidad "RAW" | Alto: se deduce la geometría | 0.1 |
| Partición borrada o tabla corrupta | Alto | 0.1 básico, 0.2 completo |
| Versiones anteriores (shadow copies) | Exacto si existe la instantánea | 0.2 |
| Disco con sectores defectuosos | Imagen primero; depende del daño | 0.1 básico, 0.2 por fases |
| Archivos fragmentados sin metadatos | Parcial | 0.2 en adelante |
| Video o foto truncados | Parcial, con reparación | 0.3 |
| ext4 | Desde Linux 5.13 el borrado limpia el nombre: nombres y extensiones se buscan en journal y directorios viejos ([12](docs/investigacion/12-ext.md)) | 0.3 |
| XFS, Btrfs | Según sistema ([14](docs/investigacion/14-btrfs-xfs-zfs.md)); XFS primero | 0.4 |
| LVM, RAID, NAS | Con metadatos sí; sin ellos, por hipótesis ([15](docs/investigacion/15-volumenes.md)) | 0.4 |
| Miembro de RAID o LVM suelto, BitLocker, ReFS | Se detecta y se explica; no se escanea como disco normal | 0.1 |
| ZFS | Árboles de transacciones anteriores | 1.x `[propuesta]` |
| APFS, HFS+, ReFS, Storage Spaces | Según sistema | 1.x |
| BitLocker | Volumen desbloqueado en Windows | 0.1 |
| BitLocker, LUKS, VeraCrypt con la clave del dueño | Se abren y se recuperan como cualquier otro; sin cabecera ni copia, imposible | 0.4 `[propuesta]` |
| Ransomware | Parcial, según la familia: copias borradas, shadow copies | 0.2 |
| Teléfono por cable (MTP) | No da acceso a los bloques: se avisa. La tarjeta SD sí se recupera | 0.1 (aviso) |
| Tarjeta o pendrive de capacidad falsa | Lo escrito más allá de la capacidad real no existe: se avisa | 0.1 (aviso) |
| Papelera de NAS, nube, versiones anteriores | Guía antes de escanear | 0.1 |
| CD, DVD, BD (ISO 9660, UDF) | Alto si el disco se lee | 1.x `[propuesta]` |
| Datos sobrescritos o formato completo (Vista+) | Imposible desde ese volumen | — |
| SSD que ya ejecutó TRIM | El contenido, imposible leyendo el disco. En ext4 pueden quedar nombres y archivos diminutos `[derivado]` | — |
| SSD interno de Mac con T2 o Apple silicon, fuera de su Mac | Imposible, aun con la contraseña ([13](docs/investigacion/13-apple.md)) | — |
| Cifrado sin clave | Imposible | — |
| Fallo mecánico o electrónico | Requiere laboratorio; Blueless lo avisa | — |

## 3. Alcance de v0.1

- Windows 10 y 11, x64.
- NTFS, exFAT, FAT12/16/32.
- Volumen, disco físico o imagen `.img` / `.dd`.
- Borrados, formateados y geometría deducida.
- NTFS comprimido (LZNT1) y nombres originales de la papelera.
- Metadatos más carving de archivos contiguos, fusionados en **un solo resultado**.
- Validadores: JPEG, PNG, PDF, ZIP/OOXML, MP4/MOV.
- GUI y CLI, en español e inglés.

## 4. Experiencia de usuario

1. **Origen:** discos y particiones con nombre, tamaño y tipo; o abrir una imagen.
2. **Objetivo:** "Borré", "Formateé", "No sé"; tipos de archivo; destino. Antes de escanear: "¿Miraste la papelera, la nube y las versiones anteriores?"
3. **Diagnóstico** en lenguaje llano, combinando lo que declara el dispositivo con un muestreo del contenido (el muestreo prevalece). Ningún tipo de disco se da por "sin TRIM": hay HDD SMR que lo tienen.
4. **Resultados en vivo:** árbol, lista y miniaturas; filtros; estado con motivo; recuperar sin esperar.
5. **Reporte:** recuperados, parciales y fallidos.

Reglas: ningún límite descubierto al final; ningún término sin explicar; el usuario no elige modos técnicos; navegable por teclado; el estado no se indica solo con color.

Mascota, colores, iconos y animación: [docs/diseno-visual.md](docs/diseno-visual.md).

## 5. Requisitos funcionales

| ID | Requisito | Versión |
|---|---|---|
| RF-01 | Listar discos y volúmenes, incluidos los sin letra o sin formato | 0.1 |
| RF-02 | Abrir imágenes y detectar particiones MBR/GPT, probando sectores de 512 y 4096 | 0.1 |
| RF-03 | Diagnosticar sistema de archivos, TRIM, BitLocker, tamaño de sector | 0.1 |
| RF-04 | Crear imagen con mapa reanudable compatible con ddrescue, sin reintentos | 0.1 |
| RF-05 | Recuperar borrados en NTFS, exFAT y FAT | 0.1 |
| RF-06 | Reconstruir tras formato, deduciendo la geometría anterior | 0.1 |
| RF-07 | Carving | 0.1 |
| RF-08 | Validar y asignar estado con motivo | 0.1 |
| RF-09 | Resultados en vivo | 0.1 |
| RF-10 | Pausar, guardar, reanudar, reabrir sin reescanear | 0.1 |
| RF-11 | Recuperar conservando ruta y fechas, sin sobrescribir | 0.1 |
| RF-12 | Reporte JSON/CSV con hashes y motivos | 0.1 |
| RF-13 | Deduplicar entre fuentes de evidencia | 0.1 |
| RF-14 | Recuperar desde shadow copies | 0.2 |
| RF-15 | Imagen por fases para discos dañados | 0.2 |
| RF-16 | Reensamblado de fragmentos | 0.2+ |
| RF-17 | E01, VHD/VHDX, VMDK, QCOW2, VDI | 0.2+ |
| RF-18 | Unidad virtual de solo lectura con los hallazgos | 0.2 |
| RF-19 | Reconstrucción en el sitio con plan, simulación y diario (`blueless-writer`): arranque y particiones primero, luego exFAT, FAT32 y NTFS. Tras formato, sin compromiso | 0.3+ |
| RF-20 | Evacuación al mismo disco sobre RF-19, con aceptación explícita del riesgo | 0.4+ |
| RF-22 | Clonado: forense, compacto sin pérdida y solo datos en uso (§5b) | 0.1 forense; 0.2 el resto |
| RF-23 | Imagen reanudable y por pasadas (IM-01 a IM-06) | 0.1 |
| RF-24 | Borrado: rápido, seguro y ceros (§5c) | 0.2 |
| RF-25 | Detectar miembros de RAID o LVM, BitLocker y ReFS, y avisar en vez de tratarlos como disco normal | 0.1 |
| RF-26 | Ningún archivo pegado o mezclado se entrega como bueno: se revisa su estructura y, si dos borrados reclaman los mismos clusters, ambos son dudosos | 0.1 |
| RF-21 | Catálogo de archivos que existieron, con volumen testigo opcional y validación contra miniaturas | 0.2+ |

## 5b. Clonado e imagen

| Modo | Qué copia | Tamaño del resultado | ¿Sirve para recuperar borrados? |
|---|---|---|---|
| **Forense** | Todos los sectores, con SHA-256 y registro de auditoría | El del disco (2 TB) | Sí; es evidencia |
| **Compacta sin pérdida** | Lee todos los sectores; no guarda los ceros y comprime | Lo que no sea cero, borrados incluidos | Sí |
| **Solo datos en uso** | Los clusters que el sistema de archivos marca ocupados, más sus metadatos | Cercano a los datos (200 GB) | **No**: lo borrado queda fuera |

- Los datos no están "en los primeros 200 GB": se reparten por todo el disco. Copiar solo el principio pierde archivos.
- Si el disco se formateó, lo que se quiere recuperar figura como libre: usar **forense** o **compacta**, nunca "solo datos en uso". La interfaz lo impide tras elegir "Formateé".
- La compacta no garantiza ahorro: restos antiguos distintos de cero también ocupan. Se muestra una estimación por muestreo antes de empezar.
- Destino: archivo de imagen o disco. Un disco destino debe ser igual o mayor (salvo "solo datos en uso", que ajusta particiones) y **se sobrescribe entero**.

### Disco con sectores dañados (requisitos, técnicas ya establecidas)

Ver [05](docs/investigacion/05-discos-y-windows.md) §10 (método de ddrescue).

| ID | Requisito |
|---|---|
| IM-01 | **Reanudar** una copia interrumpida desde el mapa, sin releer lo terminado |
| IM-02 | Pasadas: copiar lo sano saltando zonas malas, recortar, raspar y reintentar (número configurable) |
| IM-03 | Granularidad de un sector (512 o 4096 según el disco), sin perder el bloque vecino |
| IM-04 | Saltar zonas lentas, con límite de tiempo por lectura; pasada en sentido inverso |
| IM-05 | Mapa compatible con ddrescue: importar y exportar |
| IM-06 | Probado con errores, lentitud, desconexión y reanudación simulados y, antes de publicar, con un disco realmente dañado |

## 5c. Borrado de discos

| Modo | Qué hace | ¿Se puede recuperar después? |
|---|---|---|
| **Formato rápido** | Sistema de archivos nuevo y vacío | **Sí**; la pantalla lo dice |
| **Formato seguro** | Ceros en todo el volumen, verificación y sistema de archivos nuevo | En HDD, no por software |
| **Ceros** | Ceros en todo el disco físico, incluidas las tablas de particiones; verificación | En HDD, no por software |

No hay formato de bajo nivel ni comandos de firmware.

**SSD, pendrives y tarjetas:** sobrescribir con ceros **no garantiza** el borrado, porque el controlador conserva bloques fuera del alcance del software `[sin verificar]`. Blueless lo avisa y remite a la herramienta del fabricante o al cifrado. La norma vigente es [NIST SP 800-88 Rev. 2](https://csrc.nist.gov/pubs/sp/800/88/r2/final) (2025), que remite las técnicas a IEEE 2883; no se declarará cumplimiento sin revisarlas.

| ID | Requisito |
|---|---|
| BO-01 | Programa aparte (`blueless-disk`); el recuperador no contiene código que borre |
| BO-02 | Prohibido sobre el disco de Windows o el que ejecuta Blueless |
| BO-03 | Muestra modelo, serie, tamaño y contenido detectado; exige escribir la serie para confirmar |
| BO-04 | Desactivado en modo forense y mientras haya una sesión de recuperación sobre ese disco |
| BO-05 | Verificación por lectura e informe (sectores escritos, fallidos, fecha); un sector no escrito se declara |
| BO-06 | Pruebas solo sobre discos virtuales |

## 6. Arquitectura

```
blueless-core
  io/        dispositivos, imágenes, caché, mapa de rangos
  part/      MBR, GPT, búsqueda de particiones
  geometry/  hipótesis y puntuación
  fs/        ntfs, exfat, fat (luego ext, xfs, btrfs)
  carve/     firmas y recorrido
  validate/  un módulo por formato
  session/   SQLite
  export/    escritura segura
blueless-cli
blueless-gui   (egui)
```

Decisiones:
- **Rust**, MIT / Apache-2.0, un `.exe` portable.
- **`BlockSource` apilable** (`len`, `sector_size`, `read_at`), sin método de escritura. La lectura informa por rango: correcto, ilegible o no leído; "cero" y "no leído" nunca se confunden. Permitirá apilar imágenes, RAID y LVM; Btrfs y ZFS necesitan además varias fuentes identificadas, porque reparten los datos dentro del sistema de archivos.
- **La geometría es un parámetro**, con varias hipótesis; nunca se toma solo del sector de arranque.
- **Parsers propios** para NTFS y FAT; las crates existentes sirven como oráculo en las pruebas.
- **Fuentes de evidencia:** cada sistema aporta árbol vivo, restos borrados, journal, barrido y carving; todas terminan en `finding`.
- **Validadores incrementales** desde el primer día (alimentar por bloques, informar hasta dónde es válido, clonar el estado). El reensamblado depende de esto ([04](docs/investigacion/04-carving.md) §2).
- **Concurrencia:** un lector secuencial, varios analizadores, un escritor de sesión, colas acotadas.

## 7. Estados

| Estado | Condición |
|---|---|
| **Verificado** | Ubicación conocida por metadatos, validador completo (o suma del sistema de archivos correcta `[propuesta]`) y sin conflicto. Compartir bloques con un clon o instantánea del mismo dato no es conflicto |
| **Probable** | Sin validador, ubicación supuesta, o **reensamblado sin sumas de control** |
| **Parcial** | Válido solo hasta cierto byte, o con sectores ilegibles |
| **Sin comprobar** | No se pudo leer el mapa de espacio libre |
| **Dudoso** | Hay fragmentos o versiones que se contradicen |
| **Incompleto** | Faltan fragmentos o el tamaño no es creíble |
| **No soportado** | Comprimido o con *reparse point* que aún no se sabe leer |
| **Sobrescrito** | Clusters reasignados o contenido incompatible |
| **Sin datos** | La zona lee ceros donde el formato no los admite (TRIM o borrado) |
| **Cifrado** | Sin clave: por archivo (EFS) o por volumen, que se informa en el diagnóstico porque no se ven ni los nombres |

Un JPEG empalmado que solo "decodifica" nunca es Verificado. Un archivo legítimo de ceros no se marca sin mirar su tipo. Cada estado muestra su motivo; se indica cuando el formato no tiene sumas de control.

## 8. Modelo de datos (sesión SQLite)

```sql
source(id, kind, path, serial, size, sector_size, fingerprint);
scan(id, source_id, kind, last_offset, status);
volume(id, scan_id, fs, start_offset, cluster_size, generation, score);
finding(id, volume_id, origin, object_id, generation, parent_id, name?, path?, size?,
        created_at?, modified_at?, type, state, reasons, resident_data, hash);
extent(finding_id, seq, source_id, offset, length, sparse, transform);
range_status(source_id, offset, length, status);
```

Pendiente antes de 0.2: varios nombres candidatos por hallazgo, extensiones comprimidas, contenedores con varios volúmenes (APFS) y ensamblajes de RAID. Las claves y contraseñas nunca se guardan.

Varias fuentes por origen. Nombre, ruta y tamaño pueden faltar. Generaciones distintas nunca se mezclan en un árbol.

## 9. CLI

```
blueless list
blueless diagnose <origen>
blueless image <origen> --out <img> --map <mapa>
blueless scan <origen> --session <s> [--formatted] [--deep] [--types jpg,pdf] [--json]
blueless show <s> [--state verified] [--filter <patrón>] [--json]
blueless recover <s> --out <carpeta> [--state verified,probable]
```

Salidas: 0 correcto, 1 error, 2 uso, 3 permisos, 4 destino inseguro, 5 con fallos.

## 10. Seguridad

| ID | Requisito |
|---|---|
| RS-01 | El handle de datos del origen se abre solo con `GENERIC_READ` |
| RS-02 | Destino, sesión, imagen y temporales en otro disco físico (incluidos VHD montados, `subst`, Storage Spaces); si no se puede saber, se bloquea. Única excepción: RF-19 y RF-20 |
| RS-03 | Todo lo leído es hostil: sin `unsafe` en parsers, sin `unwrap` sobre datos de disco, límites, *fuzzing* |
| RS-04 | Nombres saneados contra rutas y nombres reservados |
| RS-05 | No abrir ni ejecutar recuperados; vista previa solo de imágenes con límites |
| RS-06 | Sin red ni telemetría |
| RS-07 | Toda escritura en el origen exige escaneo completo, simulación verificada y diario de deshacer en otro medio; el modo forense la desactiva |

- **SMART:** leer los datos en ATA/USB exige abrir con escritura. v0.1 usa solo vías que no la piden (consulta en NVMe, predicción de fallo) y si no, informa "no disponible".
- **BitLocker:** se escanea el volumen desbloqueado, no el disco físico (pendiente de verificar).
- Windows puede escribir en discos montados: para casos valiosos se recomienda trabajar sobre imagen.

### Requisitos forenses

Detalle en [10](docs/investigacion/10-forense.md) §5 (FO-01 a FO-18). En v0.1:

- SHA-256 de la imagen (con comando `verify`) y de cada archivo recuperado.
- Registro de auditoría solo-añadir, encadenado por hash.
- Determinismo: misma imagen, versión y opciones dan el mismo resultado.
- Procedencia por hallazgo, distinguiendo lo leído de lo inferido.
- Informe con limitaciones y lo no examinado.
- Modo forense: desactiva RF-19 y RF-20.

Se podrá decir "probado con los casos de NIST", no "certificado".

## 11. Calidad

Comparación con coincidencia **exacta (SHA-256)** contra Recuva, PhotoRec, Windows File Recovery, DMDE Free y `tsk_recover`, publicada con sus derrotas. Base: casos DFR-01 a 17 de NIST y los casos de cada documento de investigación, con formatos hechos **desde Windows**.

| ID | Criterio |
|---|---|
| CA-01 | ≥ 99 % de borrados intactos con metadatos, bit a bit |
| CA-02 | ≥ 99 % de los "Verificado" idénticos al original |
| CA-03 | Tras formato rápido sin uso en HDD, ≥ 90 % de los contiguos con metadatos supervivientes, con ruta |
| CA-04 | El hash de la imagen de origen no cambia |
| CA-05 | 24 h de *fuzzing* sin *panic* |
| CA-06 | 0 "Verificado" sobre datos aleatorios |
| CA-07 | Persona sin conocimientos recupera una carpeta borrada en ≤ 5 pantallas |

Metas de rendimiento (sin medir): primer resultado < 5 s; barrido ≥ 80 % de la velocidad secuencial; RAM < 512 MB con 4 TB; pérdida máxima de 10 s al reanudar.

## 12. Hitos

| # | Entrega | Salida |
|---|---|---|
| 0 | **Experimentos**: borrar y formatear VHD y un disco real desde Windows, volcar antes y después | Confirmar o corregir los supuestos de §14 |
| 1 | `io`, imágenes, NTFS borrados, CLI | CA-01 NTFS |
| 2 | Geometría y NTFS formateado | CA-03 |
| 3 | exFAT y FAT | CA-01, CA-03 |
| 4 | Discos reales, `image`, diagnóstico, protecciones | RS-01, RS-02 |
| 5 | Validadores, estados, carving | CA-02, CA-06 |
| 6 | GUI y sesiones | CA-07 |
| 7 | Comparación pública, firma, **0.1** | CA-05 |

Después: **0.2** shadow copies, discos dañados, fragmentos (JPEG), particiones perdidas; **0.3** ext4, reparación de MP4; **0.4** LVM, RAID, XFS, Btrfs, cifrados con clave; **1.x** APFS y HFS+ (leídos desde Windows), ReFS, Storage Spaces, ZFS; aparte, ejecutar Blueless en Linux y macOS.

## 13. Distribución

Ejecutable firmado. La firma EV ya no evita el aviso de SmartScreen; Azure Artifact Signing para particulares está limitado a EE. UU. y Canadá; SignPath ofrece firma a proyectos open source ya publicados ([05](docs/investigacion/05-discos-y-windows.md) §14).

## 14. Supuestos por verificar (hito 0)

1. Qué sobrescribe exactamente un formato rápido de Windows en NTFS, exFAT y FAT32.
2. Si cambiar tamaño de cluster o inicio de partición explica los archivos que se listan y no se pueden recuperar.
3. TRIM en exFAT/FAT32, pendrives, SD y cajas USB.
4. Palabra alta del cluster puesta a cero al borrar en FAT32 desde Windows 11.
5. Disponibilidad del nombre "Blueless".
