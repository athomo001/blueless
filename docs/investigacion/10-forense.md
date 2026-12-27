# 10 — Requisitos forenses y límites del hardware

Consultado: 2026-12-26. Marcas: **[sin verificar]** = de memoria; **[resumen]** = leído solo como extracto de buscador; **[secundaria]** = fuente comercial o divulgativa, no la norma; **[propuesta]** = decisión nuestra, no un hecho. Lo que va sin marca se leyó en el documento enlazado.

Esto no es asesoría legal. Ningún programa es "admisible" por sí solo: se admite (o no) una prueba, con su procedimiento y el testimonio de quien la obtuvo **[sin verificar]**.

## 1. Qué se exige a una herramienta forense

### 1.1 ISO/IEC 27037:2012

- Guía para identificar, recolectar, adquirir y preservar evidencia digital **[resumen]** — https://www.iso.org/standard/44381.html
- Principios: auditabilidad (un tercero puede revisar lo hecho), repetibilidad (mismo método y entorno, mismo resultado), reproducibilidad (mismo resultado con otras herramientas o entorno) y justificabilidad (poder defender cada decisión). Redacción exacta: ver la norma, que es de pago **[resumen][secundaria]** — https://truescreen.io/articles/iso-27037-digital-evidence-standard/
- Vista previa del índice — https://webstore.ansi.org/preview-pages/INCITS/preview_INCITS+ISO+IEC+27037+2012+(R2019).pdf **[resumen]**
- No se "certifica" un programa contra 27037; es una guía de procedimiento **[sin verificar]**.

### 1.2 SWGDE 17-F-002-2.0 (adquisición forense, 2023)

Todo en https://www.swgde.org/wp-content/uploads/2024/03/2023-06-15-SWGDE-Best-Practices-for-Computer-Forensic-Acquisitions-17-F-002-2.0.pdf

- Minimizar los cambios en el origen; bloqueador de escritura por hardware o software cuando sea posible. Si no se puede evitar alterar, documentarlo.
- Las herramientas deben validarse antes de usarse y el perito conocer sus limitaciones.
- Adquirir a imagen cruda o a un contenedor forense documentado y muy usado.
- Calcular hashes con algoritmo aprobado por NIST; verificar comparando con el hash del flujo de adquisición o del origen. La verificación puede no cubrir todo: sectores dañados, HPA o DCO.
- Revisar registros de errores, documentar los fallos.
- Datos mínimos: marca, modelo, serie, etiqueta; identificador del caso; tipo de adquisición, herramienta y versión; hashes; nombre y cargo de quien adquiere; fecha, hora y zona horaria; errores.
- Cadena de custodia en cada traspaso: identificador del objeto, quién entrega, quién recibe, fecha y hora, motivo.
- Tras verificar, trabajar sobre una copia.

Puede existir una revisión 2.1; comprobar en https://www.swgde.org/17-f-002 **[resumen]**.

### 1.3 NIST IR 8387 (preservación de evidencia, 2022)

Todo en https://nvlpubs.nist.gov/nistpubs/ir/2022/NIST.IR.8387.pdf

- Documentar el origen y cómo se creó cada imagen o archivo.
- Guardar los hashes separados de la evidencia, fuera del control de quien la maneja.
- Riesgos que nombra: alterar antes del hash; alterar, rehashear y sobrescribir el hash; colisiones MD5/SHA-1.
- Hashear lo antes posible; las cadenas de hashes sirven para protegerlos; blockchain no compensa para la mayoría.
- Hashes por bloques acotan qué parte quedó afectada si la comparación falla.
- MD5/SHA-1 aceptables si hace falta, preferibles los nuevos.

Marco general del proceso (recolección, examen, análisis, informe): NIST SP 800-86, de 2006 **[resumen]** — https://nvlpubs.nist.gov/nistpubs/Legacy/SP/nistspecialpublication800-86.pdf

### 1.4 Algoritmos de hash

