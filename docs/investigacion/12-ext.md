# 12. ext2 / ext3 / ext4 para recuperación de datos

Fecha de consulta: 2026-12-26. Profundiza [03](03-otros-sistemas.md) §1. Versión prevista: 0.3 (SPEC §12).

**Marcas.** `[doc]` documentación del kernel leída. `[src]` código fuente leído (solo hechos; es GPL, no se copia nada). `[derivado]` inferencia propia a partir de lo anterior: **hay que confirmarla con imágenes** (§14). `[sin verificar]` = no leído. Sin marca dentro de una tabla de estructuras = `[doc]`.

Todo lo de ext4 es **little-endian**; jbd2 es **big-endian** ([journal][K-J]).

## 0. Lo que más importa (resumen)

1. Desde **Linux 5.13** el borrado pone a cero la entrada de directorio, nombre incluido ([commit 6c09127][C-WIPE], [src namei.c][S-NAMEI]). Los nombres hay que buscarlos en el journal, en fast commits y en bloques de directorio viejos.
2. El inodo borrado conserva modo, UID, fechas, `dtime`, generación; pierde tamaño y mapa de bloques. El mapa se recupera de **copias antiguas en el journal** y de **bloques de árbol huérfanos**.
3. Desde **Linux 6.5** (registro cíclico) el journal ya no vuelve al principio en cada montaje ([src super.c][S-SUPER], `JBD2_CYCLE_RECORD`; [merge 6.5][C-CYCLE]): sobrevive más historia. `[derivado]`
4. Con `inline_data`, el borrado no parece limpiar el contenido `[derivado]` (§6).
5. `mke2fs` hace `discard` por defecto y rellena el journal con ceros: tras reformatear, en SSD casi no queda nada; en HDD sin montar pueden quedar tablas de inodos viejas enteras (§11).

## 1. Superbloque

En el byte **1024** del volumen, 1024 bytes ([super][K-SB]). Magia `0xEF53` en +0x38.

| Off | Tam | Campo | Uso |
|---|---|---|---|
| 0x00 | u32 | inodes_count | |
| 0x04 | u32 | blocks_count_lo | hi en 0x150 (solo con `64bit`) |
| 0x14 | u32 | first_data_block | 1 con bloque de 1 KiB, 0 en el resto |
| 0x18 | u32 | log_block_size | bloque = 2^(10+n) |
| 0x1C | u32 | log_cluster_size | 2^(10+n); igual que bloque sin `bigalloc` (la doc dice "blocks", ver §16) |
| 0x20 / 0x24 / 0x28 | u32 | blocks / clusters / inodes per group | |
| 0x2C, 0x30 | u32 | mtime, wtime | bytes altos en 0x275, 0x274 |
| 0x38 | u16 | magic | |
| 0x3A | u16 | state | 1 limpio, 2 errores, 4 huérfanos |
| 0x48 | u32 | creator_os | 0 = Linux (las sumas de inodo solo se verifican así, `[src]`) |
| 0x4C | u32 | rev_level | 0 = inodo de 128 y primer inodo 11 |
| 0x54, 0x58 | u32, u16 | first_ino, inode_size | |
| 0x5A | u16 | block_group_nr | grupo de esta copia |
| 0x5C / 0x60 / 0x64 | u32 | feature compat / incompat / ro_compat | |
| 0x68 | u8[16] | uuid | |
| 0x78, 0x88 | char[16], char[64] | volume_name, last_mounted | contexto para rutas |
| 0xCE | u16 | reserved_gdt_blocks | |
| 0xD0, 0xE0, 0xE4 | | journal_uuid, journal_inum (8), journal_dev | |
| 0xE8 | u32 | last_orphan | |
| 0xFD | u8 | jnl_backup_type | |
| 0xFE | u16 | desc_size | con `64bit` |
| 0x104 | u32 | first_meta_bg | |
| 0x108 | u32 | mkfs_time | **fecha del formato** (byte alto 0x276) |
| 0x10C | u32[17] | jnl_blocks | **copia del `i_block` del journal** (15) + size_hi, size_lo |
| 0x174 | u8 | log_groups_per_flex | |
| 0x175 | u8 | checksum_type | 1 = crc32c |
| 0x178 | u64 | kbytes_written | cuánto se ha escrito desde el formato |
| 0x24C | u32[2] | backup_bgs | con `sparse_super2` |
| 0x270 | u32 | checksum_seed | con `csum_seed` |
| 0x280 | u32 | orphan_file_inum | |
| 0x3FC | u32 | checksum | |

**Features que cambian el parser** ([super][K-SB]):

| compat | incompat | ro_compat |
|---|---|---|
| 0x4 journal | 0x2 filetype | 0x1 sparse_super |
| 0x200 sparse_super2 | 0x4 **recover** (journal sin aplicar) | 0x2 large_file |
| 0x400 fast_commit | 0x8 dispositivo de journal | 0x8 huge_file |
| 0x1000 orphan_file | 0x10 meta_bg | 0x10 gdt_csum |
| | 0x40 extents | 0x200 bigalloc |
| | 0x80 64bit · 0x200 flex_bg | 0x400 metadata_csum |
| | 0x400 ea_inode · 0x2000 csum_seed | 0x8000 verity |
| | 0x4000 largedir · 0x8000 inline_data | 0x10000 orphan_present |
| | 0x10000 encrypt · 0x20000 casefold | |

Un bit `incompat` desconocido no debe impedir el escaneo: se avisa y se baja la confianza.

**Copias de respaldo** ([blockgroup][K-BG], [super][K-SB]): al inicio del grupo `g`, bloque `first_data_block + g*blocks_per_group`. Con `sparse_super`: grupos 0, 1 y potencias de 3, 5, 7; con `sparse_super2`: los de `backup_bgs`; sin ninguno, todos. Con bloque de 4 KiB la primera copia está en el bloque 32768 (128 MiB). Con bloque de 1 KiB, en el 8193.

## 2. Grupos de bloques y descriptores

La tabla (GDT) sigue al superbloque; 32 bytes, o `desc_size` (≥64) con `64bit` ([group_descr][K-GD]). `flex_bg` junta bitmaps y tablas de inodos en el primer grupo de cada flex; `meta_bg` reparte la GDT (un bloque en el primero, segundo y último grupo de cada meta-grupo) ([blockgroup][K-BG]).

