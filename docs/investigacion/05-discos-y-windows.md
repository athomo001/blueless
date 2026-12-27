# 05 — Discos y Windows: referencia de implementación

Investigado el 2026-12-26; segunda ronda de verificación el mismo día (páginas completas en Markdown y cabeceras del SDK). Para usar meses después: antes de programar contra una estructura o IOCTL, abrir la URL citada.

**Cómo leer las marcas**

- Sin marca + enlace: leído en la página (el lector web a veces resume; no es cita literal).
- **[vía buscador]**: solo visto en el resumen del buscador; abrir la fuente antes de confiar.
- **[sin verificar]**: de memoria o deducción propia. Verificar contra especificación o hardware.
- **[SDK]**: leído en las cabeceras del Windows SDK 10.0.26100.0 instalado (`winioctl.h`, `ntddscsi.h`, `ntdddisk.h`, `nvme.h`, `winerror.h`).
- *secundaria*: leído, pero no es la especificación del fabricante (Wikipedia, Keramics, libyal, kernel Linux).

**Licencias:** ddrescue, TestDisk y smartmontools son GPL. Aquí solo hay ideas, comportamiento documentado y formatos. No copiar su código. Las especificaciones de libyal están bajo GFDL (texto), sirven como referencia de formato.

## Índice

1. Acceso crudo · 2. Identificar dispositivos · 3. Protección del origen · 4. VSS · 5. TRIM · 6. SMART · 7. USB · 8. SMR · 9. BitLocker · 10. Discos con fallos · 11. Particiones perdidas y RAW · 12. Imágenes · 13. Formato completo · 14. Firma y SmartScreen · 15. Implicaciones · 16. Casos de prueba · 17. Fuentes fallidas y huecos · 18. Especificación de la capa io en Windows · 19. Experimentos que lo cierran

---

## 1. Acceso crudo en Windows

### 1.1 Rutas y requisitos de `CreateFileW` [CF]

