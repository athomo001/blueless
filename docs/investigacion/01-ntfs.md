# 01. NTFS para recuperación de datos (referencia de implementación)

Investigado en la web el 2026-12-26. Segunda ronda (mismo día): se descargaron y leyeron las páginas completas; lo corregido está marcado en el texto y la "Especificación de implementación" está al final.

**Cómo leer las marcas**
- `[X]` = fuente (URL al final, en "Referencias").
- `[derivado]` = deducción propia a partir de estructuras citadas. Hay que probarla con imágenes de prueba.
- `[sin verificar]` = viene de memoria. **No programar contra ella sin comprobarla.**
- Todos los enteros son little-endian. Fechas: FILETIME UTC. Cadenas: UTF-16LE sin BOM. [M]

**Licencias.** Este documento describe formatos con palabras propias. No copiar código de ntfs-3g, ntfsprogs/ntfsundelete, TestDisk ni del driver `ntfs3` de Linux (GPL) [sin verificar la licencia de cada uno]. `ntfs3` se leyó en la segunda ronda solo para confirmar hechos del formato [N3]. libfsntfs es LGPLv3+ [LFS]: tampoco copiar su código. La crate `ntfs` es MIT/Apache-2.0 [CR].

---

## 1. Volumen y sector de arranque ($Boot)

Offsets desde el inicio del volumen [M][FB]:

| Off | Tam | Campo |
|---|---|---|
| 0x00 | 3 | salto (`EB 52 90` habitual) |
| 0x03 | 8 | firma `"NTFS    "` |
| 0x0B | 2 | bytes por sector (256..4096) |
| 0x0D | 1 | sectores por clúster: 0..128 literal; 244..255 → `2^(256-n)` |
| 0x0E..0x14 | | ceros en NTFS (reserved, FATs, root entries, total16) |
| 0x15 | 1 | media descriptor |
| 0x1C | 4 | sectores ocultos (NTFS no lo usa) |
| 0x28 | 8 | sectores totales del volumen |
| 0x30 | 8 | LCN de `$MFT` |
| 0x38 | 8 | LCN de `$MFTMirr` |
| 0x40 | 1 | tamaño de registro MFT: 0..127 = clústeres; 128..255 = `2^(256-n)` bytes (0xF6 → 1024) |
| 0x44 | 1 | tamaño de bloque de índice (misma codificación) |
| 0x48 | 8 | número de serie (los 32 bits bajos son el serial de Windows) |
| 0x1FE | 2 | `55 AA` |

- `tamaño_clúster = bytes_por_sector × sectores_por_clúster`; `offset_MFT = inicio_volumen + LCN × clúster`. [M]
- Clústeres admitidos: 512 B a 64 KiB, y 128 KiB a 2 MiB desde Windows 10 1903. [M][FMT]
- **Copia de respaldo** del boot: justo después del último clúster del volumen (a menudo el último sector de la partición, pero no siempre); no cuenta en "sectores totales". [M]
- BitLocker cambia la firma a `-FVE-FS-` (`EB 58 90 ...` en Win7+). [M]
- Validar siempre: potencias de 2, LCN dentro del volumen, registro ≥ 512. Es entrada no confiable. [derivado]

### 1.1 Archivos de metadatos (índice MFT fijo) [M]

0 `$MFT`, 1 `$MFTMirr` (copia de los 4 primeros registros), 2 `$LogFile`, 3 `$Volume`, 4 `$AttrDef`, 5 raíz `.`, 6 `$Bitmap`, 7 `$Boot`, 8 `$BadClus`, 9 `$Secure`, 10 `$UpCase`, 11 `$Extend`, 12-15 reservados, 16-23 sin uso. Dentro de `$Extend`: `$Quota`, `$ObjId`, `$Reparse`, `$RmMetadata`, `$Deleted` (Win10) y `$UsnJrnl` (índice no fijo).

## 2. MFT: registro FILE

El tamaño típico es 1024 bytes [M]; hay volúmenes con registros grandes (`format /L`) [FMT], así que **leerlo del boot y, al carvear, probar 1024 y 4096**. [derivado]

Cabecera [M]:

| Off | Tam | Campo |
|---|---|---|
| 0x00 | 4 | `FILE` (o `BAAD`: chkdsk detectó fixup incorrecto) |
| 0x04 | 2 | offset del array de fixup (USA) |
| 0x06 | 2 | número de palabras del USA |
| 0x08 | 8 | LSN de `$LogFile` |
| 0x10 | 2 | número de secuencia (sube al liberar el registro) |
| 0x12 | 2 | contador de enlaces duros |
| 0x14 | 2 | offset del primer atributo |
| 0x16 | 2 | flags: `0x1` en uso, `0x2` directorio, `0x4` en `$Extend`, `0x8` índice de vista |
| 0x18 | 4 | bytes usados |
| 0x1C | 4 | bytes asignados |
| 0x20 | 8 | referencia al registro base (0 si es base) |
| 0x28 | 2 | siguiente id de atributo |
| 0x2C | 4 | número de registro (solo NTFS 3.1, XP+) |

**Referencia de archivo** (8 bytes): 48 bits de índice MFT + 16 bits de secuencia. [M]

Los registros borrados no se quitan del MFT: se apaga el flag y se reutilizan después. [FR][MSMFT] El MFT no encoge. [MSMFT]

### 2.1 Fixups (update sequence array)

En disco, los 2 últimos bytes de cada bloque de 512 están sustituidos por un valor testigo. El USA es: `[testigo:2][original_1:2][original_2:2]...`. [M]

```
usn = u16[usa_off]
para i en 1..usa_count:
    fin = i*stride - 2          # stride = 512
    si u16[fin] != usn -> registro roto/mezclado: marcar, no descartar
    u16[fin] = u16[usa_off + 2*i]
```
- Aplicar **antes** de leer atributos, incluidos los datos residentes (si no, se corrompen 2 bytes cada 512). [derivado]
- Puede haber más entradas en el USA que sectores: validar límites. [M]
- El stride es siempre **512 bytes**, también si el sector físico es mayor ("sequence number stride") [MSH]. `ntfs3` usa el mismo valor fijo [N3].
- Ojo: [MSH] dice que `UpdateSequenceArraySize` está en bytes; [M] y `ntfs3` lo tratan como número de palabras (testigo incluido). Usar palabras. [M][N3]
- Fallo parcial: para carving, conservar lo anterior al primer sector roto, con baja confianza. [derivado]

## 3. Atributos

Recorrer desde `0x14` del registro hasta el tipo `0xFFFFFFFF`; van ordenados por tipo. [FR][M]

Cabecera común (16 bytes) [M]: `0x00` tipo(4), `0x04` longitud total(4), `0x08` no residente(1), `0x09` largo del nombre en caracteres(1), `0x0A` offset del nombre(2), `0x0C` flags(2): `0x0001` comprimido (máscara 0x00FF), `0x4000` cifrado, `0x8000` sparse; `0x0E` id(2).

**Residente** [M]: `0x10` longitud del valor(4), `0x14` offset del valor(2), `0x16` indexado(1).

**No residente** [M] (offsets desde el inicio del atributo):

| Off | Campo |
|---|---|
| 0x10 | VCN inicial (8) |
| 0x18 | VCN final (8) (visto -1 con tamaño 0) |
| 0x20 | offset de los data runs (2) |
| 0x22 | unidad de compresión, exponente: `2^n` clústeres (2). En XP se han visto datos comprimidos con 0: asumir 16 clústeres [M] |
| 0x28 | tamaño asignado (8) |
| 0x30 | tamaño real (8) |
| 0x38 | **tamaño de datos válidos** (8): más allá se lee como ceros |
| 0x40 | total asignado real (solo si unidad de compresión > 0) |

Los tamaños solo valen en el fragmento con VCN inicial 0. [M]

