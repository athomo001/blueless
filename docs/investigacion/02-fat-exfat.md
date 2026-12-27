# 02. FAT12/16/32 y exFAT: referencia para recuperación

Investigado el 2026-12-26; segunda ronda el mismo día con las fuentes descargadas y leídas completas (correcciones en el texto, "Especificación de implementación" al final). Los desplazamientos son en bytes, los enteros little-endian.

**Cómo leer las marcas**
- `[MS-FAT]`, `[MS-exFAT]`… enlazan la fuente (URL completa al final). Una marca en el título o antes de una tabla cubre toda la tabla.
- **(deducción)**: razonamiento propio a partir de las fuentes citadas. No está escrito así en ellas y necesita una prueba.
- **[sin verificar]**: viene de memoria o de una fuente que no se pudo leer.

**Licencias.** Linux (`fs/fat`, `fs/exfat`) y exfatprogs son GPL: aquí solo se describe su comportamiento. No copiar su código en Blueless (MIT/Apache-2.0). El pseudocódigo de abajo sale de las especificaciones de Microsoft.

---

## 1. FAT12/16/32

### 1.1 Disposición del volumen [MS-FAT] §2, §6.6, §6.7
Reservada → FAT(s) → directorio raíz (solo FAT12/16) → datos. El primer cluster de datos es el **2**.

```
RootDirSectors  = (RootEntCnt*32 + BytsPerSec-1) / BytsPerSec      (0 en FAT32)
FATSz           = FATSz16 != 0 ? FATSz16 : FATSz32
FirstRootDirSec = RsvdSecCnt + NumFATs*FATSz16                     (FAT12/16)
FirstDataSector = RsvdSecCnt + NumFATs*FATSz + RootDirSectors
Sector(N)       = (N-2)*SecPerClus + FirstDataSector
CountOfClusters = (TotSec - FirstDataSector) / SecPerClus          (truncado)
```
El tipo lo decide **solo** `CountOfClusters`: `<4085` FAT12; `<65525` FAT16; si no, FAT32. La cadena `FilSysType` es informativa [MS-FAT] §3.3, §3.5. Cluster máximo válido = `CountOfClusters+1`.

### 1.2 Sector de arranque / BPB [MS-FAT] §3

| Off | Tam | Campo | Notas |
|---|---|---|---|
| 0 | 3 | jmpBoot | `EB xx 90` o `E9 xx xx` |
| 3 | 8 | OEMName | libre (no identifica el FS) |
| 11 | 2 | BytsPerSec | 512, 1024, 2048, 4096 |
| 13 | 1 | SecPerClus | 1,2,4…128 |
| 14 | 2 | RsvdSecCnt | ≠0 |
| 16 | 1 | NumFATs | recomendado 2 |
| 17 | 2 | RootEntCnt | 0 en FAT32; 512 recomendado en FAT16 |
| 19 | 2 | TotSec16 | 0 en FAT32 |
| 21 | 1 | Media | F0, F8–FF |
| 22 | 2 | FATSz16 | 0 en FAT32 |
| 24 | 2 | SecPerTrk | |
| 26 | 2 | NumHeads | |
| 28 | 4 | HiddSec | sectores antes de la partición |
| 32 | 4 | TotSec32 | |
| 510 | 2 | firma | `55 AA` |

FAT12/16 desde el 36: DrvNum 36(1), Reserved1 37(1), BootSig 38(1, `0x29`), VolID 39(4), VolLab 43(11), FilSysType 54(8).

FAT32 desde el 36: FATSz32 36(4), ExtFlags 40(2; bits 0-3 FAT activa, bit 7 = sin espejo), FSVer 42(2), RootClus 44(4), FSInfo 48(2), BkBootSec 50(2), Reserved 52(12), DrvNum 64(1), Reserved1 65(1), BootSig 66(1), VolID 67(4), VolLab 71(11), FilSysType 82(8).

**Copia de respaldo** (FAT32): sector 6; son 3 sectores de arranque, y la copia de FSInfo en el 7 [MS-FAT] §3.6, §5.

### 1.3 FSInfo (solo FAT32) [MS-FAT] §5
LeadSig 0(4)=`0x41615252`, StrucSig 484(4)=`0x61417272`, Free_Count 488(4), Nxt_Free 492(4), TrailSig 508(4)=`0xAA550000`. Los contadores son orientativos; `0xFFFFFFFF` = desconocido.

### 1.4 La FAT [MS-FAT] §4

| Significado | FAT12 | FAT16 | FAT32 (28 bits) |
|---|---|---|---|
| Libre | 000 | 0000 | 0000000 |
| Siguiente | 002…MAX | 0002…MAX | 0000002…MAX |
| Defectuoso | FF7 | FFF7 | FFFFFF7 |
| Fin de cadena (escribir) | FFF | FFFF | FFFFFFF |

La spec dice que los valores entre MAX+1 y el de "defectuoso" no deben usarse, y que `FF8–FFE` / `FFF8–FFFE` / `FFFFFF8–FFFFFFE` son reservados y *pueden* interpretarse como fin de cadena.

- FAT32: enmascarar con `0x0FFFFFFF`; los 4 bits altos son reservados.
- FAT12: desplazamiento = `N + N/2`; leer 16 bits; N impar → `>>4`, par → `&0x0FFF`. Una entrada puede cruzar sector.
- FAT[0] = byte Media + unos. FAT[1] = EOC; en FAT16/32 sus 2 bits altos son "limpio" (`0x8000` / `0x08000000`) y "sin errores de E/S" (`0x4000` / `0x04000000`).
- Al formatear, la FAT entera se pone a 0 (incluido lo que sobra tras la última entrada) [MS-FAT] §4.

### 1.5 Entrada de directorio de 32 bytes [MS-FAT] §6

| Off | Tam | Campo |
|---|---|---|
| 0 | 11 | Name (8+3, relleno con 0x20, página OEM) |
| 11 | 1 | Attr: 01 RO, 02 oculto, 04 sistema, 08 etiqueta, 10 directorio, 20 archivo; `0x0F` = LFN |
| 12 | 1 | NTRes |
| 13 | 1 | CrtTimeTenth (0–199) |
| 14 | 2 | CrtTime |
| 16 | 2 | CrtDate |
| 18 | 2 | LstAccDate |
| 20 | 2 | **FstClusHI** |
| 22 | 2 | WrtTime |
| 24 | 2 | WrtDate |
| 26 | 2 | **FstClusLO** |
| 28 | 4 | FileSize (0 en directorios; máx. 4 GiB−1) |