| Off lo / hi | Campo |
|---|---|
| 0x00 / 0x20 | block_bitmap |
| 0x04 / 0x24 | inode_bitmap |
| 0x08 / 0x28 | inode_table |
| 0x0C / 0x2C | free_blocks (u16) |
| 0x0E / 0x2E | free_inodes (u16) |
| 0x10 / 0x30 | used_dirs (u16) |
| 0x12 | flags: 1 INODE_UNINIT, 2 BLOCK_UNINIT, 4 INODE_ZEROED |
| 0x18 / 0x38, 0x1A / 0x3A | csum de los bitmaps |
| 0x1C / 0x32 | itable_unused (u16) |
| 0x1E | checksum |

- Bit del bitmap de bloques = un **clúster**: `bloque = first_data_block + g*blocks_per_group + bit*(cluster/bloque)`. `[derivado]`
- `BLOCK_UNINIT`: el bitmap en disco no es válido; el grupo se considera libre salvo sus propios metadatos ([bitmaps][K-BM]).
- **Forense:** leer la tabla de inodos completa; no detenerse en `itable_unused` ni saltar `INODE_UNINIT` (ahí están los restos de un formato anterior). `[derivado]`

## 3. Inodos

Localización ([inodes][K-IN]): `g = (ino-1)/inodes_per_group`, `idx = (ino-1)%inodes_per_group`, `byte = inode_table(g)*bloque + idx*inode_size`. Raíz = 2, journal = 8, primero normal = 11 ([special][K-SP]).

| Off | Tam | Campo |
|---|---|---|
| 0x00 | u16 | mode (`0x8000` archivo, `0x4000` directorio, `0xA000` enlace) |
| 0x02 / 0x78 | u16 | uid lo / hi |
| 0x04 / 0x6C | u32 | size lo / hi |
| 0x08, 0x0C, 0x10, 0x14 | u32 | atime, ctime, mtime, **dtime** |
| 0x18 / 0x7A | u16 | gid lo / hi |
| 0x1A | u16 | links_count |
| 0x1C / 0x74 | u32/u16 | blocks lo / hi (unidades de 512 B, o bloques con `huge_file` + flag 0x40000) |
| 0x20 | u32 | flags: 0x800 cifrado, 0x1000 htree, 0x4000 data journal, 0x40000 huge, **0x80000 extents**, 0x100000 verity, 0x200000 ea_inode, **0x10000000 inline_data** |
| 0x28 | 60 B | i_block |
| 0x64 | u32 | generation |
| 0x68 / 0x76 | u32/u16 | bloque de xattr lo / hi |
| 0x7C | u16 | checksum_lo |
| 0x80 | u16 | extra_isize (normalmente 32) |
| 0x82 | u16 | checksum_hi |
| 0x84, 0x88, 0x8C | u32 | ctime/mtime/atime extra |
| 0x90, 0x94 | u32 | **crtime**, crtime_extra |
| 0x98, 0x9C | u32 | version_hi, projid |

- Campos ≥128 solo si `inode_size > 128` **y** caben en `128 + extra_isize`.
- Fecha de 64 bits: segundos `i32` + `(extra & 3) << 32`; nanosegundos `extra >> 2`. `dtime` no se amplía.
- `dtime` también es el puntero de la lista de huérfanos ([inodes][K-IN], [orphan][K-OR]): si `0 < dtime <= inodes_count`, tratarlo como enlace, no como fecha. `[derivado]` (el umbral es heurístico).

## 4. `i_block`: extensiones y mapa de bloques

**Árbol de extensiones** ([ifork][K-IF]). Nodo = cabecera de 12 B + entradas de 12 B.

| Estructura | Campos (offset) |
|---|---|
| Cabecera | 0 magic `0xF30A` · 2 entries · 4 max · 6 depth (0 = hoja, ≤5) · 8 generation |
| Índice | 0 lblock u32 · 4 hijo_lo u32 · 8 hijo_hi u16 |
| Extensión | 0 lblock u32 · 4 len u16 (>32768: sin inicializar, len−32768, **leer como ceros**) · 6 start_hi u16 · 8 start_lo u32 |
| Cola (solo bloques) | u32 checksum en `12 + 12*max` |

Raíz en `i_block`: `max = 4`. En bloque: `max = (bloque−12)/12`.

**Mapa clásico (ext2/3)**: `u32[15]` = 12 directos, indirecto, doble, triple; 0 = hueco. Sin magia ni suma ([ifork][K-IF]). Cada bloque indirecto tiene `bloque/4` punteros.

**Enlace simbólico** de menos de 60 bytes: el destino va en `i_block`. Se borra explícitamente al eliminar ([src inode.c][S-INODE]).

## 5. Directorios

Entrada lineal ([directory][K-DIR]): `0 inode u32 · 4 rec_len u16 · 6 name_len u8 · 7 file_type u8 · 8 nombre`. Sin `filetype`, `name_len` es u16. Alineada a 4, no cruza bloques. Tipos: 1 archivo, 2 dir, 7 symlink. `inode = 0` = libre. Con bloque de 64 KiB `rec_len` usa codificación especial `[sin verificar]`.

Cifrado + casefold: tras el nombre van `hash` y `minor_hash` (8 B) dentro de `rec_len`.

**Cola con `metadata_csum`**: falsa entrada de 12 B al final: `inode=0, rec_len=12, name_len=0, file_type=0xDE, csum u32`. Sirve de **firma para carving de bloques de directorio**.

**htree**: el primer bloque tiene `.` y `..` y `dx_root` (0x1C hash_version, 0x1D info_length=8, 0x1E niveles ≤2, ≤3 con largedir, 0x20 limit, 0x22 count, 0x24 block, 0x28 entradas de 8 B `hash, block`). Los nodos internos se disfrazan de entrada vacía que ocupa el bloque. **No hace falta seguir el árbol para recuperar**: leer todos los bloques lógicos del directorio en orden; los nodos índice se ven vacíos.