Tipos [M]: `0x10` $STANDARD_INFORMATION, `0x20` $ATTRIBUTE_LIST, `0x30` $FILE_NAME, `0x40` $OBJECT_ID, `0x50` $SECURITY_DESCRIPTOR, `0x60` $VOLUME_NAME, `0x70` $VOLUME_INFORMATION, `0x80` $DATA, `0x90` $INDEX_ROOT, `0xA0` $INDEX_ALLOCATION, `0xB0` $BITMAP, `0xC0` $REPARSE_POINT, `0xD0/0xE0` EA, `0x100` $LOGGED_UTILITY_STREAM (`$EFS`, `$TXF_DATA`).

**$STANDARD_INFORMATION** (48 o 72 bytes) [M]: creado(0), modificado(8), cambio MFT(16), acceso(24), flags(32); en 3.0+: owner(48), security id(52), quota(56), USN(64).

**$FILE_NAME** [M]: ref. del padre(0), 4 fechas(8..39), asignado(40), tamaño(48), flags(56), reparse tag/EA(60), largo del nombre en caracteres(64), namespace(65): 0 POSIX, 1 Win32, 2 DOS, 3 Win32+DOS; nombre(66).
- Puede haber varios (nombre largo + 8.3 + un nombre por cada enlace duro, cada uno con su padre). Preferir namespace 1/3/0 sobre 2. [M]
- Los tamaños aquí suelen estar desactualizados: usar los de `$DATA`. [M]
- Los nombres admiten surrogates sueltos [M]: en Rust usar `OsString`/WTF-16, no `String::from_utf16` estricto. [derivado]

Bits de atributos de archivo [M]: `0x1` RO, `0x2` oculto, `0x4` sistema, `0x200` sparse, `0x400` reparse, `0x800` comprimido, `0x4000` cifrado; `0x10000000` (en $FILE_NAME) sin significado confirmado (se sospecha "tiene índice $I30"; [M] lo da como desconocido): para saber si es directorio usar el flag `0x2` del registro.

### 3.1 Datos residentes
Archivos diminutos viven dentro del registro [M]; el límite práctico ronda 700-900 bytes con registros de 1 KiB [sin verificar]. Se recuperan íntegros si el registro sobrevive, sin depender de `$Bitmap` ni de la geometría, y TRIM sobre clústeres no los alcanza. [derivado] (Si el MFT como tal es descartado o sobrescrito, se pierden.)

### 3.2 Data runs

Lista de elementos terminada en `0x00`. Byte de cabecera: **nibble bajo** = bytes del campo longitud, **nibble alto** = bytes del campo offset. [DR][M]
- longitud en clústeres; offset **con signo**, relativo al LCN del run anterior (el primero, relativo a 0). [DR][M]
- tamaño de offset 0 = **run sparse** (ceros), no mueve el LCN base. [DR][M]
- En `$BadClus:$Bad` hay runs sin offset y sin flag sparse: tratarlos como sparse. [M]

Confirmado en la documentación de Microsoft [ARH]: cada registro de atributo empieza con `VCN = VCN inicial` y `LCN = 0`; ambos campos de cada tripleta son **con signo** (la longitud también: rechazar ≤ 0); un run sin bytes de LCN es un hueco.

Validaciones (datos hostiles o remanentes) [derivado]: tamaños ≤ 8; longitud > 0; LCN acumulado ≥ 0 y < total; aritmética `checked_*`; suma de longitudes = `VCN_final - VCN_inicial + 1`; no leer fuera del atributo. El relleno tras el terminador puede contener basura. [M]

### 3.3 $ATTRIBUTE_LIST

Cuando los atributos no caben en un registro, se reparten en registros de extensión; la lista (residente o no) los indexa. Solo el registro base se referencia desde fuera. [FR][M]

Entrada [M][ALE]: `0` tipo(4), `4` longitud(2), `6` largo nombre(1), `7` offset nombre(1), `8` VCN inicial(8), `16` referencia del registro que lo contiene(8), `24` id(2; Microsoft lo declara reservado), `26` nombre; alineada a 8. Lista ordenada por tipo y luego nombre [ALE].

- Un `$DATA` partido: ordenar fragmentos por VCN inicial; los tamaños están en el de VCN 0; los demás no son válidos [M]. Cada fragmento reinicia el LCN base en 0: es una lista de runs independiente [ARH][N3].
- `$MFT` (registro 0) también puede tener lista de atributos [M] → arranque en dos fases: leer runs iniciales del MFT, luego las extensiones que caen dentro de ellos. [derivado]
- Visto en la práctica: solo el primer fragmento `$DATA` lleva el flag de compresión. Heredar flags del fragmento VCN 0. [M]
- Registros de extensión huérfanos: agrupar por la referencia base (`0x20`) aunque el registro base ya no exista. [derivado]
- Tras borrar archivos grandes o muy fragmentados, fuentes de aficionados reportan direcciones de clúster puestas a cero en el registro (p. ej. >4 GB en versiones antiguas) [KC]. No es documentación oficial: **probar en Win10/11**. Si ocurre, las fuentes alternativas son `$LogFile`, VSS y carving.

## 4. Índices $I30

Un directorio es un árbol B: `$INDEX_ROOT` (residente) + `$INDEX_ALLOCATION` (bloques) + `$BITMAP` (bloques usados), los tres llamados `$I30`. Los nodos internos también contienen entradas reales. [M]

- Index root [M]: cabecera de 16 bytes (tipo indexado, colación, tamaño de bloque, clústeres por bloque) + cabecera de nodo.
- Bloque `INDX` [M]: `0` "INDX", `4` offset USA, `6` cuenta USA, `8` LSN, `16` VCN del bloque; cabecera de nodo en 0x18. **Lleva fixups.**
- Cabecera de nodo (16 bytes) [M]: `0` offset de entradas (relativo a esta cabecera), `4` tamaño usado, `8` tamaño asignado, `12` flags (`1` = tiene hijos).
- Entrada [M]: `0` ref. de archivo(8), `8` longitud(2), `10` longitud de clave(2), `12` flags(4): `1` tiene subnodo, `2` última; `16` clave = estructura $FILE_NAME; si hay subnodo, VCN en los últimos 8 bytes. Alineadas a 8.

**Slack de índice.** Entre "tamaño usado" y "tamaño asignado" quedan datos remanentes [M]: entradas viejas con nombre, fechas, tamaño y referencia. Carvear en pasos de 8 bytes validando: padre plausible, largo de nombre coherente con la longitud de clave (`66 + 2n`), namespace ≤ 3, fechas en rango. [derivado] El rebalanceo del árbol puede pisarlas. [sin verificar]

## 5. Bitmaps

- `$Bitmap` (registro 6): 1 bit por clúster, LSB primero; 1 = ocupado. [M]
- `$BITMAP` del `$MFT`: 1 bit por registro. [M]
- Sirven para **puntuar**: clúster libre = probablemente intacto; ocupado = probablemente pisado por otro archivo (o el archivo en realidad no fue borrado). "Libre" no garantiza contenido: puede haber sido reutilizado y liberado de nuevo, o descartado por TRIM. [derivado]

## 6. $LogFile (registro 2)

Diario circular de cambios de metadatos; contiene cambios de registros MFT, bitmaps e índices, y se sobrescribe con el tiempo. [LP] Dos páginas de reinicio `RSTR` y el resto páginas `RCRD`, todas con fixups. [LOG][M]