- `Name[0]`: `0xE5` borrada; `0x00` libre y no hay más después; `0x05` representa un `0xE5` real (Kanji).
- Fecha: bits 0-4 día, 5-8 mes, 9-15 año−1980. Hora: 0-4 segundos/2, 5-10 minutos, 11-15 horas. Sin zona horaria (hora local).
- Caracteres prohibidos en 8.3: `<0x20`, `" * + , . / : ; < = > ? [ \ ] |`, sin minúsculas.
- Subdirectorios: las dos primeras entradas son `.` (cluster del propio directorio) y `..` (cluster del padre; **0 si el padre es la raíz**). Sus fechas = las del directorio [MS-FAT] §6.5.
- **No parar en `0x00` al recuperar**: tras un formateo o reutilización puede haber entradas antiguas detrás **(deducción)**.

### 1.6 Nombres largos (LFN) [MS-FAT] §7

| Off | Tam | Campo |
|---|---|---|
| 0 | 1 | Ord (1..N; la última lleva `|0x40`) |
| 1 | 10 | Name1: caracteres 1-5 (UTF-16) |
| 11 | 1 | Attr = `0x0F` |
| 12 | 1 | Type = 0 |
| 13 | 1 | Chksum del nombre corto |
| 14 | 12 | Name2: caracteres 6-11 |
| 26 | 2 | FstClusLO = 0 |
| 28 | 4 | Name3: caracteres 12-13 |

En disco van **antes** de la entrada corta y en orden inverso (N, N−1, …, 1, corta). Terminan en `0x0000` y se rellenan con `0xFFFF`, salvo que el nombre sea múltiplo exacto de 13. Máximo 255 caracteres. Máscara para detectar LFN: `(Attr & 0x3F) == 0x0F`.

Suma de control sobre los 11 bytes del nombre corto [MS-FAT] §7.2:
```
sum = 0
para cada byte b de Name[0..11]:
    sum = (rotar_derecha_8bits(sum, 1) + b) mod 256
```

**Recuperación tras borrado (deducción):**
- `Ord` queda en `0xE5`, así que el orden se toma de la posición física (la LFN pegada a la corta es la n.º 1) y todas deben compartir `Chksum`.
- **El primer carácter perdido del nombre corto se puede calcular.** Cada paso de la suma es reversible (rotación + suma), así que dado `Chksum` y los bytes 1..10 existe un único byte 0. Si hay LFN no hace falta adivinar. Comprobarlo contra la primera letra del LFN (en mayúscula) como control; es un control débil de 8 bits, exigir además que el nombre sea coherente.

---

## 2. exFAT ([MS-exFAT], revisión 1.00)

### 2.1 Disposición [MS-exFAT] §2
Región de arranque principal (sectores 0–11) → respaldo (12–23) → alineación → FAT(s) en `FatOffset` → cluster heap en `ClusterHeapOffset`. Región de arranque: sector 0 VBR, 1–8 extendidos, 9 parámetros OEM, 10 reservado, **11 suma de control**.

`Sector(N) = ClusterHeapOffset + (N−2) · 2^SectorsPerClusterShift` (§5.1).

### 2.2 Sector de arranque [MS-exFAT] §3.1

| Off | Tam | Campo | Rango / notas |
|---|---|---|---|
| 0 | 3 | JumpBoot | `EB 76 90` |
| 3 | 8 | FileSystemName | `"EXFAT   "` |
| 11 | 53 | MustBeZero | |
| 64 | 8 | PartitionOffset | en sectores; 0 = ignorar |
| 72 | 8 | VolumeLength | sectores |
| 80 | 4 | FatOffset | ≥24 |
| 84 | 4 | FatLength | sectores |
| 88 | 4 | ClusterHeapOffset | sectores |
| 92 | 4 | ClusterCount | ≤ 2³²−11 |
| 96 | 4 | FirstClusterOfRootDirectory | |
| 100 | 4 | VolumeSerialNumber | derivado de fecha/hora del formateo |
| 104 | 2 | FileSystemRevision | `0x0100` |
| 106 | 2 | VolumeFlags | bit0 ActiveFat, 1 Dirty, 2 MediaFailure, 3 ClearToZero |
| 108 | 1 | BytesPerSectorShift | 9–12 |
| 109 | 1 | SectorsPerClusterShift | 0…25−BytesPerSectorShift (cluster ≤32 MiB) |
| 110 | 1 | NumberOfFats | 1 (2 solo TexFAT) |
| 111 | 1 | DriveSelect | |
| 112 | 1 | PercentInUse | 0–100 o FF |
| 510 | 2 | BootSignature | `AA55` |

Suma de arranque (§3.4): sobre los sectores 0–10, **omitiendo los bytes 106, 107 y 112**; el sector 11 repite el valor de 4 bytes.
```
sum = 0 (u32); para cada byte: sum = rotar_derecha_32(sum,1) + b
```

### 2.3 FAT y bitmap
- Entradas de 4 bytes: `[0]=F8 FF FF FF`, `[1]=FFFFFFFF`, siguiente cluster, `FFFFFFF7` defectuoso, `FFFFFFFF` fin [MS-exFAT] §4.
- La **asignación** la lleva el Allocation Bitmap, no la FAT (§5.1). Bit 0 del byte 0 = cluster 2; 1 = ocupado (§7.1.5).
- Si `NoFatChain=1`, las entradas FAT de ese archivo son **inválidas y no deben interpretarse**; es contiguo y ocupa `ceil(DataLength / tamaño_cluster)` (§6.3.4.2).
- La raíz siempre usa cadena FAT (§3.1.10).

### 2.4 Entradas de directorio (32 bytes) [MS-exFAT] §6, §7
`EntryType`: bits 0-4 TypeCode, bit 5 importancia (1 = benigna), bit 6 categoría (1 = secundaria), bit 7 **InUse**. `00` = fin de directorio; `01–7F` = sin usar (borrada).

| Activa | Borrada | Entrada |
|---|---|---|
| 81 | 01 | Allocation Bitmap |
| 82 | 02 | Up-case Table |
| 83 | 03 | Etiqueta de volumen |
| 85 | 05 | File |
| A0 | 20 | Volume GUID |
| C0 | 40 | Stream Extension |
| C1 | 41 | File Name |
| E0 / E1 | 60 / 61 | Vendor Extension / Allocation |

