# 15 — Volúmenes compuestos, NAS, ReFS y cifrado

Investigado el 2026-12-26. Complementa [03](03-otros-sistemas.md) §4 y §7 y [05](05-discos-y-windows.md) §9. Sustituye a 03 donde se contradigan (ver "Incongruencias").

**Cómo leer las marcas**

- Enlace sin marca: visto en la fuente. El lector web **resume**: antes de programar contra un desplazamiento, abrir la fuente.
- **[vía buscador]**: solo el extracto del buscador. **[sin verificar]**: memoria o deducción propia.
- *comercial*: página de una empresa de recuperación; indicio, no prueba.

**Licencias.** Kernel Linux, mdadm, LVM2, dislocker y [ms-storage-spaces-linux-project](https://github.com/woffko/ms-storage-spaces-linux-project) son GPL (lvm2 en parte LGPL); libfsrefs y libbde son LGPL. Aquí solo hay hechos de formato y pseudocódigo propio. **No copiar ni portar su código.** Sirven como oráculo externo en pruebas.

**Alcance:** dueño de los datos o perito autorizado. El cifrado solo se abre con la contraseña, clave de recuperación o archivo de clave que aporta el usuario. **Nada de adivinar, forzar ni extraer claves.**

---

## 1. Resumen: qué es factible

| Capa | Sin metadatos dañados | Con metadatos perdidos | Dificultad | Orden propuesto |
|---|---|---|---|---|
| Detectar que un disco es miembro de algo | Sí | Parcial | Baja | **Ya (0.1)** |
| mdraid lineal, 0, 1 | Sí | 1: trivial; 0: por hipótesis | Baja | 1 |
| LVM lineal y striped | Sí | Metadatos antiguos en el anillo | Media-baja | 2 |
| mdraid 5, 6, 10 | Sí | Hipótesis | Media / alta | 3 |
| Imágenes de RAID por hardware (DDF, IMSM, sin metadatos) | DDF/IMSM sí | Hipótesis + entropía | Media / alta | 4 |
| LDM (discos dinámicos) | Sí | Barrido de VBLK | Media | 5 |
| LUKS1/2, BitLocker, VeraCrypt con la clave | Sí | Sin cabecera ni copia: imposible | Media | 6 |
| LVM thin (Synology/QNAP) | Sí (estándar) | Muy alta | Alta | 7 |
| Storage Spaces | Factible para pools de Windows 11 según un proyecto reciente | — | Muy alta | 8 |
| ReFS (listar y leer) | Factible 3.x | Barrido de páginas | Muy alta | 9 |

La regla común: **cada capa es un `BlockSource` que se construye sobre otros**, y ninguna escribe.

---

## 2. BlockSource apilable

SPEC §6 ya pide `len`, `sector_size`, `read_at` e informe por rango. Para componer hace falta eso mismo y nada más:

```
enum Tramo { Ok, Ilegible(código), Ausente, Dudoso(motivo) }   # Ausente = miembro que falta

trait BlockSource:
    len() -> u64
    sector_size() -> u32                       # lógico del volumen resultante
    read_at(off, buf) -> [(rango, Tramo)]      # los rangos no Ok quedan a cero EN EL BUFFER, nunca "cero leído"

Slice   {base, inicio, largo}                  # partición, data_offset de md, PV
Concat  {[base]}                               # md lineal, LV lineal, spanned
Stripe  {[base?], chunk}                       # RAID0
Mirror  {[base?]}                              # RAID1
Parity  {[base?], chunk, layout, niveles}      # RAID4/5/6
Map     {tabla ordenada (off_lógico, largo, base, off_base)}   # LVM, LDM, Storage Spaces, thin
Crypt   {base, cipher, clave, mapa de cabecera reubicada}
```

`Slice`, `Concat` y `Stripe` sin huecos se pueden expresar como `Map`; conviene un solo `Map` con búsqueda binaria y tipos aparte solo para `Mirror`, `Parity` y `Crypt`. No crear estos tipos antes de usarlos (03, implicación 10).

```
Mirror.read(off, buf):
    para cada miembro presente, en orden de "events" descendente:
        r = miembro.read(off, buf); si todo Ok: devolver
        reintentar en el siguiente solo los rangos no Ok
    lo que ninguno da: Ilegible

Stripe.read:  chunk_n = off / C;  disco = chunk_n % N;  off_disco = (chunk_n / N)*C + off % C
              (partir la petición en límites de chunk)

Map.read:     extensión = búsqueda_binaria(off); sin extensión -> Ok con ceros (thin no asignado)
              o Ausente si su base no está
```

`Parity` en §3.3. Reglas de oro:

1. Un miembro con `events` atrasado (salió del array antes) **no se mezcla** con los demás: se ofrece como hipótesis aparte; sus bloques son viejos.
2. Lo reconstruido por paridad se marca (`Dudoso("reconstruido")`) si el array estaba sucio (write hole).
3. El ensamblaje elegido (miembros, orden, chunk, layout, desplazamientos, puntuación) se guarda en la sesión; las claves y contraseñas **nunca**.

---

## 3. mdraid (RAID por software de Linux)

### 3.1 Superbloque

Fuentes: [md_p.h](https://github.com/torvalds/linux/blob/master/include/uapi/linux/raid/md_p.h), [md.c](https://github.com/torvalds/linux/blob/master/drivers/md/md.c), [md(4)](https://man7.org/linux/man-pages/man4/md.4.html).

| Versión | Dónde (en el miembro) |
|---|---|
| 0.90 | 4 KiB en el último bloque de 64 KiB alineado: `(sectores & ~127) - 128`. Endianness del equipo que lo creó; máx. 28 discos |
| 1.0 | `(sectores - 16)` redondeado abajo a 8 sectores (8–12 KiB del final) |
| 1.1 | sector 0 |
| 1.2 | sector 8 (4 KiB) |

El miembro puede ser disco entero o partición: probar en ambos.

Superbloque 1.x (little-endian; 256 bytes + 2 por dispositivo). Magia `0xa92b4efc`.

| Off | Campo | Off | Campo |
|---|---|---|---|
| 0 | magic | 92 | raid_disks |
| 4 | major_version = 1 | 104 | reshape_position |
| 8 | feature_map | 128 | data_offset (sectores) |
| 16 | set_uuid[16] | 136 | data_size |
| 32 | set_name[32] | 144 | super_offset (debe coincidir con donde se leyó) |
| 72 | level (-1 lineal, 0,1,4,5,6,10) | 160 | dev_number |
| 76 | layout | 200 | events |
| 80 | size (usado por miembro, sectores) | 216 | sb_csum |
| 88 | chunksize (sectores) | 220 | max_dev |
| | | 256 | dev_roles[u16]: rol = `dev_roles[dev_number]` |

Roles: `0xffff` spare, `0xfffe` fallido, `0xfffd` journal. `feature_map`: 1 bitmap, 2 recovery_offset, 4 reshape, 8 bad blocks, 512 journal, 1024 PPL, 4096 layout de RAID0. Suma: `sb_csum` a cero, sumar palabras u32 LE de `256 + 2*max_dev` bytes (más un u16 final si sobra) en 64 bits, plegar alta+baja.

Trampas:

- **RAID0 con discos desiguales:** tras agotar el menor, se reparte entre los restantes (zonas). Además hubo dos disposiciones incompatibles (antes y desde Linux 3.14); si no consta en el superbloque, probar ambas ([md(4)](https://man7.org/linux/man-pages/man4/md.4.html)).
- **RAID10:** near (copias contiguas), far, offset. Codificación de `layout` (near = byte bajo, far = byte siguiente, bit 16 = offset) **[sin verificar]**.
- **Reshape a medias:** dos geometrías, antes y después de `reshape_position`. v1: detectar y avisar.
- **Bad block log** del miembro: esos sectores no son válidos; tratarlos como Ausente y reconstruir.
- **RAID4/5/6 con `recovery_offset`:** ese miembro solo vale hasta ese punto.

### 3.2 Layouts de paridad

Constantes de [raid5.h](https://github.com/torvalds/linux/blob/master/drivers/md/raid5.h): 0 left-asymmetric, 1 right-asymmetric, 2 left-symmetric, 3 right-symmetric, 4 parity-first, 5 parity-last; 8/9/10 variantes DDF de RAID6; 16–20 RAID6 con Q fija en el último disco. Left-symmetric es el valor por defecto de mdadm **[sin verificar]**.

### 3.3 Traducción (fórmulas deducidas de [raid5.c](https://github.com/torvalds/linux/blob/master/drivers/md/raid5.c))

`N` discos, `D = N - paridades`, `C` = chunk.

```
chunk_n = off / C;  fila = chunk_n / D;  k = chunk_n % D

RAID5:
  p = (N-1) - (fila % N)      # left
  p =          fila % N       # right
  asymmetric: disco = k + (1 si k >= p)
  symmetric:  disco = (p + 1 + k) % N

RAID6 (0..3):
  p = N-1 - (fila % N)  (left)   |  fila % N  (right)
  q = (p + 1) % N
  symmetric:  disco = (p + 2 + k) % N
  asymmetric: si p == N-1: disco = k+1   ; si no: disco = k + (2 si k >= p)

off_miembro = data_offset + fila*C + off % C
```

Degradado:

- RAID5: `dato = XOR(todos los demás de la fila)`.
- RAID6 ([H. P. Anvin, *The mathematics of RAID-6*](https://www.kernel.org/pub/linux/kernel/people/hpa/raid6.pdf)): GF(2^8), polinomio `0x11D`, generador `{02}`; `P = ⊕Di`, `Q = ⊕ gⁱ·Di`. Un dato con P perdida: `Dx = (Q ⊕ Qx)·g⁻ˣ`. Dos datos: `A = g^(y-x)·(g^(y-x)⊕1)⁻¹`, `B = g⁻ˣ·(g^(y-x)⊕1)⁻¹`, `Dx = A·(P⊕Pxy) ⊕ B·(Q⊕Qxy)`, `Dy = (P⊕Pxy) ⊕ Dx`. El índice `i` de cada dato en Q depende del layout (no es siempre el número de disco): validar con arrays reales.
- Con todos los miembros presentes, comprobar paridad en filas al azar da la **medida de coherencia** del ensamblaje.

Crates: no se halló parser md en Rust (03). Escribirlo.

---

## 4. LVM2

Fuentes: [label.h](https://github.com/lvmteam/lvm2/blob/main/lib/label/label.h), [layout.h](https://github.com/lvmteam/lvm2/blob/main/lib/format_text/layout.h), [import_vsn1.c](https://github.com/lvmteam/lvm2/blob/main/lib/format_text/import_vsn1.c).

```
Etiqueta (uno de los 4 primeros sectores):
  0 "LABELONE"; 8 sector u64; 16 crc u32 (desde el byte 20 hasta fin de sector);
  20 offset del contenido u32; 24 "LVM2 001"
pv_header: uuid[32 (sin verificar)], tamaño u64,
  lista de áreas de datos (offset u64, tamaño u64) terminada en ceros,
  lista de áreas de metadatos, igual
mda_header (512 B, al inicio de cada área): crc u32, magia 16 B " LVM2 x[5A%r0N*>",
  versión u32, inicio u64, tamaño u64,
  raw_locn[] {offset u64, tamaño u64, crc u32, flags u32}   # offset relativo al área
```

Little-endian **[sin verificar]**. CRC con semilla `0xf597a6cf` ([crc.h](https://github.com/lvmteam/lvm2/blob/main/lib/misc/crc.h)); polinomio CRC-32 reflejado habitual **[sin verificar]**. El texto apuntado por `raw_locn` puede dar la vuelta al final del anillo.

Texto: secciones anidadas `vg { extent_size, seqno, physical_volumes { pv0 { id, pe_start, pe_count } } logical_volumes { x { segment1 { start_extent, extent_count, type, ... } } } }`. Las claves propias de `striped` (`stripe_count`, `stripe_size`, `stripes = ["pv0", pe]`) se interpretan en el código de cada tipo de segmento **[sin verificar]**. Tamaños en sectores de 512.

```
por cada extensión i del segmento lineal:
  off_lógico = (start_extent + i) * extent_size * 512
  off_en_PV  = (pe_start + (pe_inicial + i) * extent_size) * 512
```

- **LV borrado:** recorrer todo el área de metadatos buscando textos antiguos (mayor `seqno` que aún contenga el LV). Misma lógica que las generaciones de SPEC §8. Depende de que el anillo no se haya pisado **[sin verificar cuánto dura]**.
- `raid1/5/6` de LVM usan el motor md con subvolúmenes `rimage`/`rmeta` **[sin verificar]**: reutilizar `Parity`.
- Snapshot clásico (COW): fuera de la primera entrega.

### 4.1 Thin pools

Superbloque en el bloque 0 del volumen de metadatos: csum, flags, blocknr, uuid, magia `27022010` (u64 LE), versión 2, time, trans_id, …, raíz de mapeo, raíz de detalles, tamaño de bloque de datos. Mapeo: árbol B de dos niveles (id de dispositivo → bloque virtual); valor u64 = `bloque_datos << 24 | tiempo` ([dm-thin-metadata.c](https://github.com/torvalds/linux/blob/master/drivers/md/dm-thin-metadata.c)). Bloques de 64 KiB a 1 GiB ([documentación](https://docs.kernel.org/admin-guide/device-mapper/thin-provisioning.html)). El formato de nodo del árbol B (`persistent-data`) **no se ha leído**: pendiente antes de implementar. Un thin borrado puede quedar en nodos antiguos (copy-on-write) **[sin verificar]**.

Crates: `lamlvm` (MIT) solo lineal y RAID1 (03).

---

## 5. Discos dinámicos de Windows (LDM)

Fuentes: [documentación del kernel](https://docs.kernel.org/admin-guide/ldm.html), [ldm.h](https://github.com/torvalds/linux/blob/master/block/partitions/ldm.h), [ldm.c](https://github.com/torvalds/linux/blob/master/block/partitions/ldm.c). Todo **big-endian**.

**Ubicación.** MBR: partición tipo `0x42`; base de datos de 1 MiB (2048 sectores) al final del disco; `PRIVHEAD` primario en el sector 6, copias en los sectores 1856 y 2047 de la base. GPT: particiones de tipo "LDM metadata" y "LDM data" (GUID `5808C8AA-7E8F-42E0-85D2-E1E90434CFB3` y `AF9B60A0-1431-4F62-BC68-3311714A69AD` **[sin verificar]**); el driver Linux no lo admite.

| Estructura | Campos |
|---|---|
| `PRIVHEAD` | 0x0C versión (2.11 XP, 2.12 Vista+); 0x30 GUID del disco (texto); 0x11B inicio del área lógica; 0x123 tamaño; 0x12B inicio de configuración; 0x133 tamaño |
| `TOCBLOCK` (sectores 1, 2, 2045, 2046 de la base) | 0x24 "config", 0x2E inicio, 0x36 tamaño; 0x46 "log", 0x50, 0x58 |
| `VMDB` (sector 17 de la base) | 0x04 último seq de VBLK; 0x08 tamaño de VBLK; 0x0C offset; 0x10 estado (1 = consistente); 0x12 versión 4.10 |
| `VBLK` | 0x08 grupo; 0x0C índice de fragmento; 0x0E nº de fragmentos; 0x12 flags; 0x13 tipo; 0x14 longitud; 0x18 campos |

Tipos: `0x51` volumen, `0x32` componente, `0x33` partición, `0x34/0x44` disco, `0x35/0x45` grupo. Campos de longitud variable: 1 byte de longitud + datos (números big-endian).

Jerarquía: **volumen → componente(s) → particiones**. Componente tipo 1 = stripe (con chunk y columnas), 2 = básico (concatenado), 3 = RAID. Varios componentes en un volumen = espejo. Partición: `inicio`, `offset dentro del volumen`, `tamaño`, id de disco.

```
sector_absoluto = privhead.logical_disk_start + partición.start
spanned: ordenar por volume_offset -> Concat
striped: ordenar por índice de columna -> Stripe(chunk del componente)
mirror:  Mirror de los componentes
RAID5:   Parity; rotación de Windows: left-symmetric [sin verificar]; el kernel no lo ensambla
```

Cada disco del grupo lleva la base completa **[sin verificar]**: con un solo disco se sabe qué falta. Microsoft declara obsoletos los discos dinámicos en favor de Storage Spaces **[sin verificar]** (la [página de Administración de discos](https://learn.microsoft.com/en-us/windows-server/storage/disk-management/overview-of-disk-management) no lo dice).

**Aviso al usuario:** no pulsar "Importar disco foráneo", "Reactivar" ni "Inicializar" en Windows: escriben **[sin verificar]**.

---

## 6. Storage Spaces

Microsoft no publica el formato. **Novedad respecto a 03:** existe una descripción por ingeniería inversa, con casos comprobados contra pools creados por Windows 11: [storage-spaces-format.md](https://github.com/woffko/ms-storage-spaces-linux-project/blob/main/docs/storage-spaces-format.md) (proyecto en Rust, **GPL-2.0-or-later**, joven, sin revisión independiente). No se ha contrastado aquí con ningún pool.

- Miembro: GPT, partición tipo `e75caf8f-f680-4cee-afa3-b001e56efc2d`, normalmente desde 16 MiB.
- Relativo a la partición: `0x0` cabecera `"SPACEDB "` (big-endian, CRC-32 en 0x0C de los primeros 512 B; 0x20 GUID del pool, 0x30 GUID del disco); `0x1000` base del pool (`SDBC` + entradas `SDBB` de 64 B sin checksum; secuencia en 0x40, gana la mayor); datos desde `0x2000_0000`; slab físico `n` en `0x2000_0000 + n·256 MiB`.
- Registros: 1 pool, 2 disco físico, 3 espacio, 6 espacio hijo (espejo, paridad, caché, nivel), 4 extensión `(espacio, slab virtual, columna, copia, disco, slab físico, marca obsoleta)`. Enteros "vint": 1 byte de longitud + big-endian.
- Geometría: unidades de *interleave*; simple = todas las columnas de datos; espejo = copias iguales; paridad simple = left-symmetric, columna de paridad `C-1 - fila % C`; doble paridad usa GF(16) propio (distinto de md) y con 11+ columnas códigos locales, en parte desconocidos.
- **Hay caché de escritura, journal de paridad y regiones sucias** (`SPCACHE`, `SPVDT`, `SPACEDRT`): ignorarlos puede dar datos viejos o incoherentes. Marcar Dudoso.
- No cubre Windows 8/Server 2012; Server 2019 solo en parte.

`Map`: (slab virtual, columna, copia) → (disco, slab físico); sin entrada = thin no asignado = ceros.

**Plan:** 0.1 detectar el GUID o `SPACEDB ` y decir: "este disco es parte de un Espacio de almacenamiento; conecta todos y, si Windows lo monta, escanea el volumen". Reconstrucción propia: versión 1.x, escribiendo desde la descripción de hechos y con pools propios como prueba. Fuentes comerciales: [Rossmann](https://rossmanngroup.com/problems/windows-storage-spaces-recovery); [blog de Kyle Song](https://kyl3song.github.io/windows%20storage%20spaces/Windows-Storage-Spaces-Forensics-(aka.-SPACEDB)-part-2/).

---

## 7. ReFS

Fuentes: [libfsrefs, formato](https://github.com/libyal/libfsrefs/blob/main/documentation/Resilient%20File%20System%20(ReFS).asciidoc) (muchos campos "desconocido"), [refs-format.md](https://github.com/woffko/ms-storage-spaces-linux-project/blob/main/docs/refs-format.md) (GPL; 3.1–3.14), [Prade et al.](https://cris.fau.de/publications/230337137?lang=en_GB), [visión general de Microsoft](https://learn.microsoft.com/en-us/windows-server/storage/refs/refs-overview).

**Arranque (512 B, copia al final):** 3 `"ReFS"`; 16 `"FSRS"`; 24 sectores u64; 32 bytes/sector; 36 sectores/cluster; 40 versión mayor; 41 menor; 56 serie; 64 tamaño de contenedor (0 antes de 3.4).

**Cadena:** superbloque `SUPB` → dos referencias a checkpoint `CHKP` → válido (checksum) con mayor reloj → raíces de árboles "Minstore" (`MSB+`): 0 tabla de objetos, 7 tabla de contenedores (8 copia). Cabecera de página v3 de 80 B con firma, relojes, 4 números de bloque e id de tabla. Referencia de página: 4 LCN + tipo y valor de checksum (CRC32-C o CRC-64; SHA-256 en volúmenes recientes). Raíz de directorio: objeto `0x600`; subdirectorios `0x701+`.

**Direcciones virtuales (3.x):** salvo las de las raíces 7, 8 y 12, los LCN son virtuales:
```
físico = inicio[vlcn >> bits(cpc)] + (vlcn & (cpc - 1))     # cpc = clusters por contenedor, bits = log2(cpc)+1
```
Un parser que no traduzca lee basura con checksums que fallan.

**Factibilidad.**

| Nivel | Qué da | Juicio |
|---|---|---|
| Detectar y decir la versión | Mensaje útil + `refsutil salvage -m` ([Microsoft](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/refsutil-salvage)) | Hacer ya |
| Carving de firmas | Archivos contiguos | Gratis con el motor común (integrity streams no impide) |
| Barrido de páginas `MSB+` + tabla de contenedores | Nombres y extensiones, incluidos antiguos (copy-on-write). Prade: 22 % y 23 % de recuperación en su evaluación de 3.4 (03 §4) | 1.x |
| Árbol vivo con varias versiones | Listado completo | 1.x, coste alto |

ReFS no es arrancable ni admitido en medios extraíbles según Microsoft (tabla de la visión general). Con *integrity streams* hay CRC por cluster: permite marcar **Verificado** con suma real.

---

## 8. RAID por hardware y sin metadatos

### 8.1 Metadatos conocidos

- **SNIA DDF** ([especificación 1.2](https://www.snia.org/sites/default/files/SNIA-DDFv1.2.pdf)): cabecera ancla en el **último bloque**; big-endian; firma `0xDE11DE11`; apunta a cabeceras primaria y secundaria; registros de configuración (firma `0x88888888`; `0xEEEEEEEE` es la de datos de disco físico) con `Strip_Size` = 2ⁿ·512, `Primary_Element_Count`, secuencia de discos y bloque inicial de cada uno; el nivel se define con PRL/RLQ. util-linux también mira 257 sectores antes del final [vía buscador].
- **Intel IMSM (RST)** ([super-intel.c](https://github.com/md-raid-utilities/mdadm/blob/main/super-intel.c)): metadatos cerca del final, firma `"Intel Raid ISM Cfg Sig. "`; ancla con nº de discos y volúmenes, generación y tabla de discos (serie); cada volumen: `pba_of_lba0`, `blocks_per_strip`, `raid_level`, `num_members`, `disk_ord_tbl`. Sector exacto del ancla (penúltimo) **[sin verificar]**.
- Metadatos propietarios (HP Smart Array, algunos Adaptec/LSI antiguos, cajas USB de dos bahías): sin especificación **[sin verificar]**. Que los Dell PERC usen DDF **[sin verificar]**.

Requisito previo: el usuario debe leer los discos **individualmente** (HBA/SATA en modo AHCI, o imágenes). Blueless no puede saltarse la controladora.

### 8.2 Detección de parámetros

Referencia: Zoubek, Seufert y Dewald, *Generic RAID Reassembly using Block-Level Entropy*, DFRWS EU 2016 ([diapositivas](https://ernw.de/download/DFRWS-EU-2016-Forensic-RAID-Recovery-Slides.pdf)). Su método: entropía por bloques de 512 B; saltos bruscos entre bloques consecutivos caen en múltiplos del chunk; el bloque de mayor entropía de cada fila suele ser la paridad; la posición de los datos previos a la paridad da la rotación. Evaluado con 38 arrays; falló en un caso de orden (RAID0, archivos pequeños, chunk grande). No sirve sobre discos cifrados. Evaluar su herramienta solo como comparación.

Diseño propuesto (**[sin verificar]**, propio): generar hipótesis y **puntuarlas con las estructuras del sistema de archivos**, que es más fuerte que la entropía.

```
0. Metadatos (md, DDF, IMSM, LDM, LVM, SS). Si hay y son coherentes, fin.
1. Nivel: muestrear M filas (en zonas no vacías)
     espejo:  dos discos iguales         paridad: XOR de todos == 0  (RAID5; RAID6 exige además Q)
2. Desplazamiento de datos δ y chunk C:
     buscar en cada disco GPT/MBR, arranques NTFS/ext/XFS, registros "FILE" (NTFS), grupos de bloques ext;
     los registros MFT traen su número: la secuencia número→(disco, posición) fija C, orden y δ directamente
     C ∈ {4K, 8K, …, 2M}
3. Orden y layout: N! órdenes × layouts; podar:
     disco 0 = el que tiene la tabla/arranque; continuidad de números MFT entre chunks
4. Puntuación = registros MFT/inodos consecutivos + checksums de metadatos + validadores (JPEG/PNG/ZIP) que cruzan chunks
5. Disco ausente (RAID5) y disco atrasado: repetir excluyendo cada uno; gana la mayor puntuación en archivos recientes
6. Mostrar las 3 mejores con su evidencia; el usuario confirma viendo archivos; nunca escribir en los discos
```

Puntuar con muestras (unos cientos de MiB), no el disco entero.

---

## 9. NAS (Synology, QNAP y genéricos Linux)

Se resuelven con las capas anteriores: `disco → GPT → md → [LVM → [thin]] → [LUKS] → ext4 / Btrfs`.

**Synology.** La [guía oficial](https://kb.synology.com/en-global/DSM/tutorial/How_can_I_recover_data_from_my_DiskStation_using_a_PC) usa un PC con Linux y no vale para volúmenes con caché SSD de lectura-escritura [vía buscador]: **los datos pueden estar en la caché**; exigir también el SSD o avisar. SHR = varios arrays md de distinto tamaño unidos por LVM [vía buscador, *comercial*]. Particiones de sistema y swap en md0/md1 **[sin verificar]**. Un [script comunitario](https://github.com/007revad/Synology_Recover_Data) indica que algunas versiones recientes de mdadm no aceptan la ubicación del superbloque de DSM y que hace falta un Btrfs compatible con Synology [vía buscador]: DSM se aparta del formato estándar en detalles; **probar con discos reales**, no asumir.
Cifrado: carpetas compartidas con eCryptfs (por archivo) y, desde DSM 7.2, volúmenes LUKS `aes-xts-plain64` con clave de recuperación [vía buscador, [Elcomsoft](https://blog.elcomsoft.com/2023/06/volume-encryption-in-synology-dsm-7-2-luks-with-questionable-key-management/)]; la clave de recuperación va codificada en base64. eCryptfs no es un `BlockSource`: es una capa sobre archivos, fuera de este documento.

**QNAP.** QTS: md + LVM + ext4; QuTS hero: ZFS (ver 14) [vía buscador]. Las fuentes se contradicen sobre si el LVM es estándar; hay informes de que usa un LVM modificado que las herramientas normales no abren ([linux-lvm](https://listman.redhat.com/archives/linux-lvm/2017-June/024166.html) [vía buscador]). Tratar LVM de QNAP como **no soportado hasta probarlo**; md y el carving sí funcionan.

**Windows y discos de NAS:** Windows ofrecerá "inicializar" o "formatear". La pantalla de Blueless debe decir **no**, y RS-02 debe contar todos los miembros como origen.

---

## 10. Volúmenes cifrados abiertos con la clave del dueño

`Crypt` descifra en lectura, en memoria. Sin salida a disco salvo los archivos que el usuario recupera. Claves en memoria borradas al cerrar (`zeroize`), jamás en sesión, registro, informe ni argumentos de línea de comandos (pedir por consola o GUI).

### 10.1 BitLocker

Formato: [libbde](https://github.com/libyal/libbde/blob/main/documentation/BitLocker%20Drive%20Encryption%20(BDE)%20format.asciidoc) (firma y offsets de metadatos en 05 §9.1).

- Métodos: `0x8000/1` AES-CBC 128/256 + Elephant; `0x8002/3` AES-CBC; `0x8004/5` AES-XTS 128/256.
- Protectores: `0x0000` clave en claro (suspendido), `0x0800` clave de recuperación, `0x2000` contraseña, `0x0200` archivo .BEK. TPM (`0x0100`, `0x0500`): no se puede sin el equipo original; pedir la clave de recuperación.
- Clave de recuperación: 8 grupos de 6 dígitos, cada uno divisible entre 11 → cociente u16 → 128 bits. Estirado: SHA-256 en bucle de 1 048 576 vueltas sobre {último hash, hash inicial, sal, contador}. Contraseña: UTF-16LE y doble SHA-256 como hash inicial. La clave estirada abre la VMK (AES-CCM) y esta la FVEK.
- IV: XTS = número de sector; CBC = offset en bytes cifrado con AES-ECB.
- **Cabecera reubicada:** los primeros sectores lógicos se leen (descifrados) desde el offset indicado en los metadatos; las zonas de metadatos FVE no son datos. Sin esto NTFS no aparece.
- Metadatos dañados: hay 3 copias; si fallan las tres hace falta el *key package* ([repair-bde](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/repair-bde), que además **sobrescribe el destino**).
- Cifrado parcial o conversión a medias: el volumen mezcla claro y cifrado según el tamaño cifrado de la cabecera **[sin verificar]**: probar.

### 10.2 LUKS

[LUKS1](https://www.kernel.org/pub/linux/utils/cryptsetup/LUKS_docs/on-disk-format.pdf), [LUKS2](https://gitlab.com/cryptsetup/LUKS2-docs). Big-endian.

- LUKS1: 0 `LUKS\xBA\xBE`; 6 versión 1; 8 cipher-name[32]; 40 cipher-mode[32]; 72 hash[32]; 104 payload-offset (sectores); 108 key-bytes; 112 digest[20]; 132 sal[32]; 164 iteraciones; 168 uuid[40]; 208 ocho ranuras de 48 B {activo, iteraciones, sal[32], offset de material, stripes}. Apertura: PBKDF2 → descifrar material → AF-merge → comprobar digest.
- LUKS2: cabecera binaria de 4096 B (magia, versión 2, `hdr_size`, `seqid`, `csum_alg`, sal, uuid, `hdr_offset`, checksum) + JSON (`keyslots`, `segments`, `digests`). Secundaria con `SKUL\xBA\xBE` en 0x4000, 0x8000, … 0x400000; gana la de mayor `seqid` con checksum válido. Argon2i/id o PBKDF2. Segmento: `offset`, `iv_tweak`, `sector_size`, `encryption`.
- El material de claves **no tiene copia**: si se pisó, ni con la contraseña (salvo copia de cabecera del usuario; admitir cabecera separada).
- `aes-xts-plain64`: IV = contador de sectores de 512 B aun con sector de 4096, salvo opción `iv_large_sectors` **[sin verificar]**.
- Integridad (dm-integrity) y reencriptado a medias: detectar y rechazar.

### 10.3 VeraCrypt / TrueCrypt

[Especificación](https://veracrypt.jp/en/VeraCrypt%20Volume%20Format%20Specification.html), [esquema](https://veracrypt.jp/en/Encryption%20Scheme.html), [derivación](https://veracrypt.jp/en/Header%20Key%20Derivation.html).

- **No hay firma en claro:** el usuario tiene que decir que es VeraCrypt.
- Cabecera: sal[64] + 448 B cifrados; tras descifrar: `"VERA"` en 64, tamaño de volumen en 100, inicio del área en 108, tamaño cifrado en 116, sector en 128, CRC32 de 256–511 en 72 y de 64–251 en 252, claves en 256–511.
- Copias: oculta en 65536; respaldo en `fin - 131072` (oculto en `fin - 65536`). Sistema cifrado: cabecera en el último sector de la primera pista.
- Apertura: probar KDF (PBKDF2 SHA-512/256, BLAKE2s, Whirlpool, Streebog; Argon2id) × cifrado. Es probar **algoritmos**, no contraseñas. Iteraciones sin PIM: 500 000 (sistema con SHA-256/BLAKE2s/Streebog: 200 000); con PIM: `15000 + PIM·1000` (sistema no SHA-512/Whirlpool: `PIM·2048`). Pedir PIM y algoritmo si se conocen: evita esperas largas.
- Número de unidad XTS = offset absoluto en el contenedor / 512 **[sin verificar]**.
- Volumen oculto: solo se abre si el usuario da su contraseña. Blueless no busca ni afirma la existencia de volúmenes ocultos. **Carving sobre el espacio libre del volumen exterior no detecta nada del oculto**, y recuperar no lo daña (no se escribe).

### 10.4 Implementación

Criptografía: solo RustCrypto (`aes`, `xts-mode`, `ccm`, `sha2`, `pbkdf2`, `argon2`, …; licencias MIT/Apache **[sin verificar crate a crate]**). Nunca cifrado propio.

Crates que ya hacen la capa (versiones del 2026-11-12, **muy recientes, sin historial**; usar como oráculo y evaluar después):

| Crate | Licencia | Nota |
|---|---|---|
| [`luks-core`](https://docs.rs/crate/luks-core/latest) 0.2.0 | Apache-2.0 | LUKS1/2, solo `aes-xts-plain64` |
| [`bitlocker-core`](https://docs.rs/crate/bitlocker-core/latest) 0.4.0 | **sin confirmar** (insignia Apache-2.0) | No descifra AES-256 con Elephant |
| [`veracrypt-core`](https://docs.rs/crate/veracrypt-core/latest) 0.3.0 | Apache-2.0 | Sin Argon2id ni BLAKE2s en su lista |

En Windows, la vía barata para BitLocker sigue siendo escanear el volumen ya desbloqueado (05 §9.3).

---

## 11. Detección (lo primero que hay que implementar)

Antes de tratar cualquier disco como volumen simple:

| Señal | Dónde |
|---|---|
| md | `FC 4E 2B A9` en sector 0, 8, o las posiciones finales de 1.0 / 0.90 |
| LVM | `LABELONE` en sectores 0–3 |
| LDM | MBR tipo 0x42, GUID GPT, `PRIVHEAD` en sector 6 |
| Storage Spaces | GUID GPT, `SPACEDB ` |
| DDF / IMSM | último sector / cerca del final |
| LUKS | `LUKS BA BE` |
| BitLocker | `-FVE-FS-`; To Go: GUID en offset 424 |
| ReFS | `ReFS` en 3 + `FSRS` en 16 |
| Volumen rayado sin metadatos | arranque NTFS cuyo tamaño declarado supera al disco/partición |

Los metadatos **al final** mandan sobre un sistema de archivos visible al principio: el primer disco de un RAID muestra un arranque NTFS perfectamente válido.

## 12. Casos de prueba

Imágenes generadas en una VM, con manifiesto SHA-256. `mdadm`, `lvm`, `cryptsetup` en Linux; LDM, Storage Spaces, ReFS y BitLocker desde Windows con VHDX.

| ID | Caso | Esperado |
|---|---|---|
| V-01 | md 0.90, 1.0, 1.1, 1.2 en RAID1, sobre disco y partición | Detectado; ningún miembro tratado como disco suelto sin aviso |
| V-02 | md lineal, 0 (discos desiguales, ambos layouts), 10 near/far/offset | Hashes iguales |
| V-03 | RAID5/6 en cada layout, chunks 4K–1M; con 1 y 2 miembros quitados | Hashes iguales; rangos reconstruidos marcados |
| V-04 | RAID5 con un miembro atrasado (`events` menor) | No se mezcla; hipótesis aparte |
| V-05 | RAID5 con superbloques a cero, orden de entrada barajado; NTFS y ext4; archivos grandes y solo pequeños | Hipótesis correcta entre las 3 primeras o "no se puede decidir"; nunca una incorrecta como segura |
| V-06 | LVM lineal en 2 PV, striped, raid1, LV borrado, anillo que ha dado la vuelta | Hashes; LV borrado hallado mientras sus metadatos existan |
| V-07 | Thin con snapshot | Fase posterior |
| V-08 | LDM spanned, striped, mirror, RAID5; MBR y GPT; falta un disco | Hashes / hueco declarado |
| V-09 | Storage Spaces simple, mirror, paridad, thin; pool con caché sucia | Detectado; luego hashes |
| V-10 | ReFS 3.4/3.7/3.14, 4K y 64K, con borrados y formateo | Detectado con versión |
| V-11 | LUKS1, LUKS2 (Argon2id, 4096), cabecera primaria dañada, contraseña errónea | Abre con la secundaria; error claro |
| V-12 | BitLocker XTS y CBC, contraseña y recuperación, suspendido, cifrando a medias, To Go | Hashes; To Go no aparece como FAT normal |
| V-13 | VeraCrypt normal, cascada, PIM, oculto, cabecera primaria dañada | Hashes |
| V-14 | Apilado completo md5 → LVM → LUKS → ext4; imagen Synology y QNAP reales | Hashes |
| V-15 | Metadatos hostiles: chunk 0, 2³¹ discos, extensiones solapadas, offsets fuera, JSON gigante, iteraciones/memoria KDF absurdas | Error controlado, límites; *fuzzing* |
| V-16 | Auditoría: ninguna clave en sesión, registros ni informes; handles solo lectura | Pasa |

## 13. Incongruencias con 03, SPEC.md y `crates/core`

Revisado el código tal como estaba el 2026-12-26. Ordenadas por gravedad.

1. **Miembro de RAID tratado como disco suelto.** `diagnose` (lib.rs:215-224) acepta un sistema de archivos en el offset 0 sin mirar metadatos al final. El disco 0 de un RAID0 se escanearía como NTFS normal y `recover` escribiría archivos entrelazados mal como "probable", sin aviso. Solución barata: §11, o al menos avisar si el tamaño del BPB supera la fuente.
2. **Se pierde el final del dispositivo.** `probe_len` (lib.rs:47-69) devuelve múltiplos de 4096: hasta 3584 bytes finales desaparecen en discos cuyo tamaño no lo es. Ahí viven el ancla DDF, GPT de respaldo, copias LDM, y la posición de md 1.0/0.90 depende del tamaño exacto. 05 §18.3 ya pide `IOCTL_DISK_GET_LENGTH_INFO`.
3. **"Cero" y "no leído" se confunden.** `ntfs::scan_records` rellena con ceros los sectores ilegibles (ntfs.rs:238-243) y `BlockSource::read_at` devuelve solo `io::Result<()>`, contra SPEC §6. Además falta `sector_size()`, que piden SPEC §6, 03 (implicación 1) y 05 §18.1. Sin esto no hay RAID degradado.
4. **`diagnose` aborta entero por un sector ilegible** (`?` en `volume`/`read_sector`), contra 03 (implicación 2).
5. **BitLocker To Go se identifica como FAT** (`identify`, lib.rs:134 mira `FAT32` en 82): 05 §9.1 avisa que hay que comprobar el GUID. BitLocker y ReFS salen como "Unknown", aunque RF-03 pide diagnosticar BitLocker en 0.1.
6. **El tipo de partición se descarta** (GPT y MBR): no se pueden reconocer md, LVM, LDM ni Storage Spaces; `0x42` (LDM) se trata como partición corriente.
7. **03 §7.3 y §"Fuentes que fallaron" quedan desfasados** en Storage Spaces y ReFS: ya hay un proyecto en Rust (GPL-2.0) que declara leer ambos (§6, §7). Sigue sin haber opción MIT/Apache.
8. **03 §4** dice que libfsrefs "solo lee ReFS 1"; su documento de formato describe también v3. No se comprobó qué implementa la biblioteca: **[sin verificar]**.
9. **SPEC no menciona LUKS ni VeraCrypt**, ni asigna versión a abrir BitLocker con clave ("Solo desbloqueado o con la clave | 0.1 (volumen desbloqueado)"). 05 §9.3 declara el descifrado propio "fuera de alcance". Decidir: propongo 0.1 = desbloqueado por Windows; 0.4 = `Crypt` con clave, junto a NAS.
10. **SPEC §2/§12 no menciona LDM** y sitúa ReFS y Storage Spaces en 1.x sin decir que la **detección** debe estar en 0.1.
11. **SPEC §8 no guarda ensamblajes.** Falta algo como `assembly(source_id, kind, params, score)` y `assembly_member(assembly_id, member_source_id, position, data_offset)`. Y un requisito de seguridad: claves y contraseñas no se persisten.
12. **RS-02 con varias fuentes:** `same_drive` (main.rs:59-75) recibe un solo origen; con arrays hay que comprobar todos los miembros (incluidas imágenes alojadas en el disco destino o viceversa).
13. **SPEC §4 "el usuario no elige modos técnicos"** choca con confirmar hipótesis de RAID: confirmarlas enseñando archivos de muestra, no parámetros.
14. **05 §11.3 (diagnóstico de RAW)** debe empezar por "¿es miembro de un conjunto?" antes de BitLocker y arranque.

## 14. Pendiente antes de programar

- Leer el formato de árbol B de `persistent-data` (thin) y el parser de segmentos `striped` de LVM.
- Confirmar con imágenes: offsets LVM y su CRC, `layout` de RAID10, rotación RAID5 de LDM, IV de LUKS con sector 4096 y de VeraCrypt.
- Conseguir discos reales de Synology y QNAP (o DSM virtual) antes de prometer NAS.
- Storage Spaces y ReFS: crear pools propios y contrastar la descripción GPL antes de fiarse.
- No encontrado: especificación oficial de Storage Spaces, ReFS o LDM; documentación de los cambios de LVM de QNAP; `libvsldm` (su documento de formato no se localizó).