- Página de reinicio [LOG]: `0` "RSTR", `8` ChkDskLsn, `0x10` tamaño página sistema, `0x14` tamaño página log, `0x18` offset del área de reinicio, `0x1A/0x1C` versión menor/mayor. Área: CurrentLsn en 0 (la mayor indica la vigente), `0x10` SeqNumberBits, `0x18` tamaño del archivo.
- Página de registros [LOG]: `0` "RCRD", `8` último LSN/offset, `0x10` flags, `0x18` offset del siguiente registro, `0x20` LastEndLsn.
- Registro LFS (0x30 bytes) [LOG]: ThisLsn(0), PreviousLsn(8), UndoNextLsn(0x10), longitud de datos(0x18), tipo(0x20), transacción(0x24), flags(0x28; `1` = cruza páginas).
- Registro NTFS [LOG]: redo_op(0), undo_op(2), redo_off/len(4/6), undo_off/len(8/A), atributo destino(C), nº LCNs(E), record_off(0x10), attr_off(0x12), cluster_off(0x14), VCN(0x18), LCNs(0x20).
- Opcodes útiles [LOG]: `02` InitializeFileRecordSegment, `03` DeallocateFileRecordSegment, `05` CreateAttribute, `06` DeleteAttribute, `07` UpdateResidentValue, `09` UpdateMappingPairs, `0B` SetNewAttributeSizes, `0C/0E` AddIndexEntry (root/alloc), `0D/0F` DeleteIndexEntry, `15/16` Set/ClearBitsInBitmap.

Verificado contra `ntfs3` [N3]: cabeceras LFS (0x30 bytes) y NTFS, y los códigos de operación de arriba, coinciden. Área de reinicio: en la cabecera de página, versión menor en `0x1A` y mayor en `0x1C`. Versiones que acepta: 1.0, 1.1 y 2.0. Con mayor ≥ 2 las dos páginas "cola" (copias de la última página en curso) están en las páginas 0x02 y 0x12 y los registros empiezan en la 0x22; en 1.x cambia la posición. Elegir la rama por versión. [N3]

Uso para recuperar: los *undo* de `0F`/`0D` traen la entrada de índice borrada (nombre + padre); los de `06`/`09` pueden traer el atributo o los runs previos. [derivado] Alcance temporal: a menudo minutos u horas en un disco de sistema activo [sin verificar].

## 7. $UsnJrnl

`$Extend\$UsnJrnl`, con dos streams: `$Max` (32 bytes: tamaño máx., delta, id) y `$J` (sparse; lo viejo se libera). [M] No guarda contenido, solo nombre, referencias y motivo.

**USN_RECORD_V2** [M]: `0` longitud(4), `4` mayor=2, `6` menor=0, `8` ref(8), `16` padre(8), `24` USN (= offset en $J), `32` fecha, `40` reason, `44` source, `48` security id, `52` atributos, `56` largo nombre en bytes, `58` offset, `60` nombre. Alineados a 8.

**V3** [U3]: refs de 128 bits: `0` len, `4` mayor=3, `8` ref(16), `24` padre(16), `40` USN, `48` fecha, `56` reason, `60` source, `64` secid, `68` atributos, `72` len nombre, `74` offset, `76` nombre. (Offsets calculados sumando los campos de la estructura [U3].) Existe también V4, que **no lleva nombre** (lleva una lista de extensiones modificadas) [U4]: validar la versión y saltar por `RecordLength`.

Reasons [M]: `0x100` crear, `0x200` **borrar**, `0x1000` nombre viejo, `0x2000` nombre nuevo, `0x1/0x2/0x4` sobrescribir/extender/truncar, `0x80000000` cierre.

Usos [derivado]: línea de tiempo, nombres y rutas de archivos cuyo registro ya fue reutilizado, historial de renombrados (incluida la papelera), fecha del borrado masivo. Tras formatear, carvear registros V2 sueltos en espacio libre.

## 8. Papelera ($Recycle.Bin)