**File (85)** §7.4: SecondaryCount 1(1), SetChecksum 2(2), Attributes 4(2; RO, Hidden, System, —, Directory bit 4, Archive), Create 8(4), Modified 12(4), Accessed 16(4), Create10ms 20(1), Mod10ms 21(1), UTC offset create/mod/acc 22,23,24 (1 c/u).

**Stream Extension (C0)** §7.6: Flags 1(1; bit0 AllocationPossible, **bit1 NoFatChain**), NameLength 3(1), NameHash 4(2), **ValidDataLength 8(8)**, FirstCluster 20(4), DataLength 24(8).

**File Name (C1)** §7.7: Flags 1(1), FileName 2(30) = 15 caracteres UTF-16. Entradas = `ceil(NameLength/15)`; relleno `0x0000`. Prohibidos: `0000–001F " * / : < > ? \ |`.

**Bitmap (81)** §7.1: Flags 1(1; bit0 = cuál bitmap), FirstCluster 20(4), DataLength 24(8).
**Up-case (82)** §7.2: TableChecksum 4(4), FirstCluster 20(4), DataLength 24(8).
**Etiqueta (83)** §7.3: CharacterCount 1(1, ≤11), texto 2(22).

Orden del conjunto: `85, C0, C1…` (secundarias benignas al final).

Fechas (§7.4.8–7.4.10): u32 con bits 0-4 segundos/2, 5-10 minutos, 11-15 horas, 16-20 día, 21-24 mes, 25-31 año−1980. `10ms` = 0–199. UTC offset: bit 7 = válido, bits 0-6 con signo en pasos de 15 min. Fecha = hora local; UTC = local − offset.

Contenido entre `ValidDataLength` y `DataLength`: indefinido en disco; el SO devuelve ceros (§7.6.5). **Al recuperar, exportar `DataLength` bytes y poner a cero desde `ValidDataLength`** (deducción). Directorios: `ValidDataLength = DataLength`, máx. 256 MB (§7.6.7).

### 2.5 Sumas de control [MS-exFAT] §6.3.3, §7.6.4, §7.2.2
```
SetChecksum (u16): sobre (SecondaryCount+1)*32 bytes, omitiendo los bytes 2 y 3
                   sum = rotar_derecha_16(sum,1) + b
NameHash (u16):    misma operación sobre los bytes UTF-16 del nombre EN MAYÚSCULAS (según up-case)
TableChecksum u32: rotar_derecha_32 + b sobre la tabla tal como está en disco
```
La up-case recomendada comprimida tiene TableChecksum `0xE619D30D`; la compresión es `FFFF, n` = n mapeos identidad (§7.2.5).

**Entradas borradas (deducción):** restaurar el bit 7 de cada `EntryType` y luego verificar SetChecksum. Los borrados de Linux solo quitan ese bit [LX-exfat-dir], y el estudio de Windows 10 observa lo mismo [VDM] §3.7. Si la suma cuadra, el conjunto está íntegro; NameHash valida además el nombre.

---

## 3. Qué cambia al borrar

### 3.1 FAT con Windows (controlador de ejemplo `fastfat`, publicado por Microsoft)
Secuencia leída en el código:
1. Trunca el archivo a 0: pone `FstClusLO` (y, si el volumen es FAT32, `FstClusHI`) a 0 en la entrada y libera la cadena [FF-cleanup] [FF-alloc]. Solo si la asignación quedó en 0 continúa con el paso 2 [FF-cleanup].
2. `FatDeleteDirent` escribe `0xE5` en la entrada y en sus LFN, y **restaura solo** `FileSize` y `FstClusLO` [FF-dirsup].

Ese es el origen de la palabra alta perdida: queda **0**, no basura. Fuentes independientes observan lo mismo [NTCORE] [WIKI-UNDEL] [KC]. Que el `fastfat.sys` distribuido sea idéntico al ejemplo es [sin verificar].

En los archivos `.c` leídos del ejemplo (cleanup, allocsup, dirsup, dirctrl, fsctrl, strucsup) no hay ningún código de TRIM.

Resultado: sobreviven nombre (salvo 1.er byte), LFN, atributos, fechas, tamaño y 16 bits bajos. Se pierden la cadena FAT y los 16 bits altos.

### 3.2 FAT con Linux / Android
El código de `vfat` marca `0xE5` sin tocar los campos de cluster (`vfat_unlink` → `__fat_remove_entries` solo cambia `name[0]`) [LX-fatdir] [LX-namei]; al liberar los clusters pone a 0 cada entrada de la cadena y, con la opción `discard`, además descarta los sectores [LX-fatent]. **(deducción)** un borrado hecho en Linux/Android conserva `FstClusHI`; uno hecho en Windows no. Probar siempre primero el valor guardado. Qué driver usa cada versión de Android (vfat del kernel o FUSE) es [sin verificar].

### 3.3 Cámaras y otros firmwares
El comportamiento depende del firmware: cuáles conservan `FstClusHI` o la cadena FAT es [sin verificar]. No asumir: probar el valor leído y los candidatos.

### 3.4 exFAT
- Se apaga el bit 7 de cada entrada del conjunto (Linux: `type &= 0x7F`) y se ponen a 0 los bits del bitmap [VDM] §3.7 (Windows 10) [LX-exfat-dir] [LX-exfat-fat]. La especificación dice que el resto de campos de una entrada sin usar es **indefinido** [MS-exFAT] §6.2.1: que se conserven es comportamiento observado, no garantía; validar siempre con SetChecksum.
- **La FAT no se limpia**: las cadenas de archivos fragmentados siguen ahí [VDM] §5 [LX-exfat-fat].
- `FirstCluster` (32 bits), `DataLength`, nombre y `NoFatChain` quedan intactos [VDM] §5.
- El orden recomendado de borrado es: VolumeDirty=1, directorio, FAT, bitmap, VolumeDirty=0 [MS-exFAT] §8.1. Un corte puede dejar estados intermedios.
- **Entrada inactiva ≠ archivo borrado**: renombrar o mover también deja el conjunto antiguo inactivo, con el mismo primer cluster [VDM] §3.7. Deduplicar contra entradas activas.
- Linux con `discard` descarta los clusters al borrar [LX-exfat-fat].

