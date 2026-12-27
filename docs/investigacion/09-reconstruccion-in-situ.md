# 09. Reconstrucción en el sitio y entrega sin segundo disco

Investigado el 2026-12-26. Caso de referencia: cientos de GB perdidos por formato, sin un segundo disco.

**Marcas:** `[X]` = fuente enlazada (segunda ronda de verificación el 2026-12-26). `[derivado]` = deducción propia, hay que probarla. `[sin verificar]` = memoria; no programar contra ello sin comprobarlo. No se copia código GPL (TestDisk se cita solo por su documentación).

Modos A-D según [inventos.md](../inventos.md): A unidad virtual, B reconstrucción en el sitio, C evacuación al mismo disco, D otro disco.

---

## 0. Conclusiones

1. **Viable y sin riesgo para el origen: modo A** (unidad de solo lectura). Permite ver y abrir; no rescata nada por sí solo, porque los archivos siguen solo en el disco dañado. [derivado]
2. **Modo B es viable en casos concretos, no en general.** Tras un formato, exige escribir estructuras NTFS/exFAT/FAT propias; no se halló API de Windows para decir "este archivo vive en estos clústeres ya ocupados": `FSCTL_MOVE_FILE` **mueve** datos de un archivo existente a otro LCN [MOVE], no adopta datos que ya están en disco. [derivado] [sin verificar que no exista otra]
3. **Modo C tiene un hueco de diseño** que `inventos.md` no resuelve: escribir 200 GB en sectores a ceros no basta; hace falta un sistema de archivos que los describa, y crearlo sin pisar nada cuesta casi lo mismo que B (§4). [derivado]
4. **D sigue siendo la recomendación.** Un disco externo para 200 GB cuesta menos que el riesgo. [derivado]

## 1. Reconstrucción de metadatos

### 1.1 Qué hace TestDisk (y qué no)

- Su *undelete* de NTFS **copia** los archivos a otro destino; no los restaura en el sitio. [TDU]
- El de FAT/exFAT/ext2 también se usa copiando a un destino elegido. [TDF]
- Lo que sí escribe en el origen es reparación estructural: restaurar el boot NTFS desde su respaldo o reconstruirlo, reparar el MFT desde `$MFTMirr` [TDR] y escribir la tabla de particiones [TDS].
- Conclusión: "que los archivos reaparezcan sin moverlos" va más allá de TestDisk undelete. [derivado]

### 1.2 Tres situaciones muy distintas

| Situación | Qué habría que escribir | Dificultad [derivado] |
|---|---|---|
| Boot o tabla de particiones dañados, resto intacto | Boot (o su respaldo), tabla de particiones | Baja. Primer objetivo |
| Borrado normal (sin formato) | Volver a marcar y enlazar cada archivo | Media en FAT32/exFAT, alta en NTFS |
| Formateado | Insertar los archivos viejos en el sistema nuevo, o resucitar el viejo | Alta |

### 1.3 NTFS: deshacer un borrado

Partiendo de los efectos del borrado (ver [01-ntfs.md](01-ntfs.md) §15), por archivo y por cada carpeta padre borrada [derivado]:

1. Comprobar que ningún clúster de sus *runs* está asignado a otro archivo.
2. Registro MFT: flag en uso, número de secuencia coherente con las referencias de sus hijos, fixups recalculados.
3. Bit del registro en `$MFT:$BITMAP`; bits de sus clústeres en `$Bitmap`.
4. Insertar la entrada en el índice `$I30` del padre. Es un árbol B [NT]: puede requerir dividir nodos. Es la parte difícil.
5. Coherencia de `$LogFile`: el diario registra los cambios de metadatos [LP]; si queda pendiente una transacción, el montaje puede confirmarla o revertirla [TDM] y deshacer o mezclar lo escrito. Exigir diario limpio; cómo dejarlo limpio desde fuera está [sin verificar].

Atajo posible [sin verificar]: hacer solo 2-3 y dejar que `chkdsk /f` reenlace huérfanos. **Rechazado:** chkdsk decide por su cuenta y puede perder datos [CHK].

### 1.4 exFAT: el mejor candidato para una primera versión de B