`X:\$Recycle.Bin\<SID>\`: `$I…` = metadatos, `$R…` = contenido (mismo sufijo). [RB]

| Off | Campo |
|---|---|
| 0 | versión (8): 1 = Vista..8.1, 2 = Win10+ |
| 8 | tamaño original (8) |
| 16 | fecha de borrado (FILETIME) |
| 24 | **v1**: ruta original UTF-16 terminada en NUL [RB]; en la práctica campo fijo de 520 bytes, total 544 (observado en Windows 8.1) [LH] |
| 24 | **v2**: nº de caracteres (4); en 28 la ruta, con NUL |

[RB] No asumir 544 ni el NUL: limitar a la longitud del archivo. [derivado] XP usaba `INFO2` [sin verificar].

- "Borrar" a la papelera es un renombrado/movimiento: los datos siguen asignados [sin verificar]. Al vaciarla, `$I` y `$R` quedan como borrados normales; `$I` es pequeño y suele ser residente → se recupera la ruta original. [derivado]
- Para carpetas, `$R` es un directorio: los hijos conservan sus nombres reales. [sin verificar]
- Presentar el archivo con su ruta de `$I`, no como `$RXXXXXX.ext`. [derivado]

## 9. Compresión NTFS (LZNT1)

Compresión por archivo, sin pérdida [MSC]; solo con clústeres ≤ 4 KiB [FMT][M].

**Unidades de compresión**: `2^n` clústeres (normalmente 16), alineadas en VCN. Para cada unidad [DR][M]:
1. toda sparse → ceros;
2. toda asignada → datos sin comprimir, copiar;
3. N asignados + (16−N) sparse → comprimida: concatenar los N y descomprimir.

Los runs no coinciden con las unidades: hay que trocearlos por VCN; el tramo sparse puede estar en otro fragmento de la lista de atributos. [M]

**LZNT1** [XCA][LZ]: secuencia de *chunks* independientes; cada uno produce hasta **4096 bytes**, con independencia del tamaño de clúster [XCA] §2.5.3 (una frase de [M] que dice "tamaño de clúster" contradice la especificación; prevalece [XCA]).
- Cabecera 2 bytes: bits 0-11 = tamaño de datos − 1; 12-14 firma, **debe valer 3**; bit 15 = comprimido. Cabecera `0x0000` = fin (opcional: hay que respetar además el tamaño del buffer). [XCA] §2.5.1.2
- Comprimido: byte de tags (LSB primero) + 8 elementos: bit 0 → literal; bit 1 → tupla de 2 bytes. [LZ]
- Reparto de bits de la tupla: empieza con `shift=12, mask=0x0FFF`; con `p` = posición descomprimida dentro del chunk, `i = p−1; mientras i ≥ 0x10 { shift−=1; mask>>=1; i>>=1 }`. `distancia = (t >> shift)+1`, `longitud = (t & mask)+3`. Copiar byte a byte (hay solapamiento). [LZ] Equivale a [XCA] §2.5.1.4: `D` = mayor M en 4..12 con `2^(M−1) < p`, o 4. Comprobado numéricamente para p = 1..4096. **Trampa:** la revisión 2013 de [MS-XCA] dice `2^M < p`, que es erróneo; usar la de 2021.
- Errores que rechazar: tupla con `p=0`, distancia > p, salida > 4096. [derivado]
- Casos raros observados: cabecera 0 en una unidad completa → ceros; bloque truncado → rellenar con ceros y marcar. [M]

Implementar desde [MS-XCA] (especificación abierta, §2.5 leída completa). La crate `ntfs` **no** soporta compresión [CR].

## 10. Sparse, ADS, reparse

- **Sparse**: huecos sin asignar que se leen como ceros. [MSS][M] Al exportar, preservar o expandir a ceros, y no fallar en archivos lógicamente mayores que el disco destino. [derivado] Ojo: los comprimidos usan runs sparse sin el flag sparse. [M]
- **ADS**: varios `$DATA` con nombre. [M] Ejemplos: `Zone.Identifier`, `WofCompressedData`, propiedades. [M] Recuperarlos todos; en exportación a FAT/exFAT guardarlos como archivo aparte. [derivado]
- **Reparse point** (atributo 0xC0) [M]: tag(4), longitud(2), reservado(2), datos. Tags: `A0000003` junction, `A000000C` symlink, `80000013` dedup, `80000017` WOF, `9000x01A` nube (OneDrive).
- No seguir junctions/symlinks durante el recorrido (ciclos, salida del volumen). Los marcadores de nube pueden no tener datos locales: reportarlo así, no como corrupto. [derivado]

## 11. WOF / CompactOS

Archivo con [M]: reparse tag `0x80000017`; `$DATA` sin nombre **sparse** con el tamaño real; `$DATA:WofCompressedData` con los datos.

Datos del reparse (16 bytes) [M]: versión WOF(0)=1, proveedor(4)=2, versión info(8)=1, algoritmo(12): 0 XPRESS-Huffman 4K, 1 LZX 32K, 2 XPRESS 8K, 3 XPRESS 16K. Tamaños de chunk confirmados por la API [WOFAPI].

Stream: tabla de offsets (32 bits si el tamaño original es < 4 GiB; 64 bits si no) con **`(tamaño−1) / chunk` entradas**, es decir `nº_chunks − 1` [N3]; cada offset es relativo al fin de la tabla y marca el inicio del chunk siguiente. El último chunk termina al final del stream. Un chunk cuyo tamaño comprimido iguala al descomprimido está sin comprimir [M]; comprimido mayor que el chunk = corrupto [N3]. (La fórmula `tamaño/unidad` de [M] sobra en uno cuando el tamaño es múltiplo exacto.)

Decodificadores: XPRESS-Huffman [XCA]; LZX (variante WIM) [LZ]. **Sin este soporte, un archivo WOF se "recupera" como ceros del tamaño correcto**: detectarlo siempre. [derivado]

## 12. EFS

- `$DATA` cifrado (flag 0x4000) y metadatos en `$LOGGED_UTILITY_STREAM:$EFS`. [M][EFSW]
- La clave de archivo (FEK) va cifrada con la clave pública de cada usuario (DDF) y de cada agente de recuperación (DRF). [SANS] Formato de metadatos en [MS-EFSR] v1 [EF1], v2 [EF2].
- Sin el certificado/clave privada del usuario (o DRA) no hay descifrado: perfil formateado sin copia del certificado = irrecuperable en la práctica. [derivado]
- Algoritmo por bloques de 512 bytes con IV por offset [sin verificar]. [MS-EFSR] solo describe los metadatos (versiones 1, 2 y 3 del formato; la 2 incluye un "File IV"), no el cifrado del flujo en disco [EF0].
- v0.x [derivado]: detectar, avisar, y exportar crudo (`$DATA` hasta el múltiplo de sector + `$EFS`). Nunca presentarlo como recuperado con éxito. La crate `ntfs` no soporta cifrado [CR].

## 13. VSS (shadow copies)

Proveedor de Microsoft: copia en escritura en el mismo volumen, bloques de **16 KiB**. [VSS] Solo existe si la protección/snapshots estaban activos [ST]; las copias viejas se borran al llenarse el área [MSVSS2].

- GUID identificador `3808876b-c176-4e48-b7ae-04046e6cc752` (en disco: `6B 87 08 38 76 C1 48 4E B7 AE 04 04 6E 6C C7 52`). [VSS]
- **Cabecera** en offset de volumen `0x1E00` [VSS]: id(16), versión(4), tipo=1(4), offset propio(8), …, `48` offset del catálogo (0 = sin snapshots), `56` tamaño máximo.
- **Catálogo**: bloques de 16 KiB; cabecera de 128 bytes con `40` = siguiente bloque. Entradas de 128 bytes [VSS]:
  - tipo `0x02`: `8` tamaño de volumen, `16` GUID del store, `48` fecha.
  - tipo `0x03`: `8` offset de lista de bloques, `16` GUID, `32` cabecera del store, `40` lista de rangos, `48` bitmap, `56` ref. MFT, `72` bitmap previo.
- **Bloques del store**: cabecera de 128 bytes (`20` tipo: 3 descriptores, 4 cabecera, 5 rangos, 6 bitmap; `40` siguiente). [VSS]
- **Descriptor** (32 bytes) [VSS]: offset original(0), offset relativo en store(8), offset del dato(16), flags(24: `1` forwarder, `2` overlay, `4` ignorar), bitmap overlay(28, 1 bit por 512 B).
- **Lectura de un snapshot** [VSS]: ver pseudocódigo al final. Regla corta: descriptor en el store elegido; si no, store siguiente (más nuevo); si no hay, volumen actual. La excepción "ceros" solo aplica en el store más reciente, sin descriptor inverso (forwarder) y con el bit marcado en su bitmap (y en el previo, si existe). En Windows el contenido de un bloque no usado es indefinido; libvshadow rellena ceros. Descriptores repetidos, forwarders y overlays: leer la sección completa de [VSS] antes de implementar.
- La especificación se probó hasta Windows 8 (preview); Win10/11 sin verificar. [VSS] Windows 8+ puede hacer snapshots "scoped" que solo protegen ciertos archivos: en ellos otros archivos salen mezclados. [VSS]
- Tras `vssadmin delete shadows` [BH]: las entradas del **catálogo** se sobrescriben al momento (tipo pasa a `0x01`, resto a cero); los **datos del store** quedan casi intactos; las entradas MFT de catálogo y store en `System Volume Information` sobreviven solo unos minutos. Los autores carvearon bloques de store en el orden de tipos 4, 3, 5, 6, 6 y regeneraron el catálogo (las fechas se pierden).
- Tras formatear, `0x1E00` cae dentro del `$Boot` nuevo (8 KiB) → **carvear el GUID** en bloques alineados a 16 KiB o a clúster. [derivado]

API viva como alternativa en Windows: `VSS_SNAPSHOT_PROP.m_pwszSnapshotDeviceObject` da un objeto de dispositivo que se usa como raíz del volumen para abrir archivos [VSSP]. Leerlo por sectores como volumen crudo [sin verificar].

## 14. Data Deduplication (Windows Server)

- Archivos optimizados = reparse point + chunks de tamaño variable (opcionalmente comprimidos) en contenedores bajo `System Volume Information\Dedup\ChunkStore`. [DD][DDB]
- El *garbage collection* (por defecto sábados 2:35) elimina chunks sin referencias [DD] → tras borrar un archivo, hay ventana limitada.
- No encontré especificación pública del formato; solo patentes que describen reparse → *stream map* → chunks. [PAT]
- v0.x [derivado]: detectar el tag `80000013`, avisar "deduplicado, no soportado", y recuperar aparte el chunk store completo.

---

# Escenarios de pérdida

## 15. Qué pasa al borrar (Shift+Supr / vaciar papelera)

| Estructura | Efecto |
|---|---|
| Registro MFT | flag en uso apagado; secuencia +1 cada vez que se libera [FRSH][FR] |
| `$MFT:$BITMAP` | bit libre [derivado de [M]] |
| `$Bitmap` | clústeres libres; los datos no se sobrescriben en ese momento [FR] |
| `$I30` del padre | entrada eliminada del árbol; puede quedar en slack [M] [derivado] |
| `$FILE_NAME` y runs en el registro | normalmente intactos [sin verificar; ver excepción §3.3] |
| `$UsnJrnl` / `$LogFile` | registran la operación [M][LP] |
| SSD con TRIM | Windows notifica al dispositivo los clústeres liberados (NTFS: activo por defecto) [TRIM] |

- Comprobar con `fsutil behavior query DisableDeleteNotify` (0 = TRIM activo; en NTFS viene activo por defecto) [TRIM]. Con TRIM, lo normal es leer ceros al poco tiempo [sin verificar]; `TRIM activo` no prueba que ya se hayan borrado. No encontré declaración oficial sobre recuperabilidad. Por USB, un fabricante indica que Windows 10/11 solo envía TRIM con UASP y NTFS/ReFS [PLUG]; HDD y cajas concretas [sin verificar].
- Clave de padres borrados [derivado]: el hijo guarda la secuencia que tenía el padre. Si el padre fue borrado, su secuencia subió: aceptar `seq_actual == seq_ref`, o `seq_actual == seq_ref+1` con el padre no en uso. Cualquier otra diferencia = registro reutilizado → colgar de `$Huérfanos/<id>`.
- Windows 10+ puede mover a `$Extend\$Deleted` los archivos borrados con handles abiertos [M]; ahí el nombre/padre originales pueden perderse [sin verificar] → buscar en USN/slack.

## 16. Formato rápido

- Crea un sistema de archivos y raíz nuevos; `/Q` elimina la tabla de archivos y la raíz sin recorrer sectores. [FMT]
- `format` envía TRIM salvo `/NoTrim` [FMT] → **en SSD, un formato puede hacer irrecuperable todo** (según hardware) [derivado].
- HDD: los datos y gran parte del MFT viejo permanecen. El MFT nuevo suele caer en el mismo sitio y pisa solo sus primeros registros (un fabricante cita 32 KiB en XP, 64 KiB en Vista y 256 KiB en Win7 [RH]): indicativo, no medido aquí.
- También se pisan `$Boot`, `$MFTMirr`, `$LogFile`, `$Bitmap`, `$UpCase`, etc. del nuevo volumen [sin verificar su ubicación]. Un caso documentado muestra el MFT nuevo tras formato rápido en LCN 786432 (3 GiB con clústeres de 4 KiB) y el viejo intacto en otra zona [AMG]; que sea el valor habitual, y que mkntfs use LCN bajos, [sin verificar]. No fijar esa posición en el código.
- **Trampa de geometría** [derivado]: si el volumen nuevo tiene otro tamaño de clúster u otro inicio de partición, los runs viejos interpretados con el boot nuevo apuntan a basura. Los nombres se ven, pero los archivos salen corruptos. Es una causa plausible de "Recuva lo lista pero no lo puede sacar" (hipótesis [sin verificar]).

## 17. Formato completo

- Desde Vista, el formato completo **escribe ceros en todo el volumen**; en XP y anteriores no. [KB] `/P:n` añade pasadas. [FMT]
- Resultado en Vista+ terminado: irrecuperable por software desde ese volumen [derivado]. Comprobar muestreando: si casi todo es `0x00`, informar y no prometer. Excepciones a buscar: formato interrumpido (la zona no alcanzada sobrevive), copias externas, otras particiones [derivado].

## 18. Reinstalar Windows

- Depende de lo que hizo el instalador: sin formatear (deja `Windows.old`), formato rápido, o reparticionar [sin verificar]. Un formato desde el instalador se comporta como rápido [sin verificar]. Si no se formateó, mirar primero `Windows.old` (respuesta de foro, no documentación) [ASK].
- Lo escrito por el SO nuevo está perdido; lo demás permanece. El tamaño instalado no dice **qué** sectores se pisaron. No hay cifra fiable.
- Peor zona: el MFT nuevo crece (cientos de miles de archivos de Windows) y pisa justamente el MFT viejo si comparte ubicación [derivado] → ahí solo queda carving, `$I30`/`INDX`, USN y firmas.
- La partición puede haber cambiado de inicio/tamaño (particiones EFI/Recuperación) → aplicar §19-20 sobre el **disco físico**, no sobre la letra de unidad. [derivado]
- CompactOS puede activarse [sin verificar] (§11).
- BitLocker: tras reformatear, se necesita la clave/contraseña de recuperación y metadatos FVE intactos o el *key package*; `repair-bde` escribe siempre a otro disco. [BDE] Sin clave, nada.

## 19. Reconstrucción sin boot ni MFT intacto

Orden [derivado salvo cita]:
1. Boot primario; si falla, el de respaldo (§1) [M][TD].
2. `$MFT` ↔ `$MFTMirr` [TD].
3. **Barrido único** de la imagen por sectores buscando: `FILE`, `INDX`, `NTFS    ` en +3, `RSTR`/`RCRD`, registros USN, GUID VSS, y firmas de archivos.
4. Para cada `FILE`: aplicar fixups, validar, guardar (offset absoluto, número de registro `0x2C`, secuencia, LSN, atributos).
5. Sin registros base suficientes: árbol desde `INDX` (cada entrada trae padre+nombre+tamaño); sin metadatos: carving por firmas.

TestDisk reconstruye un boot a partir de `$MFT`/`$MFTMirr`: tamaño de registro, clúster y bloque de índice. [TD]

## 20. Deducir la geometría anterior

Incógnitas: inicio de volumen `P` (bytes) y clúster `c`. [derivado todo]

**A. Clúster desde un solo registro:** en un `$DATA` no residente, sin compresión ni sparse, con VCN inicial 0 y sin fragmentos en otros registros: `c = asignado / (VCN_final + 1)`. Votar entre miles de registros.

**B. Desde `INDX`:** dos bloques consecutivos de un mismo índice difieren en VCN y en posición física; usar como verificación.

**C. Inicio de partición:**
- Registro 0 (`$MFT`) hallado en el byte `A`, con primer run en LCN `L`: `P = A − L·c`.
- Si el hallado es la copia del mirror (su contenido es idéntico), usar su LCN: probar ambas hipótesis.
- Con `$MFT` y `$MFTMirr` localizados y sus LCN conocidos: `c = (B − A)/(L_mirr − L_mft)`.
- Sin registro 0: un registro `N` en el byte `X` cae en el fragmento del MFT que empieza en `X − N·tam_reg`; ese inicio debe ser múltiplo de `c` respecto a `P`.

**D. Sin ningún dato del MFT:** tomar archivos con cabecera reconocible (JPEG, PNG, ZIP, PDF). Con `S` = offsets donde hay firmas y `L` = primer LCN de registros con esa extensión, votar `P = S − L·c` (histograma); el pico es la solución.

**E. Validar** la hipótesis: ≥N archivos cuya firma coincide con su extensión en `P + L·c`. Mostrar la puntuación al usuario.

**Varias generaciones de sistema de archivos:** agrupar registros por (`P`, `c`, tamaño de registro) y por zona de MFT; distinguir con las fechas de creación de la raíz/metadatos (fecha de cada formato) y coherencia padre-secuencia. **Nunca mezclar** registros de generaciones distintas en un mismo árbol.

Probar `c ∈ {512, 1K, …, 2M}` y `P` en múltiplos de sector (habituales: sector 63 en XP, 2048 en Vista+ [sin verificar]).

---

# Implicaciones para Blueless

1. **Solo lectura, siempre.** Nunca escribir en el origen; exportar a otro disco (comprobarlo por disco físico, no por letra). Ofrecer primero "crear imagen" con mapa de sectores ilegibles.
2. **Windows raw I/O** [CF]: requiere administrador, `OPEN_EXISTING`, `FILE_SHARE_WRITE` al abrir volúmenes; `\\.\PhysicalDriveN` / `\\.\X:`; lecturas alineadas a sector; `FSCTL_ALLOW_EXTENDED_DASD_IO` para los últimos sectores (donde está el boot de respaldo).
3. **Avisos al usuario antes de escanear:** no instalar en el disco afectado, no seguir usándolo; detectar SSD/TRIM y BitLocker.
4. **Crate `ntfs`** (código leído [CRS]): `Ntfs::new` exige un boot válido; `Ntfs::file()` no comprueba IN_USE (devuelve borrados) pero aplica fixup y falla si no cuadra, y **asume que `$MFT` no tiene `$ATTRIBUTE_LIST`**; no soporta compresión, cifrado, journaling ni reparse points [CR]. No sirve para geometría deducida ni registros carveados. Recomendación: **parser propio tolerante** sobre `trait ReadAt` para registros/atributos/runs, y usar `ntfs` como oráculo en tests sobre volúmenes sanos.
5. Geometría (`P`, `c`, tamaño de registro) como **parámetro explícito**, no leída una vez del boot. El motor debe soportar varias hipótesis. Esto es la principal ventaja frente a herramientas simples.
6. **Calidad por archivo**, visible en la GUI: Buena (runs válidos, clústeres libres, firma coincide) / Dudosa / Sobrescrita (clústeres ocupados) / Vacía (todo ceros: TRIM o formato) / Cifrada / No soportada. No decir "recuperable" solo porque el nombre aparece.
7. Parser robusto: todo es entrada hostil; sin `unwrap` sobre datos de disco; límites en recursión, ciclos de padres y tamaños; fuzzing (`cargo fuzz`) de registro, runs, índice y LZNT1.
8. Orden sugerido: (v0.1) MFT + runs + lista de atributos + rutas + papelera + LZNT1 + sparse + ADS + puntuación → (v0.2) geometría + `INDX` + formateados → (v0.3) USN, `$LogFile`, WOF → (v0.4) VSS → (después) EFS, dedup.
9. Lo que **no** se puede prometer: datos con ceros (formato completo), TRIM ejecutado, EFS/BitLocker sin clave. "Cualquier escenario" debe significar "diagnóstico honesto en cualquier escenario".
10. Disco formateado donde otra herramienta lista pero no extrae: diagnosticar en este orden: ¿HDD o SSD? → ¿los clústeres de esos archivos leen ceros o datos? → ¿cambió `c` o `P`? (§20) → ¿sobrescritos? Trabajar sobre imagen.

# Casos de prueba

**Vectores unitarios**
1. Boot 0x40 = `F6` → registro 1024; 0x0D = `F4` → 4096 sectores por clúster.
2. Runs `31 08 48 D8 01 00` → 8 clústeres en LCN 120904. [M]
3. Runs `21 02 35 52 00` → 2 en LCN 21045; `21 40 37 52 00` → 64 en 21047. [M]
4. Runs `11 30 20 01 60 11 10 30 00` → 0x30@0x20, 0x60 sparse, 0x10@0x50. [DR]
5. Runs `11 08 40 01 08 11 10 08 11 0C 10 01 04 00` → 8@0x40, 8 sparse, 16@0x48, 12@0x58, 4 sparse. [DR]
6. Offset negativo (los vectores 2-6 se comprobaron con un decodificador de prueba): `11 04 40 11 04 E0 00` → 4@0x40, 4@0x20. [derivado]
7. LZNT1 `03 B0 02 20 FC 0F` → 4096 bytes `0x20` (cabecera propia, grupo del ejemplo de [LZ]; **comprobado**). Y el ejemplo oficial de [XCA] §3.3: 59 bytes `38 B0 88 46 23 20 00 20 47 20 41 00 10 A2 47 01 A0 45 20 44 00 08 45 01 50 79 00 C0 45 20 05 24 13 88 05 B4 02 4A 44 EF 03 58 02 8C 09 16 01 48 45 00 BE 00 9E 00 04 01 18 90 00` → 142 bytes que empiezan `F# F# G A A G F# E D D E ` y terminan `E D D\0` (**comprobado**).
8. LZNT1: chunk sin comprimir, cabecera 0, tupla en posición 0 (error), distancia fuera de rango (error), truncado.
9. Fixup correcto, testigo distinto en el sector 2, `usa_count` fuera de límites.
10. `$I` v1, v2, truncado, longitud declarada mayor que el archivo, ruta con surrogate suelto.
11. Runs maliciosos: nibble > 8, LCN negativo, desbordamiento, sin terminador.