---

## 4. Qué cambia al formatear

| Origen | Qué se sabe |
|---|---|
| Cualquier FAT | La FAT se pone entera a 0 al inicializar [MS-FAT] §4. Los clusters de datos no tienen por qué tocarse. |
| Windows Vista+ **completo** | Escribe ceros en todo el volumen [KB941961]. |
| Windows **rápido** (`/q`) | No escribe ceros en todo el volumen [KB941961]; la ayuda dice que elimina la tabla de archivos y la raíz sin revisar sector a sector, y que `/NoTrim` evita el envío de TRIM durante el formato (luego, por defecto lo envía) [FMT]. Detalle byte a byte (nueva VBR, FAT a 0, raíz a 0; en exFAT nuevo bitmap, up-case y raíz, y si la FAT exFAT se pone entera a 0): [sin verificar]. |
| SD Card Formatter rápido | Reinicia los parámetros del FS; **no** borra los datos [SDF-man] [SDF-faq]. |
| SD Card Formatter *overwrite* | Sobrescribe toda el área de usuario: irrecuperable. Si se cancela, no se sobrescribe pero el FS **sí** queda reinicializado [SDF-man]. |
| exfatprogs `mkfs.exfat` (Linux) | Por defecto es rápido **y con discard** de todo el dispositivo (si es de bloques). Rápido: solo pone a cero los primeros 64 KiB, y escribe las entradas FAT de sus estructuras (0, 1, bitmap, up-case, raíz), sin limpiar toda la FAT (que empieza tras 1 MiB de alineación, fuera de los 64 KiB). `-f` pone todo a cero; `-K` sin discard [EP-mkfs] [EP-h] [EP-man]. |
| Android (`vold`) | FAT: `newfs_msdos -O android -A` [AOSP-vfat]; exFAT: `mkfs.exfat -n External` [AOSP-exfat]. Qué implementación de `mkfs.exfat` trae cada equipo y si descarta: [sin verificar]. Si es exfatprogs, descartaría por defecto. |
| Cámaras | Una fuente no oficial afirma que escriben arranque, FAT y raíz nuevos [CAM]. Algunas ofrecen formato "de bajo nivel" que puede borrar: depende del modelo [sin verificar]. |

**Consecuencias (deducción)**
- FAT32 reformateado con la misma geometría: se pierden la FAT y el primer cluster de la raíz (nombres de nivel raíz); los **subdirectorios** sobreviven completos, con las entradas *sin* `0xE5` y con `FstClusHI` intacto. Es el mejor escenario de FAT: nombre, ruta, tamaño y cluster inicial exactos; solo falta la cadena.
- exFAT reformateado: en los conjuntos de subdirectorios, los archivos `NoFatChain` son **exactos**. Los fragmentados dependen de que la FAT vieja sobreviva: comprobar su coherencia en vez de asumir que está borrada.
- Si el primer MiB de la FAT está intacto o no depende de quién formateó: decidirlo leyendo, no por el sistema.

### 4.1 TRIM / discard en SD y USB
- La spec SD define Erase (CMD32/33/38); tras borrar, los datos leen todo 0 o todo 1 según la tarjeta (registro SCR, `DATA_STAT_AFTER_ERASE`) [SD-PHY]. Discard y FULE son de versiones posteriores (6.00) [sin verificar: no leídas].
- `fsutil` documenta las notificaciones de borrado para NTFS y ReFS, no para FAT/exFAT [FSUTIL]. `Optimize-Volume` no hace nada en una "FAT extraíble" [OPTVOL]. Un fabricante indica que por USB Windows solo envía TRIM con UASP y NTFS/ReFS [PLUG]. Qué hacen `fastfat.sys`/`exfat.sys` al borrar en una FAT fija o en SD: [sin verificar].
- Regla práctica **(deducción)**: muestrear; si los clusters de una entrada leen todo `00` o `FF`, marcar "sin datos (borrado/descartado)".

---

## 5. Palabra alta del cluster en FAT32

Candidatos: `C = (H << 16) | FstClusLO`, con `H = 0 … (CountOfClusters+1) >> 16`, `2 ≤ C ≤ CountOfClusters+1`. Un volumen de 32 GiB con clusters de 16 KiB tiene ~2 M de clusters → ~32 candidatos.

**Si el valor leído de `FstClusHI` ≠ 0**, probarlo primero. Orden de filtros **(deducción)**, de barato a caro:
1. **FAT:** `C` debe estar libre (archivo borrado, sin reutilizar). Tras formateo no aplica.
2. **Directorios:** el cluster `C` debe empezar con `.` cuyo cluster es exactamente `C`, y `..` con el del padre (0 = raíz) [MS-FAT] §6.5. Es casi una prueba.
3. **Archivos:** firma al inicio del cluster coherente con la extensión; después validador completo (estructura interna, tamaño declarado = `FileSize`).
4. **Vecinos:** usar la palabra alta de entradas intactas cercanas del mismo directorio [NTCORE] (heurística del autor, sin garantía; falla con fragmentación).
5. **Orden temporal:** archivos de un mismo directorio creados seguidos suelen tener clusters crecientes; la investigación combina FAT, fecha de creación e identificación de tipo [CHANG] (solo leído el resumen). Los rangos no deben solaparse entre archivos.
6. Si quedan varios válidos, mostrarlos todos como "Probable"; si ninguno, "no localizado". Nunca elegir `H=0` por defecto sin validar.

Aplicar lo mismo a directorios borrados: sin su palabra alta se pierde el subárbol. Además, el barrido global de clusters que empiezan por `.`/`..` los encuentra igual.

---

## 6. Archivos fragmentados y reconstrucción sin FAT

### 6.1 Qué hay disponible

| Caso | Cadena | Estrategia |
|---|---|---|
| exFAT, `NoFatChain=1` | no existe ni hace falta | Contiguo exacto [MS-exFAT] §6.3.4.2 |
| exFAT, `NoFatChain=0`, borrado | suele sobrevivir [VDM] | Seguir FAT con validaciones |
| FAT borrado | puesta a 0 [LX-fatent] | Heurísticas |
| Formateado | FAT a 0 [MS-FAT]; exFAT según formateador | Heurísticas |
| 2.ª FAT distinta de la 1.ª | posible resto | Probar ambas (deducción) |

