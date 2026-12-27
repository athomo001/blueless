# 04 — Carving y reensamblado de archivos fragmentados

Referencia para implementar dentro de meses. Investigado el 2026-12-26; segunda ronda el mismo día (leídos: Garfinkel 2007, vdM-NTFS, vdM24, ITU T.81, ISO 32000-1, APPNOTE 6.3.11, PNG 3ª ed.).

**Cómo leer las marcas**
- `[Clave]`: enlace a la fuente (lista al final).
- `[resumen]`: la fuente no se pudo abrir; el dato viene del resumen que dio el buscador. Releer antes de depender de él.
- `[sin verificar]`: viene de memoria. Comprobar contra la especificación o una muestra real.
- `[propuesta]`: decisión de diseño para Blueless, no un hecho publicado. Los umbrales y pesos no están medidos.

**Regla de licencias.** Blueless es MIT/Apache-2.0. PhotoRec/TestDisk (GPL-2.0, [testdisk]), untrunc (GPL-2.0, [untrunc]), Scalpel3 (GPLv3, [Scalpel3]) y `canon_cr3` (GPL-3.0, [cr3]) **no se copian ni se traducen**. De ellos solo se toman hechos de formato e ideas descritas en prosa, y se implementa desde la especificación.

---

## 1. Qué dice la evidencia

### 1.1 Cuánto se fragmenta de verdad (NTFS)

Estudio de 220 portátiles Windows (datos 2018–2019) [vdM-NTFS]. Porcentaje de archivos fragmentados entre los que ocupan 2 o más bloques:

| Extensión | % fragmentado | Extensión | % fragmentado |
|---|---|---|---|
| jpg | 3,1 | docx | 6,2 |
| jpeg | 8,7 | xlsx | 4,1 |
| png | 3,1 | pdf | 8,1 |
| raw | 1,2 | zip | 11,2 |
| mp4 | 6,5 | sqlite | 27,8 |
| mov | 4,4 | pst | 35,8 |

(Tabla 3 de [vdM-NTFS], columna *def. IV*, verificada contra la página del PDF.)

- Media global de fragmentados (≥2 bloques): 4,4 %; **el 46,4 % de los fragmentados está fuera de orden** (el segundo fragmento puede estar *antes* en disco) [vdM-NTFS].
- Los archivos grandes se fragmentan más y en más trozos [vdM-NTFS].
- En archivos bifragmentados en orden aparecen picos de hueco en potencias de 2 (en bloques) [vdM-NTFS].
- Garfinkel 2007 (>300 discos usados de 1998–2006) daba tasas mucho mayores: JPEG 16 %, DOC 17 %, PST 58 %; 6 % de todos los archivos [G07]. En sus volúmenes NTFS, 12,2 % según el recálculo de [vdM-NTFS].
- En bifragmentados, los huecos más repetidos son 4096, 8192 y 16 384 bytes [G07].
- **No hay en estas fuentes cifras para tarjetas SD de cámaras, GoPro o DVR.** No extrapolar.

### 1.2 Líneas de trabajo

| Trabajo | Idea | Límite |
|---|---|---|
| Validación rápida de objetos + *bifragment gap carving* (BGC), Garfinkel 2007 | Con cabecera y pie encontrados, probar tamaños de hueco g = 1, 2, … y todas las posiciones coherentes hasta que el validador acepte [G07] | 2 fragmentos en orden; O(n²) por archivo, O(n⁴) para todos los de un tipo; el decodificador JPEG puede tragar sectores ajenos antes de fallar [G07] |
| Grafo y *Parallel Unique Path*, Memon y Pal 2006 | Reensamblado como *k* caminos disjuntos en un grafo de bloques; pesos por continuidad de píxeles en la unión; heurísticas voraces `[resumen]` [Memon06] | El problema exacto no es polinomial; coste al menos cuadrático en bloques `[resumen]` [Memon06] |
| SmartCarving + prueba secuencial de hipótesis (SHT), Pal, Sencar y Memon 2008 | Preproceso → agrupado por tipo → reensamblado; la SHT decide bloque a bloque dónde se rompe el archivo, con una razón de verosimilitud y dos umbrales `[resumen]` [Pal08] | Estadístico; pensado para contenido con continuidad (imagen, texto) `[sin verificar]` |
| Validador determinista JPEG, van der Meer et al. 2024 | Errores de Huffman y desbordamiento de coeficientes: punto de rotura dentro de 4 KiB en 99,997 % (baseline), peor caso 99,4 % [vdM24] | Medido contra datos **aleatorios** tras el corte, no contra otro JPEG [vdM24] |
| Scalpel3, 2026 | Validadores por formato con `validates_to`, bloques "cubiertos" por archivos ya validados, CRC de PNG como ecuación [Scalpel3] | GPLv3, C, Linux/macOS [Scalpel3] |

### 1.3 Lecciones que condicionan el diseño

1. El validador debe devolver **hasta qué byte es válido**, no un booleano [vdM24] [Scalpel3].
2. Quitar los bloques de archivos ya validados vuelve contiguos otros archivos que parecían fragmentados: repetir pasadas [Scalpel3].
3. Recuperar primero lo fácil; lo fragmentado después, con presupuesto de tiempo [Scalpel3].
4. Los formatos con suma de control se reensamblan muy bien; JPEG mal en fuera de orden. Scalpel3 recuperó exactos con huecos todos los JPEG/PNG/GIF fragmentados (13 510), pero con huecos + desorden solo 186–192 de 999 JPEG frente a ≥5217 de 5263 PNG (corpus sintético, bloques de 16 KiB, máquina de 96 núcleos) [Scalpel3].
5. "Decodifica sin error" no significa "correcto": una continuación equivocada puede decodificar muchos bytes [Scalpel3].

---

## 2. Arquitectura de reensamblado como grafo `[propuesta]`

### 2.1 Modelo

- **Nodo:** un bloque del tamaño de cluster (o sector si no se conoce la geometría; ver SPEC §10) o una *tirada* de bloques que ya valida junta.
- **Arista u→v:** "v puede seguir a u en el archivo F". Se genera perezosamente, nunca el grafo completo.
- **Solución:** un camino desde un nodo cabecera hasta un estado donde el validador dice "completo". Varios archivos = caminos disjuntos (cada bloque pertenece a uno) [Memon06].

Coste de arista, en este orden (cortar en cuanto falle):
1. **Filtro duro:** bloque libre según `$Bitmap` / Allocation Bitmap si se conoce; no cubierto; no todo ceros salvo que el formato lo admita.
2. **Filtro barato:** clase del fragmento compatible (§4).
3. **Validador incremental:** clona el estado del parser, alimenta v, mira `validates_to`.
4. **Puntuación:** evidencia específica (CRC exacto, contador secuencial, offset declarado, continuidad de píxeles) + previo de posición (contiguo > hueco potencia de 2 > hueco corto hacia delante > hueco largo > hacia atrás) [vdM-NTFS].

### 2.2 Interfaz

```rust
enum Verdict {
    NeedMore { validates_to: u64 },
    Complete { len: u64 },
    Invalid  { validates_to: u64, why: Reason },
}
trait StreamValidator: Clone {          // Clone = punto de control para retroceder
    fn feed(&mut self, block: &[u8]) -> Verdict;
}
```

`Clone` es lo que hace viable el retroceso: no revalidar desde el byte 0 en cada candidato. Las bibliotecas de decodificación habituales no exponen este estado, así que JPEG y H.264 necesitan parser propio `[sin verificar]`.

### 2.3 Búsqueda, por fases