**Inline**: `i_block[0..4]` = inodo padre, luego 56 B de entradas; continuación en el xattr `system.data`. Las entradas no cruzan las dos zonas ([inlinedata][K-ID]).

## 6. Inline data y atributos extendidos

`inline_data` ([inlinedata][K-ID]): los primeros **60 bytes** en `i_block`, el resto en el xattr `system.data` dentro del cuerpo del inodo (~160 B en total con inodos de 256). El atributo existe aunque su valor sea de longitud 0.

**xattr en el inodo** ([attributes][K-XA]): en `128 + extra_isize`, magia `0xEA020000` (u32) y entradas; **en bloque** (`file_acl`), cabecera de 32 B (magic, refcount, blocks, hash, checksum). Entrada: `0 name_len u8 · 1 name_index u8 · 2 value_offs u16 · 4 value_inum u32 · 8 value_size u32 · 12 hash u32 · 16 nombre`; lista terminada con 4 bytes a cero; cada entrada alineada a 4 `[sin verificar]`. `value_offs` es relativo a la **primera entrada** (en inodo) o al **inicio del bloque** (en bloque). Índices: 1 user, 4 trusted, 6 security, 7 system, 9 cifrado ([src xattr.h][S-XATTR]).

**Al borrar** `[derivado]` de [src inode.c][S-INODE]: `ext4_evict_inode` solo llama a `truncate` si `i_blocks != 0`. Un archivo inline tiene `i_blocks = 0` (salvo bloque de xattr), así que `i_block` y `system.data` quedarían intactos con `size = 0`. Longitud recuperable: `60 + value_size` (con `value_size = 0` el tamaño exacto queda entre 1 y 60; recortar ceros finales y validar). Estado máximo: **Probable**. Verificar en T6; el comportamiento puede variar por versión.

## 7. Journal (jbd2) y fast commits

**Ubicación.** Inodo `journal_inum` (8); si está dañado, `jnl_blocks` del superbloque; si no, buscar por magia. Dispositivo externo: superbloque ext con el mismo `journal_uuid` y el superbloque jbd2 en el bloque siguiente ([journal][K-J]). `mke2fs` lo coloca hacia la mitad del disco ([journal][K-J]).

**Cabecera común** (12 B, BE): `0 magic 0xC03B3998 · 4 blocktype · 8 sequence`. Tipos: 1 descriptor, 2 commit, 3 SB v1, 4 SB v2, 5 revocación.

**Superbloque** (BE): 0x0C blocksize · 0x10 maxlen · 0x14 first · 0x18 sequence · 0x1C start · 0x20 errno · (v2) 0x24 compat · 0x28 incompat · 0x2C ro_compat · 0x30 uuid · 0x50 checksum_type · 0x54 num_fc_blocks · 0x58 head · 0xFC checksum. Incompat: 1 revoke, 2 64bit, 4 async_commit, 8 csum_v2, 0x10 csum_v3, 0x20 fast_commit.

**Descriptor**: etiquetas desde 0x0C; cada una describe el siguiente bloque de datos del log.

| Caso | Disposición | Tamaño sin UUID |
|---|---|---|
| csum_v3 | blocknr u32, flags u32, blocknr_hi u32, csum u32 | 16 |
| resto | blocknr u32, csum u16, flags u16, [blocknr_hi u32] | 8 (32 bit) / 12 (64 bit); **+2 con csum_v2** ([src journal.c][S-JBD] `journal_tag_bytes`) |

Flags: 1 escapado (restaurar `C0 3B 39 98` en los 4 primeros bytes), 2 mismo UUID (si **no** está, siguen 16 B de UUID), 8 última. Con csum v2/v3 los 4 últimos bytes del bloque son su suma.

**Revocación**: `0x0C r_count` (bytes usados del bloque), `0x10` números de bloque (8 B con 64bit, 4 si no). Solo significa "no reaplicar este bloque desde transacciones anteriores o iguales"; **para historial se ignora**.

**Commit**: 0x0C chksum_type · 0x0D size · 0x10 chksum[8] · **0x30 commit_sec u64 · 0x38 nsec**: fecha cada versión.

**Qué contiene.** `data=ordered` (defecto) y `writeback`: solo metadatos (tablas de inodos, directorios, bitmaps, GDT, nodos de extensión, indirectos). `data=journal` o flag 0x4000: también contenido ([journal][K-J]).

**Vida útil.** Circular. "Vaciar" (desmontaje limpio) solo pone `s_start = 0` y guarda `s_head` ([src journal.c][S-JBD] `jbd2_mark_journal_empty`); no borra bloques. Existe un ioctl que sí hace `discard`/ceros ([journal][K-J]). Un kernel <6.5 reescribe desde `s_first` tras cada montaje `[derivado]`. **No confiar en `s_start`: recorrer todo el journal.**

**Fast commits.** Zona final del journal: bloques `> maxlen − num_fc_blocks` (256 por defecto `[sin verificar]`). Registros TLV **little-endian**: `tag u16, len u16, valor` ([src fast_commit.h][S-FC]):

| Tag | Valor |
|---|---|
| 1 ADD_RANGE | ino u32 + extensión de 12 B |
| 2 DEL_RANGE | ino, lblk, len |
| 3 CREAT / 4 LINK / 5 UNLINK | padre u32, ino u32, **nombre** |
| 6 INODE | ino u32 + **inodo crudo** |
| 7 PAD / 8 TAIL (tid, crc) / 9 HEAD (features, tid) | |

Son la mejor fuente de nombres recién borrados y de inodos con extensiones. El desmontaje limpio **quita el bit `fast_commit` del journal** (misma función), así que hay que explorar la zona aunque el bit esté apagado, si el superbloque ext4 tiene `compat 0x400`. Las muestras viejas se reconocen por `tid`.

## 8. metadata_csum (crc32c)

`crc(s, d)` = crc32c Castagnoli **sin inversión final**, convención del kernel. Con la crate `crc32c` (que invierte al entrar y salir): `crc(s,d) = !crc32c_append(!s, d)` `[sin verificar: comprobar con un vector]`.

`seed = checksum_seed` si `csum_seed`; si no, `crc(~0, uuid)` ([src super.c][S-SUPER], [super][K-SB]).