Validar una cadena exFAT vieja: longitud exacta = `ceil(DataLength/cluster)`, termina en `FFFFFFFF`, sin ciclos (la spec prohíbe apuntar a una entrada anterior **de la misma cadena**, §4.1.3; no exige números crecientes: un archivo fragmentado puede saltar a un cluster menor), dentro de rango, clusters libres en el bitmap, sin colisión con otros archivos [VDM] §5.1. Si algún cluster está ocupado: "parcialmente sobrescrito".

### 6.2 FAT sin cadena (deducción salvo indicación)
1. **Contiguo** desde `C`, `n = ceil(size/cluster)`. Validar.
2. **Contiguo saltando ocupados** (según la FAT actual): refleja un asignador que rellenó huecos.
3. Si falla el validador, localizar el **punto de ruptura** (primer cluster donde el formato deja de ser válido) y buscar la continuación: clusters libres siguientes, excluyendo los que son inicio de otros archivos conocidos o clusters de directorio.
4. **Bifragment gap carving** (dos fragmentos con cabecera y pie: probar todos los huecos entre ambos, descartando los que el validador rechaza) [PAT-CARVE]. Más fragmentos requiere métodos de grafo/SmartCarving [sin verificar].
5. El `FileSize` de la entrada fija el número exacto de clusters y el final: ventaja grande sobre el carving puro.
6. Mapa de exclusión: cada archivo verificado reserva sus clusters y reduce el espacio de búsqueda de los demás. Procesar primero lo seguro.

Cámaras: un estudio prevé poca fragmentación en tarjetas exFAT de cámara [VDM] §5.2 (es una previsión, no una medición). Grabaciones simultáneas (foto+vídeo, proxies, varias pistas, dashcams en bucle) intercalan clusters [sin verificar].

Contenido anterior de un archivo acortado: en exFAT la cadena FAT vieja puede seguir más allá de `DataLength` [VDM] §5.3.

---

## 7. Deducción de geometría (formateado o VBR dañada)

Recoger **todas** las hipótesis y puntuarlas; puede haber restos de varios formatos (no mezclar).

### 7.1 Fuentes directas
- FAT32: VBR respaldo en sector 6, FSInfo en 1 y 7 [MS-FAT] §3.6. exFAT: respaldo en sector 12, validable con su suma [MS-exFAT] §3.4.
  Tras reformatear, el respaldo suele ser ya el nuevo **(deducción)**: la copia antigua solo sobrevive si cambió la posición o el tipo de FS.
- Barrido por sector buscando firmas de VBR antiguas (`EXFAT   ` en +3; `55 AA` en +510 con BPB plausible); `PartitionOffset`/`HiddSec` indican dónde empezaba.
- Tabla MBR/GPT (tipo MBR `07h` para exFAT) [MS-exFAT] §10.2.

### 7.2 FAT32 con subdirectorios (deducción, método principal)
Cada cluster que empieza por `.          ` + `..         ` declara su número `N` y está en un sector conocido `S`, con `S = DataStart + (N−2)·SPC`. Con dos directorios:
```
SPC       = (S1 − S2) / (N1 − N2)          → debe ser potencia de 2, 1..128
DataStart = S1 − (N1 − 2)·SPC
```
Votar entre todos los pares. Exacto y sin firmas de archivos. `FstClusHI` del `.` está intacto salvo directorios borrados en Windows (probar `H`). Para restos de FAT antigua: `FATSz` ≈ `(CountOfClusters+2)·4` redondeado a sector; `RsvdSecCnt = DataStart − NumFATs·FATSz`.

### 7.3 exFAT (deducción)
- No hay `.`/`..`. Buscar en todo el disco conjuntos 85+C0+C1 con SetChecksum válido, y la tríada de raíz 83/81/82.
- La entrada 81 da el cluster del bitmap y su `DataLength` ≈ `ClusterCount/8`; la 82 permite localizar la up-case (checksum conocido) y fijar su sector.
- Para cada `SPC = 2^k` y cada par (entrada con `FirstCluster=N` y extensión X, cabecera tipo X hallada en sector S alineado): voto a `DataStart = S − (N−2)·SPC`. Gana el histograma. Los directorios ayudan: el cluster de un subdirectorio debe empezar por entradas válidas (85).

### 7.4 Valores por defecto (para ordenar hipótesis, nunca como verdad)

FAT32 según la tabla de la utilidad de Microsoft (sectores de 512, RsvdSecCnt=32, NumFATs=2; por debajo de 32,5 MB la tabla da error) [MS-FAT] §3.4:

| Volumen | Cluster |
|---|---|
| ≤260 MB | 0,5 KiB |
| ≤8 GB | 4 KiB |
| ≤16 GB | 8 KiB |
| ≤32 GB | 16 KiB |
| >32 GB | 32 KiB |

FAT16 (misma fuente; RsvdSecCnt=1, 2 FAT, 512 entradas raíz): ≤16 MB 1 KiB; ≤128 MB 2; ≤256 MB 4; ≤512 MB 8; ≤1 GB 16; ≤2 GB 32 KiB.

exFAT en exfatprogs: <7 MiB 512 B; ≤256 MiB 4 KiB; ≤32 GiB 32 KiB; mayor 128 KiB [EP-lib]; alineación por defecto 1 MiB [EP-inc]. La tabla de Windows coincide según un espejo de su KB [MSKB-espejo] (la página oficial no devolvió las tablas). Tarjetas de fábrica o SD Formatter usan otra disposición (ver §8): no dar por hechos clusters de 128 KiB en SDXC.

---

## 8. Tarjetas SD

Capacidad y sistema según la SD Association [SDA-CAP]:

| Tipo | Capacidad | FS |
|---|---|---|
| SD (SDSC) | ≤2 GB | FAT12/16 |
| SDHC | 2–32 GB | FAT32 |
| SDXC | 32 GB–2 TB | exFAT |
| SDUC | 2–128 TB | exFAT |