| Fase | Qué hace | Cuándo |
|---|---|---|
| F0 Metadatos | Extents de MFT/exFAT aunque estén borrados. Es la solución a la fragmentación cuando sobreviven | Siempre primero |
| F1 Contiguo | Cabecera + validar hacia delante; marcar bloques cubiertos; repetir hasta que no haya cambios | Siempre |
| F2 Restricciones exactas | Índices internos (ZIP central, xref de PDF, `stco`, TIFF offsets, CRC de PNG) fijan dónde va cada bloque | Formatos con índice |
| F3 BGC | Romper en `validates_to`, probar huecos de 1..G bloques, ordenados por el previo | Cabecera y pie conocidos |
| F4 Búsqueda en haz | Extender camino con los k mejores candidatos, retroceder, admite desorden | Bajo demanda, con presupuesto por archivo |

F3: con punto de ruptura `b` acotado por `validates_to`, probar los pares (último bloque del frag. 1 ∈ [b−δ, b], inicio del frag. 2). El validador puede dar la última posición buena un poco antes o algunos KiB después del corte real [vdM24], así que δ no puede ser 0.

Limitar G (p. ej. 10 MB) y el tiempo por archivo. Mostrar "Parcial" con el prefijo válido mientras F4 sigue.

---

## 3. Formatos

Cada ficha: firma · estructura · validación · punto de fragmentación · reparación.

### 3.1 JPEG

- **Firma:** `FF D8` (SOI) … `FF D9` (EOI) [vdM24].
- **Estructura:** segmentos APPn, DQT, DHT, SOF0 (baseline) / SOF2 (progresivo), DRI, SOS, datos entrópicos, RST0–7, EOI [vdM24]. Dentro de los datos, `FF` se escribe `FF 00` [T81 F.1.2.3]. Exif APP1 suele incluir una miniatura JPEG completa con su propio SOI/EOI [vdM24]: **el primer `FF D9` puede no ser el final**; saltar segmentos por su longitud.
- **Validación** (algoritmo publicado en [vdM24]; implementación de referencia Apache-2.0 [jpeg-fragments]):
  1. Reconstruir tablas de Huffman desde DHT.
  2. Decodificar MCU a MCU sin IDCT. Error si ningún código casa dentro de la longitud máxima.
  3. Error si el índice de coeficiente pasa de 64 (o de `Se` en progresivo). Es la comprobación que dispara primero en ~73 % de los casos.
  4. Progresivo: rangos espectrales coherentes entre SOS; en AC de refinamiento, un coeficiente nuevo tiene nibble bajo (SSSS) = 1 [T81 G.1.2.3]. **Cuidado:** el pseudocódigo de [vdM24] da error si el nibble no es 1, pero T.81 también permite ZRL y EOBn (SSSS = 0). Implementar: SSSS > 1 es error; SSSS = 0 es ZRL (RRRR = 15) o EOBn.
  5. RST en secuencia 0–7; fuera de orden implica fragmentación `[resumen]` [US10037476].
  6. Completo solo si el número de MCU cuadra con SOF y llega EOI `[sin verificar]` (EOI exigido en [Scalpel3]).
- **Punto de fragmentación:** `validates_to`. Mediana 131 bytes tras el corte; 99,9 % < 2,2 KiB (baseline). Con tablas Huffman de códigos largos empeora (99,41 % dentro de 4 KiB; todos dentro de 32 KiB) [vdM24].
- **Lo que no detecta:** unir con otro JPEG de la misma cámara (tablas iguales). Añadir: diferencia entre filas de píxeles a ambos lados de la unión y saltos de DC (color/brillo) [vdM24] [Scalpel3] [Memon06].
- **Pistas:** restart markers solo en ~1 % de los JPEG del corpus Wikimedia [vdM24] (en cámaras puede ser distinto: medirlo); permiten resincronizar [Scalpel3] y colocar fragmentos huérfanos `[resumen]` [US10037476]. La miniatura sirve de referencia visual para comprobar la foto reconstruida (trabajo de Birmingham et al., citado en [vdM24]).
- **Reparación:**
  - Truncado: decodificar hasta donde llegue, rellenar en gris y añadir EOI `[sin verificar]`. Guardar como `_reparado`, nunca sustituir.
  - Sin cabecera: se puede tomar de otra foto de la misma cámara (mismas tablas) y decodificar desde el primer RST [UMass]; Uzun y Sencar infieren tablas y submuestreo (citado en [vdM24]).
  - Siempre ofrecer extraer la miniatura/preview embebida como último recurso.

### 3.2 PNG

- **Firma:** `89 50 4E 47 0D 0A 1A 0A` [PNG].
- **Estructura:** chunks `longitud(4) | tipo(4) | datos | CRC(4)`; CRC sobre tipo+datos; IHDR primero, IDAT consecutivos, IEND último; los IDAT concatenados forman un flujo zlib [PNG].
- **Validación:** CRC por chunk, orden, inflate sin error y filtros de línea válidos [PNG] [Scalpel3].
- **Punto de fragmentación:** primer error de inflate o CRC fallido. Guardar el CRC parcial por bloque permite localizar el último bloque coherente [Scalpel3].
- **Reensamblado por CRC:** CRC32 es lineal en GF(2). Si falta **un** bloque dentro de un chunk, se puede calcular qué CRC debe tener y buscarlo en una tabla hash de CRC de bloques libres; con varios huecos, *meet-in-the-middle*. Verificar siempre después con inflate, porque 32 bits colisionan [Scalpel3]. Implementar desde la teoría de CRC, no desde su código.
- **Reparación:** truncado → conservar las líneas descomprimidas y reescribir IDAT/IEND con CRC nuevos `[sin verificar]`.

### 3.3 ZIP y OOXML (docx, xlsx, pptx)

- **Firmas** [APPNOTE]: local `PK 03 04`, descriptor `PK 07 08` (opcional), directorio central `PK 01 02`, EOCD `PK 05 06`, EOCD64 `PK 06 06`, localizador `PK 06 07`.
- **Estructura:** entradas (cabecera local + datos) → directorio central → EOCD. El central repite CRC, tamaños y **offset relativo de cada cabecera local**; el bit 3 de flags mueve CRC y tamaños a un descriptor tras los datos [APPNOTE].
- **Validación:** localizar EOCD, recorrer el central, contrastar cada cabecera local [Scalpel3]; descomprimir y comprobar CRC32 por entrada. OOXML: `word/`, `xl/workbook`, `ppt/slides` [Scalpel3].
- **Punto de fragmentación:** `posición_encontrada_del_EOCD − (offset_CD + tamaño_CD)` indica cuánto sobra por huecos `[propuesta, derivada de APPNOTE]`. Cada entrada tiene offset esperado: la primera cabecera que no está donde dice acota el salto; dentro de una entrada, falla deflate o CRC.
- **Reensamblado:** F2. Las cabeceras locales halladas en disco se emparejan por nombre + CRC + tamaño con el directorio central, lo que las coloca aunque estén en desorden `[propuesta]`.
- **Reparación:** sin EOCD, recorrer cabeceras locales y reconstruir el central `[sin verificar]`; salvar las entradas sanas una a una. En docx con `word/document.xml` roto, extraer al menos el texto y `word/media/` `[sin verificar]`.

### 3.4 DOC/XLS/PPT antiguos (OLE / Compound File)