| Objeto | Cálculo ([checksums][K-CK], [src inode.c][S-INODE]) | Dónde |
|---|---|---|
| Superbloque | `crc(~0, sb[0..0x3FC])` `[derivado]` | 0x3FC |
| Inodo | `si = crc(crc(seed, ino), gen)`; `crc(si, inodo completo con 0x7C y 0x82 a cero)` | 0x7C + 0x82 (16 bits si no cabe hi) |
| Bloque de extensiones | `crc(si, bloque[0 .. 12+12*max])` | cola |
| Hoja de directorio | `crc(si_dir, bloque[..bs−12])` | cola 0xDE |
| Nodo htree | `si_dir` sobre índice + entradas en uso + dx_tail con csum 0 | dx_tail (8 B finales) |
| Descriptor de grupo | `crc(crc(seed, grupo), desc con csum 0) & 0xFFFF` | 0x1E |
| Bitmaps | `crc(seed, bitmap)`; 16 bits con descriptor de 32 B | descriptor |
| Bloque xattr | `crc(crc(seed, nº de bloque u64), bloque con csum 0)` | +0x10 |
| jbd2: etiqueta | `js = crc(~0, uuid_journal)`; `crc(crc(js, seq_BE), bloque tal como está en el log)` ([src recovery.c][S-REC]); v2 guarda 16 bits | etiqueta |

Usos: (a) validar candidatos del carving casi sin falsos positivos; (b) **deducir el número de inodo** de una copia suelta probando `ino` candidatos; (c) separar el sistema anterior del nuevo tras reformatear. **Una suma mala no descarta: baja la confianza** (copia a medio escribir).

**Recuperar la semilla de un formato anterior** `[derivado]`: el CRC es reversible byte a byte. Con un inodo viejo de 256 B (suma de 32 bits), su `gen` y un `ino` supuesto, deshacer el CRC sobre los datos da `seed`; dos inodos que coincidan la confirman. Con `csum_seed`/UUID viejo hallado en una copia del superbloque o en el journal, es innecesario.

## 9. Cifrado fscrypt, verity, LUKS

fscrypt ([doc][K-FS]):
- El contexto va en un xattr oculto (índice 9): `version, contents_mode, names_mode, flags`, y v1: descriptor de clave (8) + nonce (16); v2: log2_data_unit_size, reservado[3], identificador de clave (16), nonce (16).
- Se cifran **contenido** (por unidad de datos, IV según posición; con políticas `IV_INO_LBLK_*` entra el número de inodo), **nombres** (mismo IV en todo el directorio) y destinos de enlaces. Tamaños, fechas, permisos y extensiones quedan en claro.
- Sin la clave maestra no hay recuperación de contenido. Blueless debe **detectarlo** (flag 0x800, incompat 0x10000), listar metadatos, marcar estado **Cifrado**, no hacer carving esperando texto y no prometer nombres. Con clave: fuera de alcance; exportar crudo + contexto es lo único razonable.
- Android usa esto con claves en hardware `[sin verificar]`.

**fs-verity** ([verity][K-VY]): el árbol Merkle va tras el archivo (alineado a 64 KiB) y da verificación real del contenido; en ese caso un hallazgo puede ser **Verificado** por hash.

**LUKS/dm-crypt**: cifra el dispositivo entero; solo sobre el volumen abierto `[sin verificar]`.

## 10. Qué pasa al borrar

Secuencia de `ext4_evict_inode` ([src inode.c][S-INODE]): `size = 0` → `truncate` (si `i_blocks`) → borrar xattrs externos → `dtime = ahora` → liberar el bit del inodo ([src ialloc.c][S-IALLOC]). El inodo **no se pone a cero**. Si el archivo sigue abierto, nada de esto ocurre hasta cerrarlo (huérfano).

| Elemento | Destino | Base |
|---|---|---|
| Bloques de datos | Intactos salvo `discard`/`fstrim` o reutilización | [Pomeranz 1][P1] |
| mode, uid bajo, gid bajo, crtime, generation | Sobreviven | [src] |
| uid/gid altos | Puestos a 0 si `dtime != 0` | [src inode.c][S-INODE] |
| size, links, blocks | 0 | [src], [P1] |
| mtime, ctime | Pasan a la hora del borrado | `[derivado]` |
| Extensiones de la raíz | `entries = 0`, `len = 0`, `start = 0`, `depth = 0`; `ee_block` puede quedar | [src extents.c][S-EXT], [P1] |
| `i_block` clásico | Punteros a 0 ([src indirect.c][S-IND]) | |
| **Hojas/índices de extensiones en bloque** | Se liberan con *forget + revoke*: la versión vaciada no suele llegar a disco y **el bloque queda con contenido anterior**. En archivos grandes truncados en varias transacciones puede quedar a medias | `[derivado]` de [src extents.c][S-EXT], [ext4_jbd2.c][S-EJ] |
| Bloques indirectos (ext3 sobre ext4) | Igual que arriba; en el driver ext3 antiguo `[sin verificar]` | `[derivado]` |
| Entrada de directorio ≥5.13 | **Toda a cero** (se amplía `rec_len` de la anterior); si es la primera del bloque, todo a cero salvo `rec_len` | [src namei.c][S-NAMEI] |
| Entrada de directorio <5.13, o escrita por otro SO | Solo se enlaza `rec_len` (la primera: `inode=0`): el nombre queda en el hueco | [commit][C-WIPE] |
| División de htree ≥5.13 | El origen de las entradas movidas se limpia | [src namei.c][S-NAMEI] |
| Copias en journal | Sobreviven hasta que el log dé la vuelta | §7 |

No asumir por la versión: **examinar el hueco siempre**; si es todo ceros, buscar en otra parte.

Renombrar, truncar y editar: los editores que guardan con archivo nuevo + `rename` dejan el inodo viejo como borrado. `[derivado]` Borrar un directorio con contenido (`rm -r`) borra primero cada hijo: nombres e inodos siguen la misma tabla.

**TRIM.** `discard` al montar es opcional; `fstrim` periódico es habitual ([fstrim(8)][FSTRIM]). Tras TRIM se pierden los datos, pero **no** lo que vive en journal o inodos (inline, `data=journal`) `[derivado]`.