- SWGDE acepta MD5 y SHA-1 para integridad e identificación de archivos si el hash queda bien registrado, pese a las colisiones **[resumen]** — https://www.swgde.org/documents/published-complete-listing/swgde-position-on-the-use-of-md5-and-sha1-hash-algorithms-in-digital-and-multimedia-forensics/
- NIST planea retirar SHA-1 para fines de 2030 **[sin verificar]**.
- **[propuesta]** SHA-256 obligatorio; MD5 y SHA-1 solo como columnas extra para cruzar con herramientas antiguas.

### 1.5 NIST CFTT: cómo se prueba una herramienta

**Borrados por metadatos** (borrador 1.1, 2009) — https://www.nist.gov/itl/ssd/cs/cftt/upload/dfr-req-1-1-pd-01.pdf

| ID | Exigencia (resumida) |
|---|---|
| DFR-CR-01 | Identificar todas las entradas borradas accesibles en metadatos residuales |
| DFR-CR-02 | Construir un objeto recuperado por cada una |
| DFR-CR-03 | Incluir todos los bloques no asignados que identifique la entrada |
| DFR-CR-04 | Componerlo solo con bloques del conjunto de bloques borrados |
| DFR-RO-01/02 | (Opcional) listar activos y sus atributos |
| DFR-RO-03 | (Opcional) informar los atributos recuperables |
| DFR-RO-04 | Si estima contenido: cada bloque a un solo archivo |
| DFR-RO-05/06 | Solo bloques del original y en su orden lógico |
| DFR-RO-07 | Mismo número de bloques que el original |
| DFR-RO-08 | Sustituir bloques reasignados por datos inocuos de igual longitud |

- Casos de prueba DFR-01 a DFR-17 (15–17 opcionales) **[resumen]** — https://arxiv.org/pdf/2512.16965
- Imágenes de prueba en CFReDS **[resumen]** (enlazadas desde el artículo anterior).

**Carving** (borrador público, abril 2014) — https://www.nist.gov/document/cftt-ffc-forensic-file-carving-tool-specification-version-10

| ID | Exigencia |
|---|---|
| FC-CR-01 | Un archivo por cada firma de cabecera soportada presente en el área de búsqueda |
| FC-CR-02 | Solo bloques del área de búsqueda |
| FC-CR-03 | Todos los bloques de un mismo archivo de origen |
| FC-CR-04 | El tipo declarado coincide con el contenido |
| FC-CR-05 | El resultado es un archivo válido de su tipo |

Plan de pruebas asociado **[resumen]** — https://www.nist.gov/document/cftt-fcc-forensic-file-carving-tool-test-assertions-and-test-plan-version-10

Ambas especificaciones son **borradores** y NIST no certifica productos **[sin verificar]**: Blueless puede decir "probado con los casos CFTT", nunca "certificado NIST".

Tensión a resolver: FC-CR-05 y la práctica forense piden no presentar como válido lo que no lo es; un recuperador quiere entregar también parciales. **[propuesta]** Entregarlos, pero en categoría y carpeta aparte.

## 2. Admisibilidad