**Imágenes de integración** (VHDX creado en Windows, con manifiesto SHA-256; guardar también un script que las regenere)
1. Borrado simple: residente, 1 run, muy fragmentado (con `$ATTRIBUTE_LIST`), >4 GiB (comprobar si Windows pone runs a cero).
2. Árbol borrado entero (secuencias de padres) y padre reutilizado.
3. Papelera: vaciada y no vaciada, carpeta completa.
4. Comprimido, sparse, comprimido+sparse, ADS, enlaces duros, nombres Unicode/8.3, rutas > 260.
5. CompactOS con los 4 algoritmos; EFS; dedup (Server).
6. Clústeres de 512 B, 4 KiB, 64 KiB; registros de 4 KiB; disco 4Kn.
7. Formato rápido con igual y **distinto** clúster; formato a exFAT encima; formato completo (debe reportar ceros).
8. Reparticionado; boot primario y/o respaldo destruidos; MFT parcialmente pisado; sectores ilegibles.
9. Reinstalación de Windows en VM sobre disco con datos conocidos.
10. VSS: 2-3 snapshots, modificar y borrar entre ellos; comparar con lo que Windows monta.
11. SSD real con y sin TRIM (no reproducible en VHDX de forma fiable [sin verificar]).

# Fuentes que fallaron o quedaron flojas