## 11. Qué sobrevive a reformatear

Hechos de `mke2fs` ([man][M-MK], [src mke2fs.c][S-MKFS]): `discard` por defecto; si el dispositivo garantiza ceros tras discard, no escribe las tablas de inodos; `lazy_itable_init` suele estar activo (solo escribe la parte usada, el kernel rellena el resto **en el primer montaje**); `lazy_journal_init` desactivado por defecto (journal a ceros); borra sectores 2–7 y los últimos ~64–128 KiB; superbloque, GDT, bitmaps, raíz y `lost+found` nuevos; **UUID nuevo**. Perfil ext4 actual: 64bit, metadata_csum, metadata_csum_seed, flex_bg, orphan_file, inodo 256 ([conf][M-CONF]); las distribuciones pueden cambiarlo.

| Escenario | Qué queda `[derivado]` |
|---|---|
| SSD/thin con discard | Prácticamente nada |
| ext4→ext4, misma geometría, HDD, **sin montar después** | Datos; tablas de inodos viejas más allá de lo inicializado, **con extensiones** (eran archivos vivos); directorios; nodos de extensiones. Journal viejo: no |
| Ídem, montado un rato | `ext4lazyinit` pone a cero las tablas: quedan datos, directorios y nodos de extensiones |
| `-K` / `-E nodiscard` en SSD | Como HDD |
| Otra geometría (tamaño de bloque, inodos por grupo, inicio) | Tablas y journal viejos en posiciones distintas pueden sobrevivir en parte: el caso bueno para recuperar el journal |
| ext→NTFS/exFAT | Todo lo no sobrescrito por el nuevo sistema |

Técnicas: (1) buscar superbloques viejos en otras posiciones (magia + coherencia; `block_group_nr`, `mkfs_time`); (2) carving de inodos sin superbloque ([AFEIC][ERNW]: patrones de modo, fechas y `0xF30A`, byte a byte); (3) carving de bloques de directorio y de extensiones; (4) journal viejo por magia en todo el volumen.

`mke2fs` puede crear un archivo de deshacer (`mke2fs-<dev>.e2undo`) cuando ya había un sistema y hay sumas + lazy init ([src mke2fs.c][S-MKFS] `should_do_undo`, [man][M-MK]): vale la pena mencionarlo al usuario de Linux (`e2undo` **escribe**: solo sobre una copia).

## 12. Técnicas, por orden

1. **Árbol vivo** (para rutas y para excluir bloques asignados).
2. **Inodos borrados** de la tabla (`dtime`, links 0, modo válido) + huérfanos (`last_orphan`, orphan file: entradas u32, magia `0x0b10ca04` en `bs−8`, [orphan][K-OR]).
3. **Historial del journal** y fast commits: por cada inodo, la versión más reciente con extensiones y `size>0`, fechada por el commit; por cada directorio, todas las entradas vistas. Es lo que hacen [extundelete][XU] y [ext4magic][XM] (este último dice no servir ya bien, ver 03).
4. **Slack de directorio** (kernels antiguos).
5. **Bloques de extensiones/indirectos huérfanos** en espacio libre: nombre no, pero mapa completo de archivos fragmentados grandes.
6. **Carving de inodos** (sin superbloque o formateado).
7. **Carving por firmas** sobre el espacio libre, respetando los bloques ya atribuidos. ext2/3 intercala bloques indirectos dentro de los datos: saltarlos al reensamblar `[derivado]`.

Ambigüedades: varias versiones del mismo `(ino, generation)` = un archivo con historia; `generation` distinta = archivo distinto (no mezclar, SPEC §8). Asociar nombre↔contenido solo por `ino` puede cruzar archivos si el inodo se reutilizó: exigir coherencia temporal (nombre visto en transacción donde el inodo tenía esa generación) o marcar la asociación como inferida.

---

# Especificación de implementación

Todo es entrada hostil. Reglas de 01-ntfs: lectura con `get(..)`, `checked_*`, sin `unwrap` sobre datos de disco, todo bucle avanza > 0. *(límite propio)* = decisión de diseño.

## E1. Tipos

```rust
struct Geometry { start: u64, block: u32, blocks: u64, bpg: u32, ipg: u32, inode_size: u16,
                  desc_size: u16, first_data: u32, cluster: u32, features: Features, csum_seed: u32 }
struct Extent  { lblk: u32, pblk: u64, len: u32, unwritten: bool }
struct Inode   { ino: Option<u32>, gen: u32, mode: u16, size: u64, links: u16, dtime: u32,
                 map: Map /* Extents | Blocks | Inline | Fast | None */, csum_ok: Option<bool> }
struct Version { inode: Inode, origin: Origin, tid: Option<u32>, commit_time: Option<i64>, byte_off: u64 }
```

## E2. Algoritmo

