# Blueless — Investigación Open Source y Guía para Crear el Spec

> **Objetivo del proyecto:** Construir **blueless**, una herramienta de recuperación de datos desde cero: más rápida, más liviana, sin muros de pago, orientada a ingeniería real (recuperación de bloques, reconstrucción de estructuras y validación de integridad) en lugar de envolver herramientas viejas o mostrar escaneos eternos sin garantía.

## 1. Catálogo de proyectos Open Source (por capa técnica)

En lugar de copiar un solo programa, conviene estudiar cómo resuelven cada subproblema los proyectos abiertos más relevantes.

*(Nota: verifica siempre la licencia de cada repositorio —GPL, LGPL, Apache, MIT, etc.— antes de reutilizar código. Si vas a diseñar **blueless** desde cero, úsalos como referencia de algoritmos, casos borde y benchmarks.)*

### A. Adquisición, clonación y tolerancia a fallos

* **GNU ddrescue**: [Web oficial](https://www.gnu.org/software/ddrescue/) | [Git / Código fuente](https://ftp.gnu.org/gnu/ddrescue/)
  Clonación sector por sector con mapa de estado (bloques buenos, malos, no intentados) y estrategia adaptativa de reintentos. Es la referencia estándar para no destruir discos con sectores defectuosos.

* **Safecopy**: [SourceForge / Descargas](https://safecopy.sourceforge.net/)
  Utilidad de rescate de bajo nivel pensada para saltar zonas dañadas rápidamente y volver luego con estrategias distintas.

* **smartmontools (smartctl)**: [Web oficial](https://www.smartmontools.org/) | [GitHub](https://github.com/smartmontools/smartmontools)
  Aunque no recupera archivos, es clave para leer telemetría SMART, detectar errores físicos reales y entender el estado del dispositivo antes de escanear.

### B. Recuperación de tablas de particiones y carving clásico

* **TestDisk / PhotoRec**: [Web oficial y descargas](https://www.cgsecurity.org/wiki/TestDisk_Download) | [GitHub](https://github.com/cgsecurity/testdisk)
  **TestDisk** es la referencia obligada para reconstruir tablas de particiones (MBR/GPT) y sectores de arranque. **PhotoRec** es el *file carver* clásico basado en firmas (*magic bytes*) y validación básica de tamaños/estructuras.

* **Scalpel**: [GitHub](https://github.com/sleuthkit/scalpel)
  *Carver* de alto rendimiento configurable mediante reglas de cabecera/pie de archivo. Útil para estudiar cómo optimizar búsquedas en flujos grandes de bytes.

* **Foremost**: [SourceForge / Descargas](https://foremost.sourceforge.net/)
  Predecesor directo de Scalpel; sirve como referencia simple para entender la estructura de reglas de carving.

### C. Análisis forense y parsers de sistemas de archivos

* **The Sleuth Kit (TSK)**: [Web oficial](https://www.sleuthkit.org/sleuthkit/) | [GitHub](https://github.com/sleuthkit/sleuthkit)
  Colección modular de librerías y utilidades (`fls`, `icat`, `mmls`, `tsk_recover`, etc.) para analizar volúmenes y sistemas de archivos (NTFS, FAT, exFAT, ext2/3/4, HFS+, etc.). Ideal para estudiar cómo se recorren estructuras sin depender del driver del SO.

* **Autopsy**: [Web oficial](https://www.sleuthkit.org/autopsy/) | [GitHub](https://github.com/sleuthkit/autopsy)
  Capa de interfaz y flujo forense sobre TSK; sirve para ver qué funcionalidades esperan los usuarios profesionales (líneas de tiempo, hashes, filtros, etiquetado, reportes).

* **Recuperabit**: [GitHub](https://github.com/Lazza/RecuperaBit)
  Proyecto en Python enfocado en reconstruir estructuras de carpetas NTFS dañadas o formateadas a partir de restos de metadatos (MFT y relaciones padre-hijo).

### D. Recuperación específica de sistemas de archivos (Unix/Linux)

* **extundelete**: [SourceForge / Descargas](https://extundelete.sourceforge.net/)
  Recuperación de archivos borrados en `ext3`/`ext4` aprovechando el journal cuando aún conserva referencias a inodos.

* **ext4magic**: [SourceForge / Descargas](https://ext4magic.sourceforge.net/)
  Herramienta avanzada para `ext3`/`ext4` que usa el journal e historial de asignaciones para reconstruir archivos y directorios en ventanas de tiempo.

### E. Inspección de imágenes, contenedores y formatos

* **libewf**: [GitHub](https://github.com/libyal/libewf)
  Soporte para formatos de imagen forense (E01) con compresión y sumas de verificación. Útil si **blueless** quiere soportar imágenes comprimidas o verificables además de dispositivos crudos.

* **plaso (log2timeline)**: [GitHub](https://github.com/log2timeline/plaso)
  Motor para extraer y correlacionar líneas de tiempo y metadatos. Muy inspirador si quieres reconstruir contexto temporal entre archivos huérfanos.

* **YARA**: [Web oficial](https://virustotal.github.io/yara/) | [GitHub](https://github.com/VirusTotal/yara)
  Motor de coincidencia de patrones rápido. Útil como referencia para diseñar un motor propio de detección de firmas y clasificación de bloques sin convertir el escáner en algo lento.

## 2. Problemas reales que Blueless puede resolver mejor

Para que **blueless** sea realmente superior a las herramientas comerciales y más potente que un *carver* básico, el *spec* debería atacar los cuellos de botella reales:

1. **Mapa térmico de recuperabilidad antes de escanear:** Detectar rápidamente regiones vacías (ceros, `0xFF`, patrones de TRIM en SSD) frente a regiones con entropía/datos reales, evitando horas de escaneo inútil.

2. **Validación estructural, no solo *magic bytes*:** Un archivo solo cuenta como "recuperable" si pasa verificaciones internas reales (estructura de chunks, checksums internos, cabeceras coherentes), reduciendo basura y falsos positivos.

3. **Fragmentación y reconstrucción como grafo:** En vez de fallar al primer sector roto o archivo partido, modelar fragmentos candidatos y proponer empalmes con un nivel de confianza.

4. **Cero escritura accidental:** Lectura estricta en modo solo lectura sobre el origen; toda salida, índice y caché vive en otra unidad.

5. **Velocidad y bajo consumo:** Lectura secuencial por bloques grandes, procesamiento paralelo (I/O separado de CPU), uso mínimo de RAM y capacidad de pausar/reanudar con un índice persistente.

6. **Transparencia total:** Mostrar métricas reales durante el escaneo (MB/s, % de bloques vacíos, candidatos válidos vs. truncados) y permitir previsualizar/exportar lo ya encontrado mientras sigue corriendo.

## 3. Pasos para crear el Spec de Blueless (para trabajar con IA)

Sigue este orden para generar un documento técnico claro que cualquier IA pueda analizar, criticar y ayudarte a mejorar antes de escribir el código principal.

### Paso 1: Definir el alcance del MVP (v0.1)

No intentes soportar todos los sistemas de archivos y formatos el primer día. Define en el *spec*:

* **Entradas soportadas:** Imagen cruda (`.img` / `.dd`) y dispositivos en modo solo lectura.

* **Sistemas objetivo iniciales:** Elegir 1 o 2 (por ejemplo, `NTFS` y `exFAT`, o `ext4`) para validar el motor de metadatos.

* **Formatos prioritarios de validación:** 5–10 tipos muy comunes y verificables (ej. `JPEG`, `PNG`, `PDF`, `ZIP`, `SQLite`, `MP4`).

* **No-objetivos explícitos:** Qué **no** hará la v0.1 (por ejemplo, sin reparación de RAID, sin recuperación en la nube, sin GUI pesada al inicio).

### Paso 2: Definir arquitectura y presupuesto de rendimiento

Escribe las restricciones duras para que la IA no te proponga una arquitectura lenta:

* **Lenguaje sugerido:** Rust, C o C++ (o Zig) para máximo rendimiento, bajo consumo de memoria y control fino de buffers/I/O.

* **Modelo de ejecución:** Pipeline desacoplado en etapas:

  1. *Ingesta / Escaneo rápido de entropía y zonas vacías*

  2. *Detección de estructuras de FS / carving estructural*

  3. *Validación de integridad y deduplicación*

  4. *Índice local (SQLite o formato binario propio) + exportación*

* **Métricas objetivo:** Throughput mínimo en lectura secuencial, uso máximo de RAM (ej. < 512 MB aunque el disco sea de 4 TB) y tiempo de respuesta para abortar/reanudar.

### Paso 3: Especificar el formato de datos y salida

Define exactamente qué produce **blueless**:

* Estructura del **archivo de sesión/índice** (para pausar y reanudar sin perder horas).

* Metadatos de cada hallazgo: `offset_inicial`, `longitud`, `fragmentos[]`, `tipo_detectado`, `score_confianza (0-100)`, `estado_integridad (valido | parcial | corrupto)`, `hash`.

* Contrato de **CLI** claro y scriptable (salidas JSON para automatización + modo interactivo limpio).

### Paso 4: Diseñar la suite de pruebas sintéticas (antes del código real)

Un proyecto de recuperación sin pruebas reproducibles se rompe fácil:

* Crear imágenes pequeñas de prueba con casos conocidos: formateo rápido, tabla GPT corrupta, archivos fragmentados en 2–3 partes, relleno con ceros (simulando TRIM) y archivos truncados.

* Definir métricas de calidad:

  * **Recall:** % de archivos íntegros del dataset recuperados.

  * **Precisión:** % de archivos reportados como "válidos" que realmente se abren sin errores.

  * **Velocidad:** GB/minuto en disco local.

### Paso 5: Ciclo de revisión con la IA

Con los pasos 1–4 escritos en un archivo `SPEC.md`, pide a la IA una revisión específica en rondas:

1. **Ronda de arquitectura:** Buscar cuellos de botella de I/O, memoria o bloqueos en discos lentos/dañados.

2. **Ronda de casos borde:** Qué pasa con sectores de 512B vs. 4K, archivos > 4 GB, desconexión repentina o nombres con caracteres inválidos.

3. **Ronda de seguridad:** Garantizar que ningún comando pueda escribir por error sobre el disco origen.

4. **Ronda de diseño de módulos:** Recién aquí pedir la estructura de carpetas, interfaces y plan de implementación por hitos.

## 4. Plantilla base para tu `SPEC.md` (lista para copiar)

```
# Blueless — Technical Specification (v0.1)

## 1. Visión y objetivos
- Problema que resuelve:
- Ventaja clave frente a Recuva / PhotoRec / TestDisk:

## 2. Alcance del MVP
- Entradas soportadas:
- Sistemas de archivos objetivo:
- Formatos con validación estructural:
- Fuera de alcance (v0.1):

## 3. Requisitos no funcionales
- Lenguaje / stack:
- Límite de RAM:
- Objetivo de velocidad (MB/s):
- Garantía de solo lectura:
- Reanudación tras corte/pausa:

## 4. Arquitectura del pipeline
1. Mapa de superficie y entropía:
2. Descubrimiento de metadatos y fragmentos:
3. Validador de integridad:
4. Índice persistente y exportador:

## 5. Modelo de datos (Hallazgo)
- Campos obligatorios y reglas de confianza:

## 6. Plan de pruebas y benchmarks
- Datasets sintéticos:
- Métricas de éxito (recall, precisión, throughput):

## 7. Riesgos y preguntas abiertas
- ...
```