- **Firma:** `D0 CF 11 E0 A1 B1 1A E1` [CFB].
- **Estructura:** cabecera de 512 bytes con versión 3 (sectores 512) o 4 (4096), número de sectores FAT, primer sector de directorio, MiniFAT y DIFAT con las 109 primeras posiciones de FAT [CFB].
- **Validación:** campos fijos de cabecera [CFB]; cadenas FAT sin ciclos ni cruces y directorio legible `[sin verificar]`.
- **Fragmentación:** la FAT interna describe el orden lógico, no el físico; tamaño ≈ (mayor sector usado + 1) × tamaño, +1 por la cabecera. El bloque equivocado se nota donde debería haber un sector FAT/directorio y no lo hay `[sin verificar]`.
- **Reparación:** extraer streams sanos `[sin verificar]`. No se encontró literatura específica de carving de CFB.

### 3.5 PDF

- **Firma:** `%PDF-1.N` (N = 0–7) … `%%EOF`; final con `startxref` + offset + `%%EOF` [PDF32000 §7.5.2, §7.5.5].
- **Estructura:** cabecera, objetos, tabla `xref` (o *xref stream* y *object streams* desde 1.5), trailer; las actualizaciones incrementales añaden secciones al final encadenadas por `Prev` [PDFA] [pypdf].
- **Validación:** seguir `startxref` → xref → cada offset debe empezar con `n g obj` [PDF32000 §7.5.4]; inflar los streams FlateDecode.
- **Varios `%%EOF`:** no cortar en el primero; seguir mientras lo posterior sea una actualización coherente [PDFA].
- **Punto de fragmentación:** primer objeto cuyo offset declarado no coincide; el desplazamiento encontrado da el tamaño del hueco `[propuesta]`. Hay trabajo que usa las xref como anclas y reensambla los streams sin marcadores `[resumen]` [LSU].
- **Reparación:** reconstruir xref escaneando `obj`/`endobj` `[sin verificar]`; salvar objetos de página e imágenes aunque falte el catálogo.

### 3.6 SQLite

- **Firma:** `SQLite format 3\0` (16 bytes) [SQLite].
- **Estructura** (big-endian) [SQLite]: tamaño de página en offset 16 (1 = 65536); contador de cambios en 24; páginas totales en 28, **válido solo si es ≠0 y el contador 24 == offset 92**; freelist en 32/36. Página B-tree: tipo `02/05/0A/0D`, primer freeblock, nº de celdas, inicio de contenido.
- **Validación:** longitud = páginas × tamaño; cada página con tipo válido y punteros dentro de rango; árbol sin ciclos [SQLite].
- **Punto de fragmentación:** un puntero hijo que lleva a una página de tipo incompatible; las claves rowid deben respetar el orden del padre `[propuesta]`. El grafo de punteros permite colocar páginas en desorden. Dado que 27,8 % aparecen fragmentadas [vdM-NTFS], merece estrategia propia.
- **WAL** (`37 7F 06 82/83`): frames con *salts* y checksum acumulativo, orden verificable; journal: `D9 D5 05 F9 20 A1 63 D7` [SQLite].
- **Reparación:** extraer filas página a página aunque el árbol esté roto. Los registros borrados viven en freelist y freeblocks, pero el formato no marca sus límites dentro del freeblock [FQLite] [SQLite]; puede haber falsos positivos. Opción: la extensión oficial *recovery* de SQLite [SQLite-rec] (verificar que `rusqlite` permita compilarla `[sin verificar]`).

### 3.7 MP4 / MOV (ISO BMFF)

- **Firma:** caja `ftyp` (tamaño en 0–3, tipo en 4–7) [MSE] [QTFF]; archivos antiguos MOV pueden no tenerla `[sin verificar]`.
- **Estructura:** cajas `tamaño(4)+tipo(4)`, tamaño 1 → tamaño de 64 bits tras el tipo; 0 → hasta el final, solo en el nivel superior [QTFF]. `moov` contiene por pista `stsd, stts, stsc, stsz, stco/co64`; `mdat` contiene las muestras [cr3] [GPMF]. **Fragmentado:** `ftyp`+`moov` (con `mvex`) y luego pares `moof`+`mdat` [MSE]: cada segmento se indexa solo, mucho más recuperable.
- **Orden típico en cámaras:** `mdat` mientras graba y `moov` al final `[resumen]` [VideoHelp] [DiskTuna].
- **Validación:** tamaños de caja coherentes; todo offset `stco/co64` + `stsz` cae dentro de `mdat`; en H.264/H.265 cada muestra se descompone en NAL con longitud prefijada que suman exactamente el tamaño de la muestra `[sin verificar]`.
- **Punto de fragmentación:**
  - Con `moov`: cada muestra tiene offset y tamaño esperados; la primera que no cuadra marca el salto. El error de cuadre de NAL da la posición del hueco y las muestras posteriores permiten resincronizar y medirlo `[propuesta]`.
  - Sin `moov`: recorrer NAL con un modelo de pista; se rompe donde la longitud es imposible `[propuesta]`.
- **`moov` separado de `mdat`** (fragmentación del final): buscar todos los `moov` huérfanos y puntuar cuántas de sus muestras caen en NAL válidos para cada `mdat` candidato `[propuesta]`.
- **Reparación sin `moov`:** método establecido: archivo de referencia sano de la misma cámara y mismos ajustes; se infieren codec y patrón de muestras [untrunc-fork]. FFmpeg solo no lo reconstruye `[resumen]` [FFmpeg-list]. Sin referencia, generar SPS/PPS candidatos para decodificar H.264: sobre 5115 vídeos y tras 500 intentos, el método publicado decodifica el 96,4 % frente a 91,9 %, 85,9 %, 77,0 % y 40,8 % de los otros cuatro [H264]. El audio necesita su propio detector (no tiene NAL) `[sin verificar]`.

### 3.8 GoPro, drones (DJI)

- GoPro parte grabaciones largas en capítulos: `GX010141.MP4`, `GX020141.MP4`… (capítulo 01, 02; grabación 0141) [GoPro-chap]. Usarlo para agrupar y nombrar.
- La telemetría GPMF es una pista `gpmd` ("GoPro MET") indexada por `stco/stsz`, con registros KLV cuya raíz es `DEVC` [GPMF]. Sirve de **ancla**: `DEVC` aparece intercalado en `mdat` y lleva contadores/tiempos que ordenan fragmentos (`TSMP` [GPMF]; uso para carving `[propuesta]`). Parser MIT/Apache propio o desde `gpmf-parser` (Apache-2.0) [GPMF].
- La cámara escribe a la vez alta y baja resolución (LRV) con clusters intercalados, por eso el carving secuencial falla `[resumen]` [DiskTuna]. Estrategia: separar las dos corrientes por SPS (resolución distinta) y tratar cada una como camino propio `[propuesta]`. La LRV recuperada sirve de guía temporal y de sustituto [DiskDrill].
- DJI: no se encontró fuente técnica. Suponer MP4 H.264/H.265 con `moov` al final y verificarlo con tarjetas reales `[sin verificar]`.

### 3.9 CCTV / DVR

Sistemas propietarios: el carving de MP4 no sirve; hay que leer tramas.
- Detección: leer en offsets 512/1024/2048 las cadenas `HIKVISION@HANGZHOU` o `DHFS4.1` [MDPI-DVR].
- Dahua: trama `DHAV` … pie `dhav`, con canal, número de trama, tamaño, fecha y checksum [MDPI-DVR].
- Hikvision: el paper da magia `0x484B5649`, tipo, tamaño, timestamp y canal [MDPI-DVR]; **contrastar con un disco real** antes de codificarlo. La literatura base describe *Master Sector* e índice `HIKBTREE` [Han15] `[resumen]`.
- Fragmentación: reordenar por (canal, timestamp, nº de trama); hueco si el salto temporal supera 2× el intervalo [MDPI-DVR]. Sus autores reportan 91,8 % de recuperación en 27 discos de laboratorio [MDPI-DVR].
- Exportar a MP4 sin recodificar [MDPI-DVR].