```
geometría(sb):
  magic == EF53 ; log_block <= 6 ; bs = 1024 << log_block
  isize potencia de 2, 128 <= isize <= bs (rev 0: 128)
  0 < bpg <= 8*bs * (cluster/bs) ; 0 < ipg <= 8*bs ; blocks > first_data
  first_data == (bs == 1024 ? 1 : 0)            # con bigalloc: aceptar 0 o 1
  desc = 64bit ? desc_size : 32 ; 32 <= desc <= bs, potencia de 2
  ngroups = ceil((blocks - first_data)/bpg) ; ngroups*ipg ~ inodes_count
  recortar blocks a lo que cabe en el origen (y avisar)
  si sb primario falla: probar respaldos para bs ∈ {1024,2048,4096,65536} con bpg = 8*bs;
     si ninguno: barrido buscando EF53 en múltiplos de 512 y puntuar hipótesis (SPEC §6)

overlay (si incompat recover):
  reproducir en memoria las transacciones con commit válido, respetando revocaciones
  -> mapa bloque_fs -> bloque_journal.  El origen no se escribe.

journal():
  runs = mapa(inodo 8) | jnl_blocks | búsqueda por magia+tipo 4
  exigir blocksize == bs ; first < maxlen ; maxlen <= bloques del journal
  para cada bloque i en 0..maxlen:                # todo, no solo desde s_start
      si magia: según tipo:
        1: para cada etiqueta (hasta LAST o fin): i_dato = envolver(i+1+k)  en [first, maxlen-fc)
           emitir Copia{fs_blk, tid, i_dato, escapado, csum_ok}
        2: registrar tid -> (commit_time, completa)
        5: registrar revocados (solo para overlay)
  descartar fs_blk >= blocks ; tid comparados con aritmética envolvente (i32)
  una copia cuyo bloque de datos fue pisado (csum malo) se marca, no se usa a ciegas
  fast commit: para cada bloque de la zona: TLV mientras off+4 <= bs y len <= resto ;
      solo a partir de un HEAD; agrupar por tid; verificar crc del TAIL si es posible

parse_inodo(bytes, ino?):
  modo con tipo válido ; size plausible (< 2^32 * bs) ; extra_isize <= isize-128 y múltiplo de 4
  csum si aplica
  mapa = flag inline ? Inline : symlink corto ? Fast : flag extents ? extensiones : bloques

extensiones(nodo, depth_esperada, visitados):
  magic F30A ; max <= capacidad del nodo ; entries <= max ; depth == esperada <= 5
  hoja: cada len>0 ; pblk >= first_data ; pblk+len <= blocks ; lblk crecientes sin solape
  índice: hijo en rango y no visitado ; límite total de nodos (límite propio: 1 Mi por inodo)
  al fallar: conservar lo válido y marcar parcial

bloques_clásicos(i_block): recursión con profundidad fija 1/2/3, puntero 0 = hueco,
  puntero fuera de rango = parcial ; conjunto de visitados

directorio(bloque):
  p = 0
  mientras p+8 <= bs:
      rec = rec_len ; exigir rec >= 8, rec%4 == 0, p+rec <= bs, 8+name_len <= rec
      si inode != 0 e inode <= inodes_count y nombre válido: emitir vivo
      hueco = [p + redondear4(8+name_len), p+rec)        # o desde p si inode == 0
      buscar en el hueco, de 4 en 4: entradas con las mismas reglas -> "nombre borrado"
      p += rec

inodos_borrados():
  para cada tabla de grupo (completa):  si no vacío y (dtime != 0 o links == 0 o bit libre)
  para cada copia de journal de un bloque de tabla: parsear sus bs/isize inodos
      ino = f(fs_blk, posición) con la GDT
  agrupar por (ino, gen) ; elegir versión = la de mayor tid con size>0 y mapa válido
  size desconocido (mapa sin inodo): deducir con validadores

recuperar(versión):
  leer extensiones por lblk ; huecos y unwritten => ceros ; truncar a size
  cluster asignado hoy a otro archivo => Sobrescrito (o Parcial)
  todo ceros donde el formato no admite => Sin datos (TRIM)
  estados según SPEC §7

ruta(ino):
  subir por entradas de directorio (vivas > journal > slack); ".." como apoyo
  conjunto de visitados, profundidad <= 1024 (límite propio) ; sin padre => $Huérfanos/<ino>
  nombres son bytes (no necesariamente UTF-8): sanear al exportar (SPEC RS-04),
  incluidos nombres reservados de Windows, ':', '\\', y colisiones por mayúsculas

carving_estructural (espacio libre o todo el volumen):
  nodo de extensiones en inicio de bloque: F30A + reglas de extensiones()
  bloque de directorio: cadena de rec_len que cubre exactamente el bloque
  inodo cada 128 B: modo, fechas en rango y coherentes, extra_isize, F30A en 0x28 o punteros en rango
  superbloque: EF53 + geometría()
```

## E3. Límites frente a entradas hostiles

| Dato | Regla |
|---|---|
| log_block_size, desc_size, inode_size | rango cerrado antes de cualquier multiplicación o desplazamiento |
| ngroups, inodes_count | `ngroups*desc <= tamaño del origen`; no preasignar según campos |
| `blocks*bs`, `pblk*bs`, `start + off` | `u64` comprobado, ≤ tamaño del origen |
| extent | entries ≤ max ≤ (bs−12)/12; depth estrictamente decreciente; sin ciclos |
| mapa indirecto | un triple de 64 KiB describe 2^42 bloques: parar en `size` y en `blocks` |
| size de inodo | no preasignar; la suma de extensiones manda; archivos dispersos enormes: exportar como dispersos o pedir confirmación si superan el destino |
| rec_len / name_len | §E2; `name_len <= 255` |
| xattr | `value_offs + value_size` dentro del cuerpo del inodo o bloque; `value_size <= 64 KiB` *(límite propio)*; `value_inum` en rango y con flag ea_inode, sin recursión |
| journal | maxlen ≤ extensión real; número de etiquetas acotado por el bloque; r_count ∈ [16, bs]; copias indexadas en disco (SQLite), no en RAM sin tope |
| TLV fast commit | `4 + len` ≤ resto del bloque; avance ≥ 4; nombre ≤ 255 |
| recursión de directorios | iterativa, visitados |
| memoria | SPEC §11: < 512 MB; tablas de inodos en streaming |

## 14. Casos de prueba

Generar en Linux (VM; anotar kernel y e2fsprogs), manifiesto SHA-256, volcar la imagen **antes y después**; variar 1K/4K, ext2/3/4, inodo 128/256. Borrar, `sync`, desmontar, y repetir sin desmontar (copia cruda).

