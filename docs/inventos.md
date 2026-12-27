# Inventos de Blueless

Ideas de diseño propias. Todo aquí es **[propuesta]**: nada está probado. No se afirma que sean inéditas hasta revisar la literatura.

## I-1. Recuperar sin copiar: cuatro formas de entregar

Caso de referencia: datos recuperables en un disco grande, sin un segundo disco donde ponerlos.

| Modo | Qué hace | Escribe en el origen | Espacio extra |
|---|---|---|---|
| **A. Unidad virtual** | Los hallazgos aparecen como una unidad de solo lectura; se navegan y abren | Nada | Ninguno |
| **B. Reconstrucción en el sitio** | Reescribe solo el índice (metadatos) para que los archivos reaparezcan donde ya están | Megabytes, reversible | Un pendrive para el diario |
| **C. Evacuación al mismo disco** | Copia a zonas demostradamente vacías | Lo recuperado | Pendrive para el diario |
| **D. Otro disco** | Copia normal | Nada | Igual a lo recuperado |

Orden de recomendación: D si hay disco; si no, A, luego B, y C como último recurso. El modo A permite ver y elegir, pero los archivos siguen "borrados" en el disco.

Límites conocidos ([09](investigacion/09-reconstruccion-in-situ.md)):
- **A:** usar Dokany o WinFsp. ProjFS queda descartado porque copia a disco lo que se abre.
- **B tras formato** solo es viable con la misma geometría (tamaño de cluster, inicio y tipo), o resucitando el sistema antiguo, que equivale a escribir un formateador que conserve datos. No se promete. Los casos asequibles, por orden: arranque o tabla de particiones dañados; exFAT borrado y contiguo; FAT32; NTFS.
- **C** necesita además un sistema de archivos que describa lo copiado. Solo es sencillo si hay espacio sin particionar y a ceros; si no, cuesta casi lo mismo que B.
- TestDisk *undelete* solo copia: B va más allá de lo que hace.

## I-2. Escritura con plan, simulación y deshacer (modos B y C)

1. **Escaneo completo** del disco. No se escribe con un mapa a medias.
2. **Mapa de reclamaciones:** cada sector queda marcado como reclamado por un hallazgo (de cualquier generación), por un metadato antiguo o actual, con datos sin dueño, a ceros, o ilegible.
3. **Plan:** lista exacta de sectores a escribir, con contenido anterior y nuevo.
4. **Simulación:** el plan se aplica en una capa virtual (*copy-on-write*) sobre el disco. Se monta y se verifica cada archivo por hash. El disco no cambia.
5. **Diario de deshacer** guardado fuera del disco (un pendrive basta en B).
6. **Aplicación** con el volumen bloqueado y desmontado, verificando cada sector.
7. **Comprobación** y, si algo falla, `blueless undo`.

Reglas:
- En C solo se escribe en sectores **a ceros y sin reclamar**, leídos en esta sesión.
- Nunca se escribe mediante el sistema de archivos montado: Windows elegiría los sectores y podría pisar registros borrados.
- Disco del sistema: solo desde un arranque externo (WinPE).
- El ejecutable de escaneo no contiene código de escritura; lo hace un binario aparte, `blueless-writer`.
- El modo forense desactiva B y C.

**Riesgo que no desaparece:** una zona a ceros puede ser parte legítima de un archivo que no se detectó (sin metadatos y fragmentado). Escribirla lo daña. El diario restaura los sectores, pero la interfaz debe exigir que el usuario lo acepte. Si un SSD aplicó TRIM, el diario tampoco devuelve lo que el controlador descarte.

## I-3. Solucionador global de clusters

En vez de recuperar archivo por archivo, resolver todo el disco a la vez: cada cluster pertenece como mucho a un archivo. Cada archivo verificado reduce las opciones de los demás. Se procesa de la evidencia más fuerte a la más débil y se deshacen asignaciones cuando surge una contradicción.

## I-4. Fusión de testigos

Un archivo perdido deja huellas en varios sitios: registro MFT, índice de carpeta, journal, miniatura, atajo, caché. Blueless las une en una sola ficha: un testigo aporta el nombre, otro el tamaño, otro una vista previa para confirmar un reensamblado.

## I-5. Arqueología de generaciones

Cada formato deja una capa. Mostrarlas como una línea de tiempo: "disco como estaba antes del formato de tal fecha", sin mezclar capas.

## I-6. Huella de sectores conocidos

Si el usuario conserva copias parciales (correo, nube, otro equipo), se calculan hashes por sector y se localizan esos archivos en el disco. Los localizados reclaman sus clusters y alimentan I-3.

## I-7. Escaneo que se adapta

Muestrear primero, leer antes las zonas con metadatos y mostrar resultados útiles en minutos; dejar para el final las regiones a ceros.

## I-9. Catálogo de fantasmas

Antes del carving, listar lo que existió (MFT, índices, journal, atajos, búsqueda de Windows, nube) con nombre, ruta, tamaño y procedencia. La recuperación va dirigida y da nombre a lo tallado. Fuentes en [08](investigacion/08-fuentes-no-convencionales.md).

## I-10. Validación visual

Comparar la foto reconstruida con la miniatura que Windows guardó de ella. Distingue "recuperado" de "abre pero está mezclado".

## I-11. Volumen testigo

Leer además el `C:` del equipo que usaba el disco perdido: ahí quedan las huellas de I-9 e I-10. Opcional y con consentimiento; sin credenciales ni cookies.

## I-12. El propio disco como donante

Tomar tablas, cabeceras e índices de los archivos sanos para reconstruir los huérfanos del mismo origen ([07](investigacion/07-experimental.md)).

## I-13. Texto desde flujos comprimidos rotos

Localizar bloques DEFLATE en todo el disco para rescatar texto de DOCX, XLSX y PDF sin cabecera. Lo desconocido se muestra como hueco.

## I-14. Procedencia por byte

Cada byte de salida es leído, deducido, estimado o ausente. Un modelo de ML solo ordena candidatos: nunca decide, ni sube el estado, ni rellena el original.

## I-15. Varias hipótesis visibles

Si dos reensamblados empatan, mostrar ambos; la elección de la persona pasa a ser una restricción del solucionador (I-3).

## I-8. Explicación por archivo

Cada resultado dice por qué está en ese estado y muestra un mapa de sus sectores: intactos, pisados, supuestos.