- Borrar = apagar el bit InUse de las entradas del conjunto (tipos `0x81-0xFF` → `0x01-0x7F`). [EX]
- `SetChecksum` cubre todas las entradas del conjunto y debe verificarse antes de usarlas. [EX] Calcularlo sobre los valores con InUse restaurado. [derivado]
- `NoFatChain=1`: el archivo es contiguo y la FAT no se usa. [EX] En ese caso basta con entradas de directorio y bits del *Allocation Bitmap*. [derivado]
- Con `NoFatChain=0` hay que comprobar o reconstruir la cadena; que Windows la conserve al borrar está [sin verificar].
- Orden recomendado al crear o asignar: `VolumeDirty=1` → FAT → bitmap → entrada de directorio → restaurar `VolumeDirty`. [EX] Recuperar un borrado es volver a asignar: Blueless usará este orden. [derivado]
- Al borrar o liberar el orden es el inverso: `VolumeDirty=1` → entrada de directorio → FAT → bitmap → restaurar. [EX] Es el que debe seguir `undo`. [derivado]
- El checksum del boot excluye `VolumeFlags` y `PercentInUse`; cualquier otro cambio en el boot obliga a recalcularlo. [EX]

### 1.5 FAT32

- La entrada borrada lleva `0xE5` en el primer byte del nombre y, en el ejemplo forense citado, la cadena FAT queda a cero. [FAT]
- Por tanto: reponer el primer carácter (desde el nombre largo o preguntando) y **reconstruir la cadena**; con fragmentación es una hipótesis. [derivado]
- Que Windows borre la palabra alta del primer clúster (`DIR_FstClusHI`) al eliminar: [sin verificar]. Si ocurre, hay que deducirla y validarla por contenido.
- Actualizar las dos FAT y FSInfo [sin verificar]. Especificación: [FATSPEC] (no se leyó su texto en esta pasada).

### 1.6 Después de un formato (caso de referencia)

Todo [derivado]:

- **Trampa de geometría:** si el sistema nuevo tiene otro tamaño de clúster, otro inicio u otro tipo, los archivos viejos pueden no empezar en frontera de clúster nueva. Entonces **no se pueden describir dentro del sistema nuevo**. B queda descartado salvo que se resucite el viejo.
- **Resucitar el sistema viejo:** boot con la geometría deducida ([01-ntfs.md](01-ntfs.md) §20) más la regeneración de los metadatos pisados (primeros registros del MFT, `$Bitmap`, índices). Equivale a escribir un `mkfs` que preserve datos.
- **Insertar en el sistema nuevo** (misma geometría): registros, índices y bitmap nuevos apuntando a clústeres viejos. Lo que el formato nuevo pisó está perdido.
- En exFAT→exFAT o FAT32→FAT32 con igual geometría es mucho más simple que en NTFS.
- No prometer B para formateados en v0.x.

## 2. Simulación (copy-on-write) y diario de deshacer

### 2.1 Overlay propio

Todo [derivado]:

- Sobre el mismo `trait ReadAt` del motor: un mapa `sector → bytes nuevos`; leer consulta el mapa y, si no, el disco (abierto solo lectura). Son pocas líneas y cubre simulación, plan y pruebas.
- Los parches de metadatos son megabytes: caben en RAM. No sirve para simular C (200 GB).
- Verificación: releer el volumen a través del overlay con el parser y comparar hash de cada archivo. **Limitación:** valida contra nuestro propio parser, que puede compartir el error con el escritor. Contrastar en CI con el driver de Windows: aplicar el plan a un VHDX de prueba, montarlo y ejecutar `chkdsk` sin parámetros (no modifica [CHK]).
- Para que Windows vea la simulación del disco real haría falta un disco virtual con escritura temporal. Arsenal Image Mounter la ofrece para imágenes [AIM]; sobre un disco físico y su licencia: [sin verificar].

### 2.2 Diario de deshacer

Todo [derivado] salvo cita:

- En **otro dispositivo físico** (basta un pendrive). Nunca en el origen.
- Cabecera: modelo, serie y tamaño del disco, tamaño de sector, hash del boot y de la tabla de particiones. Por entrada: LBA, bytes antiguos, bytes nuevos, hash.
- Escrito y confirmado en el soporte **antes** del primer sector. Escrituras al origen con *write-through*: solo un sector es atómico [WF].
- Releer cada sector sin caché tras escribirlo.
- `undo`: restaurar solo si el contenido actual es el "nuevo" o el "antiguo" previsto. Si es otra cosa, alguien escribió después: parar y preguntar.
- El diario contiene metadatos del usuario (nombres): avisarlo.
- No deshace: TRIM ejecutado, escrituras que haga Windows al montar, fallo físico del disco.

## 3. Unidad virtual de solo lectura (modo A)

| | ProjFS | WinFsp | Dokany |
|---|---|---|---|
| Qué es | Componente opcional de Windows [PFE] | Driver + DLL de terceros [WFL] | Driver + DLL de terceros [DOK] |
| Licencia | Parte de Windows | GPLv3 con excepción FLOSS [WFL]; comercial aparte [WFC] | Librería y driver LGPL; partes MIT [DOK] |
| Crate Rust | vía `windows` [sin verificar] | `winfsp`: LGPL-3.0-only en 0.13.3 [WFR]; versiones antiguas GPL-3.0 [WFRO] | `dokan`: MIT [DOKR] |
| ¿Escribe en disco local? | **Sí**: lo leído se cachea en la raíz de virtualización [PFP] | No necesariamente [derivado] | No necesariamente [derivado] |
| Solo lectura | No es un volumen; el proveedor puede denegar borrar o renombrar [PFP] | Opción `ReadOnlyVolume` [WFV] | Opción `DOKAN_OPTION_WRITE_PROTECT` [DOKH] |

Excepción FLOSS de WinFsp, tres condiciones [WFL]: licencia libre/OSI; incluir el aviso de copyright de WinFsp y un enlace a su repositorio en la interfaz y la documentación; no enlazar ni distribuir con software propietario. MIT/Apache cumple la primera [derivado]; las otras dos obligan a no permitir que un derivado propietario use esa parte.

**Descartar ProjFS** para este caso: copia a disco cada archivo abierto [PFP]; si la raíz está en el disco afectado, destruye lo que se quiere recuperar [derivado]. Además requiere activar la característica (quizá con reinicio) [PFE], es decir, escribir en el disco del sistema.

**Recomendación** [derivado]: binario aparte y opcional (`blueless-mount`). Primero Dokany (licencia más simple para un proyecto MIT/Apache: DLL LGPL + wrapper MIT); WinFsp como alternativa. Estado de mantenimiento del crate `dokan` y comparación de rendimiento: [sin verificar]. Antes de publicar, leer los textos de licencia completos; esto no es asesoría legal.

Riesgos [derivado]:
- Antivirus, indexador y miniaturas leerán la unidad virtual: lecturas masivas sobre un disco quizá enfermo. Servir desde imagen o limitar.
- Instalar el driver escribe en el disco del sistema: si es el afectado, **no instalar**; solo WinPE u otro equipo.
- WinPE no admite instaladores `.msi` [PE]: el driver hay que integrarlo de otra forma [sin verificar que sea posible].

## 4. Escribir en espacio libre del mismo disco (modo C)

- "Libre" para el sistema nuevo es justamente donde están los datos viejos. [derivado] El bitmap actual no sirve como criterio.
- Criterio mínimo (ya en `inventos.md` I-2): sector **a ceros**, sin reclamar por ningún hallazgo ni metadato, leído en esta sesión. [derivado]
- Aun así puede ser parte de un archivo no detectado (los ceros son contenido legítimo en muchos formatos). [derivado]
- No asumir que hay 1,8 TB utilizables: un formato rápido no borra los datos anteriores [derivado]. Medir tras el escaneo completo y exigir `zonas seguras ≥ tamaño + metadatos + margen`. Si no cabe, D obligatorio.
- **El hueco del sistema de archivos** [derivado]:
  - Copiar a través del volumen montado está prohibido: Windows elige los clústeres.
  - Si hay **espacio sin particionar** a ceros: crear ahí una partición y formatearla (`/NoTrim` omite el TRIM que `format` envía al formatear [FMT]). Es el único caso sencillo. Aun así modifica la tabla de particiones: diario obligatorio.
  - Si no, `blueless-writer` tendría que construir los metadatos él mismo, igual que en B.
  - Reducir el volumen con las herramientas de Windows puede mover datos: prohibido.