| Id | Procedimiento | Decide / comprueba |
|---|---|---|
| T1 | borrar 1 archivo pequeño y uno de 1 GiB; diff de inodo, directorio, bitmaps | tabla §10 |
| T2 | igual en kernel <5.13, 6.1 y ≥6.5 | nombres en slack; continuidad del journal |
| T3 | borrar, actividad creciente, medir qué sigue en el journal | vida útil |
| T4 | archivo con árbol de profundidad 1 y 2 (fragmentado a propósito); borrar; inspeccionar los nodos | hipótesis *revoke* de §10 |
| T5 | ext3: archivo > 4 MiB; borrar; bloques indirectos | ídem |
| T6 | `inline_data`: 10, 60, 100, 150 bytes y un directorio inline; borrar | §6 |
| T7 | `data=journal`: borrar y TRIM | contenido en el log |
| T8 | `fast_commit`: borrar y volcar en caliente y tras desmontar | §7 |
| T9 | archivo abierto al borrar + corte | huérfanos, `dtime` como puntero |
| T10 | reformatear: igual geometría, distinta, con/sin discard, montado o no | tabla §11 |
| T11 | `fscrypt`: listar sin clave | estado Cifrado, sin nombres falsos |
| T12 | bigalloc, meta_bg, sparse_super2, bloque 64 KiB, journal externo | geometría |
| T13 | superbloque primario y GDT a cero | respaldos |
| T14 | imagen sin desmontar (`recover`) | overlay sin escribir; hash del origen intacto (CA-04) |
| T15 | hostil: ciclo de extensiones, rec_len 0, log_block_size 255, ngroups enorme, etiqueta a bloque fuera de rango; *fuzzing* de `geometría`, `extensiones`, `directorio`, `journal` | sin pánico ni bucle (CA-05) |
| T16 | datos aleatorios | 0 "Verificado" (CA-06) |

Oráculos: `debugfs`/`dumpe2fs` y `ext4-view` para el árbol vivo; `extundelete`, `tsk_recover` solo como comparación externa.

## 15. Imágenes públicas de prueba

Descargadas y con hash **calculado por nosotros** el 2026-12-26 salvo que se diga otra cosa. No redistribuir sin revisar licencias; referenciar URL + hash.

**NIST CFReDS, Deleted File Recovery** ([página][NIST]; no publica hashes). URL base `https://cfreds-archive.nist.gov/dfr-images/`. Hay 22 imágenes `*-ext.dd.bz2` (DFR-01 a 17 y variantes); cada una tiene tres particiones ext2, ext3, ext4 de ~1 GiB en total. La descripción de qué se borró está en el documento de montaje enlazado desde la página.

| Archivo | SHA-256 del `.bz2` | SHA-256 del `.dd` |
|---|---|---|
| dfr-01-ext.dd.bz2 | `1f98fc96dfc8fe8ae53f51be391f47fcb08065d9f94aafbaa9d6d479382b0cea` | `855e7dfdc3a807beae3dadd519243f1c047d9a7bd2c08a4e70e7a8eda8f75901` |
| dfr-05-ext.dd.bz2 | `68f9c19d45b7f8fff95960365e052da6f477d91c73400ec624c837cd1d4a0981` | `968fd8a14152896b6a01d092754f58da288a3e332ca5eb4af03cb295a8ca289b` |
| dfr-05-braid-ext.dd.bz2 | `16a4213377f85373a6330e31fc24bf311a87352abd05f9cee352431732f640d1` | `28d4c8bf889f3752d2ab705c886554da5a1a42b3ce6ff68c4131f3629d6cd0d3` |
| dfr-07-ext.dd.bz2 | `5926c64afd6fed3178bcabbed77f3b88fd862e3999f5fe1da5f0124a21ea80fe` | `318324ae0a85c97cb5e88ecf33c166aded8be3a6bb7290e5e5ec0a4d921c8be0` |
| dfr-11-ext.dd.bz2 | `090172591101e9d1f4124c07b1ba810fa693d5d26c891bfb5561701975b12984` | `d744cf0669e8acd697da6a20dd694c2a4a6fd5d50f59d6dd0d7c43c0e4b3526c` |
| dfr-17-ext.dd.bz2 | `fb671d6dfac2eca6d16d8bbe9d791c408746ef8c22e017090cb0cae51cad4ed9` | `ed4efd618ba29769888a63070390f340ffff66ff7d7befbec87564118ea3de78` |

En dfr-01: particiones en los bytes 31232, 333432832 y 666865664; bloque 1 KiB, **inodo de 128**, sin metadata_csum. Son antiguas: no cubren ext4 moderno.

**DFTT, búsqueda de palabras en ext3** ([página][DFTT]): `http://prdownloads.sourceforge.net/dftt/4-kwsrch-ext3.zip?download`. MD5 de `ext3-img-kw-1.dd` `30e7f792cc853e34e17335b243605d3a` (coincide con el publicado); SHA-256 `2065c9b3fa3f1f59fd5ee2ec0ad83a987d988e9ae898497a0b48e4986010f686`. Incluye `/file3` borrado. Trae licencia GPL.

**bhavyajaink/Linux-File_System** ([repo][BH], repo docente sin revisar, sin licencia declarada): `https://raw.githubusercontent.com/bhavyajaink/Linux-File_System/main/ext3_sample.zip` y `ext4_sample.zip`. SHA-256 (coinciden con los publicados): `ext3_sample.dd` `3dd4907f4278ce21fee1472c14c39ca5bd7e4ab5010e7e3ec65590479144ec19`; `ext4_sample.dd` `a11ba773bc168ac50a3d82debaaf329712c50bf64db80cf1dd2e99cb8f47d987`. Volumen sin partición, 64 MiB, con journal pendiente; el autor planta `secret.txt` borrado (inodo 15, 5000 bytes, SHA-256 publicado `e2f362523caf5a5c5e15f86ca99b2d642b894458669a9e4195063a5ec3d29770` `[sin verificar]`). El nombre sigue en el slack, así que no refleja un borrado hecho por un kernel ≥5.13 `[derivado]`.

No se encontró imagen pública de ext4 con metadata_csum, inline_data, fast_commit, fscrypt ni reformateo: hay que generarlas (§14).

## 16. Incongruencias

**Con 03:**
1. "El nombre suele quedar en el hueco" [sin verificar] → **falso desde Linux 5.13** para borrados hechos por el kernel.
2. Técnicas de 03 omiten fast commits, huérfanos y slack/`revoke`. "Los bloques índice pueden no borrarse": plausible por el mecanismo de *revoke*; sigue pendiente de T4.
3. "Un inodo libre con `dtime != 0` identifica borrados": incompleto; `dtime` puede ser puntero de huérfanos.
4. "`mkfs.ext4` pisa tablas y suele lanzar discard": confirmado el discard; las tablas solo se pisan en parte al formatear (lazy init) y del todo al montar. El journal sí se rellena a ceros.
5. Magias `0xEF53`, `0xF30A` y las copias del superbloque, antes [sin verificar], quedan confirmadas.
6. "ext4 pone tamaño 0 y extensiones a cero" no vale para `inline_data` `[derivado]`.