- `docs.rs/ntfs/latest`: no muestra licencia ni limitaciones (se usó GitHub [CR][CRS]).
- [FC] (compresión, flatcap): contradictorio sobre la cabecera de chunk; se usó [XCA].
- [DR]: su ejemplo `21 0A 10 F6` presentado como LCN 0xF610 sería un offset negativo como primer run; no usarlo como vector.
- [FR] y flatcap en general: antiguo, con notas FIXME. [M] tiene muchos puntos marcados como desconocidos por su autor.
- La URL de SANS sobre `$I30` ya redirige al índice del blog: cita retirada.
- [LP] devolvió una página vacía. [PAT], [ST], [SANS], [KC] no sostienen ninguna afirmación verificada ([KC] se leyó: es una página de aficionado sin fecha reciente).
- [WOFAPI] solo confirma tamaños de chunk, no el formato en disco. [EFSW], [DDB], [LFS]: sin cambios, contexto.
- Sin documentación oficial de: layout de `WofCompressedData` (se apoya en [M] y [N3]), formato del chunk store de dedup, efecto de TRIM sobre recuperabilidad, qué sobrescribe exactamente un formato rápido, IV/cifrado de datos EFS, VSS en Win10/11.

# Referencias

Cada marca `[X]` del texto es un enlace. Las URLs se ven abriendo este archivo en modo fuente.

[M]: https://github.com/libyal/libfsntfs/blob/main/documentation/New%20Technologies%20File%20System%20(NTFS).asciidoc
[VSS]: https://github.com/libyal/libvshadow/blob/main/documentation/Volume%20Shadow%20Snapshot%20(VSS)%20format.asciidoc
[RB]: https://github.com/libyal/dtformats/blob/main/documentation/Windows%20Recycle.Bin%20file%20formats.asciidoc
[LZ]: https://github.com/libyal/libfwnt/blob/main/documentation/Compression%20methods.asciidoc
[FR]: https://flatcap.github.io/linux-ntfs/ntfs/concepts/file_record.html
[FB]: https://flatcap.github.io/linux-ntfs/ntfs/files/boot.html
[DR]: https://flatcap.github.io/linux-ntfs/ntfs/concepts/data_runs.html
[FC]: https://flatcap.github.io/linux-ntfs/ntfs/concepts/compression.html
[LOG]: https://flatcap.github.io/linux-ntfs/ntfs/files/logfile.html
[FMT]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/format
[KB]: https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/format-command-not-write-zeros-to-disk
[TRIM]: https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/fsutil-behavior
[MSMFT]: https://learn.microsoft.com/en-us/windows/win32/fileio/master-file-table
[MSC]: https://learn.microsoft.com/en-us/windows/win32/fileio/file-compression-and-decompression
[MSS]: https://learn.microsoft.com/en-us/windows/win32/fileio/sparse-files
[U3]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-usn_record_v3
[CF]: https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew
[DD]: https://learn.microsoft.com/en-us/windows-server/storage/data-deduplication/understand
[DDB]: https://msdn.microsoft.com/en-us/library/windows/desktop/hh769304
[BDE]: https://learn.microsoft.com/windows-server/administration/windows-commands/repair-bde
[XCA]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-xca/
[EF1]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-efsr/625335e5-a423-4d1c-be51-c696c32aa2eb
[EF2]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-efsr/5f08e2b7-5894-46ab-a3cc-d273bdeed658
[EFSW]: https://en.wikipedia.org/wiki/Encrypting_File_System
[WOFAPI]: https://technet.microsoft.com/ru-ru/scriptcenter/mt595738(v=vs.113)
[CR]: https://github.com/ColinFinck/ntfs
[LFS]: https://sources.debian.org/src/libfsntfs/20240501-1/README
[TD]: https://www.cgsecurity.org/wiki/Advanced_NTFS_Boot_and_MFT_Repair
[LH]: https://leahycenterblog.champlain.edu/?p=1250
[LP]: https://www.codeproject.com/Tips/1072219/NTFS-LogFile-Parser
[SANS]: https://www.giac.org/paper/gcfe/4010/forensic-analysis-file-decryption-ntfs/141180
[KC]: https://kcall.co.uk/recovering%20files.html
[AMG]: https://www.amagicsoft.com/kb/lab/ntfs-quick-format-test.html
[RH]: https://recoverhdd.com/blog/technical-aspects-of-recovering-data-after-a-quick-format.html
[ASK]: https://learn.microsoft.com/en-us/answers/a/12619993
[BH]: https://i.blackhat.com/us-18/Thu-August-9/us-18-Kobayashi-Reconstruct-The-World-From-Vanished-Shadow-Recovering-Deleted-VSS-Snapshots.pdf
[ST]: https://www.stellarinfo.com/blog/?p=194478
[MSVSS2]: https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2008-R2-and-2008/cc753975(v=ws.10)
[PAT]: https://patents.google.com/patent/US10394757
[MSH]: https://learn.microsoft.com/en-us/windows/win32/devnotes/multi-sector-header
[FRSH]: https://learn.microsoft.com/en-us/windows/win32/devnotes/file-record-segment-header
[ARH]: https://learn.microsoft.com/en-us/windows/win32/devnotes/attribute-record-header
[ALE]: https://learn.microsoft.com/en-us/windows/win32/devnotes/attribute-list-entry
[U4]: https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-usn_record_v4
[EF0]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-efsr/08796ba8-01c8-4872-9221-1000ec2eff31
[VSSP]: https://learn.microsoft.com/en-us/windows/win32/api/vss/ns-vss-vss_snapshot_prop
[PLUG]: https://kb.plugable.com/trim-an-ssd-in-windows-10
[N3]: https://github.com/torvalds/linux/tree/master/fs/ntfs3 (GPL-2.0: solo hechos; run.c, fsntfs.c, fslog.c, attrib.c, frecord.c)
[CRS]: https://github.com/ColinFinck/ntfs/blob/master/src/ntfs.rs y src/file.rs