- SSD: con TRIM, las zonas a ceros pueden ser datos ya descartados; escribir encima no empeora esos, pero la actividad del controlador (recolección de basura) es impredecible [sin verificar]. SMR: reescribir puede provocar reorganización interna [sin verificar].
- Disco con sectores dañados o ruidos: **C prohibido**; imagen primero.

## 5. Escritura cruda en Windows Vista y posteriores

Reglas documentadas de `WriteFile` [WF]:

**Handle de volumen (`\\.\X:`)**: la escritura tiene éxito si no hay sistema de archivos montado (o es RAW), o los sectores son de arranque, o están fuera del espacio del sistema de archivos, o el volumen está bloqueado o desmontado explícitamente.

**Handle de disco (`\\.\PhysicalDriveN`)**: tiene éxito si los sectores no caen en la extensión de ningún volumen, o el volumen que los contiene está bloqueado o desmontado, o no tiene sistema de archivos montado salvo RAW.

Bloqueo y desmontaje:
- `FSCTL_LOCK_VOLUME` falla en el volumen de sistema, en uno con archivo de paginación o con archivos abiertos. [LK] Se libera al cerrar el handle o morir el proceso. [LK]
- `FSCTL_DISMOUNT_VOLUME` desmonta aunque haya uso, pero falla en volumen de sistema o de paginación. [DM]
- Sin bloqueo, cualquier proceso puede provocar el remontaje en cualquier momento; basta llamar a `GetLogicalDrives`. [LK][DM] **Bloquear siempre primero y mantener el handle durante toda la operación.** [derivado]
- Poner el disco *offline*/solo lectura: `IOCTL_DISK_SET_DISK_ATTRIBUTES` (Win7+) [SDA], con handle de lectura **y escritura** (SDK 10.0.26100, `winioctl.h`). Si permite escribir por `PhysicalDrive` con el disco offline: [sin verificar] (experimento en 05 §19, ampliar E-05).
- `diskpart automount disable` solo evita montar volúmenes **nuevos**. [AM]
- Alineación a sector y `FSCTL_ALLOW_EXTENDED_DASD_IO`: ver [01-ntfs.md](01-ntfs.md) (implicaciones, punto 2).

**Disco del sistema:** no se puede bloquear [LK] → arranque externo (WinPE). [derivado]

WinPE:
- Pensado, entre otras cosas, para recuperar datos de equipos que no arrancan. [PE]
- En las imágenes del ADK la política SAN por defecto **monta todos los discos** (valor 1). Cambiarla a 3 (no montar) o 4 (internos offline) con `Setsanpolicy.cmd`. [SAN]
- Se reinicia solo tras 240 h (Win10 1803+) y no conserva cambios. [PE] El diario debe ir a un USB persistente. [derivado]
- Admite apps Win32 de la misma arquitectura; no `.msi`. [PE] Compilar con CRT estático. [derivado]
- Que Blueless pueda redistribuir una imagen WinPE lista: probablemente no; que cada usuario la genere con el ADK. [sin verificar]
- BitLocker: desbloquear antes con `manage-bde -unlock D: -recoverypassword …` [BLOPS]; en WinPE hay que añadir `WinPE-SecureStartup` (requiere `WinPE-WMI`), que incluye las herramientas de línea de BitLocker. [PEOC]
- WinPE trae además `WinPE-FMAPI`, API de Microsoft para descubrir y restaurar archivos borrados, incluso en volúmenes BitLocker con clave. [PEOC] Candidata a oráculo de comparación; licencia y redistribución [sin verificar].

## 6. chkdsk y lo que Windows escribe solo