**Con SPEC:**
7. §2 "SSD que ya ejecutó TRIM: imposible" es demasiado absoluto en ext4: inline data, `data=journal` y nombres/metadatos en journal sobreviven `[derivado]`. Contenido normal: sí imposible.
8. §7 no tiene estado para "contenido recuperado con tamaño deducido" (inline, mapa huérfano): usar Probable con motivo.
9. §8 `finding` necesita `ino`+`generation` (ya hay `object_id`, `generation`) y fecha de la versión/`tid`; `extent` debe admitir origen dentro del journal (con bytes de escape a restaurar → `transform`).
10. §6 lista `fs/ ntfs, exfat, fat`: habrá que añadir `ext`. La versión 0.3 de §12 es coherente con §2.

**Entre la documentación del kernel y el código** (manda el código):
11. Tamaños de etiqueta jbd2 con csum_v2: la doc dice 8/12 (24/28 con UUID); el código suma 2 más.
12. La doc de fast commit no lista el tag INODE (6).
13. La tabla de `dx_node` pone `block` en 0xE y `entries` en 0x12; con `count` (u16) en 0xA lo correcto es 0xC y 0x10 `[derivado]`.
14. `log_cluster_size`: la doc dice "2^(10+n) blocks"; es bytes, como `log_block_size` `[derivado]`.

## 17. Fuentes que fallaron

| Fuente | Fallo |
|---|---|
| [AFEIC, PDF DFRWS](https://dfrws.org/sites/default/files/session-files/2017_EU_paper_afeic_-_advanced_forensic_ext4_inode_carving.pdf) | HTTP 403; usado el informe [ERNW 61][ERNW] de la misma línea (leído en parte) y el resumen del buscador |
| [Fairbanks 2012, diapositivas](https://dfrws.org/sites/default/files/session-files/2012_USA_pres-an_analysis_of_ext4_for_digital_forensics.pdf) | HTTP 403; solo extracto: "nodo índice de extensiones no se pone a cero" `[sin verificar]` |
| docs.kernel.org `ext4/globals.html` | es un índice; se leyeron los `.rst` originales en GitHub |

No se leyeron: e2fsprogs `e2fsck`/`debugfs`, el driver ext3 antiguo, ni código de extundelete/ext4magic.

[K-SB]: https://docs.kernel.org/filesystems/ext4/super.html
[K-GD]: https://docs.kernel.org/filesystems/ext4/group_descr.html
[K-BG]: https://docs.kernel.org/filesystems/ext4/blockgroup.html
[K-BM]: https://docs.kernel.org/filesystems/ext4/bitmaps.html
[K-SP]: https://docs.kernel.org/filesystems/ext4/special_inodes.html
[K-IN]: https://docs.kernel.org/filesystems/ext4/inodes.html
[K-IF]: https://docs.kernel.org/filesystems/ext4/ifork.html
[K-DIR]: https://docs.kernel.org/filesystems/ext4/directory.html
[K-ID]: https://docs.kernel.org/filesystems/ext4/inlinedata.html
[K-XA]: https://docs.kernel.org/filesystems/ext4/attributes.html
[K-J]: https://docs.kernel.org/filesystems/ext4/journal.html
[K-CK]: https://docs.kernel.org/filesystems/ext4/checksums.html
[K-OR]: https://docs.kernel.org/filesystems/ext4/orphan.html
[K-VY]: https://docs.kernel.org/filesystems/ext4/verity.html
[K-FS]: https://docs.kernel.org/filesystems/fscrypt.html
[S-NAMEI]: https://github.com/torvalds/linux/blob/master/fs/ext4/namei.c
[S-INODE]: https://github.com/torvalds/linux/blob/master/fs/ext4/inode.c
[S-IALLOC]: https://github.com/torvalds/linux/blob/master/fs/ext4/ialloc.c
[S-EXT]: https://github.com/torvalds/linux/blob/master/fs/ext4/extents.c
[S-IND]: https://github.com/torvalds/linux/blob/master/fs/ext4/indirect.c
[S-EJ]: https://github.com/torvalds/linux/blob/master/fs/ext4/ext4_jbd2.c
[S-SUPER]: https://github.com/torvalds/linux/blob/master/fs/ext4/super.c
[S-XATTR]: https://github.com/torvalds/linux/blob/master/fs/ext4/xattr.h
[S-FC]: https://github.com/torvalds/linux/blob/master/fs/ext4/fast_commit.h
[S-JBD]: https://github.com/torvalds/linux/blob/master/fs/jbd2/journal.c
[S-REC]: https://github.com/torvalds/linux/blob/master/fs/jbd2/recovery.c
[C-WIPE]: https://github.com/torvalds/linux/commit/6c0912739699d8e4b6a87086401bf3ad3c59502d
[C-CYCLE]: https://github.com/torvalds/linux/commit/53ea167b212f675e40420498e46fa31553b406ac
[M-MK]: https://github.com/tytso/e2fsprogs/blob/master/misc/mke2fs.8.in
[M-CONF]: https://github.com/tytso/e2fsprogs/blob/master/misc/mke2fs.conf.in
[S-MKFS]: https://github.com/tytso/e2fsprogs/blob/master/misc/mke2fs.c
[P1]: https://righteousit.com/wp-content/uploads/2024/04/understanding-ext4-part-1-extents.pdf
[ERNW]: https://static.ernw.de/whitepaper/ERNW_Whitepaper_61_What-is-new-in-ext4-for-incident-analysis-and-digital-forensics_signed.pdf
[XU]: https://dyn.manpages.debian.org/trixie/extundelete/extundelete.1.en.html
[XM]: https://ext4magic.sourceforge.net/ext4magic_en.html
[FSTRIM]: https://man7.org/linux/man-pages/man8/fstrim.8.html
[NIST]: https://cfreds-archive.nist.gov/dfr-test-images.html
[DFTT]: https://dftt.sourceforge.net/test4/index.html
[BH]: https://github.com/bhavyajaink/Linux-File_System