- EE. UU.: la enmienda de 2023 a la Regla 702 exige que quien propone al experto demuestre que es "más probable que no" que se cumplen los requisitos, y apunta contra afirmaciones exageradas como "tasa de error cero" **[resumen]** — https://judicature.duke.edu/articles/the-2023-amendment-to-federal-rule-of-evidence-702-the-inside-story/ · texto: https://uscode.house.gov/us/usc/t28a/courtRules/Evid/aVII/rule702/
- Factores Daubert habituales: probado, revisado por pares, tasa de error conocida, estándares y aceptación **[sin verificar]**; sobre herramientas digitales **[resumen]** — https://ww2.coastal.edu/mmurphy2/materials/forensics/law/evidence
- El código abierto facilita la revisión y la falsabilidad, pero no sustituye la validación **[resumen]** — https://typeset.io/pdf/open-source-digital-forensics-tools-the-legal-argument-1-1ewsfczdnj.pdf
- Chile: la Fiscalía tiene un reglamento de custodia de especies incautadas (actualizado 2025) que define la evidencia digital; la cadena de custodia se documenta en un formulario único e ininterrumpido **[resumen]** — https://www.fiscaliadechile.cl/sites/default/files/documentos-transparencia/Reglamento_sobre_Custodia_Especies_Incautadas_actualizado_2025.pdf
- Chile: Ley 21.459 de delitos informáticos **[resumen]** — https://www.bcn.cl/leychile/navegar?idLey=21459
- Chile: arts. 187–188 del Código Procesal Penal sobre conservación de especies **[sin verificar]**.
- Se asume Chile solo como ejemplo; la jurisdicción del usuario no está confirmada.

## 3. Formatos e intercambio

### 3.1 E01 / EWF

Todo en https://raw.githubusercontent.com/libyal/libewf/main/documentation/Expert%20Witness%20Compression%20Format%20(EWF).asciidoc (documento de ingeniería inversa de libyal, no norma oficial; se leyeron los primeros 100 000 caracteres de 144 000).

- Trozos de 32 KiB por defecto, zlib o sin comprimir, con Adler-32.
- Hash MD5 del medio; secciones `digest` con MD5 y SHA1 (EnCase 6.12+). **No** se documenta un SHA-256 en esas secciones.
- Sección `error2`: rangos de sectores ilegibles, rellenados con ceros.
- Segmentos; EnCase los limita a unos 2000 MiB.
- La contraseña de E01 no cifra los datos.
- libewf es LGPLv3+ y lee/escribe E01 **[resumen]** — https://github.com/libyal/libewf/wiki

### 3.2 AFF4

Todo en https://raw.githubusercontent.com/aff4/Standard/master/inprogress/AFF4StandardSpecification-v1.0a.md (carpeta "inprogress").

- ZIP64 (o carpeta) con metadatos RDF en `information.turtle`.
- Compresión LZ4, Deflate o Snappy.
- Hash lineal MD5/SHA1/SHA256/SHA512/BLAKE2b y hash por bloques opcional.
- Distingue `aff4:Zero`, `aff4:UnknownData` (no leído a propósito) y `aff4:UnreadableData` (ilegible). Coincide con el principio de `BlockSource` de SPEC §6.

**[propuesta]** v0.1: imagen cruda + mapa + manifiesto de hashes (SWGDE admite imagen cruda si integridad y metadatos van aparte, §1.2). E01 de lectura en 0.2; AFF4 después.

### 3.3 DFXML

- XML para describir objetos forenses; esquema en https://github.com/dfxml-working-group/dfxml_schema **[resumen]**
- `fileobject` lleva nombre, hashes y ubicación; `byte_runs` son los tramos en el medio, cada uno con sus hashes opcionales **[resumen]** — https://forensics.wiki/digital_forensics_xml_schema · https://repository.data2type.de/DFXML/v_1.1.1/html/el.byte_run.html
- El XSD exige los hijos de `fileobject` en un orden fijo: validar la salida con `xmllint` en las pruebas **[resumen]** — https://raw.github.com/dfxml-working-group/dfxml_schema/v1.1.0/dfxml.xsd
- Encaja directo con la tabla `extent` de SPEC §8.

### 3.4 NSRL

- El RDS de NIST es un conjunto de hashes de software conocido; ahora se publica solo como RDSv3 en SQLite, con una variante mínima del conjunto "Modern"; los archivos son muy grandes **[resumen]** — https://www.nist.gov/itl/csd/secure-systems-and-applications/national-software-reference-library-nsrl/nsrl-download-0
- Sirve para ocultar o marcar archivos conocidos. "Conocido" no significa "benigno" ni "irrelevante" **[sin verificar]**.
- Para un usuario que recupera fotos: quita ruido de sistema tras una reinstalación. **[propuesta]** Importación opcional de un RDS local; nunca descargarlo (RS-06, sin red).