### 3.10 RAW de cámara

| Formato | Base / firma | Validación y fin |
|---|---|---|
| CR3 | ISO BMFF, marca `crx `, `moov` con `uuid` Canon (`CMT1–4`, `THMB`), pistas JPEG + CRX, `co64/stsz`, `uuid` PRVW con JPEG 1620×1080 [cr3] | Como MP4: offsets dentro de `mdat` |
| CR2 | TIFF `II*\0`, IFD en 16, `CR` en offset 8, versión 2.0; offset 12 → IFD del RAW `[resumen]` [PRONOM-CR2] [libopenraw] | Fin = máx(offset+longitud) de todos los IFD |
| NEF, ARW, DNG | TIFF: `II`/`MM`, 42, offset a IFD; `StripOffsets` 273 y `StripByteCounts` 279 [TIFF]; que estos formatos sean TIFF `[sin verificar]` | Igual, incluyendo SubIFD, tiles (324/325) y MakerNotes `[sin verificar]` |
| RAF | Empieza por `FUJIFILMCCD-RAW` `[sin verificar]` | Offsets de JPEG y CFA en cabecera `[sin verificar]` |

- **Fragmentación:** los JPEG embebidos usan el validador de 3.1 y localizan el corte. Los datos sensor sin comprimir no tienen validador (solo continuidad estadística); los comprimidos requieren decodificador específico `[sin verificar]`.
- **Reparación:** extraer el JPEG de vista previa a resolución completa o reducida [cr3].
- Aviso: un TIFF genérico se confunde con RAW; decidir por Make/Model del IFD0 `[sin verificar]`.

### 3.11 Otros (fase posterior)

- **GIF:** `GIF89a`, sub-bloques LZW, trailer `3B` [Scalpel3].
- **MP3:** cadena de cabeceras de trama, sin pie [Scalpel3].
- **AVI/WAV (RIFF):** tamaño en cabecera e índice `idx1` `[sin verificar]`.
- **7z, RAR, PST, PSD:** sin investigar.

---

## 4. Clasificación de fragmentos

- La entropía separa texto/ceros/estructurado de comprimido, **no** distingue JPEG de ZIP, MP4 o cifrado: los tipos de alta entropía son el caso difícil `[resumen]` [LightCNN] y lo recoge [vdM24].
- FiFTy (red compacta, 75 tipos): ~77,5 % medio; referencia anterior 69 % [FiFTy]. En 512 bytes, ~65–76 % según el trabajo `[resumen]` [LightCNN] [NGram]. JPEG-contra-resto ~99 % `[resumen]` [LightCNN].
- Dataset FFT-75: bloques de 512 y 4096, licencia CC BY según IEEE DataPort `[resumen]` [FFT75]; código Apache-2.0 [fifty-repo].

**Recomendación `[propuesta]`:** sin ML al principio. Por bloque: ¿ceros?, entropía, proporción imprimible, histograma de `FF xx` (en datos JPEG casi todo `FF` va seguido de `00` o RST), cuadre de NAL, firmas internas (`DEVC`, `PK`, `obj`). El ML solo podaría candidatos; nunca decide solo. Si llega, inferencia con `tract-onnx` u `ort` (MIT/Apache) [crates].

---

## 5. Confianza `[propuesta]`

No hay métrica publicada calibrada que copiar. Se mantiene la decisión del SPEC §12 (estado + motivos) y se añade **nivel de evidencia**:

| Nivel | Evidencia | Ejemplos | Estado |
|---|---|---|---|
| E4 Criptográfica/CRC total | Sumas cubren todo el contenido y pasan | PNG, ZIP/OOXML | Verificado |
| E3 Estructura + decodificación total | Decodifica entero, sin sumas | JPEG contiguo, MP4 con `moov`, SQLite, PDF | Verificado (formato sin suma: indicarlo) |
| E2 Reensamblado sin suma | Varios fragmentos aceptados por decodificador | JPEG reconstruido | **Probable**, nunca Verificado |
| E1 Parcial | Prefijo válido hasta N | cualquiera | Parcial |
| E0 Solo firma | — | formatos sin validador | Probable |

Ojo: el SPEC §12 da "Verificado" a todo lo que pase validador sin conflicto; para archivos empalmados por Blueless eso es falso positivo seguro en algunos casos (ver 1.3-5).

Datos a guardar por hallazgo: nº de fragmentos, extents, margen de puntuación respecto al 2.º candidato (si es pequeño, ofrecer ambas versiones), bytes validados / tamaño esperado.

**Medición del producto:** por formato y escenario, contra manifiesto de hashes: exactos, parciales, incorrectos, no recuperados (mismo desglose que [Scalpel3]) y **precisión de "Verificado"** = verificados bit a bit iguales / verificados. Esta última es la que no se puede perder.

---

## 6. Crates de Rust

Versión y licencia consultadas en la API de crates.io el 2026-12-26 [crates]. La idoneidad descrita no está probada.

| Uso | Crate (versión) | Licencia | Nota |
|---|---|---|---|
| Firmas | `memchr` 2.8.4, `aho-corasick` 1.1.5 | Unlicense/MIT | |
| Parsing | `nom` 8.0.0, `binrw` 0.15.2 / `zerocopy` 0.8.66 | MIT / MIT / BSD-2 o Apache o MIT | |
| JPEG (decodificar, píxeles) | `zune-jpeg` 0.5.19, `jpeg-decoder` 0.3.2 | MIT/Apache(/Zlib) | El validador incremental es propio |
| PNG, CRC, deflate | `png` 0.18.1, `crc32fast` 1.5.6, `flate2` 1.1.11, `miniz_oxide` 0.9.1 | MIT/Apache(/Zlib) | |
| ZIP, XML, CFB | `zip` 9.10.1, `quick-xml` 0.43.0, `cfb` 0.17.0 | MIT | |
| PDF | `lopdf` 0.48.0, `pdf` 0.10.0 | MIT | |
| MP4 | `re_mp4` 0.6.0, `mp4` 0.14.0 (2023) | MIT | |
| MP4/audio | `mp4parse` 0.17.0, `symphonia` 0.6.1 | MPL-2.0 | Copyleft por archivo; utilizable sin modificar `[sin verificar]` |
| SQLite | `rusqlite` 0.44.0 | MIT | |
| TIFF/Exif | `tiff` 0.11.3, `kamadak-exif` 0.6.2 | MIT / BSD-2 | `nom-exif`: licencia "non-standard", evitar hasta revisar |
| RAW | `rawler` 0.8.0, `rawloader` 0.37.2 | **LGPL-2.1** | No enlazar en el núcleo; con Rust estático complica la distribución `[sin verificar]` |
| Sistemas de archivos | `ntfs` 0.4.0, `exfat` 0.1.0, `fatfs` 0.3.6, `gpt` 4.1.0, `mbrman` 0.7.0 | MIT(/Apache) | Ver si sirven para borrados |
| Otros | `rayon`, `sha2`, `blake3`, `proptest`, `arbitrary` | permisivas | |

LibRaw (C++) es LGPL-2.1 o CDDL `[resumen]` [LibRaw].

---

## 7. Datasets de prueba