- Los usuarios y dispositivos pueden saltarse la norma (FAT32 en SDXC): detectar por contenido, no por capacidad **(deducción)**.
- La SD Association dice que su formateador usa parámetros FAT optimizados para la memoria flash [SDF-faq]. Que la spec alinee particiones y datos a la "boundary unit" solo consta en una fuente secundaria [SDF-GH]; los valores por capacidad (partición en sector 8192 en SDHC, 32768 en SDXC) [sin verificar].
- El área protegida no la formatea el SD Formatter [SDA-FMT].
- exFAT puede llevar en el sector 9 (OEM Parameters) la estructura Flash Parameters con `EraseBlockSize` y `PageSize`, GUID `{0A0C7E46-3399-4021-90C8-FA6D389C4BA2}` [MS-exFAT] §3.3.4.
- Daños físicos, capacidad falsa y controladora en solo lectura: fuera de este documento.

---

## Implicaciones para Blueless

1. **Parser propio** para FAT/exFAT que lea entradas borradas, con límites y sin confiar en ningún campo (RS-03). El tipo FAT se decide por número de clusters, pero en modo recuperación aceptar BPB inconsistente y generar hipótesis.
2. `FsScanner` debe recibir **geometría como parámetro** (hipótesis), no leerla solo de la VBR.
3. Modelo: guardar `fs_variant`, geometría, origen de la cadena (`fat1`, `fat2`, `no_fat_chain`, `asumido_contiguo`, `reconstruido`), candidatos de cluster y `valid_data_length`.
4. Cambios sugeridos a `SPEC.md`:
   - §8: borrado exFAT = apagar bit 7 (también `E0/E1`); exportar ceros tras `ValidDataLength`; inactivo puede ser renombrado/movido.
   - §9: la palabra alta en borrados de Windows es 0 siempre que C>0xFFFF; Linux la conserva. El 1.er carácter corto **sí** se recupera con la suma LFN.
   - §10: "en exFAT y FAT32 el formato borra las FAT" es demasiado fuerte para exFAT: exfatprogs no limpia toda la FAT (sí puede hacer discard). Windows sin verificar.
   - §2: añadir FAT12/16 (SD ≤2 GB y cámaras antiguas); el coste extra es pequeño.
   - §12: un archivo de ceros legítimo no debe marcarse "Sobrescrito" sin más (usar `ValidDataLength` y el tipo).
5. Orden de trabajo: exFAT/NoFatChain y FAT32 subdirectorios (resultados exactos) → palabra alta → cadenas exFAT → geometría → fragmentos.
6. Experimentos pendientes antes de dar nada por cierto (en VHD/SD real, con volcado antes y después): formato rápido de Windows en FAT32 y exFAT (¿FAT a 0 entera?), borrado desde Explorador en Windows 11, TRIM en lector SD/USB, formato y borrado en al menos una cámara y un Android.

## Casos de prueba

| ID | Preparación | Esperado |
|---|---|---|
| F-01 | FAT12, FAT16, FAT32 con 4084/4085 y 65524/65525 clusters | Tipo correcto |
| F-02 | FAT32, borrar en Windows archivo con cluster >0xFFFF | `FstClusHI`=0; se localiza por candidatos; hash idéntico |
| F-03 | Igual, borrado en Linux | `FstClusHI` intacto, usado directamente |
| F-04 | Borrado con LFN de 13, 14, 26 y 255 caracteres, con acentos y emoji | Nombre completo; 1.er carácter corto calculado |
| F-05 | LFN huérfanas o con checksum erróneo | Se descartan, sin pánico |
| F-06 | Directorio borrado en cluster alto | Árbol recuperado verificando `.` |
| F-07 | Fragmentado en 2 y 3 trozos, borrado | 2: recuperado; 3: parcial con motivo, nunca "Verificado" falso |
| F-08 | Formato rápido FAT32 misma y distinta geometría | Subdirectorios con ruta; geometría deducida por `.`/`..` |
| F-09 | VBR y respaldo borrados | Geometría correcta por votación |
| F-10 | Cadena FAT con ciclo / fuera de rango | Corte seguro |
| E-01 | exFAT, borrar contiguo y fragmentado | Ambos bit a bit; SetChecksum válido tras restaurar bit 7 |
| E-02 | Renombrar y mover sin borrar | No aparecen como borrados duplicados |
| E-03 | `ValidDataLength` < `DataLength` | Cola a cero |
| E-04 | Cluster reutilizado tras borrar | "Sobrescrito"/"Parcial" |
| E-05 | Cluster 0x40000+, sectores de 4096, cluster de 32 MiB | Sin desbordamientos |
| E-06 | Reformateo: Windows rápido, mkfs `-K`, mkfs por defecto, `-f`, SD Formatter rápido y overwrite, cámara, Android | Registrar qué sobrevive; con ceros, diagnosticar "sin datos" |
| E-07 | Dos formatos sucesivos con distinto cluster | Generaciones separadas |
| E-08 | Conjunto que cruza límite de cluster de directorio | Se recompone siguiendo la cadena del directorio |
| X-01 | Fuzzing de VBR, FAT y entradas | Sin pánicos ni lecturas fuera de rango |

---

## Fuentes

