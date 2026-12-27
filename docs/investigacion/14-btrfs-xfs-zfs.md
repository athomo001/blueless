# 14. Btrfs, XFS y ZFS para recuperación de datos

Fecha de consulta: 2026-12-26. Amplía [03](03-otros-sistemas.md) §5–6 y añade ZFS, que no estaba.

**Citas y marcas.** "[sin verificar]" = memoria, inferencia o no comprobado con una imagen. **[fuente]** = leído en el código fuente; el código de Linux es GPL-2.0 y OpenZFS es CDDL: **solo se toman hechos, no se copia ni traduce código**. Nada de esto se ha probado todavía contra imágenes propias.

## 0. Resumen

| Sistema | Qué sobrevive a un borrado | Datos verificables | Dificultad | Orden propuesto |
|---|---|---|---|---|
| XFS | Extensiones en el inodo libre; nombre en el bloque de directorio; copias en el log | No (CRC solo en metadatos) | Media | 1.º |
| Btrfs | Hojas antiguas enteras (nombre, tamaño, fechas, extensiones) | Sí, por sector | Alta | 2.º |
| ZFS | Árboles de txg anteriores; snapshots | Sí, por bloque | Muy alta | 3.º (decisión aparte) |

---

# XFS

Fuente principal: [XFS Algorithms & Data Structures](https://cdn.kernel.org/pub/linux/utils/fs/xfs/docs/xfs_filesystem_structure.pdf) (rev. 2025). Campos comprobados con [xfs_format.h](https://github.com/torvalds/linux/blob/master/fs/xfs/libxfs/xfs_format.h) [fuente].

## X1. Estructuras (desplazamientos en bytes, **big-endian**; CRC32C en little-endian)

```
Superbloque  (sector 0 de cada AG; el de AG 0 es el primario)
  000 "XFSB" | 004 blocksize:u32 | 008 dblocks:u64 | 020 uuid[16] | 030 logstart:u64 | 038 rootino:u64
  054 agblocks:u32 | 058 agcount:u32 | 060 logblocks:u32 | 064 versionnum:u16 (&0xF = 4 o 5)
  066 sectsize:u16 | 068 inodesize:u16 | 06A inopblock:u16 | 06C fname[12]
  078 blocklog | 079 sectlog | 07A inodelog | 07B inopblog | 07C agblklog  (u8)
  0C0 dirblklog:u8 | 0C8 features2:u32 | 0D0 compat | 0D4 ro_compat | 0D8 incompat (u32) | 0E0 crc
  0F8 meta_uuid[16]
AGI (sector 2 del AG): 00 "XAGI" | 08 seqno | 0C length | 10 count | 14 root | 18 level | 1C freecount  (u32)
Btree de inodos ("IABT"/"IAB3", cabecera corta: 16 bytes v4, 56 v5)
  registro: startino:u32 | freecount:u32 | free:u64
  con sparse inodes: startino:u32 | holemask:u16 | count:u8 | freecount:u8 | free:u64
Inodo (dinode)
  00 "IN" | 02 mode:u16 | 04 version | 05 format (1 local, 2 extents, 3 btree) | 10 nlink:u32
  18 nextents:u64 (solo NREXT64) | 20 atime | 28 mtime | 30 ctime | 38 size:u64 | 40 nblocks:u64
  4C nextents:u32 | 50 anextents:u16 | 52 forkoff (×8) | 53 aformat | 5A flags:u16 | 5C gen:u32
  60 next_unlinked:u32 ; el "literal area" empieza en 64h (v1/v2)
  v3: 64 crc (LE) | 70 lsn | 78 flags2 | 90 crtime | 98 ino:u64 | A0 uuid[16] ; literal area en B0h
Extensión (bmbt, 128 bits): [127] unwritten | [126:73] offset lógico | [72:21] fsblock | [20:0] bloques
Hoja bmbt ("BMAP"/"BMA3", cabecera larga 24 bytes v4, 72 v5): 04 level:u16 | 06 numrecs:u16
  v5: 28 uuid[16] | 38 owner:u64 (= nº de inodo)
Bloque de directorio ("XD2B"/"XD2D" v4, "XDB3"/"XDD3" v5; cabecera 16 / 64 bytes)
  v5: 18 uuid[16] | 28 owner:u64 (inodo del directorio)
  entrada: inumber:u64 | namelen:u8 | nombre | [ftype:u8] | relleno a 8 | tag:u16
  hueco:   freetag=FFFF:u16 | length:u16 | ... | tag:u16
Directorio corto (dentro del inodo): count:u8 | i8count:u8 | parent:u32/u64 |
  { namelen:u8 | offset:u16 | nombre | [ftype] | inumber:u32/u64 }*
Registro de log: cabecera de 512 bytes con magia FEEDBABE; los primeros 4 bytes de cada sector se
  sustituyen por el nº de ciclo (originales en h_cycle_data). Item de inodo: tipo 123Bh, en el
  orden de bytes del equipo que escribió (LE en x86).
```

Direcciones:

```
fsblock -> agno = fsb >> agblklog ; agbno = fsb & ((1<<agblklog)-1)
           byte = (agno*agblocks + agbno) * blocksize
ino     -> agno = ino >> (agblklog+inopblog) ; agbno = (ino >> inopblog) & ((1<<agblklog)-1)
           índice en el bloque = ino & (inopblock-1)
```

## X2. Qué pasa al borrar

- Antes de liberar el inodo, el núcleo trunca el archivo: `xfs_ifree` exige `nextents = 0` y `nblocks = 0` ([xfs_inode.c](https://github.com/torvalds/linux/blob/master/fs/xfs/xfs_inode.c)) [fuente]. Después pone `mode = 0`, `format = extents`, `forkoff = 0` e incrementa `gen` ([xfs_inode_util.c](https://github.com/torvalds/linux/blob/master/fs/xfs/libxfs/xfs_inode_util.c)) [fuente].
- Al volcar el inodo, con 0 extensiones no se escribe nada en el *literal area* ([xfs_inode_fork.c](https://github.com/torvalds/linux/blob/master/fs/xfs/libxfs/xfs_inode_fork.c), `xfs_iflush_fork`) [fuente]. Por eso los registros antiguos **siguen ahí aunque los contadores estén a cero**. Coincide con [Pomeranz](https://righteousit.com/2024/07/09/recovering-deleted-files-in-xfs/) y [xfs_undelete](https://github.com/ianka/xfs_undelete). Un artículo sobre [TSK para ext4/XFS](https://pdfs.semanticscholar.org/5f4f/2a0469f341bb46bddfa11308c69157295835.pdf) afirma que todos los metadatos quedan a cero (visto solo en extracto): contradice lo anterior y se descarta salvo que una imagen diga otra cosa.
- El tamaño del inodo queda a 0.
- **Directorio en bloque:** la entrada pasa a hueco. `freetag`+`length` pisan solo los 4 bytes **altos** del número de inodo; sobreviven los 4 bajos y el nombre. Si el hueco se funde con uno anterior, la cabecera se escribe en el anterior y la entrada queda casi entera (se pisa el `tag` final) ([xfs_dir2_data.c](https://github.com/torvalds/linux/blob/master/fs/xfs/libxfs/xfs_dir2_data.c), `xfs_dir2_data_make_free`) [fuente].
- **Directorio corto:** se compacta con `memmove` ([xfs_dir2_sf.c](https://github.com/torvalds/linux/blob/master/fs/xfs/libxfs/xfs_dir2_sf.c)) [fuente]; solo pueden quedar restos tras la última entrada.
- Si se libera el *chunk* entero de 64 inodos, desaparece del btree y sus buffers se marcan obsoletos: en disco puede quedar un estado **anterior** del inodo, incluso con tamaño [sin verificar, inferencia de `xfs_ifree_cluster`].
- El log puede contener versiones del inodo previas al truncado (con `size`) [sin verificar].
- Con formato btree, las hojas `BMA3` liberadas conservan las extensiones y el `owner` hasta que se reutilicen [sin verificar].

**Formateado.** `mkfs.xfs` descarta el dispositivo por defecto; `-K` lo evita ([mkfs.xfs(8)](https://man7.org/linux/man-pages/man8/mkfs.xfs.8.html)). En SSD, lo normal es que no quede nada. En HDD, los inodos antiguos fuera de las zonas reescritas se distinguen en v5 por `di_uuid` [sin verificar].

## X3. Algoritmo

```
g = leer_sb(sector 0) ; validar X5 ; si falla, probar sectores 0 de otros AG (buscar "XFSB")

barrido:                                   # no depender de los btrees: los chunks liberados no salen
  para cada bloque b del volumen:
    si b empieza por "IN" cada inodesize: inodo(b, i)
    si magia ∈ {XD2B,XD2D,XDB3,XDD3}: directorio(b)
    si magia ∈ {BMAP,BMA3} y level == 0: extensiones[owner] += registros

inodo(x):
  v3: exigir crc, uuid ∈ {sb_uuid, meta_uuid}, di_ino == posición calculada (si no: resto de otro FS)
  si mode != 0: archivo vivo (o estado anterior) -> extensiones según nextents
  si mode == 0:
      área = x[B0h | 64h .. inodesize]
      recs = []
      para cada trozo de 16 bytes:
          r = decodificar ; parar si r es todo ceros, len == 0, fuera del volumen,
                                 o r.off < fin del anterior   # fork de atributos o resto viejo
          recs += r
      hallazgo(ino, extensiones=recs, fechas, tamaño=desconocido)

directorio(b):
  recorrer entradas y, dentro de cada hueco, re-analizar en pasos de 8 buscando
  {inumber, namelen>0, nombre sin NUL ni '/', ftype<=7, tag == desplazamiento propio (si no se pisó)}
  nombre(ino_bajo32, padre=owner)          # casar con inodos libres; ambigüedad => varios candidatos

log (segunda fase): recorrer FEEDBABE, restaurar ciclos, extraer items 123Bh -> versiones de inodo
tamaño: log > validador de formato > (último off+len)*blocksize
```

## X4. Lo que no cubrir al principio

*Realtime*, log externo, `rmapbt` como fuente (mapa bloque→dueño, útil para marcar sobrescritos), *reflink* (bloques compartidos: no es conflicto), *metadir*, *zoned*.

## X5. Límites hostiles (*límites propios*)

| Dato | Regla |
|---|---|
| blocksize / sectsize / inodesize | potencia de 2 en 512..65536 / 512..32768 / 256..2048; `inopblock == blocksize/inodesize` |
| `*log` | coherentes con su tamaño; `agblklog <= 31`; desplazamientos con `checked_shl` |
| agblocks, agcount | > 0; `agcount*agblocks*blocksize` sin desbordar y acotado por el origen |
| extensión | `len > 0`, `agbno+len <= agblocks`, `agno < agcount` |
| btrees | nivel <= 16, `numrecs` cabe en el bloque, conjunto de visitados |
| entrada de directorio | avance >= 8, `namelen` 1..255, dentro del bloque |
| log | `h_len` <= 256 KiB; no preasignar según campos del disco |

---

# Btrfs

Fuentes: [On-disk format](https://btrfs.readthedocs.io/en/latest/dev/On-disk-format.html) (se declara incompleto) y [btrfs_tree.h](https://github.com/torvalds/linux/blob/master/include/uapi/linux/btrfs_tree.h) [fuente].

## B1. Estructuras (**little-endian**; desplazamientos en hex)

```
Superbloque (4096 bytes; en 10000h, 4000000h (64 MiB) y 4000000000h (256 GiB))
  000 csum[32] | 020 fsid[16] | 030 bytenr | 040 "_BHRfS_M" | 048 generation
  050 root | 058 chunk_root | 060 log_root   (direcciones LÓGICAS, u64)
  090 sectorsize:u32 | 094 nodesize:u32 | 0A0 sys_chunk_array_size:u32 | 0BC incompat:u64 | 0C4 csum_type:u16
  0C6 root_level | 0C7 chunk_root_level | 0C9 dev_item (62h; devid al inicio) | 12B label[256]
  23B metadata_uuid[16] | 32B sys_chunk_array[800h] | B2B backup_roots[4] de A8h cada uno
root_backup: 00 tree_root,gen | 10 chunk_root,gen | 20 extent,gen | 30 fs_root,gen | 40 dev,gen
             50 csum,gen | 60 total,used,num_devices | 98 niveles[6]
Cabecera de nodo (65h): 00 csum[32] | 20 fsid | 30 bytenr | 50 generation | 58 owner | 60 nritems:u32 | 64 level
Clave (11h): objectid:u64 | type:u8 | offset:u64
Item de hoja (19h): clave | data_off:u32 (desde el fin de la cabecera) | size:u32
Puntero interno (21h): clave | blockptr:u64 | generation:u64
INODE_ITEM  (1,  A0h): 00 generation | 08 transid | 10 size | 18 nbytes | 28 nlink:u32 | 34 mode:u32
                       40 flags:u64 | 70 atime | 7C ctime | 88 mtime | 94 otime (cada uno sec:u64,nsec:u32)
INODE_REF   (12; clave=(ino,12,padre)): index:u64 | name_len:u16 | nombre   (varios seguidos)
INODE_EXTREF(13): parent:u64 | index:u64 | name_len:u16 | nombre
DIR_ITEM(84)/DIR_INDEX(96): location:clave | transid:u64 | data_len:u16 | name_len:u16 | type:u8 | nombre
EXTENT_DATA (108; clave=(ino,108,off_archivo)):
  00 generation | 08 ram_bytes | 10 compression | 11 encryption | 14 type (0 inline, 1 regular, 2 prealloc)
  inline: datos desde 15h
  si no: 15 disk_bytenr (0 = hueco) | 1D disk_num_bytes | 25 offset | 2D num_bytes
EXTENT_CSUM (128; objectid = -10, offset = dirección lógica): vector de sumas, una por sector
ROOT_ITEM   (132): inode_item[A0h] | A0 generation | A8 root_dirid | B0 bytenr (raíz) | EE level
CHUNK_ITEM  (228; clave.offset = inicio lógico): 00 length | 10 stripe_len | 18 type | 2C num_stripes:u16
              2E sub_stripes:u16 | 30 stripes[n] = {devid:u64, offset:u64, uuid[16]}
Árboles: 1 raíces, 2 extensiones, 3 chunks, 5 FS, 7 sumas; subvolúmenes >= 256
csum_type: 0 CRC32C, 1 xxhash, 2 SHA-256, 3 BLAKE2
compression: 0 ninguna, 1 zlib, 2 LZO, 3 zstd [sin verificar]
perfil (chunk.type): RAID0 1<<3, RAID1 1<<4, DUP 1<<5, RAID10 1<<6, RAID5 1<<7, RAID6 1<<8,
                     RAID1C3 1<<9, RAID1C4 1<<10
```

## B2. Copy-on-write: qué sobrevive

- Un cambio nunca reescribe el nodo: escribe otro y sube hasta la raíz. Al borrar, las hojas anteriores conservan `INODE_ITEM`, nombre y extensiones completos hasta que se reutilice su sitio.
- El commit periódico es cada 30 s por defecto y `discard=async` es el valor por defecto desde Linux 6.2 en dispositivos que lo admiten ([opciones de montaje](https://btrfs.readthedocs.io/en/latest/ch-mount-options.html)). En SSD, lo liberado puede recortarse pronto.
- Los 4 *backup roots* cubren solo las últimas transacciones (en un sistema activo, del orden de minutos [sin verificar, inferencia]) y nada garantiza que sus bloques sigan intactos. **El barrido de hojas es la fuente principal; los backup roots, la barata.**
- Un snapshot retiene todo lo que referencia: recuperación exacta.
- El *log tree* (`log_root`) guarda cambios sincronizados aún no consolidados [sin verificar su valor para borrados].
- Un `balance` mueve chunks: las direcciones lógicas de hojas viejas pueden requerir un árbol de chunks antiguo (también se barre) [sin verificar].
- **Formateado.** `mkfs.btrfs` hace TRIM de todo el dispositivo salvo `-K` ([mkfs.btrfs](https://btrfs.readthedocs.io/en/latest/mkfs.btrfs.html)). Sin TRIM, los nodos anteriores se separan por `fsid`.

Herramientas existentes como referencia externa: [`btrfs restore`](https://btrfs.readthedocs.io/en/latest/btrfs-restore.html) (`-t` raíz alternativa, `-u` espejo, `-D` simulación; no modifica el origen), [btrfscue](https://github.com/cblichmann/btrfscue), crate [`btrfs-forensic`](https://github.com/SecurityRonin/btrfs-forensic) 0.2.0 (Apache-2.0; calidad no evaluada).

Literatura: [Forensic analysis of B-tree file system (Btrfs)](https://www.sciencedirect.com/science/article/abs/pii/S1742287618302135) (solo resumen: los nodos internos y la antigüedad del volumen mejoran lo recuperable); [Hilgert et al., Btrfs multidispositivo](https://dfrws.org/wp-content/uploads/2019/06/paper_forensic_analysis_of_multiple_device_btrfs_configurations_using_the_sleuth_kit.pdf) (HTTP 403, solo extracto).

## B3. Algoritmo

```
sb = el superbloque válido (magia, csum, bytenr == posición) de mayor generation
mapa = chunks de sys_chunk_array ; completar leyendo chunk_root
físico(lógico, n): chunk que contiene lógico; rel = lógico - inicio
   single/DUP/RAID1*: cualquier stripe: offset + rel (si la suma falla, probar otra copia)
   RAID0:  nr = rel / stripe_len ; s = nr % num ; phys = offset[s] + (nr/num)*stripe_len + rel%stripe_len
   RAID10: f = num/sub ; grupo = nr % f ; cualquiera de sub ; fila = nr / f
   RAID5/6: fase posterior
   partir las lecturas que crucen stripe_len ; devid ausente => tramo ilegible

vivo:    recorrer root tree -> cada ROOT_ITEM de subvolumen/snapshot -> su árbol
antiguo: lo mismo desde cada backup root
barrido: cada posición alineada a sectorsize del dispositivo (incluye chunks ya liberados):
   exigir fsid == metadata_uuid efectivo, csum de [20h..nodesize], level == 0, nritems cabe
   agrupar por (owner, generation)
   INODE_ITEM / INODE_REF / EXTENT_DATA -> versiones[(owner, ino, generation)]

reconstruir(ino):
   candidatas = versiones ausentes del árbol vivo, de mayor a menor generation
   para cada una: unir EXTENT_DATA de hojas con generation compatible, sin solapar;
       huecos sin explicar => Parcial (salvo incompat NO_HOLES, donde el hueco es legítimo)
   ruta: subir INODE_REF hasta 256; visitados; si falta, $Huérfanos/<subvol>/<ino>
   datos: inline -> copiar ; regular -> si comprimido, descomprimir la extensión entera
          y tomar [offset, offset+num_bytes) ; prealloc -> ceros
   comprobar EXTENT_CSUM (actual o antiguo): coincide => contenido verificado
```

## B4. Límites hostiles (*límites propios* salvo indicación)

| Dato | Regla |
|---|---|
| sectorsize / nodesize | potencia de 2; 4096..65536; `nodesize >= sectorsize` |
| sys_chunk_array_size | <= 2048; cada entrada avanza |
| chunk | `length > 0`, `stripe_len` potencia de 2, `1 <= num_stripes <= 1024`, cabe en el item, sin solapes, `num/sub > 0` |
| árbol | `level < 8` (del formato), hijo con nivel exactamente uno menor, visitados |
| item | `data_off + size <= nodesize - 65h`; `nritems*19h` cabe |
| nombres | `name_len <= 255` y dentro del item |
| compresión | entrada y salida <= 128 KiB por extensión (límite del formato, [compression.h](https://github.com/torvalds/linux/blob/master/fs/btrfs/compression.h)) |
| extensión sin comprimir | <= 128 MiB; no preasignar según `size` |

---

# ZFS

Fuentes: [ZFS On-Disk Specification, borrador de Sun 2006](https://people.cs.umass.edu/~liberato/courses/2020-spring-compsci590k/files/ondiskformat0822.pdf) (**anticuado**) y cabeceras de [OpenZFS](https://github.com/openzfs/zfs/tree/master/include/sys): `spa.h`, `vdev_impl.h`, `uberblock_impl.h`, `dnode.h`, `sa_impl.h` [fuente].

## Z1. Estructuras (decimal; **orden de bytes del equipo que escribió**: se detecta por la magia)

```
Etiqueta de vdev (256 KiB × 4: L0 @0, L1 @256K, L2 @N-512K, L3 @N-256K)
  0 pad 8K | 8K boot env 8K | 16K nvlist XDR 112K | 128K anillo de uberblocks 128K
  nvlist: pool_guid, guid, top_guid, txg, state, vdev_tree{type, ashift, asize, children}
  Tras L0+L1 hay 3,5 MiB reservados: los datos empiezan en 4 MiB
Ranura de uberblock = 1 << clamp(ashift,10,13) bytes  -> 128 ranuras (ashift<=10), 32 (12), 16 (13)
  0 magic 00bab10c | 8 version | 16 txg | 24 guid_sum | 32 timestamp | 40 rootbp (128 bytes)
  al final de la ranura: {magia 0x210da7ab10c7a11, checksum[32]}
blkptr (128 bytes, palabras u64):
  0..47  3 DVA: w0 asize[0:23] (sectores 512), vdev[32:55]; w1 offset[0:62] (sectores), gang[63]
  48 prop: lsize[0:15] psize[16:31] (valor = sectores-1) | comp[32:38] | embebido[39] | cksum[40:47]
           tipo[48:55] | nivel[56:60] | cifrado[61] | dedup[62] | byteorder[63] (1 = LE)
  72 phys_birth | 80 birth_txg | 88 fill | 96 checksum[32]
  disco o mirror: byte = DVA.offset*512 + 4 MiB
  embebido: los datos van dentro del propio puntero; gang: bloque de punteros
compresión: 2 off, 3 lzjb, 5..13 gzip-1..9, 14 zle, 15 lz4, 16 zstd (0 inherit, 1 on, 4 empty)
checksum:   2 off, 6 fletcher2, 7 fletcher4, 8 sha256, 11 sha512, 12 skein, 13 edonr, 14 blake3
dnode (512 bytes × slots):
  0 type | 1 indblkshift | 2 nlevels | 3 nblkptr | 4 bonustype | 7 flags | 8 datablkszsec:u16
  10 bonuslen:u16 | 12 extra_slots | 16 maxblkid | 24 used | 64 blkptr[nblkptr] | bonus | spill (final)
objset: dnode meta (512) + cabecera ZIL + os_type (1 MOS, 2 ZPL, 3 ZVOL)
ZAP: microzap (tipo (1<<63)+3; entradas de 64 bytes: valor:u64, cd:u32, pad:u16, nombre[50]);
     fatzap (cabecera (1<<63)+1, hojas (1<<63)+0, trozos encadenados; enteros en big-endian)
Cadena: uberblock -> MOS -> objeto 1 (directorio) -> root DSL dir -> dataset (ds_bp) -> objset ZPL
        -> objeto 1 (master node: ROOT) -> directorios ZAP -> dnode de archivo
Atributos ZPL actuales: "System Attributes" en el bonus. Cabecera {magic 0x2F505A:u32, layout_info:u16
  (10 bits layout, 6 bits tamaño/8), longitudes[]:u16}; el orden de campos (mode, size, parent,
  mtime...) lo define una tabla de layouts en ZAP del propio dataset.
```

El documento de 2006 describe `znode_phys_t` en el bonus, checksums y compresiones hasta SHA-256/lzjb, dnodes fijos y ranuras de 1 KiB: en pools actuales hay que seguir las cabeceras de OpenZFS.

## Z2. Copy-on-write: qué sobrevive

- Al borrar, el dnode se pone **a cero** en la nueva txg ([dnode_sync.c](https://github.com/openzfs/zfs/blob/master/module/zfs/dnode_sync.c), `dnode_sync_free`) [fuente] y desaparece la entrada ZAP. La versión anterior del bloque de dnodes sigue en otro sitio.
- Los bloques liberados se retienen `TXG_DEFER_SIZE = 2` txg antes de reutilizarse [fuente; valor leído en una cabecera de OpenZFS]. Más atrás, cualquier uberblock antiguo es "lo que quede".
- Snapshots: recuperación exacta mientras existan.
- `zpool import -T <txg>` retrocede, pero es destructivo si se importa en escritura y el propio manual lo llama último recurso ([zpool-import(8)](https://openzfs.github.io/openzfs-docs/man/master/8/zpool-import.8.html)). Blueless lee en solo lectura, sin importar.
- **Pool recreado.** La inicialización de etiquetas escribe el anillo de uberblocks entero con ceros salvo la plantilla ([vdev_label.c](https://github.com/openzfs/zfs/blob/master/module/zfs/vdev_label.c), `vdev_label_init`) [fuente]: tras `zpool create` **no quedan uberblocks antiguos**; solo queda barrer en busca de objsets y bloques de dnodes.
- `zpool destroy` es otra cosa: el pool queda marcado y `zpool import -D` lo lista (mismo manual).
- TRIM: propiedad `autotrim` ([zpoolprops(7)](https://openzfs.github.io/openzfs-docs/man/master/7/zpoolprops.7.html)); apagada por defecto [sin verificar].
- El ZIL contiene registros de operaciones síncronas recientes (incluidos borrados con nombre y escrituras) [sin verificar su utilidad].
- Carving: con compresión (LZ4 es habitual) rinde poco ([curso PSU](https://web.cecs.pdx.edu/~dmcgrath/courses/Su26/forensics/zfs.html)).

Literatura: [Hilgert, Lambertz y Plohmann, DFRWS 2017](https://dfrws.org/?p=696), almacenamiento agrupado con ZFS en The Sleuth Kit (solo resumen). Referencia externa: crates [`zfs-forensic`](https://docs.rs/zfs-forensic) 0.1.4 (Apache-2.0, recupera desde snapshots) y [`lamzfs`](https://docs.rs/crate/lamzfs/latest) 0.2.0 (MIT); no evaluadas.

## Z3. Algoritmo

```
por cada origen: leer las 4 etiquetas; validar nvlist; agrupar por pool_guid; montar vdev_tree
uberblocks = todas las ranuras válidas (magia, checksum) de todas las etiquetas, orden (txg, timestamp) desc
leer(bp): para cada DVA: físico según vdev (disco/mirror al principio; raidz/dRAID: fase posterior)
          leer psize; verificar checksum; descomprimir a lsize; si falla, siguiente DVA
para ub en uberblocks:                      # el primero es "vivo"; el resto, historia
    MOS = leer(ub.rootbp) -> datasets y snapshots -> objsets
    recorrer desde ROOT ; registrar (dataset, objeto, gen) con sus blkptr
    podar subárboles cuyo blkptr (DVA+birth+checksum) ya se visitó
    fallo de lectura => marcar y seguir (no abortar la txg)
borrados = presentes en snapshot o txg antigua y ausentes en la viva
barrido (pool recreado o sin MOS): cada 2^ashift, buscar bloques lz4/sin comprimir que
    descompriman a una matriz de dnodes plausible [sin verificar; coste alto]
```

## Z4. Límites hostiles (*límites propios*)

| Dato | Regla |
|---|---|
| nvlist XDR | dentro de 112 KiB; profundidad <= 8; hijos <= 1024; cada par avanza |
| ashift | 9..16 |
| lsize / psize | <= 16 MiB; `psize <= lsize`; descompresión con salida exactamente acotada |
| DVA | dentro del vdev, con sumas comprobadas; vdev < nº de hijos |
| indirección | nivel <= 8, hijo = nivel-1, presupuesto total de bloques por recorrido (gang incluido) |
| dnode | `nblkptr` 1..3; `64 + 128*nblkptr + bonuslen <= 512*(1+extra_slots)` |
| ZAP / SA | índices de trozo en rango, visitados, longitudes dentro del bloque |

Cifrado nativo: sin clave solo se listan datasets; estado Cifrado.

---

# Casos de prueba

Cada uno: imagen generada en una VM Linux, manifiesto SHA-256 previo, anotar versión de núcleo, mkfs y opciones de montaje; volcado tras `umount`/`export`. Repetir con `discard` activado.

| Id | Procedimiento | Comprueba |
|---|---|---|
| XFS-1 | v5 4K/512: borrar 1, 100 y 1000 archivos; 30 % de actividad después en una variante | extensiones tras `mode=0` |
| XFS-2 | directorios corto, de bloque y de varios bloques; borrar entradas contiguas y sueltas | nombres e `inumber` bajo |
| XFS-3 | archivo con > 21 extensiones | hojas BMA3 huérfanas |
| XFS-4 | borrar un árbol entero (chunks liberados) | barrido frente a btree |
| XFS-5 | mkfs sobre mkfs, con y sin `-K` | separación por uuid |
| XFS-6 | inodos > 32 bits (volumen grande disperso) | ambigüedad de nombres |
| BTR-1 | borrar y desmontar al instante; variante con 5 min de escrituras | backup roots frente a barrido |
| BTR-2 | zlib, lzo, zstd, inline, huecos, `nodatacow` | lectura y sumas |
| BTR-3 | snapshot, borrar, borrar snapshot | retención |
| BTR-4 | DUP, RAID0, RAID1, RAID10; quitar un disco | mapa de chunks |
| BTR-5 | `balance` tras borrar | direcciones antiguas |
| BTR-6 | mkfs sobre mkfs con y sin `-K` | fsid |
| ZFS-1 | ashift 9 y 12; borrar; sincronizar 0, 3 y 200 txg | cuántos uberblocks sirven |
| ZFS-2 | lz4/zstd/off; archivo embebido y grande (indirectos) | lectura |
| ZFS-3 | snapshot + borrado; dataset y pool destruidos | DSL |
| ZFS-4 | `zpool create` sobre pool anterior | que el anillo quede vacío |
| HOSTIL | *fuzzing* de cada parser; ciclos en árboles; tamaños enormes; bombas de descompresión | CA-05 |

## Imágenes públicas

| Imagen | Contenido | Licencia / aviso |
|---|---|---|
| [dfvfs `test_data/xfs.raw`](https://github.com/log2timeline/dfvfs/tree/main/test_data) | XFS pequeño (existe, comprobado por HTTP); sin borrados documentados | repositorio Apache-2.0 [sin verificar] |
| [forensics-samples](https://github.com/eribertomota/forensics-samples) | Btrfs de 150 MB con directorios `*2` borrados | imágenes MIT; contenido CC-BY-SA-4.0 / LGPL |
| [iblue.team](https://www.iblue.team/general-notes-1/disk-images-for-various-filesystems-and-configurations/ufs-ffs-btrfs-xfs) | Btrfs y XFS de 2 GB, ZFS de 1 y 2 discos; sin borrados declarados | sin licencia visible: no redistribuir |
| [openzfs/zfs-images](https://github.com/openzfs/zfs-images) | pools de referencia por versión | sin licencia declarada: solo uso local |
| [Dataset Btrfs forense](https://pmc.ncbi.nlm.nih.gov/articles/PMC5998747/) | imágenes de un estudio | página no legible (antirrobot); [sin verificar] |

No se halló una imagen pública con borrados y manifiesto para XFS ni ZFS: hay que generarlas.

---

# Incongruencias

## Con [03](03-otros-sistemas.md)

| 03 dice | Lo hallado |
|---|---|
| §6: al liberar la entrada se pisan los primeros 4 bytes; asociar nombres "solo parcialmente" | Se pisa la mitad **alta** del inodo; la baja y el nombre quedan, y a veces todo. En bloques de directorio la asociación es viable; falla en directorios cortos y es ambigua con inodos > 32 bits |
| §6 y tabla: en XFS "se pierde nombre y tamaño" | El nombre suele estar; el tamaño puede estar en el log [sin verificar] |
| §6: no se recuperan archivos de más de 21 extensiones | Límite de `xfs_undelete`; las hojas BMA3 con `owner` podrían superarlo [sin verificar] |
| §6: big-endian [sin verificar] | Confirmado, con excepciones: CRC en LE y log en el orden del equipo |
| §6: "XFS no borra las extensiones" | Correcto en bytes, pero `nextents`, `nblocks` y `size` quedan a 0: no se puede usar el contador |
| §6: `mkfs.xfs` deja inodos antiguos | Falta: descarta el dispositivo por defecto (igual `mkfs.btrfs`) |
| §5: `discard=async` desde 6.2 (Bugzilla) | Confirmado por la documentación oficial |
| §5: reapuntar con *backup roots* como primera técnica | Solo 4 generaciones; priorizar barrido de hojas. Falta: el árbol de chunks también puede ser antiguo |
| Orden: Btrfs antes que XFS | Propuesta: XFS primero (un solo dispositivo, sin compresión ni mapa de chunks) |
| Implicación 1: md/LVM como capa bajo el FS basta | Btrfs y ZFS gestionan varios discos **dentro** del FS |
| ZFS ausente | Añadido aquí |

## Con [SPEC.md](../../SPEC.md)

1. **ZFS no aparece** en §2 ni en §12. Decidir: añadirlo (1.x) o declararlo fuera. Mientras, detectarlo por las etiquetas y avisar.
2. **§6 `BlockSource` apilable** no cubre Btrfs/ZFS: sus parsers necesitan **N fuentes identificadas por `devid`/`guid`** y su propio mapeo (chunks, DVA, raidz).
3. **§8 `extent(offset, length, sparse, transform)`** no expresa extensiones comprimidas: faltan posición en el archivo, longitud física, longitud lógica y desplazamiento dentro del bloque descomprimido. No urge hasta 0.4, pero NTFS comprimido ya roza el mismo problema.
4. **§7 estados:** Btrfs y ZFS traen sumas por bloque. Definir si "suma del sistema de archivos correcta" basta para **Verificado** sin validador de formato (propuesta: sí, mostrando el motivo; con `nodatacow` no hay sumas). En XFS no hay sumas de datos.
5. **§7 "Cifrado"** solo menciona EFS "o similar": incluye ZFS nativo.
6. **§2:** falta avisar de que reformatear con `mkfs.xfs`/`mkfs.btrfs` en SSD equivale a TRIM completo, y que recrear un pool ZFS borra el historial de uberblocks.
7. **§8 `finding.name?/size?`** ya admite lo que XFS necesita; añadir posibilidad de **varios nombres candidatos** por hallazgo.

## Fuentes que fallaron

| Fuente | Fallo |
|---|---|
| Artículos DFRWS de Hilgert et al. (PDF y presentación) | HTTP 403 |
| PMC5998747 | verificación antirrobot |
| Copia del borrador ZFS en people.freebsd.org | no descargó un PDF; se usó la de UMass |
| Recuperación de borrados en XFS o ZFS revisada por pares y con método reproducible | no se encontró |