---

# Especificación de implementación

Alcance: NTFS. Todo es entrada hostil: lectura con comprobación de límites (`get(..)`, `checked_*`), sin `unwrap` sobre datos de disco, ningún bucle cuyo avance dependa de un campo sin exigir avance > 0. Los números marcados *(límite propio)* son decisiones de diseño, no del formato.

## E1. Estructuras (offsets en bytes, LE)

```
Boot        (512)  03 "NTFS    " | 0B bps:u16 | 0D spc:u8 | 28 total_sectors:u64 | 30 mft_lcn:u64
                   38 mirr_lcn:u64 | 40 rec_code:u8 | 44 idx_code:u8 | 48 serial:u64 | 1FE 55 AA
RecordHdr          00 "FILE" | 04 usa_off:u16 | 06 usa_count:u16 | 08 lsn:u64 | 10 seq:u16 | 12 links:u16
                   14 first_attr:u16 | 16 flags:u16 | 18 used:u32 | 1C alloc:u32 | 20 base_ref:u64
                   28 next_attr_id:u16 | 2C record_no:u32 (solo si usa_off >= 30h)
FileRef     (u64)  índice = v & 0000_FFFF_FFFF_FFFF ; seq = v >> 48
AttrHdr     (16)   00 type:u32 | 04 len:u32 | 08 non_res:u8 | 09 name_len:u8 | 0A name_off:u16
                   0C flags:u16 | 0E id:u16
Resident    +10    10 value_len:u32 | 14 value_off:u16 | 16 indexed:u8
NonResident +10    10 vcn_first:u64 | 18 vcn_last:i64 | 20 runs_off:u16 | 22 comp_unit:u16
                   28 alloc_size:u64 | 30 data_size:u64 | 38 valid_size:u64 | [40 total_alloc:u64]
AttrListEntry      00 type:u32 | 04 len:u16 | 06 name_len:u8 | 07 name_off:u8 | 08 vcn_first:u64
                   10 file_ref:u64 | 18 id:u16 | 1A nombre
StdInfo            00 ctime | 08 mtime | 10 mft_time | 18 atime | 20 attrs:u32 | (v3) 40 usn:u64
FileName           00 parent_ref | 08..27 4×FILETIME | 28 alloc | 30 size | 38 attrs:u32 | 3C reparse/EA:u32
                   40 name_len:u8 | 41 namespace:u8 | 42 nombre UTF-16
IndexRoot          00 attr_type:u32 | 04 collation:u32 | 08 block_size:u32 | 0C clusters:u32 | 10 NodeHdr
IndxBlock          00 "INDX" | 04 usa_off:u16 | 06 usa_count:u16 | 08 lsn:u64 | 10 vcn:u64 | 18 NodeHdr
NodeHdr     (16)   00 entries_off:u32 (desde NodeHdr) | 04 used:u32 | 08 alloc:u32 | 0C flags:u32 (1=rama)
IndexEntry         00 file_ref | 08 len:u16 | 0A key_len:u16 | 0C flags:u32 (1=subnodo, 2=última)
                   10 clave (FileName) | len-8: vcn hijo si flags&1
UsnV2              00 len:u32 | 04 major=2 | 06 minor | 08 ref | 10 parent | 18 usn | 20 time
                   28 reason | 2C source | 30 secid | 34 attrs | 38 name_len:u16 | 3A name_off:u16 | 3C
UsnV3              igual con ref/parent de 16 bytes: 08, 18 | 28 usn | 30 time | 38 reason | 3C source
                   40 secid | 44 attrs | 48 name_len | 4A name_off | 4C
RecycleI           00 version:u64 | 08 size:u64 | 10 deleted:FILETIME | v1: 18 ruta | v2: 18 n:u32, 1C ruta
Reparse            00 tag:u32 | 04 len:u16 | 06 0 | 08 datos.  WOF: 08 1 | 0C 2 | 10 1 | 14 algoritmo (0..3)
```
(En WOF los offsets 00..0C de la tabla de §11 son relativos a los datos, es decir +8 aquí.)

```rust
struct Geometry { start: u64, sector: u32, cluster: u32, record: u32, total_clusters: u64 }
struct Run { vcn: u64, lcn: Option<u64>, len: u64 }          // None = hueco
struct Stream { name: Vec<u16>, flags: u16, comp_unit: u8, data_size: u64, valid_size: u64,
                body: Body /* Resident(Vec<u8>) | Runs(Vec<Run>) */, complete: bool }
```

## E2. Algoritmo