### 3.5 Líneas de tiempo

- Formato "body" de Sleuth Kit (una línea por objeto, campos separados por `|`, con MD5, nombre, inodo, modo, UID, GID, tamaño y cuatro tiempos en época Unix) **[resumen]** — https://wiki.sleuthkit.org/Body-file
- `mactime` lo ordena en una cronología **[resumen]** — https://manpages.ubuntu.com/manpages/noble/man1/mactime.1.html
- Plaso construye "súper líneas de tiempo" y exporta, entre otros, l2tcsv y json_line **[resumen]** — https://web.cecs.pdx.edu/~dmcgrath/courses/Su26/forensics/plaso.html
- **[propuesta]** Exportar body file (es trivial desde `finding`); no reimplementar Plaso.
- Los tiempos de NTFS se pueden falsificar y FAT guarda hora local sin zona **[sin verificar]**; ver [01](01-ntfs.md) y [02](02-fat-exfat.md).

## 4. Qué permite el hardware y qué no

### 4.1 SSD SATA/NVMe tras TRIM

Base: https://blog.elcomsoft.com/2025/06/what-trim-drat-and-dzat-really-mean-for-ssd-forensics/ **[secundaria]**

- TRIM/Deallocate lo envía el sistema operativo; después el controlador puede borrar ya, más tarde o nunca.
- Tres comportamientos al leer: indefinido (puede devolver datos viejos, ceros o basura), DRAT (siempre lo mismo, normalmente ceros), DZAT (ceros garantizados). La mayoría de SSD modernos, sobre todo NVMe, al menos DRAT.
- Leyendo por la interfaz normal, lo "trimeado" en la práctica no vuelve, aunque los datos sigan físicamente en la NAND.
- En unidades indefinidas, dos adquisiciones pueden dar hashes distintos.
- La recolección de basura puede actuar poco después de encender; hay bloqueadores de escritura que dejan pasar TRIM.

NVMe:
- El campo DLFEAT declara qué devuelve un bloque desasignado (ceros, 0xFF o "no informado") **[resumen]** — https://manpages.ubuntu.com/manpages/noble/man2/nvme_id_ns_dlfeat.2.html
- Deallocate es orientativo: declarar el comportamiento no garantiza que todo lo pedido se desasigne **[resumen]** — https://lists.gnu.org/archive/html/qemu-devel/2021-04/msg06197.html

Por USB:
- Windows 8+ envía UNMAP a dispositivos de la pila SCSI, incluido UASP **[resumen]** — https://learn.microsoft.com/en-us/windows/win32/w8cookbook/new-api-allows-apps-to-send--trim-and-unmap--hints-to-storage-media
- Si una caja concreta lo deja pasar depende del puente: no asumir "externo = sin TRIM" **[resumen][secundaria]** — https://kb.plugable.com/data-storage/trim-an-ssd-in-windows-10
- Windows puede reenviar TRIM a todo el espacio libre (`Optimize-Volume -ReTrim`) — https://learn.microsoft.com/powershell/module/storage/optimize-volume **[resumen]**. Por eso, en SSD, el tiempo con el volumen montado cuenta.

Consecuencia: el diagnóstico debe decir "lee ceros; con TRIM esto no se recupera por software", pero solo tras muestrear (SPEC §4).

### 4.2 Firmware (PC-3000 y similares)

Base: **[secundaria][resumen]**, laboratorio comercial — https://rossmanngroup.com/services/ssd-data-recovery/controllers