| Dataset | Contenido | Licencia / aviso |
|---|---|---|
| DFRWS 2006 [DFRWS06] | Imagen cruda 50 MB sin FS; JPEG, ZIP, HTML, texto, Office fragmentados; disposición publicada; MD5 del zip `bd09d612fc8b3f92662b98f9456f2ada` | Sin licencia declarada: descargar en CI, no redistribuir |
| DFRWS 2007 [DFRWS07] | Más tipos y fragmentación más compleja | Sin licencia declarada |
| NIST CFReDS carving [CFReDS] | 5 familias (gráficos, documentos, archivos, audio, vídeo) × L0 contiguo, L1 en orden, L2 desordenado, L3 incompleto, L4 anidado, L5 trenzado | Términos no declarados en la página |
| govdocs1 [govdocs] | ~1 M archivos de sitios .gov | "libremente redistribuibles" según su leal saber; **contiene malware**: no abrir |
| raw.pixls.us [pixls] | RAW de muchas cámaras | CC0 (usar el filtro CC0) |
| FFT-75 [FFT75] | Fragmentos etiquetados | CC BY `[resumen]` |
| Lista JPEG de vdM24 [jpeg-fragments] | 230 157 nombres de Wikimedia | Cada imagen con su licencia [vdM24] |

Falta un corpus libre de GoPro/DJI/DVR: hay que grabar el propio.

---

## 8. Especificación de implementación de validadores

Los límites numéricos son `[propuesta]` (configurables, sin medir) salvo que se cite la norma.

### 8.0 Contrato común

```rust
enum Verdict {
    NeedMore    { validates_to: u64 },
    Complete    { len: u64, level: Evidence },
    Invalid     { validates_to: u64, why: Reason },
    Unsupported { validates_to: u64, what: Reason }, // variante legal que no sabemos decodificar
    LimitHit    { validates_to: u64, limit: Reason },
}
```

- `validates_to`: offset **exclusivo** del último byte consumido sin contradicción. Nunca retrocede. No es el punto de corte: el corte real suele estar antes.
- `Unsupported` y `LimitHit` **no son** `Invalid`: no descartan el candidato ni permiten llamarlo corrupto. Se informan como Parcial/Probable.
- `feed` acepta trozos de cualquier tamaño, incluso de 1 byte, y da el mismo veredicto (CV-19). Tras un veredicto final, ignora lo que llegue.
- Estados que necesitan acceso aleatorio (EOCD, `xref`, `moov` al final) van en una segunda interfaz sobre `Read + Seek` de extents; el parser secuencial no la simula acumulando el archivo en RAM.
- Clonado barato: tablas inmutables en `Arc`; el estado mutable, pequeño. El estado de inflate arrastra una ventana de 32 KiB: usar uno clonable (verificar en `miniz_oxide` `[sin verificar]`) o guardar puntos de control cada N bloques.
- Seguridad: `#![forbid(unsafe_code)]`, aritmética `checked_*`, ninguna reserva de memoria proporcional a un campo del archivo antes de tener esos bytes, sin recursión (pila explícita con profundidad máxima), presupuesto de trabajo (bytes de salida e iteraciones) además del reloj.

| Límite por candidato | Valor inicial |
|---|---|
| Longitud de entrada (JPEG / PNG / PDF) | 512 MiB / 1 GiB / 2 GiB |
| Longitud ZIP y MP4 | la del volumen |
| Píxeles de imagen | 2²⁹ |
| Profundidad de anidamiento | 32 |
| Salida de inflate | menor de: tamaño declarado, 4 GiB, 1032 × entrada (cota teórica de DEFLATE `[sin verificar]`) |
| Entradas/objetos/muestras en índices | 2²⁴ y nunca más de los que caben en los bytes disponibles |

### 8.1 JPEG [T81]

**Estados:** `Soi → Marker → SegLen → SegBody → ScanHeader → Entropy → (Rst → Entropy)* → Marker … → Eoi`.

1. `Soi`: `FF D8`.
2. `Marker`: `FF`, saltando `FF` de relleno, y código ≠ `00`. `Dn`, `D8` fuera de sitio → Invalid.
3. `SegLen`: 2 bytes BE, ≥ 2; el cuerpo es `len − 2`. APPn/COM se saltan enteros (así no se ve el EOI de la miniatura).
4. `DQT`: Pq 0/1, Tq 0–3, 64 valores, sin sobrantes en el segmento.
5. `DHT`: Tc 0/1, Th 0–3, 16 contadores; suma ≤ 256; las longitudes forman un código de prefijo válido (sin sobresuscripción).
6. `SOF0/1/2`: longitud = 8 + 3·Nf; P = 8 en baseline; X > 0; Y > 0 (o DNL: Unsupported); Nf 1–4; Hi, Vi 1–4; Tq 0–3; un solo SOF. Sin pérdida o aritmético → Unsupported.
7. `ScanHeader`: Ns 1–4, componentes declarados en SOF, tablas ya definidas. Secuencial: Ss=0, Se=63, Ah=Al=0. Progresivo: DC con Ss=Se=0; AC con 1 ≤ Ss ≤ Se ≤ 63 y Ns=1; Ah=0 o Ah=Al+1; llevar por componente y coeficiente el Al ya visto.
8. Bloques esperados: entrelazado, `ceil(X/(8·Hmax)) · ceil(Y/(8·Vmax))` MCU; no entrelazado, `ceil(xi/8)·ceil(yi/8)` con `xi = ceil(X·Hi/Hmax)`.
9. `Entropy`: quitar `00` tras `FF`; decodificar Huffman; categoría DC ≤ 11 y AC ≤ 10 con P = 8; índice ≤ Se. En refinamiento AC, reglas de 3.1; hace falta un bit por bloque y coeficiente "ya no es cero" (presupuestarlo: es la memoria dominante en progresivo).
10. `Rst`: con DRI ≠ 0, un RSTm cada Ri MCU, m cíclico 0–7; reinicia predictores DC y EOBRUN. Antes del marcador solo relleno de bits 1.
11. Fin de scan al completar los bloques; debe venir un marcador. `Eoi` con al menos un scan → Complete. Progresivo con EOI antes de refinar todo: válido pero marcar "calidad incompleta".

**Entradas hostiles:** máximo 1000 scans y 1000 segmentos antes del primer SOS; `X·Y` dentro del límite antes de reservar; EOBRUN no puede exceder los bloques restantes.

**Casos borde:** miniatura Exif; datos tras EOI (MPF, vídeo de "foto en movimiento" `[sin verificar]`): devolver `len` hasta EOI e informar del apéndice; varios DHT/DQT redefinidos entre scans; gris; CMYK (Nf=4); JPEG sin DHT (MJPEG `[sin verificar]`) → Unsupported; último scan truncado → Parcial.

**Nivel:** como máximo E3 (no hay suma).

### 8.2 PNG [PNG]

**Estados:** `Sig → ChunkHeader → ChunkData → ChunkCrc → ChunkHeader … → Done`; `ChunkData` de IDAT alimenta `Zlib → Scanline`.

1. Firma de 8 bytes.
2. `ChunkHeader`: longitud ≤ 2³¹−1; tipo = 4 letras ASCII; el primero es IHDR con longitud 13.
3. IHDR: ancho y alto en 1..2³¹−1; pares tipo/profundidad permitidos: 0→{1,2,4,8,16}, 2→{8,16}, 3→{1,2,4,8}, 4→{8,16}, 6→{8,16}; compresión 0, filtro 0, entrelazado 0/1.
4. Orden: PLTE antes de IDAT, longitud múltiplo de 3 y ≤ 768, obligatorio en tipo 3, prohibido en 0 y 4; IDAT consecutivos; IEND de longitud 0 y último. Chunk crítico desconocido → Unsupported; auxiliar desconocido → solo CRC.
5. `ChunkCrc`: CRC-32 de tipo+datos, calculado al vuelo.
6. `Zlib`: método 8, ventana ≤ 32 768, Adler-32 final.
7. `Scanline`: calcular de antemano el tamaño descomprimido (7 pasadas Adam7; pasada vacía no tiene bytes de filtro); byte de filtro 0–4 al inicio de cada línea; en tipo 3, índices dentro de PLTE (requiere desfiltrar).
8. Complete: tamaño exacto, fin de zlib, IEND con CRC correcto.