| Objetivo | Ruta |
|---|---|
| Disco físico | `\\.\PhysicalDriveN` (desde 0) |
| Volumen | `\\.\X:` sin barra final (`\\.\X:\` abre el directorio raíz, no el volumen), o `\\?\Volume{GUID}` **sin** barra final (`CreateFile` trata la barra como directorio raíz; las funciones de volumen devuelven y exigen la barra) [NAMING] |

Para acceso directo [CF]:
- Privilegios de administrador.
- `dwCreationDisposition = OPEN_EXISTING`.
- Al abrir un volumen: `dwShareMode` debe incluir `FILE_SHARE_WRITE` (se refiere a compartir, no a pedir escritura). Usar `FILE_SHARE_READ | FILE_SHARE_WRITE`.
- `dwDesiredAccess = 0` permite consultar atributos del dispositivo sin acceder a sus datos [CF].
- Para leer los últimos sectores de un volumen hace falta `FSCTL_ALLOW_EXTENDED_DASD_IO` [CF] [LEN]: el driver del sistema de archivos deja de comprobar límites y manda la E/S al driver de dispositivo, que sigue fallando fuera de la partición [EXTDASD]. Da acceso a clústeres sobrantes entre el último útil y el fin de partición [EXTDASD]. Que la copia de arranque NTFS caiga ahí sigue **[sin verificar]** (experimento E-01).
- Volumen de un fichero o letra → disco físico: `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` (número de disco y offset por extensión; un volumen puede abarcar varios discos) [CF].

### 1.2 Alineación y tamaños de sector [BUF]

- Los handles de volumen pueden ser no cacheados aunque no se pida; Microsoft recomienda abrirlos con `FILE_FLAG_NO_BUFFERING` y cumplir sus reglas [CF].
- Offset y longitud: múltiplos del tamaño de sector. Dirección del buffer: alineada al sector **físico** ("según el disco, puede no exigirse"); Microsoft recomienda alinear toda la E/S al físico [BUF].
- Sector lógico: unidad de direccionamiento. Físico: unidad real de lectura/escritura (512e = 512 lógico / 4096 físico) [BUF].
- `IOCTL_DISK_GET_DRIVE_GEOMETRY` da el lógico; el físico sale de `IOCTL_STORAGE_QUERY_PROPERTY` → `STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR.BytesPerPhysicalSector` [BUF].
- `VirtualAlloc` alinea a página (4096 en x64), suficiente en casi todos los casos [BUF]. CD-ROM usa sectores de 2048 [BUF].
- Tamaño total: `IOCTL_DISK_GET_LENGTH_INFO` (disco, volumen o partición) [LEN]; exige handle con acceso de lectura (`FILE_READ_ACCESS`) [SDK]. `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` también devuelve el tamaño (`DiskSize`, "siempre correcto") y funciona sin acceso (`FILE_ANY_ACCESS`) [SDK] [GEOM].

En Rust: `std::os::windows::fs::FileExt::seek_read(buf, offset)` existe y mueve el cursor del archivo [RSFE]; sirve para prototipo con `OpenOptions` + `custom_flags`. Que `metadata().len()` no sirva para dispositivos sigue **[sin verificar]**. Para la implementación real (timeouts) usar `ReadFile` solapado, §18.

### 1.3 Qué restringe Windows al escribir (Blueless no escribe en el origen)

Desde Vista, escribir en un volumen montado o en sectores de disco que pertenezcan a él falla salvo bloqueo/desmontaje, RAW, sectores de arranque o zonas fuera del sistema de archivos [WF]. La restricción documentada es de **escritura**; la lectura cruda de un volumen montado funciona (**[sin verificar]** como garantía formal). Consecuencia: el origen montado puede cambiar mientras se lee.

### 1.4 Bloqueo y desmontaje

`FSCTL_LOCK_VOLUME` [LOCK]:
- Falla si hay archivos abiertos, o si es el volumen de sistema o tiene archivo de paginación.
- Antes de bloquear, el sistema **vacía la caché al volumen** (es decir, escribe en el origen lo pendiente).
- Se mantiene hasta `FSCTL_UNLOCK_VOLUME` o cerrar el handle (también si el proceso muere).
- El handle se abre con `FILE_SHARE_READ | FILE_SHARE_WRITE`.
- NTFS trata un volumen bloqueado como desmontado.

`FSCTL_DISMOUNT_VOLUME` no comprueba archivos abiertos, y sin bloqueo previo cualquier proceso puede volver a montar [LOCK].

Patrón propuesto: intentar lock; si falla, continuar sin él y avisar "el volumen está en uso; puede cambiar durante el escaneo". No forzar desmontaje.

### 1.5 Bitmap de clusters

`FSCTL_GET_VOLUME_BITMAP` devuelve un bit por cluster (1 = ocupado); es una foto que puede quedar obsoleta al instante; requiere handle de volumen abierto con cualquier acceso (solo administradores); el LCN inicial puede redondearse hacia abajo [BITMAP]. Solo vale para el sistema de archivos **montado** actual: para volúmenes formateados o RAW hay que leer las estructuras en disco. Preferir `$Bitmap`/FAT leídos en crudo, que además funciona con imágenes (decisión de diseño).

---

## 2. Identificar dispositivos

`IOCTL_STORAGE_QUERY_PROPERTY` + `StorageDeviceProperty` → `STORAGE_DEVICE_DESCRIPTOR` [SDD]: `RemovableMedia`, `BusType`, offsets (desde el inicio de la estructura) a cadenas ASCII de fabricante, producto, revisión y **número de serie** (0 = no existe). Pedir primero `STORAGE_DESCRIPTOR_HEADER` para saber el tamaño.

| Dato | Cómo |
|---|---|
| Tipo de bus | `BusType` [SDD] → `STORAGE_BUS_TYPE` [BUS]: Unknown=0, Scsi=1, Atapi=2, Ata=3, 1394=4, Ssa=5, Fibre=6, Usb=7, RAID=8, iScsi=9, Sas=10, Sata=11, Sd=12, Mmc=13, Virtual=14, FileBackedVirtual=15, Spaces=16, Nvme=17, SCM=18, Ufs=19 |
| HDD o SSD | `StorageDeviceSeekPenaltyProperty` → `DEVICE_SEEK_PENALTY_DESCRIPTOR.IncursSeekPenalty` [SEEK] [CHEN]. En volúmenes sobre varios discos, comprobar disco a disco [CHEN]. Puentes USB pueden fallar la consulta **[sin verificar]** → mostrar "desconocido" |
| Particiones que ve Windows | `IOCTL_DISK_GET_DRIVE_LAYOUT_EX` **[vía buscador]** [DISKIOCTL] |
| Mismo disco físico (origen vs destino) | `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` [EXT]; `IOCTL_STORAGE_GET_DEVICE_NUMBER` → `STORAGE_DEVICE_NUMBER {DeviceType, DeviceNumber, PartitionNumber}` [DEVNUM] [DEVNUMS] |

El número de dispositivo solo se garantiza hasta que se retire el dispositivo o se reinicie el sistema [DEVNUM]: la sesión debe identificar el origen por serie + tamaño + huella de contenido.

---

## 3. Protección del origen

Windows puede escribir en una unidad montada (journal, índices, `System Volume Information`, TRIM programado) **[sin verificar]**. Opciones:

1. `IOCTL_DISK_SET_DISK_ATTRIBUTES` con `SET_DISK_ATTRIBUTES`: `DISK_ATTRIBUTE_OFFLINE` (0x1), `DISK_ATTRIBUTE_READ_ONLY` (0x2), `AttributesMask` elige cuáles cambian, `Persist` los conserva tras reiniciar; Windows 7+ [SETATTR]. **Exige handle con lectura y escritura** [SDK], distinto del handle de datos. Manual: `diskpart` → `attributes disk set readonly` [DPATTR].
   - Cambia configuración del sistema: pedir confirmación, usar `Persist = FALSE` y restaurar. Comportamiento en el disco del sistema y en extraíbles: **[sin verificar]** (E-05).
2. `diskpart` → `automount disable`: solo impide montar volúmenes básicos y dinámicos **nuevos** [AUTOMOUNT]; no protege uno ya montado. El registro `StorageDevicePolicies\WriteProtect` para USB: **[sin verificar]**, sin documentación oficial hallada.
3. Ninguna de estas es un bloqueador de escritura por hardware **[sin verificar]**.

---

## 4. Volume Shadow Copy (VSS)

- El proveedor del sistema usa copy-on-write: antes de completar una escritura en el volumen, el bloque anterior se copia al área de diferencias ("diff area"), que puede estar en el mismo u otro volumen. Las instantáneas son de solo lectura [VSS].
- Cada instantánea tiene un objeto de dispositivo (`Win32_ShadowCopy.DeviceObject` [SHADOW]) y puede exponerse como dispositivo montado de solo lectura [VSSEXP]. La forma `\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopyN` **[vía buscador]**. Listado: `vssadmin list shadows` (con `/for=X:`) [VSSADM].
- Borrar las copias elimina los puntos de restauración **[vía buscador]** [VSSADM].

Uso para recuperación **[sin verificar]**:
- Es la fuente **más fiable** cuando existe: el archivo borrado o sobrescrito puede estar íntegro en una instantánea anterior. Funciona incluso en SSD con TRIM para los bloques que se copiaron al diff area (no está garantizado que VSS preserve bloques liberados y recortados: probar).
- Enumerar con WMI `Root\CIMV2`, `Win32_ShadowCopy.DeviceObject` [SHADOW]; requiere administrador **[sin verificar]**.
- Se puede abrir el dispositivo como volumen y pasarle el mismo parser NTFS, o recorrerlo con la API de archivos.
- **Nunca** crear una instantánea del origen: crearla escribe en disco.
- Sin formateo: tras formatear el volumen las instantáneas dejan de ser accesibles por Windows; restos del diff area podrían tallarse.
- Los extraíbles FAT/exFAT no tienen instantáneas.

---

## 5. TRIM

### 5.1 Semántica

- TRIM/UNMAP notifica al dispositivo los clusters liberados [FSUTIL]. Activo por defecto en NTFS y ReFS v1; ReFS v2 desactivado; si el dispositivo declara no soportarlo, no se envían notificaciones [FSUTIL]. La página oficial **no menciona FAT32 ni exFAT**.
- Consulta: `fsutil behavior query DisableDeleteNotify` (**0 = TRIM activo**, 1 = desactivado) [FSUTIL]. Desactivarlo afecta a futuros borrados, no revierte nada ya enviado **[vía buscador]** [TRIMVENDOR].
- Lo que devuelve un bloque recortado depende del dispositivo. ATA: soporte TRIM = palabra 169 bit 0 (y versión ≥ 7); ceros garantizados tras TRIM = además palabra 69 bits 14 y 5 (máscara 0x4020) [ATABITS] (*secundaria*: kernel Linux, no el estándar T13). NVMe: `DLFEAT` (byte 33 de Identify Namespace), bits 2:0: 0 = no informado, 1 = ceros, 2 = unos [SDK]. Sin garantía, un bloque recortado puede devolver datos viejos durante un tiempo: **leer siempre, no predecir**.

### 5.2 Por tipo de medio

| Medio | Expectativa | Fuente |
|---|---|---|
| SSD interno SATA/NVMe + NTFS | Recorte casi inmediato; borrados normalmente irrecuperables | [FSUTIL] + **[sin verificar]** |
| SSD + FAT32/exFAT | Sin documento oficial. Indicios de que Windows no hace TRIM **[vía buscador]** [SANDISK] [TRIMGIST]; `Optimize-Volume` no hace nada en "Removable FAT" [OPTVOL] (no dice nada del borrado). **Probar (E-03)** antes de afirmarlo en la UI | |
| SSD externo USB | Posible si el puente usa UASP y soporta UNMAP; fuentes contradictorias sobre si es automático al borrar **[vía buscador]** [PLUG] [TRIMUSB]. También puede hacerlo "Optimizar unidades" | |
| Pendrive y tarjeta SD/microSD | El fabricante indica que no soportan TRIM en Windows **[vía buscador]** [SANDISK]; TRIM se ignora en lectores USB **[vía buscador]** [SDFMT] | |
| SD en lector nativo (SDBus) | SD tiene comandos discard/erase; el comportamiento depende de la tarjeta **[vía buscador]** [SDERASE]. Cámaras y móviles pueden borrar al formatear **[sin verificar]** | |
| HDD SMR | Puede soportar TRIM (ver §8) | |
| HDD CMR | Sin TRIM **[sin verificar]** como regla general | |

### 5.3 Detección

1. `StorageDeviceTrimProperty` → `DEVICE_TRIM_DESCRIPTOR { Version, Size, TrimEnabled }`, Windows 7+ [TRIMD]. Indica TRIM habilitado para el dispositivo; **no** que un sector concreto haya sido recortado.
2. Seek penalty (§2). No usar TRIM como sustituto de "es SSD": pueden discrepar **[vía buscador]** [OSRSSD].
3. Política del sistema (`DisableDeleteNotify`), solo relevante si el borrado ocurrió en este PC (deducción). `format` envía TRIM por defecto y `/NoTrim` lo evita [FORMAT]: en un SSD que declare TRIM, un formato rápido hecho por Windows puede haberlo descartado todo.
4. **Evidencia real (la que manda):** tomar los runs de archivos borrados hallados en metadatos y leerlos. Si casi todos son 0x00 (o 0xFF) pero sus entradas indican formatos con firma (JPEG, ZIP...), declarar "contenido descartado" con la proporción medida. Muestrear además espacio libre.

Semáforo: TRIM soportado → ámbar "probable"; muestreo confirma ceros → rojo. Nunca prohibir el escaneo: los archivos residentes en la MFT y los metadatos sobreviven **[sin verificar]**.

---

## 6. SMART desde Windows

### 6.1 NVMe (vía oficial) [NVME]

`IOCTL_STORAGE_QUERY_PROPERTY`, Windows 10+:
- `PropertyId = StorageDeviceProtocolSpecificProperty` (o `StorageAdapter...` para el controlador), `QueryType = PropertyStandardQuery`.
- En `AdditionalParameters`, `STORAGE_PROTOCOL_SPECIFIC_DATA`: `ProtocolType = ProtocolTypeNvme`, `DataType = NVMeDataTypeLogPage`, `ProtocolDataRequestValue = NVME_LOG_PAGE_HEALTH_INFO`, `ProtocolDataOffset = sizeof(STORAGE_PROTOCOL_SPECIFIC_DATA)`, `ProtocolDataLength = sizeof(NVME_HEALTH_INFO_LOG)` (mínimo 512).
- Respuesta: `STORAGE_PROTOCOL_DATA_DESCRIPTOR`; validar `Version`, `Size`, offset y longitud [NVME].
- Identify: `NVMeDataTypeIdentify`.
- `NVME_HEALTH_INFO_LOG` (512 bytes) [SDK]: `CriticalWarning` (bits: 0 poco repuesto, 1 temperatura, 2 fiabilidad degradada, 3 solo lectura, 4 fallo de respaldo volátil), `Temperature[2]` (Kelvin), `AvailableSpare`, `AvailableSpareThreshold`, `PercentageUsed`, y contadores de 16 bytes `PowerOnHours`, `UnsafeShutdowns`, `MediaErrors`.

### 6.2 ATA/SATA

- Vías: `IOCTL_STORAGE_PREDICT_FAILURE` → `STORAGE_PREDICT_FAILURE {DWORD PredictFailure; BYTE VendorSpecific[512]}` [PREDICT]; es `FILE_ANY_ACCESS`, **no necesita escritura** [SDK]; falla con `STATUS_INVALID_DEVICE_REQUEST` si el disco no lo soporta [PREDICT]. `SMART_RCV_DRIVE_DATA` y ATA pass-through (`SMART_CMD` B0h, `READ_ATTRIBUTES` D0h, cilindro 4Fh/C2h) exigen lectura **y escritura** [SDK].
- `IOCTL_ATA_PASS_THROUGH`: no requiere administrador pero sí acceso de lectura/escritura, y debe ser síncrono; pensado para transferencias < 16 KB [ATAPT]. `IOCTL_SCSI_PASS_THROUGH_DIRECT` declara `FILE_READ_ACCESS | FILE_WRITE_ACCESS` [SDK]. Buffer alineado según `STORAGE_ADAPTER_DESCRIPTOR.AlignmentMask` [SPTD].
- Atributos que Backblaze usa como señal de fallo: 5, 187, 188, 197, 198 (valor bruto > 0 → investigar); no todos los fabricantes los reportan **[vía buscador]** [BB]. Nombres habituales (5 reasignados, 197 pendientes, 198 incorregibles) **[sin verificar]**.

### 6.3 USB

SMART solo si el puente ofrece pass-through: estándar SAT (ATA PASS-THROUGH 12 o 16; 48 bits exige el de 16) o comandos propietarios (JMicron, ASMedia, Realtek; también para NVMe en caja USB); hay puentes con SAT incompleto que fallan **[vía buscador]** [SMUSB] [SMTICKET]. No replicar la tabla de smartmontools (GPL); v0.1: "SMART no disponible por USB" es respuesta válida.

---

## 7. Puentes USB

- Algunos gabinetes presentan discos de más de ~2 TB con sectores lógicos de **4096** aunque el disco use 512. La tabla de particiones queda escrita en unidades de 4K; al conectar el disco por SATA (o a otro gabinete) "desaparecen" las particiones. Varía por firmware **[vía buscador]** [BRIDGE] [SABRENT].
  - Regla de implementación: si no hay GPT/MBR coherente, **reinterpretar** la tabla con 512 y con 4096 (LBA×tamaño) y validar contra la firma del sistema de archivos en cada offset. No asumir que el sector del dispositivo es el que se usó al particionar.
- Otros riesgos **[sin verificar]**: capacidad truncada a 2 TiB en puentes antiguos; un sector defectuoso puede colgar el puente y desconectar el dispositivo; el puente oculta SMART, serie real y TRIM; cifrado por hardware en algunos discos externos (al extraer el disco de la caja los datos son ilegibles).

---

## 8. SMR

Todo de fuentes comerciales de recuperación, **[vía buscador]**, tratar como indicio:
- Los SMR de consumo son normalmente *drive-managed*: el host los ve como discos normales [SMRW] [SMRR].
- Algunos soportan TRIM; en ellos los sectores recortados desaparecen de la tabla de traducción y se leen como ceros aunque sigan en el plato [SMRR]. No todos declaran TRIM [SMRML].
- La recolección en segundo plano puede degradar las opciones mientras el disco siga encendido [SMRN].

Implicación: **un HDD no implica "sin TRIM"**. Usar `TrimEnabled` también en discos con seek penalty.

---

## 9. BitLocker

### 9.1 Firma en disco [BDE]

| Variante | Offset 0 | Offset 3 (8 bytes) |
|---|---|---|
| Vista | `EB 52 90` | `-FVE-FS-` |
| 7 y posteriores | `EB 58 90` | `-FVE-FS-` |
| To Go (FAT) | `EB 58 90` | `MSWIN4.1` |

- Fin de sector `55 AA`. En 7+: GUID identificador en offset 160 y tres offsets de bloques de metadatos FVE en 176/184/192 (relativos al volumen). To Go: GUID en 424, offsets en 440/448/456 [BDE]. **To Go no se distingue por la firma**: comprobar el GUID.

### 9.2 Estado desde Windows

- WMI `Root\CIMV2\Security\MicrosoftVolumeEncryption`, clase `Win32_EncryptableVolume`:
  - `GetProtectionStatus`: 0 sin protección (sin cifrar, parcialmente cifrado **o clave en claro en el disco**), 1 protegido, 2 desconocido (p. ej. bloqueado) [BLPROT].
  - `GetLockStatus`: 0 accesible, 1 bloqueado [BLLOCK]. **Es la consulta que necesita Blueless antes de leer.**
  - `GetConversionStatus` (descifrado, cifrado, en curso, pausado) **[vía buscador]** [BLWMI].
  - Suspender no descifra: guarda la clave maestra protegida con una clave en claro [BLFAQ]. `manage-bde -status` muestra el estado y `manage-bde -unlock D: -recoverypassword …` desbloquea [BLOPS]. Que todo esto requiera administrador: **[sin verificar]**.

### 9.3 Comportamiento de lectura **[sin verificar]**

- Volumen desbloqueado leído por `\\.\X:` → datos **descifrados** (el filtro `fvevol.sys` actúa en la capa de volumen).
- El mismo rango leído por `\\.\PhysicalDriveN` → **cifrado**. Por tanto, escanear BitLocker siempre por el handle de volumen.
- Una imagen del disco físico contiene datos cifrados: requiere desbloquearla (montarla) o descifrado propio (fuera de alcance).
- Volumen bloqueado: la lectura falla; pedir desbloqueo desde Windows.
- Formatear un volumen BitLocker destruye los metadatos de clave: lo anterior suele ser irrecuperable incluso con la contraseña. Verificar antes de ponerlo en la UI.
- Con `Used Disk Space Only` solo se cifra lo ocupado al activarlo [BLFAQ]; el espacio libre puede contener datos en claro o basura no coherente (deducción).

---

## 10. Discos con fallos (fuera de v0.1; diseñar el mapa desde ya)

### 10.1 Algoritmo de GNU ddrescue 1.30 [DDR] (solo ideas)

Estados de bloque: no probado → no recortado → no raspado → sector malo / terminado.

| Fase | Qué hace |
|---|---|
| 1. Copying | Hasta 4 pasadas en bloques grandes. 1 y 2 en direcciones opuestas: ante fallo marca el bloque "no recortado" y **salta** (también salta zonas lentas); 3 y 4 leen lo saltado por lento. De la 2 a la 4 se abandona el resto del bloque tras el primer error. La dirección se invierte en cada pasada |
| 2. Trimming | Sector a sector desde los bordes de los bloques fallidos (primero los contiguos a datos buenos) hasta topar con error |
| 3. Sweeping | Lee lo no probado que se saltó por errores, sin saltos, recortando si hace falta |
| 4. Scraping | Hacia delante, sector a sector, lo que queda sin raspar |
| 5. Retrying | Opcional (por defecto 0): reintenta sectores malos N pasadas, alternando dirección, una vez por pasada |

(La versión 1.28 describía 4 fases y hasta 5 pasadas de copia [DDR128]: el algoritmo evoluciona.)

Parámetros [DDR]:
- Cluster de copia: 64 KiB por defecto (`-c`).
- Salto en fase 1 (`-K`): se **duplica** con cada error o lectura lenta, hasta el máximo (por defecto 1 % de la entrada), y vuelve al inicial al leer bien. Inicial por defecto: tamaño/32768, mínimo 64 KiB; 0 desactiva el salto. Cada sector se intenta como mucho dos veces antes de los reintentos.
- Velocidad mínima (`-a`): por debajo se salta en las 2 primeras pasadas; 0 = 1/10 de la media.
- Timeout desde la última lectura buena (`-T`): infinito por defecto.
- Dirección inversa (`-R`), unidireccional (`-u`), dominio limitado por otro mapfile (`-m`).

Consejos del manual [DDR]: nunca rescatar una partición montada en lectura-escritura; mejor ni montada en solo lectura; **nunca reparar el sistema de archivos de un disco con errores de E/S**.

### 10.2 Formato mapfile [DDR]

Texto: comentarios `#`, una línea de estado (`posición  estado  pasada`) y una lista de bloques `posición tamaño estado`, contiguos y sin solaparse. Números en decimal, hex u octal; `current_pass` solo decimal. Ejemplo del manual:

```
# Mapfile. Created by GNU ddrescue version 1.30
# Command line: ddrescue -d -c18 /dev/fd0 fdimage mapfile
# Start time:   2015-07-21 09:37:44
# Current time: 2015-07-21 09:38:19
# Copying non-tried blocks... Pass 1 (forwards)
# current_pos  current_status  current_pass
0x00120000     ?               1
#      pos        size  status
0x00000000  0x00117000  +
0x00117000  0x00000200  -
0x00117200  0x00001000  /
0x00118200  0x00007E00  *
0x00120000  0x00048000  ?
```

| Estado actual | Significado | | Estado de bloque | Significado |
|---|---|---|---|---|
| `?` | copiando | | `?` | no probado |
| `*` | recortando | | `*` | fallido, sin recortar |
| `%` | barriendo | | `/` | fallido, sin raspar |
| `/` | raspando | | `-` | sector malo |
| `-` | reintentando | | `+` | terminado |
| `F` | rellenando | | | |
| `G` | generando mapfile | | | |
| `+` | terminado | | | |

El mapfile se guarda periódicamente (con `.bak`) y al interrumpir, para reanudar [DDR] [DDR128].

### 10.3 Errores y tiempos en Windows

- Timeout: `HKLM\System\CurrentControlSet\Services\Disk\TimeoutValue`, 1–255 s; **10 s** si no existe. Desde Windows 8 manda el `IoTimeoutValue` del miniport si lo define [TO2].
- Tras agotar el tiempo, la clase de disco reintenta la operación 8 veces, cada una con timeout completo [EV154] (el artículo trata de tramas FC perdidas): con 10 s, **una lectura mala puede bloquear ~90 s** (deducción).
- Eventos 153 (reintento) y 129 (reset) **[vía buscador]** [DISKERR].
- Códigos (número y nombre [SYSERR] [SDK]): 5 ACCESS_DENIED, 19 WRITE_PROTECT, 21 NOT_READY, 23 CRC, 27 SECTOR_NOT_FOUND, 31 GEN_FAILURE, 87 INVALID_PARAMETER, 121 SEM_TIMEOUT, 433 NO_SUCH_DEVICE, 995 OPERATION_ABORTED, 1117 IO_DEVICE, 1167 DEVICE_NOT_CONNECTED. **Cuál devuelve realmente un disco enfermo o un USB desconectado: [sin verificar]** (E-07).
- `ReadFile` no tiene parámetro de timeout: usar E/S solapada + `GetOverlappedResultEx(ms)` + `CancelIoEx`. `CancelIoEx` solo **marca** la cancelación: la operación puede completarse igual, y no se puede reutilizar `OVERLAPPED` ni buffer hasta que termine [CANCEL]. Si el comando ya enviado al disco se aborta: **[sin verificar]**. No cambiar `TimeoutValue` del usuario.

---

## 11. Particiones perdidas y discos RAW

### 11.1 MBR [MBR]

Sector 0: código 0x000–0x1BD; firma de disco en 0x1B8; 4 entradas de 16 bytes en 0x1BE; `55 AA` en 0x1FE. Entrada: estado (0), CHS inicio (1–3), tipo (4), CHS fin (5–7), **LBA inicial (8–11)**, **nº de sectores (12–15)**, little-endian. Límite 2 TiB con sectores de 512. Extendidas: cadena de EBR; en cada uno la 1.ª entrada apunta a la partición lógica **relativa a ese EBR** y la 2.ª al siguiente EBR **relativo al inicio de la extendida** (ceros en el último) [EBR] (*secundaria*). Detectar bucles.

### 11.2 GPT [GPT]

- MBR protector con tipo `EE` en LBA 0.
- Cabecera primaria en LBA 1; copia en el **último** LBA; la matriz de entradas de respaldo va justo antes.
- Cabecera: `EFI PART` (0), revisión (8), tamaño (12, usualmente 92), CRC32 (16; se calcula con el campo a 0 sobre el tamaño de cabecera), LBA actual (24), LBA copia (32), primer/último LBA usable (40/48), GUID de disco (56), LBA de entradas (72), nº (80), tamaño de entrada (84), CRC32 de la matriz (88).
- Entrada: GUID tipo (0), GUID único (16), primer LBA (32), último inclusive (40), atributos (48), nombre UTF-16LE de 36 unidades (56).
- Matriz ≥ 16 KiB: con sector 512, primer usable ≥ 34; con 4096, ≥ 6.

Lectura: validar CRC primaria → si falla, copia al final → si falla, barrido. Limitar nº y tamaño de entradas (entrada no confiable).

### 11.3 Búsqueda de particiones (ideas, TestDisk)

- TestDisk: "Quick Search" y "Deeper Search"; la profunda localiza particiones FAT32/NTFS por el **sector de arranque de respaldo** y tarda horas [TD]; recorre los cilindros y también busca superbloques de respaldo ext **[vía buscador]** [TDMENU]. La geometría CHS equivocada produce falsos positivos o ausencias; candidatos solapados se marcan como borrados para que el usuario elija **[vía buscador]** [TD].
- Diseño para Blueless **[sin verificar]**:
  1. Probar primero offsets habituales: LBA 63, alineación 1 MiB, múltiplos de cilindro (255×63).
  2. Barrido completo por sector buscando `NTFS    `, `EXFAT   `, BPB FAT (`55 AA` + campos coherentes) y `-FVE-FS-`; sirve el mismo barrido del escaneo profundo (una sola lectura).
  3. Validar cada candidato (NTFS: `$MFT` legible donde dice el BPB; el tamaño cabe en el disco). Un arranque de respaldo implica inicio = posición − (tamaño del volumen).
  4. Puntuar y mostrar solapamientos; **no escribir ninguna tabla**: Blueless recupera archivos desde la geometría virtual.
- "RAW" en Windows = no hay sistema de archivos reconocido: cubre arranque dañado, cifrado, formato ajeno (ext4, APFS) o sectores 512/4096 cruzados. Diagnosticar en ese orden: BitLocker → copia de arranque → desajuste de sector → barrido.

---

## 12. Imágenes de disco

### 12.1 E01 (EWF) [EWF]

- Cabecera de archivo de 13 bytes: firma `45 56 46 09 0D 0A FF 00` (`EVF\x09\x0d\x0a\xff\x00`), `0x01`, nº de segmento (2 bytes, desde 1), `00 00` [EWF] (*secundaria*: libewf). Segmentos `.E01, .E02...`.
- Descriptor de sección de 76 bytes: tipo (16), offset de la siguiente (8), tamaño (8), relleno (40), Adler-32 (4). `next`/`done` cierran; su tamaño puede ser 0 o 76 según el creador.
- `volume` (variante EnCase/FTK, 1052 bytes): tipo de medio (0), nº de chunks (4), sectores por chunk (8), bytes por sector (12), nº de sectores (16, 8 bytes), Adler-32 en 1048.
- `table`: cabecera de 24 bytes (nº de entradas en 0, offset base en 8, checksum en 20); entradas de 4 bytes, bit alto = comprimido; pie Adler-32. `table2` es copia. `sectors` contiene los datos.
- Chunks comprimidos con zlib; sin comprimir llevan Adler-32 al final. `hash` opcional con MD5.
- EWF2 (`.Ex01`) es otro formato [EWF] [EWFW].
- Errores a tolerar: table dañada → usar table2; segmento ausente → zona ilegible en el mapa.

### 12.2 VHD [VHD]

Big-endian [VHD] (*secundaria*). Pie de 512 bytes al final: `conectix` (0), offset siguiente (16, −1 si fijo), tamaño (48; "data size"), tipo (60: 2 fijo, 3 dinámico, 4 diferencial), checksum (64, complemento a uno), UUID (68). Dinámico: copia del pie al inicio, cabecera `cxsparse` de 1024 bytes (offset BAT en 16, nº bloques en 28, tamaño de bloque en 32, def. 2 MiB). BAT de 32 bits = sector del bloque; `FFFFFFFF` = ausente; datos en `entrada×512 + tamaño_bitmap`. Límite ~2040 GB **[vía buscador]** [VHDW].

### 12.3 VHDX [VHDX] [VHDXSPEC]

`vhdxfile` en 0 (sección de 64 KiB). Dos cabeceras de 4 KiB `head` (CRC32-C, número de secuencia en 8, log en 68/72), dos tablas de regiones `regi` de 64 KiB (BAT y metadatos). BAT de 64 bits: bits 0–2 estado, bits altos (44) offset en MiB. Estados de bloque de datos: 0 no presente, 1 indefinido, 2 cero, 3 unmapped, 6 presente, 7 parcial (diferencial). Entradas por chunk = 2^23 × sector lógico / tamaño de bloque, más una de bitmap de sectores. Región `metadata`: tamaño virtual, sector lógico/físico, tamaño de bloque, localizador de padre. **Hay un log**: si no está vacío (`LogGuid` ≠ 0) es obligatorio reproducirlo antes de cualquier otra E/S, desde la secuencia válida más nueva; quien no sepa hacerlo no debe abrir el archivo [VHDXLOG]. Blueless lo reproduce **sobre un overlay en memoria**, nunca en el archivo.

### 12.4 VMDK [VMDK]

Descriptor de texto (`createType`, líneas de extensión: FLAT, SPARSE, ZERO, VMFS, VMFSSPARSE...). Sparse: cabecera de 512 bytes `KDMV`: versión (4), flags (8), capacidad en sectores (12), grain size (20), descriptor embebido (28/36), entradas por grain table (44, típico 512), GD redundante (48), GD (56; −1 = al final), compresión (77). Entrada 0 = disperso o en el padre; 1 = ceros si el flag de v2. `streamOptimized`: grains comprimidos con marcadores y pie que repite la cabecera. `COWD`: cabecera de 2048 bytes. Snapshots forman cadena padre-hijo.

### 12.5 Alternativa nativa VHD/VHDX

`OpenVirtualDisk` + `AttachVirtualDisk`: requiere `SE_MANAGE_VOLUME_PRIVILEGE`; el volumen anfitrión no puede estar comprimido ni cifrado con EFS; no funciona con imágenes en SD con controlador nativo [ATTACH]. Flags: `ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY` (0x1), `..._NO_DRIVE_LETTER` (0x2) [ATTFLAG]. Preferir parser propio: sin privilegios, sin montar nada, igual flujo que `.img` (CU-4).

Seguridad para todos: imagen = entrada hostil. Acotar asignaciones, validar offsets, limitar descompresión, detectar cadenas de padres cíclicas y **no abrir rutas de padre/extensión fuera de la carpeta de la imagen** (rutas UNC incluidas).

---

## 13. Formato completo y rápido

- Desde Vista, el formato **completo** escribe ceros en todo el volumen; en XP y anteriores no [FMT]. Rápido: `format /q`, diskpart `quick`, Explorador y Administración de discos [FMT].
- `/P:N` escribe ceros en todos los sectores y después N pasadas aleatorias; `/Q` lo anula. `/Q` borra la tabla de archivos y el directorio raíz sin recorrer sectores. `/NoTrim` omite el TRIM del formateo [FORMAT].
- Matices **[sin verificar]**: solo afecta al volumen formateado (no a espacio de particiones anteriores fuera de sus límites); cámaras, consolas, `mkfs` y utilidades de terceros pueden hacer otra cosa; un formato completo interrumpido deja intacto lo posterior al punto alcanzado; en SSD, el formato rápido puede recortar todo el volumen (¡peor que en HDD!) — probar.
- Por tanto: **no preguntar y creer; muestrear** el volumen y reportar el porcentaje en ceros y hasta dónde llega.

---

## 14. Firma de ejecutables y SmartScreen

### 14.1 SmartScreen [SS]

- Evalúa reputación del **editor** (certificado) y del **hash** del archivo. Firmado y nuevo puede avisar igualmente.
- Sin firma o autofirmado: "Windows protegió su PC", y la reputación empieza de cero en **cada versión**.
- OV y EV: aviso hasta acumular reputación; **EV ya no salta SmartScreen**.
- Microsoft Store: sin aviso.
- No hay umbral publicado: semanas y cientos de instalaciones. No existe envío para consumidores.
- Smart App Control (Windows 11) puede bloquear sin firma.
- No modificar el binario tras firmar; mantener la misma identidad.

### 14.2 Opciones

| Opción | Condiciones | Fuente |
|---|---|---|
| **SignPath Foundation** (gratis OSS) | Licencia OSI sin doble licencia; sin componentes propietarios; proyecto mantenido y **ya publicado**; documentado; MFA; roles autor/revisor/aprobador; página "Code signing policy"; builds verificables y aprobación manual; sin funciones de "hacking"; aceptación discrecional. La página figura como borrador | [SIGNPATH] |
| **Azure Artifact Signing** (antes Trusted Signing) | Desde 9,99 USD/mes; suscripción Azure de pago; organizaciones de EE. UU., Canadá, UE, Reino Unido, Australia, Nueva Zelanda, Japón, Corea del Sur, Singapur, Suiza, Noruega, Israel; **particulares solo EE. UU. o Canadá**; no emite EV; firma desde CI | [SS] [ASQS] [ASFAQ] |
| Certificado OV/EV comercial | Coste anual; clave en hardware **[sin verificar]** | |
| Microsoft Store | Sin avisos; una app que exige administrador y acceso a disco crudo puede tener trabas de certificación **[sin verificar]** | [SS] |

Plan: v0.1 sin firma, con SHA-256 publicado y builds reproducibles en CI; solicitar SignPath tras el primer release. Distribuir también por winget/scoop **[sin verificar]** que reduzca avisos.

---

## 15. Implicaciones para Blueless

1. **RS-01 vs SMART:** el pass-through ATA/SCSI y `SMART_RCV_DRIVE_DATA` exigen lectura y escritura [SDK] [ATAPT]. No abrir el handle de datos con escritura. v0.1: NVMe por `QUERY_PROPERTY` (§6.1), ATA por `IOCTL_STORAGE_PREDICT_FAILURE` (sí/no, sin escritura); atributos SMART, omitir. Igual para `SET_DISK_ATTRIBUTES`: handle aparte, solo si el usuario lo pide.
2. `BlockSource` necesita: sector lógico **y** físico, buffers alineados, lecturas divididas hasta sector ante error, y un resultado por rango (ok / ilegible / no probado) en vez de solo `bad_sector(offset,length)`. Guardar el mapa compatible con mapfile de ddrescue (importar/exportar) deja hecha la base para discos con fallos.
3. **RF-04** `image`: desde v0.1, fase 1 con salto exponencial + mapa reanudable es barata; no reintentar. Distinguir "cero leído" de "no leído" (el SPEC rellena con ceros: conservar el mapa, o el diagnóstico de TRIM/formato se contamina).
4. **RS-02:** resolver destino, sesión, imagen y temporales a número(s) de disco vía extensiones de volumen; incluir carpetas montadas, `subst`, VHD montados (el archivo anfitrión puede estar en el disco origen) y Storage Spaces. Si no se puede resolver, bloquear.
5. BitLocker: escanear por volumen, nunca por disco físico; detectar `-FVE-FS-` y To Go por GUID.
6. Diagnóstico = propiedades (`TrimEnabled`, seek penalty, bus) **+ muestreo de contenido**; el muestreo gana. Revisar el texto de §4.1 del SPEC "Disco mecánico, sin TRIM": hay SMR con TRIM.
7. Añadir VSS como fuente de recuperación (candidato v0.1/v0.2): solo lectura, alto valor para CU-2, no escribe.
8. Desajuste 512/4096 de cajas USB: probar ambos al parsear particiones; barato y salva casos.
9. §10 del SPEC: la fila "formato completo → nula" vale para el formato de Windows Vista+ completado sobre ese volumen; medir, no asumir.
10. CA-04 (hash sin cambios) solo es demostrable sobre imágenes; sobre discos reales, documentar que Windows puede escribir y ofrecer poner el disco en solo lectura/offline con confirmación y restauración.
11. Elevación: imágenes sin administrador; dispositivos con manifiesto `requireAdministrator` solo en un proceso auxiliar o relanzando **[sin verificar]**.
12. Formatos de imagen: `.img/.dd` en v0.1; luego VHD/VHDX, E01, VMDK. Crates candidatas: revisar licencia (libewf es LGPL **[sin verificar]**).
13. Firma: decidir nombre y licencia antes de solicitar SignPath; la identidad del certificado será "SignPath Foundation" **[sin verificar]**.

## 16. Casos de prueba

| ID | Caso | Esperado |
|---|---|---|
| D-01 | Leer disco 512n, 512e y 4Kn (VHDX con sector 4096) | Mismos hashes de archivos; sin errores de alineación |
| D-02 | Lectura no alineada pedida por un parser | La capa io la alinea; no llega `ERROR_INVALID_PARAMETER` |
| D-03 | Leer el último sector de un volumen | Correcto (extended DASD) |
| D-04 | Sin administrador: imagen / disco | Imagen funciona; disco → salida 3 con explicación |
| D-05 | Volumen con archivo abierto y volumen de sistema | Lock falla, escaneo continúa con aviso |
| D-06 | Destino en otra partición del mismo disco, carpeta montada, `subst`, VHD alojado en el origen | Bloqueado |
| D-07 | Auditoría de handles | El de datos se abre solo con `GENERIC_READ`; test que falla si aparece escritura |
| T-01 | SSD real NTFS: borrar, esperar, escanear | "Contenido descartado"; ningún "Verificado" falso |
| T-02 | Mismo en exFAT y FAT32 (SSD SATA, NVMe, SSD USB UASP, pendrive, SD) | Registrar matriz real TRIM sí/no (resuelve §5.2) |
| T-03 | Formato rápido y completo en HDD, SSD y SD (Windows y cámara) | Porcentaje en ceros correcto; matriz de resultados |
| T-04 | Formato completo interrumpido al 30 % | Recupera lo posterior y lo informa |
| V-01 | Borrar archivo con instantánea VSS previa | Se ofrece la versión de la instantánea; hash igual |
| B-01 | Volumen BitLocker y To Go: bloqueado, desbloqueado, suspendido, cifrando | Estado correcto; desbloqueado se recupera por volumen |
| B-02 | Disco físico con BitLocker | No se tallan datos cifrados como "vacío"; se redirige al volumen |
| F-01 | Fuente simulada con sectores malos, lecturas lentas y desconexión | Fases correctas; reanuda desde mapfile; sin repetir lo terminado |
| F-02 | Exportar mapa y abrirlo con ddrescue/ddrescueview, e importar uno suyo | Ida y vuelta sin pérdidas |
| P-01 | Borrar partición MBR y GPT; destruir GPT primaria; destruir ambas | Partición hallada; nada escrito |
| P-02 | Arranque NTFS primario a ceros | Usa la copia |
| P-03 | Imagen particionada con sector 4096 presentada como 512 y viceversa | Detectado y recuperado |
| P-04 | EBR en bucle, GPT con 2^32 entradas, offsets fuera del disco | Error controlado, sin panic ni memoria desbocada |
| I-01 | Mismo disco como raw, E01 (comprimido y sin), VHD fijo/dinámico/diferencial, VHDX con log sucio, VMDK sparse/streamOptimized/split | Contenido idéntico |
| I-02 | E01 con table dañada / segmento ausente; fuzzing de cada contenedor | table2 usada; zona marcada ilegible; sin panic |
| S-01 | SMART en NVMe, SATA, USB con y sin SAT | Datos o "no disponible", nunca cuelgue ni error fatal |
| R-01 | Release firmado y sin firmar en Windows 11 limpio | Documentar el aviso real y las instrucciones |

## 17. Fuentes fallidas y huecos

**Fallaron (primera ronda; lo de VSS se resolvió en la segunda)**
- `https://www.gnu.org/software/ddrescue/manual/ddrescue_manual.html` → HTTP 429. **Sustituida** con éxito por `https://www.gnu.org/s/ddrescue/manual/ddrescue_manual.html` [DDR].
- `.../win32/fileio/volume-shadow-copy-service-overview` → HTTP 404. Sustituida por [VSS].
- Segunda ronda: la especificación FAT32 [FATSPEC en 09] no se pudo descargar.

**Sigue abierto** (ver §19): lectura de BitLocker desbloqueado (volumen vs disco físico: sin documentación hallada); efecto de formatear un volumen BitLocker; `StorageDevicePolicies`; TRIM en exFAT/FAT32 y por USB; especificación SD (CMD38); estándares T13/NVM Express originales (solo se leyeron cabeceras del SDK y kernel Linux); especificación oficial VHD y VMDK; detalle de GPT en TestDisk.

## 18. Especificación de implementación de la capa io en Windows

Base: [CF] [BUF] [EXTDASD] [LEN] [LOCK] [CANCEL] [OVLEX] [SDK]. Lo marcado **(E-nn)** depende de un experimento de §19. Crate `windows-sys` para las llamadas; el `unsafe` queda en este módulo.

### 18.1 Contrato

`BlockSource` (SPEC §6): `len()`, `sector_size()` (lógico; guardar además el físico), `read_at(offset, buf)`. **Sin método de escritura.** Resultado por rango: `Ok`, `Ilegible(código)`, `NoLeído`. Imágenes y disco comparten el trait.

### 18.2 IOCTLs y estructuras

| Llamada | Entrada → salida | Acceso mínimo del handle [SDK] |
|---|---|---|
| `IOCTL_STORAGE_GET_DEVICE_NUMBER` | — → `STORAGE_DEVICE_NUMBER {DeviceType, DeviceNumber, PartitionNumber}` | ninguno |
| `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` | — → `VOLUME_DISK_EXTENTS {NumberOfDiskExtents, Extents[{DiskNumber, StartingOffset, ExtentLength}]}`; con `ERROR_MORE_DATA` (234) agrandar y repetir **[sin verificar]** | ninguno |
| `IOCTL_STORAGE_QUERY_PROPERTY` | `STORAGE_PROPERTY_QUERY {PropertyId, QueryType=PropertyStandardQuery(0)}`; ids: Device=0, AccessAlignment=6, SeekPenalty=7, Trim=8 | ninguno |
| `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX` | — → `DISK_GEOMETRY_EX {Geometry.BytesPerSector, DiskSize}` | ninguno |
| `IOCTL_DISK_GET_LENGTH_INFO` | — → `GET_LENGTH_INFORMATION {Length}` | **lectura** |
| `FSCTL_ALLOW_EXTENDED_DASD_IO` | — → — (solo volúmenes) | ninguno |
| `FSCTL_LOCK_VOLUME` / `FSCTL_UNLOCK_VOLUME` | — → — (solo volúmenes) | ninguno |

Descriptores: `STORAGE_DEVICE_DESCRIPTOR` [SDD], `STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR {…, BytesPerLogicalSector, BytesPerPhysicalSector, BytesOffsetForSectorAlignment}` [ALIGN], `DEVICE_SEEK_PENALTY_DESCRIPTOR` [SEEK], `DEVICE_TRIM_DESCRIPTOR` [TRIMD]. Tamaño variable: pedir primero `STORAGE_DESCRIPTOR_HEADER {Version, Size}`. Offsets de cadenas y `Size` vienen del dispositivo: comprobar contra lo devuelto.

### 18.3 Orden de apertura

```
abrir(origen):
  1. h_q = CreateFileW(ruta, 0, SHARE_READ|SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL)
  2. con h_q: extents o device_number; alignment, device, seek_penalty, trim; geometry_ex
     - una propiedad que falla = "desconocido", nunca error fatal
  3. comprobar destino/sesión/temporales contra los discos del origen (RS-02); si no se resuelve, abortar
  4. h = CreateFileW(ruta, GENERIC_READ, SHARE_READ|SHARE_WRITE, NULL, OPEN_EXISTING,
                     FILE_FLAG_NO_BUFFERING | FILE_FLAG_OVERLAPPED, NULL)
     - ERROR_ACCESS_DENIED → "ejecutar como administrador"
  5. si es volumen:
       DeviceIoControl(h, FSCTL_ALLOW_EXTENDED_DASD_IO)
       intentar FSCTL_LOCK_VOLUME; si falla, seguir y avisar "el volumen puede cambiar"
       (bloquear vacía la caché pendiente al volumen [LOCK]: avisar antes)
  6. len = IOCTL_DISK_GET_LENGTH_INFO(h)
     logico = alignment.BytesPerLogicalSector ?: geometry.BytesPerSector
     fisico = alignment.BytesPerPhysicalSector ?: max(logico, 4096)
     validar: potencias de 2, 512 <= logico <= fisico <= 1 MiB, len % logico == 0
```

`FILE_SHARE_WRITE` es obligatorio al abrir volúmenes [CF]; no pide permiso de escritura. Con `h` solicitado como `GENERIC_READ`, las operaciones que declaran `FILE_WRITE_ACCESS` en [SDK] quedan denegadas.

Con un handle solapado, `DeviceIoControl` necesita su propio `OVERLAPPED` con evento (excepto lo que la página indique como `NULL`); más simple: hacer los IOCTL en `h_q` cuando no piden acceso.

### 18.4 Lectura

```
read_at(off, out):                       # off/len arbitrarios
  si off >= len: devolver 0
  a = alinear_abajo(off, fisico); b = min(alinear_arriba(off+out.len, fisico), len)
  buf = VirtualAlloc (alineado a página, >= físico) [BUF]; trozos de 1 MiB (E-08)
  para cada trozo [p, n]:
     r = leer(p, n)
     si r es error de datos: repetir en bloques de tamaño físico y luego lógico;
         marcar solo los sectores que fallan como Ilegible; no reintentar (v0.1)
     si r es "dispositivo perdido": parar, guardar el mapa, no rellenar

leer(p, n):
  ov = {Offset: p as u32, OffsetHigh: p >> 32, hEvent: evento manual}
  si ReadFile(h, buf, n, NULL, &ov) == FALSE y GetLastError() != ERROR_IO_PENDING(997): error
  si GetOverlappedResultEx(h, &ov, &leidos, T_ms, FALSE) == FALSE:
     si GetLastError() == WAIT_TIMEOUT(258):
         CancelIoEx(h, &ov)
         GetOverlappedResult(h, &ov, &leidos, TRUE)   # esperar SIEMPRE antes de reutilizar ov/buf
         si terminó bien: usar los datos; si no: Lento/NoLeído
     si no: error GetLastError()
  leidos < n: solo lo leído es Ok
```

[OVLEX] [CANCEL] [RF]. La espera final puede tardar lo que tarden los reintentos del driver (~90 s con valores por defecto, §10.3): la lectura va en un hilo propio y la UI no lo espera. `T_ms` inicial propuesto: 30000 (sin fuente; ajustar con E-07).

### 18.5 Clasificación de errores

| Código | Tratamiento propuesto (E-07) |
|---|---|
| 23 CRC, 27 SECTOR_NOT_FOUND, 1117 IO_DEVICE | Ilegible: subdividir |
| 121 SEM_TIMEOUT, 995 OPERATION_ABORTED | NoLeído (reintentable en otra pasada) |
| 21 NOT_READY, 433 NO_SUCH_DEVICE, 1167 DEVICE_NOT_CONNECTED, 31 GEN_FAILURE | Dispositivo perdido: parar y guardar |
| 87 INVALID_PARAMETER | Bug de alineación o fuera de rango: fallar ruidosamente, **no** marcar como sector malo |
| 5 ACCESS_DENIED | Permisos o BitLocker bloqueado: parar |
| 38 HANDLE_EOF | Fin |
| Cualquier otro | NoLeído + registrar el número |

Al reanudar, revalidar serie + tamaño + huella antes de leer (el número de disco puede haber cambiado [DEVNUM]).

## 19. Experimentos que lo cierran

Todos con VM o discos de sacrificio; guardar versión de Windows, modelo, bus y resultado.

| ID | Pregunta | Método | Decide |
|---|---|---|---|
| E-01 | ¿Sin extended DASD se pierde la copia de arranque NTFS? | VHDX NTFS; leer el último sector de la partición por volumen con y sin el FSCTL; comparar con `PhysicalDrive` | §18.3 paso 5 |
| E-02 | ¿Qué IOCTL funcionan sin administrador con acceso 0? | Lista de §18.2 sin elevar, disco SATA, NVMe, USB | Detección sin UAC |
| E-03 | ¿Windows recorta en exFAT/FAT32 al borrar y al formatear? | Patrón conocido, borrar/`format /q`, esperar, releer en crudo. SSD SATA, NVMe, USB UASP, pendrive, SD; repetir con NTFS como control | §5.2 y textos de la UI |
| E-04 | ¿BitLocker: volumen descifrado y disco cifrado? ¿Qué error da bloqueado? ¿Qué queda tras formatear? | VHDX con BitLocker; leer el mismo rango por las dos rutas; bloquear; formatear | §9.3 |
| E-05 | ¿`SET_DISK_ATTRIBUTES` sirve en USB, SD y disco del sistema? ¿Se restaura al morir el proceso? | Aplicar con `Persist=FALSE`, matar proceso, consultar `attributes disk` | §3 |
| E-06 | ¿Lock + lectura no cambian nada? | Hash del VHDX antes/después, montado, con y sin lock | CA-04 |
| E-07 | ¿Qué códigos y tiempos dan un sector malo, un disco colgado y un tirón de cable? ¿`CancelIoEx` acorta la espera? | Disco defectuoso real y USB desconectado durante lectura; registrar código, duración, eventos 153/129/154 | §18.4 y §18.5 |
| E-08 | Tamaño de trozo óptimo y máximo por puente USB | 64 KiB a 8 MiB secuencial | Constante de §18.4 |
| E-09 | ¿Geometría y alineación responden en handle de volumen y en puentes USB? ¿Sector 4096 falso? | Consultar en cada hardware; mismo disco por SATA y por caja | §7, §18.3 paso 6 |
| E-10 | ¿VSS conserva bloques borrados antes de recortarlos? | Instantánea, borrar en SSD NTFS, leer desde la instantánea | §4 |

[CF]: https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew
[NAMING]: https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-volume
[EXTDASD]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_allow_extended_dasd_io
[LEN]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_get_length_info
[GEOM]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_get_drive_geometry_ex
[EXT]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_volume_get_volume_disk_extents
[DEVNUM]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_storage_get_device_number
[DEVNUMS]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-storage_device_number
[BUS]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ne-winioctl-storage_bus_type
[ALIGN]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-storage_access_alignment_descriptor
[RSFE]: https://doc.rust-lang.org/std/os/windows/fs/trait.FileExt.html
[AUTOMOUNT]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/automount
[SHADOW]: https://learn.microsoft.com/en-us/previous-versions/windows/desktop/vsswmi/win32-shadowcopy
[OPTVOL]: https://learn.microsoft.com/en-us/powershell/module/storage/optimize-volume
[FORMAT]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/format
[PREDICT]: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ni-ntddstor-ioctl_storage_predict_failure
[BLLOCK]: https://learn.microsoft.com/en-us/windows/win32/secprov/getlockstatus-win32-encryptablevolume
[BLFAQ]: https://learn.microsoft.com/en-us/windows/security/operating-system-security/data-protection/bitlocker/faq
[BLOPS]: https://learn.microsoft.com/en-us/windows/security/operating-system-security/data-protection/bitlocker/operations-guide
[SYSERR]: https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes--0-499-
[CANCEL]: https://learn.microsoft.com/en-us/windows/win32/fileio/cancelioex-func
[OVLEX]: https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getoverlappedresultex
[RF]: https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-readfile
[EBR]: https://en.wikipedia.org/wiki/Extended_boot_record
[VHDXLOG]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-vhdx/0d588e33-23a6-4c71-b27f-87d97ac3e914
[ATTFLAG]: https://learn.microsoft.com/en-us/windows/win32/api/virtdisk/ne-virtdisk-attach_virtual_disk_flag
[BUF]: https://learn.microsoft.com/en-us/windows/win32/fileio/file-buffering
[WF]: https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-writefile
[LOCK]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume
[BITMAP]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_get_volume_bitmap
[DISKIOCTL]: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ni-ntdddisk-ioctl_disk_get_drive_layout_ex
[SDD]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-storage_device_descriptor
[SEEK]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-device_seek_penalty_descriptor
[CHEN]: https://devblogs.microsoft.com/oldnewthing/20201023-00/?p=104395
[SETATTR]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-set_disk_attributes
[DPATTR]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/attributes-disk
[VSS]: https://learn.microsoft.com/en-us/windows-server/storage/file-server/volume-shadow-copy-service
[VSSEXP]: https://learn.microsoft.com/en-us/windows/win32/vss/exposing-and-surfacing-shadow-copied-volumes
[VSSADM]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/vssadmin-list-shadows
[FSUTIL]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/fsutil-behavior
[TRIMD]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-device_trim_descriptor
[TRIMVENDOR]: https://rossmanngroup.com/services/ssd-data-recovery/trim-data-recovery
[ATABITS]: https://raw.githubusercontent.com/torvalds/linux/master/include/linux/ata.h
[SANDISK]: https://support-en.sandisk.com/app/answers/detailweb/a_id/25185
[TRIMGIST]: https://gist.github.com/CKingX/d9843b2afa58d5dad78e192fa5ea61aa
[PLUG]: https://kb.plugable.com/data-storage/trim-an-ssd-in-windows-10
[TRIMUSB]: https://learn.microsoft.com/en-us/answers/a/817150
[SDFMT]: https://github.com/flashcarts/sdFormatWindows
[SDERASE]: https://lists.openwall.net/linux-ext4/2020/12/07/10
[OSRSSD]: https://community.osr.com/discussion/comment/293431
[NVME]: https://learn.microsoft.com/en-us/windows/win32/fileio/working-with-nvme-devices
[ATAPT]: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddscsi/ni-ntddscsi-ioctl_ata_pass_through
[SPTD]: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddscsi/ni-ntddscsi-ioctl_scsi_pass_through_direct
[BB]: https://www.backblaze.com/blog/what-smart-stats-indicate-hard-drive-failures/
[SMUSB]: https://www.smartmontools.org/wiki/USB
[SMTICKET]: https://www.smartmontools.org/ticket/1352
[BRIDGE]: https://owenwalpole.mataroa.blog/blog/recovering-from-usb-bridge-sector-translation/
[SABRENT]: https://www.sabrent.com/blogs/storage/the-problem-with-large-disks
[SMRW]: https://www.wikipedia.org/wiki/Shingled_recording
[SMRR]: https://rossmanngroup.com/technical-reference/smr-hard-drive-recovery
[SMRML]: https://lore.kernel.org/all/3dec5806-d5fd-686d-b086-a93361491b30@gmail.com/
[SMRN]: https://northwind.gr/wd-smr-recovery-tools-failure
[BDE]: https://github.com/libyal/libbde/blob/main/documentation/BitLocker%20Drive%20Encryption%20(BDE)%20format.asciidoc
[BLWMI]: https://learn.microsoft.com/en-us/windows/win32/secprov/getconversionstatus-win32-encryptablevolume
[BLPROT]: https://learn.microsoft.com/en-ie/Windows/Win32/secprov/getprotectionstatus-win32-encryptablevolume
[DDR]: https://www.gnu.org/s/ddrescue/manual/ddrescue_manual.html
[DDR128]: https://manpagez.com/info/ddrescue/ddrescue-1.28/Algorithm.php
[TO2]: https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/registry-entries-for-scsi-miniport-drivers
[EV154]: https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/disk-event-id-154
[DISKERR]: https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-and-disk-errors
[MBR]: https://en.wikipedia.org/wiki/Master_boot_record
[GPT]: https://en.wikipedia.org/wiki/GUID_Partition_Table
[TD]: https://www.cgsecurity.org/testdisk_doc/partition_recovery.html
[TDMENU]: https://sources.debian.org/data/main/t/testdisk/5.5-1/doc/MenuAnalyse.html
[EWF]: https://raw.githubusercontent.com/libyal/libewf/main/documentation/Expert%20Witness%20Compression%20Format%20%28EWF%29.asciidoc
[EWFW]: https://loc.gov/preservation/digital/formats/fdd/fdd000409.shtml
[VHD]: https://keramics.github.io/vhd.html
[VHDW]: https://en.wikipedia.org/wiki/VHD_(file_format)
[VHDX]: https://keramics.github.io/vhdx.html
[VHDXSPEC]: https://learn.microsoft.com/openspecs/windows_protocols/ms-vhdx/
[VMDK]: https://github.com/libyal/libvmdk/blob/main/documentation/VMWare%20Virtual%20Disk%20Format%20(VMDK).asciidoc
[ATTACH]: https://learn.microsoft.com/en-us/windows/win32/api/virtdisk/nf-virtdisk-attachvirtualdisk
[FMT]: https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/format-command-not-write-zeros-to-disk
[SS]: https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation
[ASQS]: https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart
[ASFAQ]: https://learn.microsoft.com/en-us/azure/artifact-signing/faq
[SIGNPATH]: https://signpath.org/terms