- PC-3000 SSD (ACE Lab) usa el "modo tecnológico" de ciertos controladores (Phison, Silicon Motion, Marvell) para reconstruir la capa de traducción (FTL). Entrar puede requerir puentear pines y cargar un microcargador.
- El soporte depende del controlador y firmware; varios modernos no están cubiertos, y las páginas consultadas se contradicen. Consultar la lista de ACE Lab.
- Tras TRIM, solo queda opción si la NAND aún no se borró y hay acceso tecnológico **[secundaria]** — https://rossmanngroup.com/problems/can-you-recover-data-after-trim
- Modo de fábrica para imagen de SSD: rara vez compensa **[secundaria]** — https://blog.elcomsoft.com/2025/06/what-trim-drat-and-dzat-really-mean-for-ssd-forensics/

Usa comandos propietarios por fabricante. **Fuera del alcance de Blueless**: riesgo de inutilizar la unidad y sin documentación pública **[sin verificar]**.

### 4.3 Chip-off

Base **[secundaria][resumen]** — https://rossmanngroup.com/services/ssd-data-recovery/chip-off-nand · https://rossmanngroup.com/technical-reference/how-ssd-controller-encryption-works

- Desoldar la NAND y leerla exige reconstruir después FTL, aleatorizado XOR y ECC.
- Con cifrado ligado al controlador (AES siempre activo), la NAND cruda es texto cifrado y sin controlador no hay clave: hay que reparar el controlador original.
- Los bloques ya borrados salen borrados.
- En encapsulados que integran controlador y NAND, no es viable.

Es trabajo de laboratorio: ningún software lo hace desde el PC.

### 4.4 HDD SMR

- Tres modelos: gestionado por el disco, por el host, o consciente del host; algunos admiten TRIM **[resumen]** — https://www.wikipedia.org/wiki/Shingled_recording
- El soporte de TRIM varía según fabricante y modelo **[resumen]**, foro — https://learn.microsoft.com/en-us/answers/a/6897923
- El disco traduce direcciones lógicas a físicas; tras TRIM puede devolver ceros aunque el plato conserve la magnetización, y recuperarlo exigiría trabajo de firmware **[secundaria][resumen]** — https://rossmanngroup.com/technical-reference/smr-hard-drive-recovery
- No encontramos mediciones publicadas de cuánto sobreviven copias viejas en la caché persistente. Diseño de cachés SMR, sin enfoque forense **[resumen]** — https://www.ccs.neu.edu/~pjd/papers/muCache-MASCOTS-2020.pdf
- Escribir en un SMR dispara reorganización interna en segundo plano **[sin verificar]**: otra razón contra evacuar al mismo disco (RF-20).

### 4.5 Resumen de límites para software

| Situación | Blueless por la interfaz normal | Laboratorio |
|---|---|---|
| HDD CMR, borrado o formato rápido, sin reescritura | Sí | No hace falta |
| Sectores sobrescritos | No | En la práctica tampoco **[sin verificar]** |
| SSD/SMR que devuelve ceros tras TRIM | No | A veces, según controlador |
| SSD con TRIM indefinido | Quizá; imagen inmediata | — |
| Sectores defectuosos | Parcial, con imagen | Posible mejora |
| Fallo mecánico o de electrónica | No | Sí |
| Cifrado sin clave | No | No |

### 4.6 Caso "datos recuperables sin un segundo disco"

Escribir lo recuperado en sectores "sin datos" del mismo disco **altera el origen**, contra §1.2 y §1.3, y "el sistema de archivos dice libre" no significa "no hay datos": ahí están justamente los borrados y los restos aún no descubiertos. Ya está recogido como RF-20 en SPEC (aceptación explícita, desactivado en modo forense). Técnica en [09](09-reconstruccion-in-situ.md). Nunca compatible con un informe que afirme integridad del origen.

## 5. Requisitos que Blueless debe cumplir

Todo esto es **[propuesta]**, derivada de las secciones anteriores.

