# 07 — Investigación experimental y reciente (2018–2026)

Complementa a [04-carving.md](04-carving.md) y no lo repite. Consultado el 2026-12-26.

**Marcas**
- Sin marca: leído en la fuente enlazada mediante una herramienta que la resume. Verificar la cifra contra el original antes de publicarla.
- `[resumen]`: solo se vio el extracto del buscador.
- `[sin verificar]`: de memoria.
- `[estimación]`: juicio propio sobre coste o viabilidad; no está medido.
- `[propuesta]`: idea para Blueless, sin probar.

"PC común" = CPU de 6–16 hilos, sin GPU o con una GPU de consumo.

## 0. Resumen

| Técnica | Madurez | ¿PC común? | Para Blueless |
|---|---|---|---|
| Clasificación de fragmentos con DL | Media: 65–82 % en 75 tipos | Sí, inferencia `[estimación]` | Poda opcional |
| Predicción de bytes con modelo generativo | Muy verde | No compensa | No |
| Restauración de JPEG/video corrupto con visión | Buena visualmente, **inventa píxeles** | Requiere GPU | Solo complemento etiquetado, nunca evidencia |
| JPEG huérfano sin cabecera (algorítmico) | Sólida | Sí `[estimación]` | **Sí, alta prioridad** |
| Cabeceras H.264 generadas | Sólida | Sí `[estimación]` | **Sí** |
| DEFLATE a mitad de flujo y con huecos | Sólida | Sí | **Sí** (DOCX/XLSX/PDF/PNG/ZIP) |
| Restricciones SAT/ILP/probabilísticas | No se halló literatura reciente | — | Hueco para innovar |
| SQLite borrados | Madura, hay código Apache-2.0 en Rust | Sí | **Sí** |
| Hash por sector/bloque | Madura | Sí | **Sí** (archivos conocidos) |
| ssdeep/TLSH/sdhash | Débil con fragmentos | Sí | Secundario |
| Inferencia automática de formatos | Orientada a protocolos | Parcial | Investigación futura |

---

## 1. Clasificación de fragmentos