- `chkdsk` sin parámetros no corrige; `/f`, `/r`, `/x`, `/b` sí. [CHK] Sobre un volumen en uso puede informar errores espurios. [CHK]
- En FAT puede liberar o convertir cadenas perdidas; `/freeorphanedchains` las libera sin guardar su contenido. [CHK]
- Un volumen con *dirty bit* se revisa automáticamente al reiniciar; `fsutil dirty query` lo consulta. [CHK]
- **Nunca ejecutar chkdsk que repare antes de tener los datos fuera.** [derivado] Excluir el volumen de la revisión al arranque: `chkntfs /x X:` (no es acumulativo: listar todos en una orden). [CHKNT] Es un cambio de configuración del sistema: pedir permiso y restaurar con `chkntfs /d` (que restablece todos los valores por defecto). [CHKNT]
- Al montar, NTFS puede confirmar o revertir transacciones pendientes y cambiar indicadores del volumen; Windows puede crear carpetas ocultas (papelera y similares). [TDM] Cada una de esas escrituras elige clústeres "libres", que aquí contienen los datos viejos. [derivado]
- Indexador, antivirus, restauración del sistema, TRIM programado/optimización y OneDrive también pueden escribir en un volumen montado [sin verificar].

Orden de arranque de cualquier sesión [derivado]:
1. Avisar: no usar el disco, no aceptar "reparar unidad", no ejecutar chkdsk, no optimizar.
2. Detectar si es SSD/TRIM y BitLocker.
3. Si no es el disco del sistema: bloquear o dejar offline durante el escaneo.
4. Escanear en solo lectura.

## 7. Riesgos de pérdida irreversible

| # | Riesgo | Modo | Mitigación |
|---|---|---|---|
| R1 | Escribir sobre datos no detectados | B, C | Solo ceros sin reclamar; aceptación explícita; preferir D |
| R2 | Disco equivocado (el número de `PhysicalDriveN` no persiste entre reinicios ni reconexiones [DEVN]) | B, C | Verificar serie + hash de boot antes de cada sesión |
| R3 | Corte de energía a mitad | B, C | Diario previo; orden de escritura; batería/SAI |
| R4 | Remontaje y escrituras de Windows durante o tras aplicar | B, C | Bloqueo mantenido; verificar antes de liberar |
| R5 | `$LogFile` o chkdsk revierten o "reparan" | B | Diario limpio; no marcar dirty |
| R6 | Clúster compartido entre dos archivos tras reconstruir: al borrar uno, el otro se daña | B | Rechazar todo archivo con solapamiento |
| R7 | Usuario usa el volumen reconstruido como sano | B | Recomendar copiar todo y reformatear |
| R8 | ProjFS hidratando en el disco origen | A | No usar ProjFS |
| R9 | Instalar o ejecutar Blueless en el disco afectado | todos | Versión portable desde USB |
| R10 | TRIM / recolección de basura en SSD | todos | Detectar, avisar, actuar rápido; el diario no lo revierte |
| R11 | Disco que falla se degrada al escanear | todos | Imagen con mapa de errores; no escribir |

## 8. Casos de prueba

Sobre VHDX creados en Windows, con manifiesto SHA-256 y script regenerador. Todos [derivado].

**Overlay y diario**
1. Aplicar plan en overlay: el origen conserva su SHA-256 completo.
2. Plan → aplicar → `undo`: imagen idéntica bit a bit.
3. Matar el proceso tras cada sector escrito (inyección de fallos): `undo` siempre restaura.
4. Diario truncado o con hash erróneo: se rechaza antes de escribir.
5. Sector modificado por terceros entre aplicar y `undo`: se detiene.
6. Disco con distinta serie o boot: se rechaza.

**Reconstrucción**
7. Solo boot borrado (NTFS, exFAT, FAT32): reparar; Windows monta; hashes iguales.
8. exFAT borrado contiguo (`NoFatChain`) y fragmentado.
9. FAT32 borrado: nombre largo y corto, archivo en clústeres > 65535, fragmentado (debe marcar "dudoso").
10. NTFS borrado: índice que obliga a dividir nodo; carpeta padre borrada; `$LogFile` pendiente.
11. Clúster reutilizado: se niega a reconstruir ese archivo.
12. Formato rápido con igual y con distinto clúster: en el segundo, B debe quedar deshabilitado con explicación.
13. Tras cada reconstrucción: `chkdsk` sin parámetros sin errores; montar/desmontar 3 veces y rehashear.