**Usadas**
- [MS-FAT] Microsoft FAT Specification (2005, contribución a la SDA), copia en MIT: https://academy.cba.mit.edu/classes/networking_communications/SD/FAT.pdf
- [MS-exFAT] https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification
- [VDM] Vandermeer et al., *Forensic Analysis of the exFAT artefacts*: https://arxiv.org/pdf/1804.08653
- [FF-cleanup] https://github.com/microsoft/Windows-driver-samples/blob/main/filesys/fastfat/cleanup.c
- [FF-alloc] https://github.com/microsoft/Windows-driver-samples/blob/main/filesys/fastfat/allocsup.c
- [FF-dirsup] https://github.com/microsoft/Windows-driver-samples/blob/main/filesys/fastfat/dirsup.c
- [LX-fatdir] https://github.com/torvalds/linux/blob/master/fs/fat/dir.c (GPL)
- [LX-fatent] https://github.com/torvalds/linux/blob/master/fs/fat/fatent.c (GPL)
- [LX-exfat-dir] https://github.com/torvalds/linux/blob/master/fs/exfat/dir.c (GPL)
- [LX-exfat-fat] https://github.com/torvalds/linux/blob/master/fs/exfat/fatent.c (GPL)
- [EP-mkfs] https://github.com/exfatprogs/exfatprogs/blob/master/mkfs/mkfs.c (GPL)
- [EP-h] https://github.com/exfatprogs/exfatprogs/blob/master/mkfs/mkfs.h (GPL)
- [EP-man] https://man.archlinux.org/man/mkfs.exfat.8
- [EP-lib] https://github.com/exfatprogs/exfatprogs/blob/master/lib/libexfat.c (GPL)
- [EP-inc] https://github.com/exfatprogs/exfatprogs/blob/master/include/libexfat.h (GPL)
- [LX-namei] https://github.com/torvalds/linux/blob/master/fs/fat/namei_vfat.c (GPL)
- [FMT] https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/format
- [OPTVOL] https://learn.microsoft.com/en-us/powershell/module/storage/optimize-volume
- [PLUG] https://kb.plugable.com/trim-an-ssd-in-windows-10 (fabricante)
- [SD-PHY] https://www.cs.utexas.edu/~simon/395t_os/resources/Part_1_Physical_Layer_Simplified_Specification_Ver_3.01_Final_100518.pdf
- [PAT-CARVE] https://patents.google.com/patent/US9348832
- [AOSP-vfat] https://android.googlesource.com/platform/system/vold/+/refs/heads/main/fs/Vfat.cpp
- [AOSP-exfat] https://android.googlesource.com/platform/system/vold/+/refs/heads/main/fs/Exfat.cpp
- [KB941961] https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/format-command-not-write-zeros-to-disk
- [FSUTIL] https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/fsutil-behavior
- [SDA-CAP] https://www.sdcard.org/developers/sd-standard-overview/capacity-sd-sdhc-sdxc-sduc/
- [SDA-FMT] https://www.sdcard.org/downloads/formatter/
- [SDF-faq] https://www.sdcard.org/downloads/formatter/faq/
- [SDF-man] https://www.sdcard.org/pdf/SD_CardFormatterUserManualEN.pdf
- [NTCORE] https://ntcore.com/?p=676 (blog)
- [WIKI-UNDEL] https://en.wikipedia.org/wiki/Undeletion
- [KC] https://kcall.co.uk/recovering%20files.html (página de aficionado)

**Usadas solo por resumen o extracto de buscador (no leídas enteras)**
- [KUTS] https://www.researchgate.net/publication/371920634_The_Peculiarities_of_Deleted_Files_Recovery_in_FAT32_File_System (403 al intentar leerlo)
- [CHANG] https://link.springer.com/chapter/10.1007/978-3-030-37337-5_38 (503 al intentar leerlo)
- [SDF-GH] https://github.com/blaufish/sdcardformatting (secundaria)
- [CAM] https://ffotografoshop.net/should-you-format-your-memory-card-in-the-camera-or-a-computer/ (baja fiabilidad)
- [MSKB-espejo] https://blog.csdn.net/DlMmU/article/details/103884940 (espejo de la KB 140365)

**Fallaron o no sirvieron**
- FAT32 spec 1.03 en Harvard (conexión cortada): https://cscie92.dce.harvard.edu/spring2024/
- Misma spec en Northeastern (404): https://course.khoury.northeastern.edu/csg256/handouts/fat32_spec_1.03.pdf
- Foro Parallax (HTTP 202 sin PDF): https://forums.parallax.com/uploads/attachments/52979/61992.pdf
- `fatgen103.doc` de Microsoft: descargado, no leído (se usó la versión 2005, más reciente): https://download.microsoft.com/download/1/6/1/161ba512-40e2-4cc9-843a-923143f3456c/fatgen103.doc
- Springer (503), texto completo de [CHANG]: no obtenido.
- KB de tamaños de cluster de Microsoft, sin tablas: https://support.microsoft.com/en-us/topic/default-cluster-size-for-ntfs-fat-and-exfat-9772e6f1-e31a-00d7-e18f-73169155af95
- SD *File System Specification* (parte 2): no obtenida.
- Sin fuente fiable encontrada: formato rápido de Windows byte a byte, TRIM en SD/USB con FAT/exFAT, borrado y formato en cámaras concretas, forense específica de Android.

---

## Especificación de implementación

Todo es entrada hostil. Aritmética en `u64` comprobada; ningún bucle sin límite. *(límite propio)* = decisión de diseño.

### E1. Estructuras

```
BPB común     00 jmp | 0B bps:u16 | 0D spc:u8 | 0E rsvd:u16 | 10 nfats:u8 | 11 root_ents:u16 | 13 tot16:u16
              15 media | 16 fatsz16:u16 | 1C hidden:u32 | 20 tot32:u32 | 1FE 55 AA
BPB FAT32     24 fatsz32:u32 | 28 ext_flags:u16 | 2A fsver:u16 | 2C root_clus:u32 | 30 fsinfo:u16
              32 bkboot:u16 | 42 bootsig | 43 volid:u32 | 47 label[11] | 52 fstype[8]
FSInfo        000 41615252 | 1E4 61417272 | 1E8 free:u32 | 1EC next:u32 | 1FC AA550000
Dir (32)      00 name[11] | 0B attr | 0C ntres | 0D ctime10 | 0E ctime | 10 cdate | 12 adate
              14 clus_hi:u16 | 16 wtime | 18 wdate | 1A clus_lo:u16 | 1C size:u32
LFN (32)      00 ord | 01 name1[5×u16] | 0B 0F | 0C 0 | 0D chksum | 0E name2[6] | 1A 0 | 1C name3[2]

exFAT boot    03 "EXFAT   " | 0B..3F ceros | 40 part_off:u64 | 48 vol_len:u64 | 50 fat_off:u32
              54 fat_len:u32 | 58 heap_off:u32 | 5C clus_count:u32 | 60 root_clus:u32 | 64 serial:u32
              68 rev:u16 | 6A vol_flags:u16 | 6C bps_shift:u8 | 6D spc_shift:u8 | 6E nfats:u8
              6F drive | 70 percent | 1FE 55 AA
File      85  00 type | 01 sec_count | 02 set_chk:u16 | 04 attrs:u16 | 08 ctime:u32 | 0C mtime:u32
              10 atime:u32 | 14 c10ms | 15 m10ms | 16 c_utc | 17 m_utc | 18 a_utc
Stream    C0  00 type | 01 flags (1=alloc, 2=NoFatChain) | 03 name_len | 04 name_hash:u16
              08 valid_len:u64 | 14 first_clus:u32 | 18 data_len:u64
Name      C1  00 type | 01 flags | 02 nombre[15×u16]
Bitmap    81  01 flags | 14 first_clus | 18 data_len        Up-case 82: 04 chk:u32 | 14 | 18
Label     83  01 n (<=11) | 02 texto
```