```
geometría(boot):
  exigir "NTFS    "; bps ∈ {256,512,1024,2048,4096}
  spc = b<=128 ? b : b>=244 ? 1<<(256-b) : error ; spc potencia de 2 ; cluster = bps*spc <= 2 MiB
  rec = c<128 ? c*cluster : 1<<(256-c) ; aceptar solo potencia de 2 en 512..=65536 (límite propio)
  mft_lcn, mirr_lcn < total_sectors/spc

leer_registro(buf[rec]):
  exigir "FILE"; usa_off par; usa_count >= 2; usa_off + 2*usa_count <= 510
  (usa_count-1)*512 <= rec
  para i en 1..usa_count: fin = i*512-2
      si u16[fin] != u16[usa_off]: torn = i (parar; válido solo lo anterior a (i-1)*512, confianza baja)
      u16[fin] = u16[usa_off+2i]
  exigir first_attr múltiplo de 8, >= 2A, < used <= rec

atributos(rec):
  p = first_attr
  mientras p+4 <= used y u32[p] != FFFFFFFF:
      len = u32[p+4]; exigir len >= 18h, len%8 == 0, p+len <= used
      validar dentro de [p, p+len): nombre, valor residente, runs_off (>= 40h si no residente)
      emitir; p += len

decodificar_runs(bytes, vcn_first, vcn_last, total_clusters):
  vcn = vcn_first; lcn = 0; i = 0
  mientras i < bytes.len() y bytes[i] != 0:
      v = b&0F; l = b>>4; exigir 1<=v<=8, l<=8, i+1+v+l <= bytes.len()
      n = leer_i(v); exigir n > 0, vcn+n <= vcn_last+1
      si l == 0: push(vcn, None, n)
      si no: lcn = checked(lcn + leer_i(l)); exigir 0 <= lcn y lcn+n <= total_clusters; push(vcn, Some(lcn), n)
      vcn += n
  complete = (vcn == vcn_last+1)        # si no: conservar lo leído y marcar parcial

archivo(base):
  attrs = atributos(base)
  si hay ATTRIBUTE_LIST (leerla con sus runs; máx. 256 KiB, límite propio):
      para cada entrada: registro = entrada.ref.índice
          aceptar solo si su base_ref apunta a base (índice y seq, con la tolerancia +1 de §15)
          no seguir listas dentro de extensiones; visitar cada registro una vez
  agrupar por (tipo, nombre); ordenar por vcn_first; tamaños/flags/comp_unit del fragmento vcn 0
  huecos entre fragmentos => complete = false (no rellenar en silencio)

arranque_MFT:
  reg0 = leer_registro(mft_lcn) (si falla: mirr_lcn)
  runs = $DATA de reg0; si tiene ATTRIBUTE_LIST: cargar extensiones que caigan en runs ya conocidos,
         repetir hasta no avanzar

leer(stream, off, n):   # off+n <= data_size
  bytes en [valid_size, data_size) = 0
  residente: copiar
  sin compresión: por run; hueco => ceros
  compresión (flags&00FF == 1): U = 2^(comp_unit o 4) clústeres; exigir U*cluster <= 64 KiB (límite propio)
      por unidad alineada en VCN: asignados a, huecos h
      a==0 => ceros ; h==0 => copiar ; si no: exigir que los asignados vayan primero; lznt1(concat)
      flags&00FF > 1 => no soportado
  cifrado (flags&4000) => no soportado (exportar crudo aparte)
  reparse WOF => usar $DATA:WofCompressedData (§11), nunca el $DATA sin nombre

lznt1(src) -> hasta U*cluster bytes:
  mientras quedan >= 2:
      h = u16; si h == 0: fin
      n = (h&0FFF)+1; exigir n <= quedan
      si !(h&8000): copiar n
      si no: exigir (h>>12)&7 == 3; grupos de tag; p = salida del chunk
             tupla: p > 0; D = menor M>=4 con 2^M >= p ; dist = (t>>(16-D))+1 ; len = (t & (FFFF>>D))+3
             exigir dist <= p, p+len <= 4096
  al fallar: conservar salida, rellenar con ceros, marcar corrupto

wof(stream, size, alg):
  c = [4096, 32768, 8192, 16384][alg]; n = (size-1)/c ; w = size < 2^32 ? 4 : 8 ; tabla = n*w
  inicio(i) = i==0 ? 0 : tabla[i-1] ; fin(i) = i<n ? tabla[i] : len(stream)-tabla
  exigir inicio <= fin, tabla+fin <= len(stream), fin-inicio <= c
  crudo si fin-inicio == tamaño esperado (c, o el resto en el último)

carvear_índice(bloque INDX tras fixup):
  p recorre [18h+used, fin) en pasos de 8
  aceptar entrada si: 10h+key_len <= len <= resto, key_len == 66+2*name_len, namespace <= 3,
      name_len >= 1, padre.índice < registros_MFT, 4 fechas en 1980..ahora+1 año (límite propio)

ruta(entrada):
  subir por parent_ref; conjunto de visitados; profundidad máx. 1024 (límite propio)
  padre válido si seq igual, o seq+1 y no en uso (§15); si no => $Huérfanos/<índice>
  sanear cada componente al exportar: sin "..", separadores, NUL, nombres reservados de Windows

vss_leer(store k, bloque de 16 KiB):
  si k tiene descriptor (aplicando overlay si k es el store activo):
      si forwarder y existe k+1: leer k+1 en el offset relativo ; si no: volumen en el offset del store
  si no, si existe k+1: vss_leer(k+1)          # iterativo, máx. nº de stores
  si no, si hay descriptor inverso: volumen
  si no, si bit(bitmap actual) y (sin bitmap previo o bit(previo)): ceros
  si no: volumen
```

## E3. Validaciones de límites (resumen)

| Dato | Regla |
|---|---|
| usa_off / usa_count | dentro del primer sector; `(count-1)*512 <= tamaño` |
| longitud de atributo | ≥ 0x18, múltiplo de 8, dentro de `used` |
| value_off+value_len, name_off+2*name_len, runs_off | dentro del atributo |
| data_size, valid_size | `valid <= data`; si no hay runs suficientes, parcial; no preasignar memoria según data_size |
| run | longitud > 0; `lcn+len <= total_clusters`; suma sin desbordar |
| entrada de lista / de índice | avance > 0 y múltiplo de 8 |
| `$I` | `24 + 2n <= len` (v1) o `28 + 2n <= len` (v2), n <= 32767 |
| USN | `len >= 3C/4C`, múltiplo de 8, `name_off+name_len <= len`, mayor ∈ {2,3} (4: saltar) |
| todo offset final | `start + lcn*cluster + n <= tamaño del dispositivo`, en `u64` comprobado |

## E4. Experimentos que lo cierran

En VM Windows 11 y Windows 10, con VHDX (y hardware real donde se indique); volcado antes y después; manifiesto SHA-256.

| Id | Pregunta abierta | Procedimiento | Decide |
|---|---|---|---|
| N1 | ¿Se ponen a cero los runs al borrar (> 4 GiB, muy fragmentado)? (§3.3) | borrar 1 GiB, 5 GiB y uno con lista de atributos; comparar registros | si hace falta `$LogFile`/VSS para archivos grandes |
| N2 | ¿`$FILE_NAME` y runs quedan intactos tras borrar? | diff del registro antes/después | tabla §15 |
| N3 | Límite residente con registros de 1 KiB y 4 KiB | crear archivos de 500..4000 bytes paso 8 | §3.1 |
| N4 | LZNT1 con clústeres de 512 B y 1 KiB | comprimir, leer crudo, comparar con lectura de Windows | tamaño de unidad y chunk |
| N5 | Efecto de formato rápido (mismo y distinto clúster, con y sin `/NoTrim`) | diff por sectores | §16, ubicación del MFT nuevo |
| N6 | Formato del instalador de Windows | reinstalar en VM y diff | §18 |
| N7 | TRIM en SSD SATA/NVMe/USB-UASP (hardware real) | borrar y muestrear a 0 s, 10 s, 5 min, tras reinicio | mensajes al usuario |
| N8 | Vida útil de `$LogFile` y `$UsnJrnl` | carga de trabajo normal, medir LSN más antiguo | §6 |
| N9 | Papelera: ¿datos quedan asignados? ¿hijos de `$R` conservan nombre? | mover carpeta a papelera y volcar | §8 |
| N10 | `$Extend\$Deleted`: ¿se pierde nombre/padre? | borrar con handle abierto y apagar la VM | §15 |
| N11 | VSS en Win10/11 | 3 snapshots, comparar nuestro lector con el dispositivo montado | §13 |
| N12 | EFS: cifrado por bloque de 512 e IV | archivo conocido cifrado, con clave exportada | §12 (después de v0.x) |
| N13 | ¿El rebalanceo pisa el slack de `$I30`? | crear 10 000, borrar por tandas, contar recuperables | valor de §4 |

## Nota sobre formato rápido (búsqueda del 2026-12-26, extractos de buscador)

Fuentes de practicantes coinciden con lo anterior: el formato rápido escribe un MFT nuevo y mínimo, y los registros antiguos se recuperan barriendo por firmas `FILE` ([foro](https://www.forensicfocus.com/forums/general/recovering-from-full-format/), [laboratorio](https://www.amagicsoft.com/kb/lab/ntfs-quick-format-test.html)). No se halló un experimento revisado por pares que mida byte a byte qué se sobrescribe en Windows 10/11 `[vía buscador]`.