**ByteNet (2024)** combina bytes crudos y vista de imagen 2D ([arXiv 2410.20855](https://arxiv.org/html/2410.20855v1)). Precisión media en FFT-75, escenario 1:

| Método | 512 B | 4096 B |
|---|---|---|
| ByteFormer (de ese paper) | 73,2 % | 81,9 % |
| ByteResNet | 71,0 % | 82,1 % |
| CNN-LSTM | 66,5 % | 78,6 % |
| DSCNN | 65,9 % | 78,5 % |
| FiFTy | 65,6 % | 77,5 % |

- Coste (escenario 2, 512 B): FiFTy 0,27 M parámetros / 0,07 G MACs / 78,9 %; DSCNN 0,09 M / 0,01 G / 75,8 %; ByteFormer 30,35 M / 1,61 G / 91,1 %; ByteFormer-S 0,12 G MACs / 89,0 %. Entrenado con 2× RTX 3090; no informa velocidad de inferencia ([ByteNet](https://arxiv.org/html/2410.20855v1)).
- Código: [Byte2Image](https://github.com/wenyang001/Byte2Image), MIT.
- CarveFormer (Swin V2, ECCWS 2025), FFT-75 escenario 1: 72,10 % en 512 B y 82,99 % en 4096 B ([artículo](https://papers.academic-conferences.org/index.php/eccws/article/view/3552)). No mejora en 512 B a ByteFormer (73,2 %) de la tabla anterior.
- **Coste** `[estimación]`: 200 GB en bloques de 4 KiB son ~52 M de bloques. Un modelo de 0,01–0,1 G MACs es asumible en horas en CPU; uno de 1,6 G solo para los bloques dudosos.
- **Utilidad:** 1 de cada 5 bloques de 4 KiB sigue mal clasificado en 75 tipos. Sirve para ordenar candidatos, no para descartarlos `[estimación]`.

## 2. Modelos generativos y de lenguaje

- **bGPT para carving (2026):** predice la continuación de BMP de 32×32 y ordena candidatos. Con 100 candidatos y 30 pruebas, el correcto quedó 1.º en 20 y en el top 5 en 24. Límites: solo BMP, salida ~8 kB, sin coste informado ni código ([arXiv 2604.11010](https://arxiv.org/html/2604.11010v1)). Las cifras no permiten pensar en uso real: el banco de pruebas es diminuto.
- **BLMSP (2026):** un modelo sobre bytes de bitstreams de video corruptos aporta pistas semánticas; mejora media de 2,51 dB PSNR en restauración. Entrenado con 4× RTX 4090; no se vio enlace a código ([arXiv 2608.21837](https://arxiv.org/html/2608.21837)).
- **LLM como validador en PDF:** CPR (DFRWS EU 2026) carva objetos, reconstruye relaciones, usa una base de mapeos de fuentes y un LLM para validar el texto `[resumen]` ([CPR](https://dfrws.org/wp-content/uploads/2026/03/CPR-Corrupted-PDF-recovery-algorithm-for_2026_Forensic-Science-Internationa.pdf)). No se pudieron leer resultados.
- REPDF (DFRWS EU 2026) repara PDF por mapeo de fuentes y relaciones entre objetos; 90,67 % de texto recuperado `[resumen]` ([PDF](https://dfrws.org/wp-content/uploads/2026/03/REPDF-Repairing-corrupted-PDF-files-through-f_2026_Forensic-Science-Interna.pdf)). CPR declara ~166 % más de recuperación que herramientas previas y publica código y datos `[resumen]`.
- No se encontró ningún trabajo que mida alucinaciones de LLM al reparar archivos.

## 3. JPEG con datos faltantes o sin cabecera

### 3.1 Algorítmico (lo más útil)

- **Uzun y Sencar 2015, fragmentos huérfanos:** descomprimen un fragmento sin cabecera y estiman los parámetros espaciales. Conocidas las tablas Huffman, identifican "muy fiablemente" el resto de ajustes en fragmentos ≥4 KiB; quedan errores de ancho, posición de bloques y color/brillo, que bajan mucho por encima de 32 KiB ([registro](https://gcris.etu.edu.tr/handle/20.500.11851/1182)).
- **JpgScraper (IEEE TIFS 2020):** continuación; declara mejorar significativamente el estado del arte `[resumen]` ([registro](https://elmi.hbku.edu.qa/en/publications/jpgscraper-an-advanced-carver-for-jpeg-files/)). No se obtuvieron cifras ni código.
- **Sencar y Memon 2009:** agrupan fragmentos por tablas Huffman y construyen una pseudocabecera `[resumen]` ([DFRWS](https://dfrws.org/sites/default/files/session-files/2009_USA_paper-identification_and_recovery_of_jpeg_files_with_missing_fragments.pdf)).
- **Coste** `[estimación]`: probar unas pocas cabeceras donantes por fragmento es CPU pura y viable.

### 3.2 Visión por computador

- **Two-ACIR (CVPR 2023):** decodificador JPEG robusto + compensación de color y desplazamiento de bloques + redes. Cityscapes: 42,05 / 40,09 / 38,92 dB PSNR a 512×256 / 1024×512 / 2048×1024; CelebA-HQ 35,45 dB con BER 10⁻⁴. Entrenado en RTX 3090; sin tiempos de inferencia ([ar5iv](https://ar5iv.labs.arxiv.org/html/2304.06976)).
- **Ojo:** el daño modelado son bits invertidos en JPEG bajo cifrado de disco, no fragmentos ausentes ni cabecera perdida ([ar5iv](https://ar5iv.labs.arxiv.org/html/2304.06976)).
- Código [Two-ACIR](https://github.com/wenyang001/Two-ACIR), MIT; no se ven pesos publicados.
- La primera etapa (autocompensación por similitud de contenido) no necesita entrenamiento `[resumen]` ([arXiv](https://arxiv.org/pdf/2304.06976)): es la parte aprovechable en CPU.

## 4. Video

- **Cabeceras H.264 generadas (Altinisik y Sencar, TIFS 2021):** evaluado en >55 000 videos; 11,3 intentos de decodificación por video de media, >10× mejor que pegar cabeceras conocidas. Sobre 5115 videos y 500 intentos: 96,4 % decodificados frente a 91,9 % o menos de otros cuatro métodos; con 10 intentos, solo 26 % ([arXiv 2104.14522](https://arxiv.org/abs/2104.14522)).
- **Lewis, tesis de Cambridge (2012):** reordena bitstreams H.264 Baseline con bloques barajados en volcados de memoria, usando una descripción de la sintaxis que incluye dónde hay errores ([UCAM-CL-TR-813](https://www.cl.cam.ac.uk/techreports/UCAM-CL-TR-813.pdf)). Es anterior a 2018, pero es la base directa de la idea de "restricciones de sintaxis". Solo se leyó el resumen.
- **BSCV (NeurIPS 2023):** >28 000 clips H.264 corruptos; necesita máscaras de la zona dañada. YouTube-VOS 240p: 31,95 dB frente a 31,00 del mejor inpainting comparado; 0,2–0,26 s/frame a 480p–720p. No corrompe cabeceras ni start codes ([arXiv 2309.13890](https://arxiv.org/html/2309.13890v2)). [Código y pesos](https://github.com/LIUTIGHE/BSCV-Dataset), **sin licencia declarada**: no reutilizar.
  (La sede NeurIPS es `[sin verificar]`.)
- **Versión ciega (2025):** ya no requiere máscaras manuales; mejora ~0,4–0,5 dB sobre BSCVR-P; 4× RTX 3090 ([arXiv 2507.22481](https://arxiv.org/pdf/2507.22481), [código](https://github.com/LIUTIGHE/B2SCVR), licencia no comprobada).
- **Coste** `[estimación]`: a 0,25 s/frame, 10 min a 30 fps son ~75 min de GPU. Fuera del núcleo.

## 5. DEFLATE dañado o a mitad de flujo (documentos, PNG, ZIP, correo comprimido)

Es la línea con mejor relación beneficio/esfuerzo.

- **pugz (2019):** descomprimir gzip desde un punto arbitrario es "en principio imposible" por DEFLATE; lo resuelven para texto ([arXiv 1905.07224](https://arxiv.org/pdf/1905.07224)): arranca con contexto desconocido y propaga los caracteres indeterminados, que en ciertos archivos desaparecen según avanzan los bloques.
- **rapidgzip (HPDC 2023):** lo generaliza a datos arbitrarios, buscando inicios de bloque por prueba y error; 8,7 GB/s con 128 núcleos (base64) y 5,6 GB/s (corpus Silesia) ([arXiv 2308.08955](https://arxiv.org/pdf/2308.08955)). ~1 falso positivo del buscador de bloques cada 625 MB de datos aleatorios `[resumen]` ([diapositivas](https://www.slideshare.net/MaximilianKnespel1/hpdc23-rapidgzip)). [Código](https://github.com/mxmlnkn/rapidgzip) **MIT/Apache-2.0**: compatible.
- **Brown 2011/2013:** localiza el primer bloque tras la corrupción y rellena los bytes desconocidos con un modelo de lenguaje. 2011: inferencia única para ~30 % de las referencias, reconstruyendo ~75 % de los bytes desconocidos con >90 % de acierto `[resumen]` ([DFRWS](https://dfrws.org/presentation/reconstructing-corrupt-deflated-files/)). 2013: n-gramas largos, +8,9 % de bytes reconstruidos de media en 21 idiomas, +20,9 % correctos y 1/12 del tiempo `[resumen]` ([ficha](https://dfrws.org/?p=839)). Herramienta [ZipRec](https://sourceforge.net/projects/ziprec/files) (código abierto, licencia sin confirmar). CPU.
- **DOCX fragmentado (piloto 2026):** ante una parte rota, prueba bloques con un decodificador DEFLATE vivo (512 B, presupuesto 400 candidatos, hasta 32 saltos, CRC-32 como cierre). Fragmentación "realista": recall 0,882 frente a 0,826 contiguo (p = 0,085, 17 documentos, no concluyente). Barajado: ganancia +0,001 a +0,013 y la **precisión cae hasta 0,085** por bloques equivocados. Corpus sintético generado con python-docx; medido en un Ryzen 7 7700X ([IJRSI](https://rsisinternational.org/journals/ijrsi/uploads/vol13-iss11-pg2852-2863-202612_pdf.pdf), [código MIT](https://github.com/isnyx94/carving-framework-doc-docx)).

## 6. Documentos y correo parciales

- **PDF con Scalpel3 (tesis LSU 2026):** xref como anclas y reensamblado de streams; 9 546 de 10 000 PDF objetivo recuperados byte a byte (SHA-256), con 1 000 PDF más fragmentados en cada bloque como ruido. Sintético; la tesis está embargada hasta 2027 ([LSU](https://repository.lsu.edu/gradschool_theses/6477)). Scalpel3 es GPLv3: solo ideas (ver 04).
- **PST (tesis OU 2021, M. Peters):** validador de PST guiado por la especificación que reconoce fragmentos y sirve para reensamblarlos; solo se leyó el resumen, sin cifras ([PDF](https://cs.ou.nl/members/hugo/supervision/2021-mart.peters-msc-thesis.pdf)).
- **libpff** recupera correos borrados *dentro* de un PST/OST; versión alfa según [Forensic Focus](https://www.forensicfocus.com/news/libpff-alpha-released-for-open-source-pst-and-ost-forensics/) `[resumen]`. Licencia LGPL-3.0 `[sin verificar]`.
- **EML:** un mensaje por archivo; el borrado se recupera a nivel de sistema de archivos `[resumen]` ([KoreaScience](https://koreascience.kr/article/JAKO201110334670180.pdf)). Sus cabeceras de texto permiten carving de fragmentos `[sin verificar]`.
- **Texto plano:** reensamblado con modelos estadísticos tipo compresión entre pares de fragmentos (Shanmugasundaram y Memon, anterior a 2018) `[resumen]` ([PDF](https://typeset.io/pdf/automatic-reassembly-of-document-fragments-via-context-based-3r8mipza1b.pdf)).

## 7. Restricciones, grafos y modelos probabilísticos

- **No se encontró** carving con SAT, ILP, MRF ni *belief propagation* entre 2018 y 2026. No significa que no exista: fueron pocas búsquedas.
- Lo más cercano: puntuaciones de adyacencia optimizadas globalmente (patentes, p. ej. [US 7941464](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/7941464)) `[resumen]`; grafo y SHT (ver 04); búsqueda en haz + LDPC en el canal de "papel rasgado", teoría de códigos, no forense ([arXiv 2601.11501](https://arxiv.org/pdf/2601.11501)) `[resumen]`; CRC de PNG como ecuación en [Scalpel3](https://arxiv.org/pdf/2608.20363).
- **Patentes:** antes de implementar un reensamblado global por puntuaciones o SHT, revisar vigencia de las patentes citadas (p. ej. [US 8407192](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/8407192)) `[sin verificar]`.

## 8. SQLite

Comparativa sobre el corpus Nemetz (CC0). **La publica el autor de una de las herramientas comparadas** ([tabla](https://securityronin.github.io/sqlite-forensic/recovery-comparison/)):

| Herramienta | Borrado en página (0C) recall / precisión | Tabla sobrescrita (0D) recall / precisión |
|---|---|---|
| sqlite-forensic | 0,833 / 1,000 | 1,000 / 1,000 |
| FQLite | 0,798 / 0,798 | 1,000 / 1,000 |
| sqlite_dissect | 0,607 / 0,689 | 0,895 / 0,857 |
| bring2lite | 0,476 / 1,000 | 0,368 / 1,000 |
| undark | 0,167 / 0,583 | 0,053 / 0,091 |

- El recall es sobre filas todavía recuperables; sobre todas las borradas, en 0D cae a ~0,42–0,44. Son 18 bases de datos pequeñas ([tabla](https://securityronin.github.io/sqlite-forensic/recovery-comparison/)).
- [sqlite-forensic](https://github.com/SecurityRonin/sqlite-forensic): **Rust, Apache-2.0**; freelist, espacio libre en página, tablas eliminadas, WAL y journal. Candidato a dependencia; auditar madurez antes (MSRV 1.96, proyecto de un proveedor).
- Banco neutral: especificación [NIST CFTT SQLite](https://www.nist.gov/document/cftt-document-sqlite-data-recovery-specification-test-assertions-and-test-cases-april-2021) `[resumen]`.
- [AutoDFBench 1.0](https://arxiv.org/pdf/2512.16965) automatiza pruebas CFTT de archivos borrados, carving y SQLite con precisión/recall/F1 ([código](https://github.com/akila-UCD/AutoDFBench), licencia no comprobada). Útil para CI.

## 8 bis. Evaluación reciente de herramientas (preprint, dic. 2026)

Gernot, [arXiv 2612.13225](https://arxiv.org/pdf/2612.13225): 40 imágenes FAT32/exFAT/ext4/NTFS, 26 584 archivos con posición conocida, análisis preregistrado. Un solo autor, sin revisión por pares.

- La regla de "recuperado" cambia el ranking. Recall **exacto**: PhotoRec 0,757, tsk_recover (todos) 0,708, Scalpel3 0,364, Scalpel 0,064. Scalpel pasa a primero (0,931) si basta cubrir el 90 %, con precisión estricta 0,014 y 56 GB escritos por GB de imagen.
- Metadatos y carving se complementan: de los borrados o sin metadatos, 51 % lo recuperan ambos, 38 % solo carving, 0,1 % solo metadatos.
- Imágenes reformateadas: `tsk_recover` recupera 0,898 (FAT32), 0,467 (exFAT) y **nada en NTFS**. Relevante para el caso de disco formateado.
- Para Blueless: publicar recall exacto, precisión y volumen escrito (ver idea 8).

## 9. Hash por sector y similitud

### 9.1 Hash por sector/bloque
- Comparar hashes de bloques del disco contra una base de archivos conocidos permite hallar archivos fragmentados, incompletos o modificados en parte ([Garfinkel y McCarrin 2015](https://calhoun.nps.edu/entities/publication/54d4c00b-0bee-48f1-9dd9-15731c2cb7c1)) `[resumen]`.
- Con ~1 M de archivos objetivo hubo muchas falsas identificaciones por bloques comunes de Office y multimedia ("no probatorios"); proponen HASH-SETS y HASH-RUNS `[resumen]` (misma fuente).
- Filtrar esos bloques con reglas funciona mejor que un umbral de entropía `[resumen]` (tesis NPS 2015, vista en el buscador; enlace no abierto).
- [hashdb](https://github.com/NPS-DEEP/hashdb): C++; licencia en su archivo COPYING, no comprobada; sin cifras de rendimiento publicadas en el repositorio.
- **Coste** `[estimación]`: hashear 200 GB está limitado por la lectura del disco, no por la CPU (BLAKE3).

### 9.2 Coincidencia aproximada
- DFRWS USA 2025 (Jakobs et al.): ssdeep, sdhash, TLSH y MRSHv2 en ejecutables son inadecuados o poco fiables para la mayoría de casos evaluados `[resumen]` ([PDF](https://dfrws.org/wp-content/uploads/2025/05/Bytewise-approximate-matching-Evaluating-common-scenarios-for-executable-files.pdf)).
- DLAM (2022): con fragmentos pequeños ssdeep y TLSH quedan en ~50 % (azar); un transformer tipo TinyBERT llega a 82,6–97,4 % en JS, PDF y XLSX. Entrenado con V100; sin tiempo de inferencia ([arXiv 2208.11367](https://arxiv.org/html/2208.11367), [código](https://github.com/warlmare/DLAM), licencia no indicada).
- Licencias: [ssdeep](https://github.com/ssdeep-project/ssdeep) **GPL-2.0** (no enlazar); [sdhash](https://github.com/sdhash/sdhash) Apache-2.0, poco mantenido; [TLSH](https://github.com/trendmicro/tlsh) exige conservar LICENSE y NOTICE (Apache-2.0 o BSD `[sin verificar]`), mínimo 50 B.

## 10. Inferencia automática de formatos

- **BinaryInferno (NDSS 2023):** solo con muestras; límites de campo con precisión 0,69, recall 0,73, falsos positivos 0,04 en 10 protocolos `[resumen]` ([NDSS](https://ndss-symposium.org/ndss-paper/binaryinferno-a-semantic-driven-approach-to-field-inference-for-binary-message-formats)).
- **BinPRE (CCS 2024):** perfección de formato 0,73; F1 de tipos 0,74. Necesita instrumentar el binario que parsea (Pin), ~59 % de sobrecarga, <2 min para 50 mensajes en un i5; solo protocolos ([arXiv 2409.01994](https://arxiv.org/html/2409.01994v1), [código](https://github.com/BinPRE/BinPRE), licencia no indicada).
- **AIFORE** (USENIX): campos por análisis de *taint* + red neuronal `[resumen]` ([USENIX](https://www.usenix.org/node/285498)).
- Nada de esto está probado sobre formatos de archivo propietarios en carving. Para Blueless: a lo sumo, herramienta de desarrollo para estudiar formatos DVR `[estimación]`.

---

## Fuentes que fallaron

| Fuente | Fallo |
|---|---|
| Brown 2011, Jakobs 2025, CPR y REPDF 2026 (dfrws.org) | HTTP 403 en la primera ronda; sin otra copia abierta hallada. Solo extractos; no se insistió |
| Young et al. 2012 y ADA585505 (calhoun, dtic) | Segunda ronda: página sin texto / HTTP 403 |
| Two-ACIR y BSCV en PDF de arXiv | >10 MB; se usó ar5iv/HTML |
| ZipRec wiki (sourceforge.net) | Bloqueado por la herramienta |
| core.ac.uk (Garfinkel–McCarrin completo) | HTTP 403 |
| calhoun.nps.edu (Young et al. 2012, hashes de sector) | Página sin texto útil; **sin cifras de falsos positivos ni rendimiento** |
| repository.lsu.edu (PDF de la tesis) | Embargada; solo resumen |
| JpgScraper (elmi.hbku) | Sin respuesta; solo extracto |
| Lee et al. 2025 (FSI:DI 55, falsos positivos SQLite) | No localizada; citada solo por un proveedor |
| ChatAFL | No apareció; es fuzzing de protocolos `[sin verificar]`, no se persiguió |
| Actas DFRWS/IEEE 2018–2024 | No recorridas sistemáticamente; la cobertura es por búsqueda, no exhaustiva |

---

## Ideas originales que Blueless podría combinar

"Original" = no se vio descrito así en las búsquedas; no es una afirmación de novedad.

1. `[propuesta]` **Oráculo de restricciones unificado.** Cada validador emite restricciones ("el byte X del archivo está en algún bloque con CRC Y", "aquí empieza un NAL de longitud N", "el offset de xref apunta a `n 0 obj`") y un único solucionador asigna bloques a archivos con exclusividad. Primero propagación (lo forzado), después haz; SAT/ILP solo para subproblemas pequeños. Ataca el hueco de §7.
2. `[propuesta]` **Sustracción de lo conocido.** Antes de reensamblar, descartar bloques que pertenecen a archivos ya validados o a una base de hashes (Windows, programas, copias que el usuario aún tenga). Reduce el espacio de candidatos.
3. `[propuesta]` **El propio disco como donante.** Cosechar tablas Huffman, SPS/PPS, índices y muestras de los archivos sanos del mismo disco y usarlos para los huérfanos (une §3.1 y §4). Sin pedir al usuario un archivo de referencia.
4. `[propuesta]` **Búsqueda de bloques DEFLATE en todo el disco.** Un pase estilo rapidgzip que indexe inicios de bloque plausibles permite salvar texto de DOCX/XLSX/PDF sin cabecera. Los bytes de ventana desconocida se muestran como huecos.
5. `[propuesta]` **Procedencia por byte.** Cada byte de salida es `leído`, `deducido por restricción`, `estimado por modelo` o `ausente`. Un modelo nunca escribe sobre el original ni sube el nivel de evidencia; lo estimado va en un archivo aparte marcado.
6. `[propuesta]` **ML solo como ordenador de candidatos.** Cascada: filtros baratos → modelo pequeño → validador. El validador decide. Medir la ganancia en candidatos probados antes de incluir ningún modelo.
7. `[propuesta]` **Varias hipótesis visibles.** Cuando dos reensamblados empatan, ofrecer ambos con miniatura; la elección humana se convierte en restricción para el resto.
8. `[propuesta]` **Banco de pruebas público con precisión, no solo recall.** El piloto DOCX muestra que ampliar la búsqueda puede añadir basura (§5). Cada técnica entra solo si no baja la precisión de "Verificado".
9. `[propuesta]` **Aviso sobre escribir en el mismo disco.** En un disco formateado, "libre según el sistema de archivos actual" incluye justo los datos a recuperar. Escribir allí solo tendría sentido sobre sectores demostrados a cero o ya copiados y verificados, y aun así arriesga la única copia. Por defecto debe seguir siendo otro disco; cualquier excepción necesita diseño y pruebas propias.