### E2. Algoritmo

```
montar_fat(bpb):                         # en modo estricto; en recuperación cada fallo baja confianza
  bps ∈ {512,1024,2048,4096}; spc ∈ {1,2,4,..,128}; rsvd>0; nfats ∈ 1..=4 (límite propio)
  fatsz = fatsz16 o fatsz32 (>0); tot = tot16 o tot32
  root_secs = (root_ents*32 + bps-1)/bps
  data = rsvd + nfats*fatsz + root_secs ; exigir data < tot
  n = (tot-data)/spc ; tipo por n (<4085, <65525, resto)
  exigir fatsz*bps >= bytes_de_fat(n+2)

fat(c): exigir 2 <= c <= n+1 ; FAT12 off=c+c/2 (16 bits) ; FAT16 2c ; FAT32 4c & 0FFFFFFF
cadena(c, máx): visitados; mientras 2<=c<=n+1, no visitado, len<máx: push; c=fat(c)
                devolver (lista, fin = EOC | libre | malo | fuera_de_rango | ciclo)

leer_dir(clusters, borrado):
  lfn = []
  para cada e de 32 bytes (máx. 2 MiB por directorio, límite propio):
     si name[0]==00: en recuperación seguir, marcando "tras fin"
     si (attr & 3F)==0F: acumular en lfn; continuar
     borrada = name[0]==E5
     frag = sufijo contiguo de lfn con el mismo chksum (máx. 20 entradas)
     si no borrada: exigir ord N|40, N-1, ..., 1 y chksum == suma(name)
     si borrada: recuperar name[0] invirtiendo la suma; comprobar contra el LFN (control débil)
     nombre = LFN (cortar en 0000) o 8.3 (05 => E5) ; emitir ; lfn = []

invertir_suma(chk, name[1..11]):  s = chk
  para i de 10 a 1: s = rol8((s - name[i]) & FF, 1)
  name[0] = s                                  # suma final = rotr(0)+name[0] = name[0]

candidatos(e):  lo = clus_lo ; hi_guardado primero si != 0
  C = (h<<16)|lo, h en 0..=(n+1)>>16, 2<=C<=n+1 ; ordenar con los filtros de §5

extraer_fat(e, C):
  k = ceil(size/cluster) ; si size==0: vacío
  si e activa: cadena(C,k)   si borrada: política contiguo / saltando ocupados (§6.2), marcar "asumido"

montar_exfat(boot):
  suma de sectores 0..10 == sector 11 (si no: probar respaldo en sector 12)
  9<=bps_shift<=12 ; spc_shift <= 25-bps_shift ; nfats ∈ {1,2} ; FFFFFFF5 >= clus_count
  fat_off>=24 ; fat_len*bps >= (clus_count+2)*4 ; heap_off >= fat_off+fat_len*nfats
  vol_len >= heap_off + clus_count<<spc_shift ; 2<=root_clus<=clus_count+1

leer_conjunto(dir, i):
  t = byte0 ; activo = t&80 ; base = t|80 ; exigir base==85 ; n = sec_count ; 2<=n<=255, sin salir del directorio
  las n siguientes: (t_i|80) con bit6 (secundaria) ; [0]==C0 ; luego k=ceil(name_len/15) C1 ; 1<=name_len
  copiar; poner bit 7 en cada type; suma16 (saltando bytes 2,3) == set_chk
  name_hash == suma16(up-case(nombre))        # si falla: nombre dudoso
  exigir valid_len <= data_len <= clus_count<<cluster_shift
  first_clus==0 => data_len==0 ; si no 2<=first_clus<=clus_count+1

extraer_exfat(s):
  k = ceil(data_len/cluster)
  NoFatChain: exigir first+k-1 <= clus_count+1 ; contiguos
  si no: cadena por FAT; válida si longitud k, último FFFFFFFF, sin repetidos (los saltos hacia clusters menores son legales)
         si no es válida: candidato contiguo, marcado "asumido"
  estado = libres en bitmap? "Probable" : "Parcial/Sobrescrito"
  escribir data_len bytes; cero desde valid_len
```

Un nombre de 255 caracteres usa 18 secundarias (1 Stream + 17 Name); detrás puede haber secundarias benignas.

### E3. Límites

| Dato | Regla |
|---|---|
| cluster | 2..=cuenta+1 antes de calcular offset |
| cadena | visitados + longitud máxima = clusters del volumen |
| directorio | exFAT ≤ 256 MiB [MS-exFAT] §7.6.7; recursión ≤ 128 y visitados |
| tamaño de archivo | FAT ≤ 4 GiB−1; no preasignar según `size`/`data_len` |
| nombre | ≤ 255 UTF-16; sanear al exportar (separadores, `..`, reservados de Windows) |
| up-case | tabla comprimida `FFFF n`: no pasar de 65536 mapeos |
| offset final | ≤ tamaño del dispositivo |

### E4. Experimentos que lo cierran

VHD/SD real, imagen antes y después, hashes. Registrar versión de Windows/firmware.

| Id | Pregunta | Procedimiento | Decide |
|---|---|---|---|
| F1 | `fastfat.sys` real = ejemplo (§3.1) | borrar archivo con cluster > 0xFFFF desde Explorador y `del`, Win10 y 11 | palabra alta |
| F2 | Formato rápido Windows FAT32 y exFAT | diff por sectores, con y sin `/NoTrim` | ¿FAT a 0 entera?, qué sobrevive |
| F3 | TRIM al borrar/formatear en SD y USB (lector, pendrive, disco FAT fijo) | muestrear clusters a 0 s, 10 min, tras expulsar; trazar con ETW si leen datos | mensaje "sin datos" |
| F4 | exFAT: ¿Windows conserva campos y FAT al borrar/renombrar? | 3 archivos fragmentados, borrar, renombrar, mover | §3.4 |
| F5 | Android: driver y `mkfs.exfat` de cada equipo | formatear y borrar en 2 equipos, diff | §3.2, §4 |
| F6 | Cámaras: borrado, formato, fragmentación foto+vídeo | al menos 2 cámaras | §3.3, §6 |
| F7 | SD Formatter rápido y disposición de fábrica | leer MBR/VBR de tarjetas nuevas por capacidad | §7.4, §8 |
| F8 | Tasa de acierto de candidatos de palabra alta | corpus con borrados reales, medir por filtro | orden de §5 |