| ID | Requisito | De | Versión |
|---|---|---|---|
| FO-01 | Origen abierto solo lectura (RS-01); el informe declara si hubo bloqueador físico (lo indica el usuario) y que Blueless no impide escrituras de Windows ni del firmware | §1.2, §4.1 | 0.1 |
| FO-02 | SHA-256 de la imagen calculado al adquirir, por flujo y por bloques; comando `verify` | §1.2, §1.3 | 0.1 |
| FO-03 | SHA-256 de cada archivo recuperado, releído desde el destino | §1.2 | 0.1 |
| FO-04 | Rangos no leídos e ilegibles registrados y distintos de ceros reales | §1.2, §3.2 | 0.1 |
| FO-05 | Registro de auditoría solo-añadir, encadenado por hash: comandos, opciones, versión y hash del binario, errores, hora con zona. El hash final se muestra para anotarlo fuera | §1.3 | 0.1 |
| FO-06 | Metadatos de caso: identificador, operador, marca/modelo/serie, notas, traspasos de custodia | §1.2, §2 | 0.1 básico |
| FO-07 | Determinismo: misma imagen + misma versión + mismas opciones = mismos hallazgos, IDs y hashes, con cualquier número de hilos; prueba automática | §1.1 | 0.1 |
| FO-08 | Procedencia por hallazgo: fuente de evidencia, extents en bytes, método, motivo del estado; lo inferido se distingue de lo leído | §1.1, §1.5 | 0.1 |
| FO-09 | Informe HTML legible + JSON/CSV, con limitaciones y lo no examinado; sin prometer "tasa de error cero" | §2 | 0.1 (amplía RF-12) |
| FO-10 | Exportar DFXML validado contra el XSD | §3.3 | 0.2 |
| FO-11 | Exportar body file | §3.5 | 0.2 |
| FO-12 | Leer E01; AFF4 después | §3.1, §3.2 | 0.2+ |
| FO-13 | Filtro con RDS de NSRL local y opcional | §3.4 | 0.3 |
| FO-14 | Correr CFTT DFR-01–17 y carving, publicar resultados y tasas de error por versión | §1.5, §2 | 0.1 (ya en SPEC §11) |
| FO-15 | Medir bloques compartidos: ningún bloque en dos hallazgos "Verificado"; bloques reasignados marcados | DFR-RO-04/08 | 0.1 |
| FO-16 | Modo forense: desactiva RF-19/RF-20, exige imagen o confirma trabajo sobre original | §4.6 | 0.1 |
| FO-17 | Diagnóstico honesto de TRIM/SMR/cifrado; derivar a laboratorio sin intentar comandos de fabricante | §4 | 0.1 |
| FO-18 | Sesión, registro e informe fuera del disco de origen (RS-02) | §1.2 | 0.1 |

## 6. Fuentes que fallaron o quedaron incompletas

| Fuente | Problema |
|---|---|
| `nist.gov/itl/ssd/software-quality-group/.../cftt-technical/deleted-file` | HTTP 404 |
| Texto de ISO/IEC 27037 | De pago; solo extractos y fuentes secundarias |
| `nist.gov/.../nsrl-download/non` | Solo describe conjuntos auxiliares y RDS 2.41; no el esquema de RDSv3 (tablas sin verificar) |
| arXiv 2512.16965 | El PDF no se pudo leer; solo extracto del buscador |
| Especificación EWF | Leída hasta 100 000 de 144 000 caracteres |
| Specs CFTT finales (no borrador) | No encontradas |
| CPP de Chile arts. 187–188 | Sin texto oficial |
| Especificación NVMe (nvmexpress.org) | No consultada; DLFEAT vía páginas man |
| Lista oficial de ACE Lab | No consultada |
| Estudios de remanencia en SMR | No encontrados |

## 7. Pendiente

1. Descargar el esquema real de RDSv3 y el XSD DFXML vigente.
2. Conseguir las imágenes CFReDS de borrados y carving y añadirlas a CI.
3. Experimento propio: TRIM en SSD SATA, NVMe y caja USB, y en un HDD SMR (hito 0).
4. Revisión de FO-06 y FO-09 por un perito de la jurisdicción donde se vaya a usar.
