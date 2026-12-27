# 13. APFS y HFS+ (incluye FileVault, Core Storage, Fusion y T2/Apple silicon)

Fecha de consulta: 2026-12-26. Profundiza §2 y §3 de [03](03-otros-sistemas.md). Alcance en SPEC: 1.x.

**Cómo leer.** Las siglas [AR], [TN], etc. están en [Referencias](#referencias). `[probado]` = comprobado aquí con un lector desechable sobre las imágenes de dfvfs (§8). `[sin verificar]` = memoria o inferencia. Lo marcado *(límite propio)* es decisión de diseño. No se copió código GPL.

## 1. Resumen: qué se puede prometer

| Situación | Resultado |
|---|---|
| APFS sin cifrar, disco externo o HDD, poco uso tras borrar | Bueno: checkpoints, snapshots y nodos antiguos |
| APFS cifrado por software (externo, contraseña conocida) | Igual que sin cifrar, tras descifrar `[probado]` |
| SSD interno de Mac con T2 o Apple silicon, fuera de su Mac | **Imposible** (cifrado ligado al hardware, aun sin FileVault) [PS] |
| SSD con TRIM ya ejecutado | Imposible leyendo el disco |
| Volumen borrado con "Borrar contenido y ajustes" (T2/AS) | **Imposible**: se destruye la clave [PS] |
| HFS+ sin cifrar | Limitado: journal, huecos de nodos y carving |
| HFS+ cifrado (FileVault 2) | Requiere descifrar antes la capa Core Storage [FVDE] |
| Fusion Drive | Requiere los dos dispositivos |

## 2. APFS: estructuras

Little-endian. `paddr` = número de bloque desde el inicio del **contenedor**. Tamaño de bloque 4096..65536 [AR]. Partición GPT `7C3457EF-0000-11AA-AA11-00306543ECAC` [AR].

```
Contenedor (nx_superblock)
 ├─ área de descriptores de checkpoint (anillo): checkpoint_map + copias de nx_superblock
 ├─ área de datos de checkpoint (anillo): spaceman, reaper, ...
 ├─ omap del contenedor ──> superbloques de volumen (APSB)
 └─ APSB ─> omap del volumen ─> árbol del sistema de archivos (registros j_*)
         ├─> árbol de referencias de extensiones
         └─> árbol de metadatos de snapshots
```

### 2.1 Cabecera de objeto y suma (32 bytes)

`00 cksum:u64 | 08 oid:u64 | 10 xid:u64 | 18 type:u32 | 1C subtype:u32` [AR]

- `type & 0xFFFF`: 1 NXSB, 2 raíz B, 3 nodo B, 5 spaceman, 0xB omap, 0xC checkpoint map, 0xD APSB, 0x11 reaper; `'keys'`/`'recs'` para keybags [AR].
- `type & 0xC0000000`: 0 virtual, `0x40000000` físico, `0x80000000` efímero; `0x10000000` cifrado [AR].
- `subtype`: 9 cola libre, 0xB omap, 0xE árbol de archivos, 0xF referencias de extensiones, 0x10 metadatos de snapshot [AR].

**Fletcher-64** (Apple solo lo nombra; receta de [LFA] completada y `[probado]` sobre todos los objetos): palabras de 32 bits LE desde el byte 8 hasta el final del objeto; `lo = (lo + w) mod 0xFFFFFFFF`, `hi = (hi + lo) mod 0xFFFFFFFF`; `c1 = 0xFFFFFFFF - (lo+hi) mod 0xFFFFFFFF`; `c2 = 0xFFFFFFFF - (lo+c1) mod 0xFFFFFFFF`; suma = `c2<<32 | c1`. Un bloque de ceros en los 8 primeros bytes se descarta.

### 2.2 nx_superblock (hex, desde el inicio del objeto) [AR]

```
20 magic "NXSB" | 24 block_size:u32 | 28 block_count | 30 features | 38 ro_compat | 40 incompat
48 uuid[16] | 58 next_oid | 60 next_xid
68 xp_desc_blocks:u32 | 6C xp_data_blocks:u32 | 70 xp_desc_base | 78 xp_data_base
80 desc_next | 84 data_next | 88 desc_index | 8C desc_len | 90 data_index | 94 data_len   (u32)
98 spaceman_oid | A0 omap_oid (físico) | A8 reaper_oid | B4 max_file_systems:u32
B8 fs_oid[100] | 3D8 counters[32] | 4D8 blocked_out(prange) | 4E8 evict_tree_oid | 4F0 flags | 4F8 efi_jumpstart
500 fusion_uuid[16] | 510 keylocker(prange) | 540 test_oid | 548 fusion_mt_oid
550 fusion_wbc_oid | 558 fusion_wbc(prange) | 568 newest_mounted | 570 mkb_locker(prange)
```
`prange` = `paddr:u64, blocks:u64`. `incompat`: 0x2 versión 2, 0x100 Fusion.
El bit alto de `xp_*_blocks` indica área **no contigua** (la base es entonces un árbol B de `prange`) [AR].

`checkpoint_map` (tipo 0xC): `20 flags:u32 (1 = último) | 24 count:u32 | 28 entradas de 40 bytes {type, subtype, size, pad (u32); fs_oid, oid, paddr (u64)}` [AR].

### 2.3 omap

`omap_phys`: `20 flags | 24 snap_count | 28 tree_type | 2C snap_tree_type | 30 tree_oid | 38 snap_tree_oid | 40 most_recent_snap` [AR].
Árbol: clave `{oid:u64, xid:u64}`, valor `{flags:u32, size:u32, paddr:u64}`. Búsqueda: mayor `xid <= X` para ese `oid` [AR]. Flags del valor: 1 borrado, 4 cifrado, 8 sin cabecera.

### 2.4 apfs_superblock (hex) [AR]

```
20 magic "APSB" | 24 fs_index | 28 features | 30 ro_compat | 38 incompat | 40 unmount_time
60 meta_crypto[20] | 74 root_tree_type | 80 omap_oid (físico) | 88 root_tree_oid (virtual)
90 extentref_tree_oid | 98 snap_meta_tree_oid | A0 revert_to_xid | B0 next_obj_id
B8 num_files | C0 num_dirs | C8 num_symlinks | D8 num_snapshots | F0 vol_uuid[16]
100 last_mod | 108 fs_flags | 2C0 volname[256] | 3C4 role:u16 | 3D0 er_state_oid
3F0 volume_group_id[16] | 400 integrity_meta_oid | 408 fext_tree_oid
```
`fs_flags`: 0x1 sin cifrar, 0x8 una sola clave (VEK; el caso de macOS) `[probado]`. `incompat`: 0x1 no distingue mayúsculas, 0x8 no distingue normalización, 0x20 volumen sellado.

### 2.5 Nodo de árbol B [AR]

```
20 flags:u16 (1 raíz, 2 hoja, 4 clave/valor fijos) | 22 level:u16 | 24 nkeys:u32
28 toc(off,len) | 2C free(off,len) | 30 key_free_list | 34 val_free_list | 38 datos
```
- TOC en `38 + toc.off`. Entrada fija: `k:u16, v:u16`; variable: `k_off, k_len, v_off, v_len` (u16).
- Claves desde `38 + toc.off + toc.len`, hacia delante. Valores **hacia atrás** desde el final del nodo (menos 40 bytes de `btree_info` si es raíz).
- En ramas el valor es el `oid` del hijo (virtual en el árbol de archivos; físico en omap). En volúmenes sellados lleva además el hash.

### 2.6 Registros del árbol de archivos [AR]

Toda clave empieza por `u64`: `obj_id = v & 0x0FFF_FFFF_FFFF_FFFF`, `tipo = v >> 60`: 1 snapshot, 2 extensión física, 3 inodo, 4 xattr, 5 enlace hermano, 6 dstream, 7 estado cifrado, 8 extensión de archivo, 9 entrada de directorio, 11 nombre de snapshot.

```
drec (9)    clave +8 len_hash:u32 (len = v & 0x3FF, incluye NUL) +12 nombre UTF-8
            (volúmenes que distinguen mayúsculas y normalización: len:u16 y nombre en +10)
            valor 00 file_id | 08 date_added | 10 flags:u16 (tipo = &0x0F; 4 dir, 8 archivo) | 12 xfields
inodo (3)   00 parent_id | 08 private_id | 10 create | 18 mod | 20 change | 28 access | 30 internal_flags
            38 nchildren/nlink:i32 | 44 bsd_flags | 48 uid | 4C gid | 50 mode:u16 | 54 uncompressed_size | 5C xfields
extensión(8) clave +8 logical:u64 ; valor 00 len_flags:u64 (len = &0x00FF_FFFF_FFFF_FFFF, bytes)
            08 phys_block | 10 crypto_id
xattr (4)   clave +8 name_len:u16, +10 nombre ; valor 00 flags:u16 (1 stream, 2 embebido) | 02 len:u16 | 04 datos
xfields     num:u16, used:u16, num × {type:u8, flags:u8, size:u16}, datos alineados a 8
            tipo 4 nombre, 8 dstream {size, alloced, crypto_id, escritos, leídos}, 13 bytes dispersos
```
- El tamaño del archivo está en el dstream del inodo. Las extensiones se buscan por `private_id`, no por el número de inodo [AR].
- Raíz = inodo 2; padre de la raíz = 1; privado = 3; primer inodo de usuario = 16. En grupos de volúmenes el volumen de sistema usa ids desde `0x0800_0000_0000_0000` [AR].
- Fechas: nanosegundos desde 1970 UTC. Apple dice sin signo; [LFA] las trata con signo.
- `len_flags` trae el flag `0x01` en volúmenes cifrados `[probado]`: hay que enmascarar, aunque [AR] dice que no hay flags.
- `phys_block == 0` = hueco [sin verificar].

### 2.7 Snapshots, clones, compresión, sellado

- Snapshot: registro en el árbol de metadatos, clave = xid; valor `00 extentref_tree | 08 sblock (APSB físico) | 10 create | 18 change | 30 name_len:u16 | 32 nombre` [AR][LFA]. Leer un snapshot = usar su APSB y resolver el omap con ese xid. Time Machine crea uno por hora, lo conserva 24 h y lo borra antes si falta espacio; también antes de actualizar macOS [TMS].
- Clones: varios inodos comparten bloques (refcnt en el árbol de extensiones) [AR]. **Compartir bloques no es conflicto.**
- Enlaces duros: registros 5 y 12; un inodo, varios nombres [AR].
- Compresión (también HFS+): xattr `com.apple.decmpfs`, cabecera `"fpmc" | método:u32 | tamaño:u64` (LE). Datos en el xattr: 3 zlib, 7 LZVN, 9 sin comprimir, 11 LZFSE, 13 LZBITMAP; en el *resource fork* por bloques de 64 KiB: 4, 8, 10, 12, 14 (mismo orden) [LFA][LFH]. El flujo de datos normal está vacío.
- Volumen de sistema sellado: árbol con hashes, sin cabeceras en nodos y extensiones en un árbol aparte (`fext_tree`) [AR]. Es el sistema operativo: baja prioridad.

### 2.8 Espacio libre

`spaceman` (objeto efímero del checkpoint): `20 block_size | 24 blocks_per_chunk | 28 chunks_per_cib | 2C cibs_per_cab | 30 dev[2]` (48 bytes cada uno: `block_count, chunk_count, cib_count:u32, cab_count:u32, free_count, addr_offset:u32`). Los `cib` listan `{xid, addr, block_count:u32, free_count:u32, bitmap_addr}` [AR]. Orden de bits y significado de `bitmap_addr == 0` (tramo libre): [sin verificar]. Los bloques liberados pasan por colas (`sm_fq`) antes de reutilizarse [AR].

## 3. APFS: qué sobrevive

| Hecho | Efecto |
|---|---|
| Copy-on-write: el nodo nuevo se escribe en otro bloque | Las versiones anteriores quedan hasta que se reutilicen o reciban TRIM |
| Anillo de checkpoints finito | Pocos estados "oficiales" (imagen de prueba: 8 bloques = 4 checkpoints `[probado]`). Macs activos rotan en segundos o minutos [sin verificar] |
| Los APSB antiguos sobreviven fuera del anillo | En las imágenes hay APSB de xid 2..4 y 2..7 `[probado]` |
| Sin snapshots, el omap vigente no conserva xids viejos | Hay que encontrar **nodos omap antiguos**, no solo consultar el actual [sin verificar] |
| Snapshot vivo | Recuperación exacta del estado capturado |
| Vaciar papelera | El registro sale del árbol vigente; queda en hojas antiguas |
| Borrar volumen o formatear el contenedor | Sobreviven bloques antiguos; sin cifrado, se distinguen por xid. Cifrado sin keybag: nada |
| TRIM | Apple lo usa en sus SSD; en terceros depende de `trimforce` o de la caja USB [sin verificar]. Pendiente de medir |

Antecedentes: [Plum y Dewald][ERNW] recuperan por barrido de NXSB, APSB y nodos; en su imagen de 100 MB su herramienta `afro` recuperó los documentos borrados y la comercial comparada no [AFRO] (evaluación propia, un solo caso pequeño; sin snapshots, cifrado ni compresión).

## 4. Cifrado y límites reales

### 4.1 T2 y Apple silicon [PS]

- El volumen interno está **siempre cifrado**. Sin FileVault la clave la protege solo el UID del hardware; con FileVault, contraseña más UID. El UID no sale del Secure Enclave.
- Consecuencia: chip o SSD extraído, o imagen cruda tomada sin las claves del equipo, es irrecuperable. Ni la contraseña ni la clave de recuperación sirven fuera de ese Mac [sin verificar, inferencia de lo anterior].
- *Share Disk* (Apple silicon, desde Recuperación, con contraseña) comparte **archivos**, no bloques, según se describe: el otro equipo la ve en Red [SD]. No sirve para buscar borrados [sin verificar].
- Ejecutando en el propio Mac: el formato documentado por Apple cubre solo cifrado por software; con hardware "solo el kernel interactúa con el almacenamiento interno" [AR]. Que `/dev/rdiskN` entregue texto claro, con SIP y en bloques libres, está **sin verificar**. No prometerlo.
- *Target Disk Mode* en Intel con T2 podría exponer bloques descifrados tras la contraseña [sin verificar, requiere hardware].
- Diagnóstico obligatorio: si es el SSD interno de T2/AS y no está en su Mac, decirlo antes de escanear.

### 4.2 APFS cifrado por software (discos externos, Macs sin T2) `[probado]` de extremo a extremo

```
1. keylocker (nx 0x510) -> descifrar AES-XTS con clave = uuid_contenedor × 2; objeto 'keys'
2. kb_locker en +0x20: 00 version=2 | 02 nkeys | 04 nbytes | 10 entradas (alineadas a 16):
     00 uuid[16] | 10 tag:u16 | 12 len:u16 | 18 datos      tag 2 = VEK envuelta, 3 = prange del keybag
3. keybag del volumen: AES-XTS con uuid_volumen × 2; objeto 'recs'; tag 3 = KEK envuelta, 4 = pista
4. blob DER-like: 30 { 81 hmac, 82 sal, A3 { 81 uuid, 82 flags, 83 clave envuelta, 84 iteraciones, 85 sal } }
5. derivada = PBKDF2-HMAC-SHA256(contraseña, sal, iteraciones, 32)
   KEK = AES-KeyUnwrap(derivada, KEK envuelta) ; VEK = AES-KeyUnwrap(KEK, VEK envuelta)     (RFC 3394)
6. XTS en unidades de 512 B; tweak = bloque × (block_size/512) + i
     nodos del árbol: bloque = paddr ; datos: bloque = crypto_id (no paddr)
```
- Pasos 1-3 y 5-6 salen de [AR] y [LFA]; PBKDF2-SHA256, el anidamiento DER y el tamaño de unidad se confirmaron con la imagen (32 bytes de VEK, 180 920 iteraciones). `flags & 2` = AES-128 heredado de CoreStorage [LFA] `[sin verificar]`.
- La clave de recuperación personal se usa igual que la contraseña (usuario `EBC6C064-0000-11AA-AA11-00306543ECAC`) [AR].
- Cifrados: nodos del árbol de archivos y datos. **En claro**: NXSB, APSB, omap, árbol de extensiones `[probado]`. Sin clave se sabe el nombre del volumen y cuántos archivos hay, nada más.
- Los nodos cifrados antiguos se descifran con la misma VEK `[probado]`. Tras cambio de clave o cifrado a medias (`er_state`, flags de generación del omap) hace falta la configuración anterior [AR].
- El hmac del blob y las claves por archivo (iOS, clase de protección) quedan fuera.

### 4.3 Core Storage (HFS+ con FileVault 2, y Fusion de HFS+)

Cabecera de 512 B con `"CS"` en el byte 88, copia al final; AES-XTS; contraseña → PBKDF2-SHA256 → KEK → clave de volumen; necesita `EncryptedRoot.plist.wipekey` de la partición Recovery HD [FVDE]. Es una capa `BlockSource` bajo el parser HFS+, no parte de HFS+.

### 4.4 Fusion

SSD + HDD forman un contenedor. Cada uno tiene NXSB en su bloque 0 con el mismo `fusion_uuid` salvo el bit más alto (1 = dispositivo principal, el SSD). Las direcciones del HDD llevan el marcador `0x4000_0000_0000_0000 >> log2(block_size)`. Hay un árbol intermedio de caché (`fusion_mt`: `paddr` → `{lba, len, flags}`) y una caché de escritura diferida (`fusion_wbc`: listas `{lba_caché, lba_destino, len}`) [AR]. Si el HDD no está al día, la copia buena está en el SSD. Sin los dos dispositivos: resultado parcial y avisado. El formato publicado está incompleto ("sin descripción") y [AR] decía en 2018 que no cubría Fusion.

## 5. HFS+

Big-endian [TN]. Cabecera de volumen en el byte 1024 (`H+` v4 o `HX` v5); **copia 1024 bytes antes del final**, que solo se actualiza si cambian los archivos especiales [TN]. Puede ir dentro de un envoltorio HFS (MDB en 1024: firma embebida en `0x7C`, extensión en `0x7E`; inicio = `drAlBlSt×512 + start×drAlBlkSiz`) [TN].

```
VolumeHeader (512, hex)  00 sig | 02 ver | 04 attrs | 08 lastMounted | 0C journalInfoBlock | 10 create | 14 modify
  20 files | 24 folders | 28 blockSize | 2C totalBlocks | 30 freeBlocks | 40 nextCNID | 44 writeCount
  70 allocation | C0 extents | 110 catalog | 160 attributes | 1B0 startup          (ForkData, 80 B c/u)
ForkData   00 logicalSize:u64 | 08 clump | 0C totalBlocks | 10 8×{start:u32, count:u32}
Nodo       00 fLink | 04 bLink | 08 kind:i8 (-1 hoja, 0 índice, 1 cabecera, 2 mapa) | 09 height | 0A numRecords
           offsets u16 al final, en orden inverso, numRecords+1 (el último = inicio del espacio libre)
BTHeader (en 0E) 00 depth | 02 root | 06 leafRecords | 0A firstLeaf | 0E lastLeaf | 12 nodeSize:u16
           14 maxKeyLen | 16 totalNodes | 1A freeNodes | 25 keyCompare (CF/BC) | 26 attributes
Clave catálogo   keyLength:u16 | parentID:u32 | name_len:u16 | UTF-16BE (NFD)
Archivo (248, tipo 2)  00 type | 02 flags | 08 CNID | 0C create | 10 contentMod | 14 attrMod | 18 access
           20 permisos{uid, gid, adminFlags:u8, ownerFlags:u8, mode:u16, special:u32}
           30 type, creator | 58 dataFork | A8 resourceFork
Carpeta (88, tipo 1)   02 flags | 04 valence | 08 CNID | 0C fechas... 
Hilo (tipos 3 y 4)     00 type | 04 parentID | 08 name_len | nombre   (clave: CNID propio + nombre vacío)
Clave extents          keyLength=10 | forkType:u8 (0 datos, FF recursos) | pad | fileID:u32 | startBlock:u32
Clave atributos        keyLength | pad:u16 | fileID:u32 | startBlock:u32 | name_len:u16 | UTF-16BE   [LFH]
Atributo en línea      00 0x10 | 0C tamaño:u32 | 10 datos [LFH] ; 0x20 fork, 0x30 extensiones [TN]
```
- Bitmap de asignación: 1 = ocupado, **bit más alto = bloque menor** [TN].
- Fechas: segundos desde 1904 UTC (hasta 2040); `createDate` del volumen es hora local [TN].
- CNID < 16 reservados (2 raíz, 3 extents, 4 catálogo, 8 atributos); pueden reutilizarse (bit 12 de attrs) [TN].
- Enlaces duros: archivo `hlnk`/`hfs+` cuyo `special` apunta a `iNode<n>` en la carpeta `\0\0\0\0HFS+ Private Data`; borrados con descriptor abierto = `temp<CNID>` [TN].
- Archivos especiales y atributos pueden superar 8 extensiones y seguir en *extents overflow* [TN].

### 5.1 Journal

`JournalInfoBlock` (en `journalInfoBlock × blockSize`): `00 flags (1 dentro del volumen, 2 otro dispositivo, 4 sin inicializar) | 24 offset:u64 | 2C size:u64`.
Cabecera: `00 magic 0x4A4E4C78 | 04 endian 0x12345678 | 08 start:u64 | 10 end:u64 | 18 size:u64 | 20 blhdr_size | 24 checksum | 28 jhdr_size` [TN].
Lista de bloques: `00 max:u16 | 02 num:u16 | 04 bytes_used | 08 checksum | 10 binfo[]` de 16 B `{bnum:u64, bsize:u32, next:u32}`; `binfo[0]` encadena; datos = `binfo[1..num-1]`; `bnum = ~0` se salta; destino = `bnum × jhdr_size` [TN][LFH].
Suma: `c = 0; por byte b: c = (c << 8) ^ (c + b)` en 32 bits; resultado `!c`, con el campo checksum a cero; cabecera 44 bytes, lista 32 [TN].

**El journal se escribe en el orden de bytes del equipo, no en big-endian**: el driver escribe `ENDIAN_MAGIC` en nativo y al abrir intercambia si no coincide [XNU] (líneas 1828 y 1973 de `hfs_journal.c`). En un Mac Intel o ARM es little-endian; el **contenido** de los bloques sigue siendo HFS+ big-endian. TN1150 (`num_blocks`, `num_blocks+1` entradas) es ambiguo en el conteo: tratar `num` como total de entradas [sin verificar].

### 5.2 Qué sobrevive

| Fuente | Qué da |
|---|---|
| Journal, **incluida la zona ya aplicada** (fuera de `start..end`) | Copias antiguas de nodos de catálogo con nombre, fechas y extensiones; circular y pequeño [TN]. Burghardt y Feldman lo usan para archivos borrados [BF] (solo se vio el resumen) |
| Espacio libre dentro de nodos (entre el último registro y los offsets) | Registros sueltos [sin verificar] |
| Nodos libres del árbol (mapa del B-tree) | Hojas antiguas completas [sin verificar] |
| Registro de hilo | Nombre y padre si desaparece el registro principal (se borra a la vez; mismo riesgo) |
| Bloques libres | Carving |
| Formateado | Cabecera alternativa antigua (si la geometría difiere) y nodos del catálogo anterior [sin verificar] |

Un borrado elimina el registro y compacta el nodo, así que suele pisarse pronto. No hay snapshots en HFS+.

## 6. Algoritmo

```
apfs_abrir(fuente):
  nx0 = bloque 0 ; si firma/suma fallan, barrer en busca de "NXSB" válido
  candidatos = NXSB válidos del área de descriptores (+ bloque 0), por xid descendente
  para nx en candidatos: cargar sus checkpoint_map y efímeros; primero sin errores = vigente
                         (los demás válidos se guardan como estados antiguos)
  si incompat & FUSION: exigir segunda fuente o marcar parcial

apfs_recuperar(c):
  1. barrido secuencial único, por bloque:
       si suma válida: indexar {paddr, tipo, subtipo, oid, xid}      # NXSB, APSB, omap, hojas
  2. volúmenes = APSB agrupados por vol_uuid; si cifrado: pedir contraseña, obtener VEK,
       segundo barrido: descifrar con tweak=paddr y aceptar solo si suma válida
  3. generaciones = árbol vigente ∪ APSB de snapshots ∪ APSB antiguos ∪ APSB de checkpoints
       para cada (APSB, xid): recorrer árbol resolviendo oid por su omap (mayor xid <= X)
  4. hojas huérfanas: asignarlas a un volumen solo si una hoja omap (actual o antigua) enlaza
       (oid,xid)->paddr, o si descifran con su VEK; si no, grupo "sin volumen"
       (los obj_id se repiten entre volúmenes: no mezclar)
  5. registros -> finding(obj_id, xid); borrado = no está en el árbol vigente
       ruta = subir por drec/parent_id dentro de la MISMA generación; si falta, $Huérfanos
  6. contenido: extensiones de private_id; comprobar bitmap y extensiones vigentes
       ocupado por otro dueño y no por clon/snapshot -> Sobrescrito
       todo ceros donde el formato no los admite -> Sin datos
       no hay suma de datos: "Verificado" exige validador de formato
  7. carving sobre bloques libres; deduplicar (RF-13) por (volumen, obj_id, tamaño, hash)

hfsplus_recuperar(f):
  vh = 1024 (o envoltorio, o CS descifrado); si falla, copia final; si fallan, barrer nodos
  árbol vivo: catálogo + extents overflow + atributos (leaf chain con conjunto de visitados)
  journal: recorrer el búfer ENTERO en busca de cabeceras de lista con suma válida;
           cada bloque = (bnum, datos, orden); si bnum cae en catálogo -> parsear como nodo
           (no reproducir el journal sobre el origen; si se quiere, sobre una capa en memoria)
  huecos y nodos libres: probar registro en cada offset par
  barrido de bloques libres: nodo hoja si kind=-1, height=1, offsets crecientes y registros válidos
  fusionar por (CNID, fork); versiones distintas = generaciones distintas
```

## 7. Límites hostiles

Lectura comprobada (`get`, `checked_*`), sin `unwrap` sobre datos de disco, sin recursión sin tope (RS-03).

| Dato | Regla |
|---|---|
| block_size | potencia de 2, 4096..65536; `block_count × bs <= tamaño de la fuente` |
| Áreas de checkpoint | enmascarar bit alto; `base+blocks <= block_count`; blocks <= 2^16 *(límite propio)*; índices `% blocks` |
| `cpm_count`, `max_file_systems`, `nkeys` | que quepan en el bloque; fs <= 100 |
| TOC, claves, valores | todo offset y largo dentro del nodo; `v_off <= fin`; clave <= 832 y valor <= 3808 [AR] |
| Árbol B | `level` estrictamente decreciente, profundidad <= 16 *(límite propio)*, conjunto de visitados |
| omap | paddr < block_count; `size` múltiplo de bloque |
| Extensiones | `len` múltiplo de bloque y > 0; `phys+len/bs <= block_count`; no preasignar según `size` |
| Nombres | longitud incluye NUL; UTF-8/UTF-16 inválido -> sustituir; sanear al exportar (RS-04, `:` y `/`) |
| Ruta | visitados, profundidad <= 1024 *(límite propio)* |
| decmpfs | tamaño declarado con tope; salida por bloque <= 64 KiB; la expansión se corta en el tamaño declarado |
| Keybag | `nbytes <= bloque`; `len < 512` [AR]; prange <= 16 bloques *(límite propio)*; DER sin anidar > 4; **iteraciones <= 10^7** *(límite propio)*, cancelable |
| Claves | contraseña, KEK y VEK solo en memoria, borradas al terminar; nunca en sesión, log ni informe |
| HFS+ blockSize | potencia de 2 >= 512; `totalBlocks × blockSize <= tamaño` |
| nodeSize | potencia de 2, 512..32768; `numRecords` cabe; offsets >= 14, pares, estrictamente crecientes |
| Journal | `start,end` dentro de `[jhdr_size, size)`; `bytes_used > 0`; una sola vuelta; `bsize` múltiplo de 512 |
| fLink / mapa | sin ciclos; nodo < totalNodes |

## 8. Casos de prueba e imágenes

### 8.1 Públicas

| Imagen | Contenido | Licencia / nota |
|---|---|---|
| [dfvfs `test_data`](https://github.com/log2timeline/dfvfs/tree/main/test_data) `apfs.raw` (SHA-256 `e3e3adcb…1a3f29`) | Contenedor sin partición, volumen `apfs_test`, xid 4 | Apache-2.0 |
| `apfs_encrypted.dmg` (`33fe6f18…9d8485`) | GPT, contenedor en el byte 20480, `SingleVolume`, contraseña `apfs-TEST` | Apache-2.0 |
| `hfsplus.raw` (`03cfaa73…289b08`) | HFS+ sin journal | Apache-2.0 |
| `hfsplus_zlib.dmg`, `fvdetest.qcow2` | DMG comprimido; Core Storage (contenido no revisado) | Apache-2.0 |
| [wsdf.zip](https://blog.cugu.eu/files/wsdf.zip) | APFS 100 MB con carpeta borrada [AFRO] (no descargada) | Licencia no indicada: no redistribuir |
| [Digital Corpora](https://digitalcorpora.org/corpora/disk-images/), [CFReDS](https://cfreds-archive.nist.gov/) | Buscar material macOS; no se halló imagen APFS | sin verificar |

Los scripts [generate_test_data_macos.sh](https://github.com/log2timeline/dfvfs/blob/main/utils/generate_test_data_macos.sh) muestran cómo crear más con `hdiutil`.

Vectores comprobados en `apfs_encrypted.dmg`: keybag del contenedor en el bloque 88 (tags 3, 2), del volumen en el 86 (tag 3); 180 920 iteraciones; nodos de árbol descifrables en los bloques 93, 99, 105, 113, 124 (xid 2..6); en el 124, el objeto 19 tiene datos en el bloque 111 que empiezan por `place,user,passw`. En `apfs.raw`: APSB en 90, 104, 107 (xid 2, 3, 4); 12 nombres en entradas de directorio en xid 3 (`passwords.txt`, `a_file`, `a_directory`…).

**Ninguna de estas imágenes tiene borrados ni journal.** Hacen falta las propias, creadas en un Mac, con manifiesto SHA-256.

### 8.2 A crear (volcado antes y después)

| Id | Caso | Qué mide |
|---|---|---|
| A1 | APFS externo: borrar, desmontar ya | hallazgos por checkpoint, APSB antiguo y hoja huérfana |
| A2 | Igual tras 1 min, 10 min, 1 h de uso | vida real de las versiones |
| A3 | Con snapshot previo; snapshot borrado | recuperación exacta |
| A4 | SSD USB/TB con y sin TRIM (hardware real) | TRIM |
| A5 | Cifrado por software + borrado; cifrado a medias | §4.2 |
| A6 | Varios volúmenes con los mismos obj_id; clones; enlaces duros; dispersos | no mezclar, no falsos "Sobrescrito" |
| A7 | decmpfs en cada método | descompresores |
| A8 | Borrar volumen y reformatear contenedor (APFS y a otro FS) | formato |
| A9 | Fusion, entero y sin un disco | degradación |
| A10 | Mac T2/AS: intentar leer el interno | confirmar §4.1 |
| H1 | HFS+ con journal: borrar y volcar (Intel y Apple silicon) | orden de bytes, hallazgos del journal |
| H2 | HFS+ con 10 000 archivos, borrado por tandas | valor del slack |
| H3 | Fragmentado > 8 extensiones; resource fork; enlaces duros | overflow |
| H4 | HFSX con distinción de mayúsculas; envoltorio HFS; Apple Partition Map | detección |
| H5 | Core Storage cifrado | §4.3 |
| F | Fuzzing de cada parser; CA-05 y CA-06 | sin *panic* |

Oráculos en pruebas (no en el producto): `libfsapfs`, `libfshfs`, `libfvde` (LGPL, como programas externos).

## 9. Crates (consultados en crates.io, 2026-12-26)

| Crate | Licencia | Uso |
|---|---|---|
| `aes-kw` 0.3.1, `pbkdf2` 0.13.0, `xts-mode` 0.6.0 (MIT) | MIT/Apache-2.0 | cifrado §4.2; no escribir criptografía propia |
| `flate2`, `lzfse_rust` 0.2.1 | MIT/Apache-2.0 | decmpfs zlib y LZFSE; LZVN y LZBITMAP sin revisar |
| `apfs` 0.5.2, `apfs-core` 0.3.0, `hfsplus` 0.6.1, `hfsplus-forensic` 0.4.0 | MIT o Apache-2.0 | oráculos; capacidades no revisadas (salvo `apfs`, ver 03) |
| `exhume_apfs` 0.4.0 | **GPL-3.0** | descartado |

## Incongruencias

### Con 03-otros-sistemas.md

| 03 dice | Lo hallado |
|---|---|
| "Endianness por parser (jbd2 y HFS+ big-endian)" | El **journal** de HFS+ va en orden nativo (little-endian en Macs actuales); se decide por el campo `endian` (§5.1) |
| Barrer el contenedor buscando nodos con Fletcher válido (sirve también formateados) | En volúmenes cifrados los nodos del árbol no validan sin VEK; hay que descifrar antes `[probado]` |
| "El caso viable es el volumen desbloqueado en el propio equipo o discos externos sin cifrar" | Los externos **cifrados con contraseña** también son viables (§4.2). El caso "en el propio equipo" con lectura cruda está sin verificar; y Blueless 0.1 es solo Windows |
| "Leer el SSD interno fuera del Mac solo da texto cifrado [sin verificar]" | Confirmado por Apple, también con FileVault apagado |
| "Time Machine crea snapshots locales [sin verificar]" | Confirmado: cada hora, 24 h, borrables si falta espacio |
| `hfsplus-forensic`: licencia no comprobada | Apache-2.0 (0.4.0); existe además `apfs-core` |
| HFS+: no menciona cifrado ni Fusion | FileVault 2 y Fusion de HFS+ usan Core Storage: capa aparte |

### Con SPEC.md

| SPEC | Problema | Propuesta |
|---|---|---|
| §7 "Verificado… sin clusters en conflicto" | Clones, snapshots y enlaces duros comparten bloques legítimamente | conflicto = otro dueño que no sea clon/snapshot del mismo dato |
| §7 "Cifrado: EFS o similar sin clave" (por archivo) | En APFS/CoreStorage sin clave no hay ni nombres: no salen hallazgos | diagnóstico por **volumen** ("cifrado, pide contraseña"/"imposible: T2") |
| §2 "BitLocker… / Cifrado sin clave: imposible" | Falta el caso "con la clave no basta" (T2/AS fuera del equipo) | añadir fila |
| §8 `volume(start_offset, cluster_size, generation)` | Contenedor con varios volúmenes que comparten espacio; sin desplazamiento propio | nivel contenedor o `parent_volume_id` + `uuid` |
| §8 `extent(..., transform)` | XTS necesita `crypto_id`; decmpfs transforma el archivo entero, no la extensión; hay forks y xattrs | `transform` en `finding` y parámetro en `extent` |
| §8 `source` / §6 `BlockSource` | Fusion: una dirección elige dispositivo por un bit alto | apilado "por niveles", no solo concatenado |
| RF-02 "MBR/GPT" | Discos Mac antiguos usan Apple Partition Map y envoltorio HFS | añadir APM en 1.x |
| §12 "1.x … Linux y macOS" | Leer APFS/HFS+ externos desde Windows no exige portar la app | separar los dos hitos |

### Dentro de las fuentes

- [AR] llama "virtual" al `om_tree_oid`; en las imágenes los nodos omap son **físicos** `[probado]`.
- [AR] dice que `len_and_flags` no tiene flags; aparece `0x01` `[probado]`.
- [AR] (nombre de campo) muestra `name_len:u16` en `j_drec_key_t` y habla de `name_len_and_hash:u32`: son las dos variantes de §2.6.
- [AR] 2018 decía "sin cifrado ni Fusion"; la edición 2020 documenta el cifrado por software y parte de Fusion, **no** el de hardware.
- [LFA] dice que el keybag del contenedor se observó sin cifrar; en la imagen está cifrado con el UUID `[probado]`.

## Referencias

- [AR]: Apple File System Reference (2020-06-22), https://developer.apple.com/support/downloads/Apple-File-System-Reference.pdf
- [TN]: TN1150, HFS Plus Volume Format, https://developer.apple.com/library/archive/technotes/tn/tn1150.html
- [PS]: Apple Platform Security, cifrado de volumen con FileVault, https://support.apple.com/guide/security/sec4c6dc1b6e/web
- [SD]: Share Disk, https://support.apple.com/120079
- [TMS]: snapshots locales, https://support.apple.com/102154
- [XNU]: https://github.com/apple-oss-distributions/hfs/blob/main/core/hfs_journal.c (APSL: solo hechos)
- [LFA]: libfsapfs, formato APFS (LGPL: solo hechos), https://github.com/libyal/libfsapfs/blob/main/documentation/Apple%20File%20System%20(APFS).asciidoc
- [LFH]: libfshfs, formato HFS, https://github.com/libyal/libfshfs/blob/main/documentation/Hierarchical%20File%20System%20(HFS).asciidoc
- [FVDE]: libfvde, formato FileVault, https://github.com/libyal/libfvde/blob/main/documentation/FileVault%20Drive%20Encryption%20(FVDE).asciidoc
- [ERNW]: Plum y Dewald, *APFS Internals for Forensic Analysis*, https://static.ernw.de/whitepaper/ERNW_Whitepaper65_APFS-forensics_signed.pdf (el artículo ARES 2018 de recuperación no se leyó)
- [AFRO]: https://insinuator.net/2018/10/comparison-of-our-tool-afro-apfs-file-recovery-with-blackbag-blacklight-and-sleuthkit/
- [BF]: Burghardt y Feldman, *Using the HFS+ journal for deleted file recovery*, DFRWS 2008, https://dfrws.org/presentation/using-the-hfs-journal-for-deleted-file-recovery/

### No conseguido

Texto completo de Burghardt y Feldman (HTTP 403), de Hansen y Toolan (*Digital Investigation*, 2017) y del artículo ARES 2018; estudios medidos sobre TRIM o vida de checkpoints en macOS; especificación del cifrado por hardware.