**Entradas hostiles:** bytes esperados ≤ límite de píxeles antes de reservar (basta mantener dos líneas); inflate se corta en el tamaño esperado + 1; iCCP/zTXt/iTXt **no se descomprimen** al validar; máximo 10⁶ chunks.

**Casos borde:** APNG (`acTL/fcTL/fdAT`): comprobar CRC y secuencia; datos tras IEND; CRC malo solo en chunk auxiliar con imagen sana → E3 "reparable", no Invalid; IDAT de longitud 0.

**Nivel:** E4.

### 8.3 PDF [PDF32000]

**Estados (secuencial):** `Header → Body{Lex, Obj, Dict, Stream, EndStream} → Xref → Trailer → StartXref → Eof → (Body… | Done)`.

1. `%PDF-1.[0-7]` (§7.5.2). Aceptar `%PDF-2.x` `[sin verificar]`.
2. `n g obj` … `endobj`; lexer que respeta comentarios, cadenas `( )` con escapes y paréntesis anidados, `< >`, `<< >>`: un `endobj` o `%%EOF` dentro de una cadena o stream no cuenta.
3. `stream`: si `/Length` es directo, saltar esa cantidad y exigir `endstream`; si es indirecto o falla, buscar `endstream` y marcar para verificar después.
4. `xref` clásica: subsecciones `inicio cantidad`, entradas de exactamente 20 bytes (§7.5.4). O *xref stream* (`/Type /XRef`, `/W`, `/Index`, §7.5.8) y archivos híbridos con `XRefStm`.
5. `trailer` → `startxref` → offset → `%%EOF` (§7.5.5). El offset debe apuntar a un `xref` o a un objeto XRef ya visto.
6. **Segunda pasada (acceso aleatorio):** seguir `/Prev`; cada entrada en uso apunta a `n g obj` con ese número; `/Root` existe; inflar FlateDecode y object streams (`/N`, `/First`).
7. Tras `%%EOF`: si siguen objetos cuya xref encadena con `/Prev` a la anterior, continuar; si no, Complete con `len` tras el fin de línea.

**Entradas hostiles:** `/Prev` con conjunto de visitados y máximo 1024 secciones; objetos ≤ 8 388 607 (Tabla C.1); anidamiento ≤ 32; `/W` cada campo ≤ 8 bytes; inflate con presupuesto global por archivo; nunca ejecutar JavaScript, acciones ni filtros de imagen para validar.

**Casos borde:** linearizado (dos xref, la primera cerca del inicio); actualizaciones incrementales; cifrado (no se puede inflar: solo estructura, nivel E3 como máximo e indicarlo); basura antes de la cabecera (offsets desplazados); xref rota pero objetos sanos → Parcial reparable; PDF incrustado dentro de un stream.

**Nivel:** E3. El Adler-32 de cada Flate cubre solo ese stream.

### 8.4 ZIP / OOXML [APPNOTE]

**Estados:** `Sig → LocalHeader → Name/Extra → Data → [Descriptor] → Sig … → CentralEntry* → [Zip64Eocd → Zip64Locator] → Eocd → Comment → Done`.

1. `PK 03 04`, cabecera fija de 30 bytes (§4.3.7). Un ZIP vacío empieza por `PK 05 06`.
2. Flags: bit 0 cifrado (no comprobar CRC: Unsupported para contenido), bit 3 descriptor, bit 11 UTF-8. Tamaños `0xFFFFFFFF` → extra `0x0001` (ZIP64).
3. `Data`: método 0 copia, 8 inflate, con CRC-32 y contador; otros → saltar por tamaño y marcar la entrada sin verificar.
4. Descriptor (§4.3.9): con o sin firma `0x08074b50`; tamaños de 4 u 8 bytes. Con método 8 el fin lo marca DEFLATE. Método 0 + bit 3 es ambiguo: probar cada `PK 07 08` cuyo tamaño y CRC cuadren.
5. Central (§4.3.12, 46 bytes fijos): cada entrada coincide con una local en nombre, método, CRC, tamaños y offset. El orden puede diferir (§4.4.1.3).
6. EOCD (§4.3.16, 22 bytes + comentario ≤ 65 535): número de entradas, tamaño y offset del central cuadran; valores `0xFFFF`/`0xFFFFFFFF` remiten a ZIP64 (§4.4.1.4). Acceso aleatorio: buscar EOCD en los últimos 65 557 bytes.
7. OOXML: exigir `[Content_Types].xml` y la parte principal (`word/document.xml`, `xl/workbook.xml`, `ppt/presentation.xml`); XML bien formado `[sin verificar contra ECMA-376]`.

**Entradas hostiles:** nombres nunca se usan como ruta al extraer sin sanear (`..`, absolutas, unidades, nombres reservados de Windows, ADS con `:`); entradas solapadas (bomba zip) → rechazar rangos que se pisan; ZIP anidados no se abren; sin DTD ni entidades externas en XML; cantidad declarada de entradas no dimensiona reservas.

**Casos borde:** prefijo autoextraíble (offsets desplazados por una constante); varios volúmenes → Unsupported; `PK` dentro de una entrada almacenada (docx dentro de zip); comentario que contiene `PK 05 06`; entradas de directorio; cabecera local huérfana de una versión anterior.

**Nivel:** E4 solo si **todas** las entradas pasan CRC y el central cuadra; si no, Parcial con lista por entrada.

### 8.5 MP4 / MOV [QTFF] [MSE]

ISO 14496-12/-15 no se ha leído: nombres y campos de tablas y NAL son `[sin verificar]`.

**Estados:** `BoxHeader → {Container: push | Table: acumular | Mdat: saltar | Other: saltar} → BoxHeader … → CrossCheck → Done`.

1. Cabecera: tamaño 32 bits + tipo; 1 → 64 bits; 0 → hasta el final y solo en nivel superior; tamaño ≥ 8 (≥ 16 si es extendido) [QTFF]; `uuid` añade 16 bytes. Hijo nunca excede al padre.
2. Contenedores: `moov trak mdia minf stbl edts dinf mvex moof traf udta`.
3. Por pista: `stsd` (codec y `avcC`/`hvcC`), `stts`, `stsc`, `stsz`/`stz2`, `stco`/`co64`; opcionales `stss`, `ctts`. Cada `entry_count` × tamaño de entrada cabe en la caja.
4. `CrossCheck`: derivar offset y tamaño de cada muestra (`stco` + `stsc` + `stsz`); las muestras de `stts` = `stsz`; todas dentro de un `mdat`, sin solaparse.
5. Fragmentado: `ftyp` + `moov` con `mvex`, pares `moof`+`mdat` [MSE]; `mfhd.sequence_number` creciente; resolver `tfhd`/`trun` (base = `moof` si default-base-is-moof).
6. Códec (H.264/H.265): los NAL con prefijo de longitud suman exactamente la muestra; bit prohibido a 0; tipo plausible.
7. Complete: `moov` + todos los rangos de muestra presentes. `len` = fin de la última caja de nivel superior plausible.