**Windows**
14. Escritura sin bloqueo en sectores de un volumen montado: falla; con bloqueo: funciona.
15. Archivo abierto en el volumen: el bloqueo falla y no se escribe nada.
16. Volumen de sistema: B y C bloqueados con mensaje de WinPE.
17. Arranque de WinPE con política 4: el disco interno no se monta.

**Modos A y C**
18. Unidad virtual: crear, borrar y renombrar fallan; origen sin cambios; nombres inválidos para Win32 se muestran saneados.
19. C con ceros insuficientes: rechazado. Con archivo "oculto" sin metadatos que contiene ceros: documentar el daño esperado y comprobar que `undo` lo restaura.
20. SSD real con TRIM (manual).

## 9. Lo que no se pudo confirmar

- Requisito de sistema de archivos de ProjFS (la documentación consultada no lo menciona).
- Comportamiento de Windows al borrar en FAT32 y exFAT (cadena FAT, palabra alta).
- Que no exista API que asigne clústeres concretos ya ocupados a un archivo (solo se descartó `FSCTL_MOVE_FILE`).
- Restablecer `$LogFile` desde fuera de forma segura.
- Escritura por `PhysicalDrive` con el disco offline.
- Empaquetado de Dokany/WinFsp en WinPE.
- Si Windows conserva la cadena FAT de exFAT al borrar; la especificación no lo dice (solo da el orden de escritura). Experimento: borrar un archivo fragmentado en VHDX exFAT y FAT32 y volcar FAT, bitmap y entrada.

## Referencias

[TDU]: https://cgsecurity.org/testdisk_doc/undelete_ntfs.html
[TDF]: https://www.cgsecurity.org/testdisk_doc/undelete_fat.html
[TDR]: https://www.cgsecurity.org/wiki/Advanced_NTFS_Boot_and_MFT_Repair
[TDS]: https://cgsecurity.org/wiki/TestDisk_Step_By_Step
[TDM]: https://www.cgsecurity.org/testdisk_doc/forensics.html
[NT]: https://github.com/libyal/libfsntfs/blob/main/documentation/New%20Technologies%20File%20System%20(NTFS).asciidoc
[LP]: https://www.codeproject.com/Tips/1072219/NTFS-LogFile-Parser
[EX]: https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification
[FAT]: https://sans.org/blog/fat-and-fat-directory-entries
[FATSPEC]: https://cscie92.dce.harvard.edu/spring2024/Microsoft%20Extensible%20Firmware%20Initiative%20FAT32%20File%20System%20Specification,%20Version%201.03,%2020001206.pdf
[AIM]: https://www.ghacks.net/2014/10/22/arsenal-image-mounter-for-windows-review/
[PFE]: https://learn.microsoft.com/en-us/windows/win32/projfs/enabling-windows-projected-file-system
[PFP]: https://learn.microsoft.com/en-us/windows/win32/projfs/provider-overview
[WFL]: https://github.com/winfsp/winfsp/blob/master/License.txt
[WFC]: https://winfsp.dev/com/
[WFR]: https://docs.rs/crate/winfsp/latest/source/Cargo.toml
[WFRO]: https://docs.rs/crate/winfsp/0.5.2+winfsp-1.11
[WFV]: https://docs.rs/crate/winfsp/latest/source/src/host/volumeparams.rs
[DOK]: https://cdn.jsdelivr.net/gh/dokan-dev/dokany@master/README.md
[DOKR]: https://docs.rs/crate/dokan/latest/source/Cargo.toml
[MOVE]: https://learn.microsoft.com/en-us/windows/win32/fileio/defragmenting-files
[DOKH]: https://raw.githubusercontent.com/dokan-dev/dokany/master/dokan/dokan.h
[BLOPS]: https://learn.microsoft.com/en-us/windows/security/operating-system-security/data-protection/bitlocker/operations-guide
[PEOC]: https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/winpe-add-packages--optional-components-reference
[CHKNT]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/chkntfs
[DEVN]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_storage_get_device_number
[WF]: https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-writefile
[LK]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume
[DM]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_dismount_volume
[SDA]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_set_disk_attributes
[AM]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/automount
[SAN]: https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/winpe-storage-area-network--san--policy?view=windows-11
[PE]: https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/winpe-intro?view=windows-11
[CHK]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/chkdsk
[FMT]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/format