**Entradas hostiles:** tablas leídas por ventanas, no cargadas enteras; muestras totales acotadas por `tamaño de mdat`; `stsz` con tamaño constante y contador 2³²−1 no puede iterarse sin cota; profundidad ≤ 32; máximo 10⁵ cajas fuera de fragmentos; `cmov` (moov comprimido) → Unsupported.

**Casos borde:** `moov` antes o después; `mdat` de tamaño 0 o sin actualizar (grabación cortada); `free`/`wide` entre cajas; MOV sin `ftyp`; fin indeterminado: parar en el primer tipo no imprimible o desconocido tras `moov`+`mdat`; HEIC/CR3 comparten contenedor: decidir por marca de `ftyp` antes de exigir pistas.

**Nivel:** E3 si todas las muestras de vídeo cuadran; solo estructura de cajas → E1/Probable (el contenido de `mdat` no está comprobado).

---

## Implicaciones para Blueless

1. **Los metadatos valen más que cualquier carving.** La mayoría de los archivos no está fragmentada [vdM-NTFS]; con runs de MFT o cadenas exFAT vivos, la fragmentación ya está resuelta. En exFAT, con `NoFatChain=0` la FAT es válida y debe seguirse [exFAT].
2. **Para superar a Recuva en lo fragmentado, el orden rentable es:** (a) validadores incrementales con `validates_to`; (b) pasada de bloques cubiertos; (c) BGC; (d) PNG/ZIP por restricciones; (e) JPEG con continuidad y retroceso; (f) MP4 con referencia; (g) búsqueda en haz; (h) DVR.
3. **Diseñar `Validator` incremental desde el primer día.** La firma actual del SPEC §6 (`validate(reader) -> {estado, longitud, motivos}`) sirve si `longitud` es "válido hasta", pero falta poder pausar y clonar el estado.
4. **El SPEC deja el empalme fuera de v0.1** (§2, §19). Si se quiere como diferenciador, BGC para JPEG y la reparación MP4 con referencia son los candidatos a adelantar. Decisión del usuario.
5. **Desorden:** casi la mitad de los fragmentados [vdM-NTFS]. BGC solo no lo cubre.
6. **Honestidad:** un empalme sin suma de control nunca se muestra como "Verificado". Vista previa para que decida la persona.
7. **Unidad de bloque:** depende de la geometría (SPEC §10). Con cluster mal deducido, F3/F4 no funcionan.
8. **Seguridad:** todos los validadores comen datos hostiles; límites de tamaño, iteraciones y tiempo, y fuzzing (SPEC RS-03). Alertas de bombas de descompresión en ZIP/PNG/PDF.
9. **Rendimiento en HDD:** F3/F4 saltan mucho; recomendar trabajar sobre imagen.
10. No prometer las cifras de la literatura: casi todas son sobre datos sintéticos.

---

## Casos de prueba `[propuesta]`

Generados por script con manifiesto SHA-256 y disposición de bloques. Bloques de 4 KiB, 32 KiB y 128 KiB. "Exacto" = hash igual.

| ID | Escenario | Criterio |
|---|---|---|
| CV-01 | Cada formato contiguo, relleno ceros y aleatorio | Exacto, longitud exacta |
| CV-02 | JPEG baseline en 2 fragmentos, hueco 1, 2, 4, 8, 1024 bloques de datos aleatorios | Punto de corte ≤ 4 KiB; exacto |
| CV-03 | Hueco ocupado por **otro JPEG de la misma cámara** | Exacto o marcado Parcial/Probable; jamás Verificado incorrecto |
| CV-04 | Dos JPEG trenzados (A1 B1 A2 B2) | Ambos, sin reutilizar bloques |
| CV-05 | Segundo fragmento antes del primero (JPEG, PNG, ZIP) | Exacto en PNG/ZIP; JPEG medido |
| CV-06 | JPEG progresivo, con RST, con miniatura Exif, gris, 4:2:0 | Sin falsos errores; no cortar en EOI de miniatura |
| CV-07 | PNG con 1, 2 y 3 bloques desplazados dentro de un IDAT | Exacto vía CRC |
| CV-08 | DOCX en 2 y 3 fragmentos; ZIP64; con descriptor | Exacto; tipo correcto |
| CV-09 | PDF con actualización incremental y xref stream | No truncar en el primer `%%EOF` |
| CV-10 | SQLite con páginas desordenadas; con registros borrados | Reordenado; borrados marcados como tales |
| CV-11 | MP4 sin `moov`, con y sin referencia | Reproducible con referencia; sin ella, motivo claro |
| CV-12 | MP4 con `moov` al final separado por hueco | Emparejado correcto entre ≥3 candidatos |
| CV-13 | Tarjeta GoPro real: LRV+MP4 simultáneos, borrada | Capítulos agrupados; corrientes no mezcladas |
| CV-14 | CR2, CR3, NEF, ARW, DNG, RAF reales | Longitud exacta; preview extraíble si está truncado |
| CV-15 | Archivo con bloque faltante (CFReDS L3) | Parcial con `validates_to`; nunca Verificado |
| CV-16 | DFRWS 2006/2007 y CFReDS L0–L5 | Tabla publicada comparando con PhotoRec |
| CV-17 | 10 GB aleatorios y fragmentos de cabeceras | 0 Verificados falsos |
| CV-18 | Entradas maliciosas (longitudes enormes, ciclos, bombas zip) | Sin panic, memoria y tiempo acotados |
| CV-19 | Fuzzing de cada `StreamValidator`, con clonado y alimentación troceada | Mismo veredicto que alimentado de una vez |
| CV-20 | DVR (imagen de Dahua/Hikvision) | Orden temporal correcto por canal |

---

## Fuentes que fallaron

| Fuente | Fallo | Sustituto |
|---|---|---|
| Pal/Sencar/Memon 2008 | dfrws.org dio 403; no se halló otra copia abierta | Se mantiene `[resumen]` |
| Memon y Pal 2006 (IEEE TIP); Pal y Memon 2009 (IEEE SPM) | De pago; el enlace de autor del segundo ya no sirve el PDF | `[resumen]` |
| Han et al. 2015 (Hikvision) | Springer, sin copia claramente abierta | [MDPI-DVR], `[resumen]` |
| ISO 14496-12/-15 | De pago | [QTFF], [MSE]; resto `[sin verificar]` |
| ISO 32000-2, DNG, ECMA-376, RAF, DJI | No consultados o no hallados | `[sin verificar]` |
| MDPI DVR, exFAT | Leídos solo en parte | — |

---

## Fuentes

[G07]: https://simson.net/clips/academic/2007.DFRWS.pdf
[T81]: https://www.w3.org/Graphics/JPEG/itu-t81.pdf
[PDF32000]: https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf
[QTFF]: https://developer.apple.com/documentation/quicktime-file-format/atoms
[vdM-NTFS]: https://cs.ou.nl/members/hugo/papers/dfrws-apac20.pdf
[vdM24]: https://cs.ou.nl/members/hugo/papers/dfrws-eu24.pdf
[jpeg-fragments]: https://github.com/parsingdata/jpeg-fragments
[Scalpel3]: https://arxiv.org/pdf/2608.20363
[Sweval]: https://engineering.purdue.edu/dcsl/reading/2010/jevin-carving.pdf
[Wiki-carving]: https://en.wikipedia.org/wiki/File_carving
[Memon06]: https://doi.org/10.1109/tip.2005.863054
[Pal08]: https://dfrws.org/presentation/detecting-file-fragmentation-point-using-sequential-hypothesis-testing/
[US10037476]: https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10037476
[UMass]: https://people.cs.umass.edu/~liberato/courses/2019-spring-compsci590f/lecture-notes/04-jpeg-recovery
[PNG]: https://www.w3.org/TR/png-3/
[APPNOTE]: https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT
[CFB]: https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/05060311-bfce-4b12-874d-71fd4ce63aea
[PDFA]: https://pdfa.org/wp-content/uploads/2023/08/PDF-Basics-CheatSheet.pdf
[pypdf]: https://pypdf.readthedocs.io/en/5.6.0/_sources/dev/pdf-format.md.txt
[LSU]: https://repository.lsu.edu/gradschool_theses/6477
[SQLite]: https://www.sqlite.org/fileformat2.html
[SQLite-rec]: https://sqlite.org/recovery.html
[FQLite]: https://link.springer.com/chapter/10.1007/978-3-030-98467-0_5
[MSE]: https://www.w3.org/TR/mse-byte-stream-format-isobmff/
[VideoHelp]: https://forum.videohelp.com/showthread.php?p=2803896
[FFmpeg-list]: https://ffmpeg.org/pipermail/ffmpeg-user/2017-December/038192.html
[untrunc]: https://github.com/ponchio/untrunc
[untrunc-fork]: https://github.com/anthwlock/untrunc
[H264]: https://arxiv.org/pdf/2104.14522
[GoPro-chap]: https://flaviocopes.com/apps/tutorials/gopro-chapter-missing/
[GPMF]: https://github.com/gopro/gpmf-parser
[DiskTuna]: https://www.disktuna.com/mp4-mov-fragmented-video-recovery
[DiskDrill]: https://www.cleverfiles.com/help/advanced-camera-recovery/
[MDPI-DVR]: https://www.mdpi.com/2078-2489/16/11/983
[Han15]: https://doi.org/10.1007/978-3-319-25512-5_13
[cr3]: https://github.com/lclevy/canon_cr3
[PRONOM-CR2]: https://www.nationalarchives.gov.uk/pronom/fmt/592
[libopenraw]: https://libopenraw.pages.freedesktop.org/formats/cr2
[TIFF]: https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf
[exFAT]: https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification
[testdisk]: https://github.com/cgsecurity/testdisk
[LightCNN]: https://arxiv.org/pdf/2305.00656
[NGram]: https://arxiv.org/pdf/2304.06983
[FiFTy]: https://arxiv.org/abs/1908.06148
[FFT75]: https://ieee-dataport.org/open-access/file-fragment-type-fft-75-dataset/embed
[fifty-repo]: https://github.com/mittalgovind/fifty
[crates]: https://crates.io/
[LibRaw]: https://github.com/LibRaw/LibRaw
[DFRWS06]: https://github.com/dfrws/dfrws2006-challenge
[DFRWS07]: https://github.com/dfrws/dfrws2007-challenge
[CFReDS]: https://cfreds-archive.nist.gov/FileCarving/index.html
[govdocs]: https://digitalcorpora.org/corpora/file-corpora/
[pixls]: https://raw.pixls.us/

Las referencias de arriba son definiciones Markdown (no se ven al renderizar). Índice visible:

| Clave | URL |
|---|---|
| G07 | <https://simson.net/clips/academic/2007.DFRWS.pdf> |
| T81 | <https://www.w3.org/Graphics/JPEG/itu-t81.pdf> |
| PDF32000 | <https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf> |
| QTFF | <https://developer.apple.com/documentation/quicktime-file-format/atoms> |
| vdM-NTFS | <https://cs.ou.nl/members/hugo/papers/dfrws-apac20.pdf> |
| vdM24 | <https://cs.ou.nl/members/hugo/papers/dfrws-eu24.pdf> |
| jpeg-fragments | <https://github.com/parsingdata/jpeg-fragments> |
| Scalpel3 | <https://arxiv.org/pdf/2608.20363> |
| Sweval | <https://engineering.purdue.edu/dcsl/reading/2010/jevin-carving.pdf> |
| Wiki-carving | <https://en.wikipedia.org/wiki/File_carving> |
| Memon06 | <https://doi.org/10.1109/tip.2005.863054> |
| Pal08 | <https://dfrws.org/presentation/detecting-file-fragmentation-point-using-sequential-hypothesis-testing/> |
| US10037476 | <https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10037476> |
| UMass | <https://people.cs.umass.edu/~liberato/courses/2019-spring-compsci590f/lecture-notes/04-jpeg-recovery> |
| PNG | <https://www.w3.org/TR/png-3/> |
| APPNOTE | <https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT> |
| CFB | <https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/05060311-bfce-4b12-874d-71fd4ce63aea> |
| PDFA | <https://pdfa.org/wp-content/uploads/2023/08/PDF-Basics-CheatSheet.pdf> |
| pypdf | <https://pypdf.readthedocs.io/en/5.6.0/_sources/dev/pdf-format.md.txt> |
| LSU | <https://repository.lsu.edu/gradschool_theses/6477> |
| SQLite | <https://www.sqlite.org/fileformat2.html> |
| SQLite-rec | <https://sqlite.org/recovery.html> |
| FQLite | <https://link.springer.com/chapter/10.1007/978-3-030-98467-0_5> |
| MSE | <https://www.w3.org/TR/mse-byte-stream-format-isobmff/> |
| VideoHelp | <https://forum.videohelp.com/showthread.php?p=2803896> |
| FFmpeg-list | <https://ffmpeg.org/pipermail/ffmpeg-user/2017-December/038192.html> |
| untrunc | <https://github.com/ponchio/untrunc> |
| untrunc-fork | <https://github.com/anthwlock/untrunc> |
| H264 | <https://arxiv.org/pdf/2104.14522> |
| GoPro-chap | <https://flaviocopes.com/apps/tutorials/gopro-chapter-missing/> |
| GPMF | <https://github.com/gopro/gpmf-parser> |
| DiskTuna | <https://www.disktuna.com/mp4-mov-fragmented-video-recovery> |
| DiskDrill | <https://www.cleverfiles.com/help/advanced-camera-recovery/> |
| MDPI-DVR | <https://www.mdpi.com/2078-2489/16/11/983> |
| Han15 | <https://doi.org/10.1007/978-3-319-25512-5_13> |
| cr3 | <https://github.com/lclevy/canon_cr3> |
| PRONOM-CR2 | <https://www.nationalarchives.gov.uk/pronom/fmt/592> |
| libopenraw | <https://libopenraw.pages.freedesktop.org/formats/cr2> |
| TIFF | <https://www.itu.int/itudoc/itu-t/com16/tiff-fx/docs/tiff6.pdf> |
| exFAT | <https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification> |
| testdisk | <https://github.com/cgsecurity/testdisk> |
| LightCNN | <https://arxiv.org/pdf/2305.00656> |
| NGram | <https://arxiv.org/pdf/2304.06983> |
| FiFTy | <https://arxiv.org/abs/1908.06148> |
| FFT75 | <https://ieee-dataport.org/open-access/file-fragment-type-fft-75-dataset/embed> |
| fifty-repo | <https://github.com/mittalgovind/fifty> |
| crates | <https://crates.io/> |
| LibRaw | <https://github.com/LibRaw/LibRaw> |
| DFRWS06 | <https://github.com/dfrws/dfrws2006-challenge> |
| DFRWS07 | <https://github.com/dfrws/dfrws2007-challenge> |
| CFReDS | <https://cfreds-archive.nist.gov/FileCarving/index.html> |
| govdocs | <https://digitalcorpora.org/corpora/file-corpora/> |
| pixls | <https://raw.pixls.us/> |
