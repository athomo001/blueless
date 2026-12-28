# Plan de trabajo

**Este es el primer documento que se lee al retomar el proyecto.** Al terminar una tarea, se marca y se actualiza "Dónde vamos".

## Dónde vamos

- **Estado:** motor, consola, ventana, borrado e instalador escritos. Compilan sin avisos en Windows.
- **Primera prueba real (ventana):** corrigió el pingüino cortado y el 0 % eterno. Ahora busca por pasadas: tabla vigente, zona de la tabla anterior, por contenido y recorrido completo.
- **Sin ejecutar:** `blueless-disk` en Windows, el instalador con estos cambios y la ventana en Linux. No se prueba en el equipo de quien desarrolla.
- **Resultados:** árbol por ubicación y por tipo, casillas, miniaturas, vista previa, pausa y detener; se escanea una vez y se recupera lo marcado. Sin probar.
- **Publicado:** v0.0.1 con CI en verde.
- **Hecho después (sin probar en CI):** guardar y reabrir la sesión (JSON, no SQLite), fechas originales, espacio libre del destino.
- **ext2/3/4 (adelantado de 0.3):** inodos, carpetas y journal. `pruebas/ext_real.py` en verde en CI. Faltan *fast commits*, *inline data*, `meta_bg` y los casos T1-T16 de 12.
- **Linux (adelantado de 1.x, rama `develop`):** lista de discos, destino seguro, borrado y paquetes `.deb`, `.rpm` y AppImage. CI en verde (`33fd0bd`), con pruebas sobre un disco `loop`; falta probar en un equipo real.
- **Siguiente acción:** probar los paquetes en un Linux con escritorio; pasar `develop` a `main`; después, lo de 0.2.
- **Falta del alcance 0.1:** miniaturas de vídeo, inglés, pruebas con volúmenes de Windows y archivos de cámaras, *fuzzing*, firma.

**Pruebas:** se ejecutan en la integración continua (`.github/workflows/ci.yml`), no en el equipo de quien desarrolla.

## Orden y dependencias

```
P0 Investigación ─► F1 Base ─► F2 NTFS ─► F3 Formateados ─► F4 exFAT/FAT
        │              │            ▲                             │
        └─► P1 Experimentos ────────┘                             │
                       └─► F5 Discos reales ─► F6 Validación ─► F7 GUI ─► F8 Publicar 0.1
```

No se pasa de fase sin cumplir su **salida**.

## P0. Investigación

- [x] Herramientas, sistemas de archivos, carving, discos, competencia, forense (00–10)
- [x] Verificación en fuentes primarias (lo que sigue abierto pasa a P1)
- [x] Stack de Rust y forma de generar imágenes de prueba (11)
- [x] Ajustar SPEC con lo que la verificación cambie

**Salida:** toda afirmación de la que dependa el diseño tiene fuente leída o un experimento asignado en P1.

## P0.5. Investigación completa (antes de seguir programando)

- [x] ext2/3/4 (12)
- [x] APFS y HFS+ (13)
- [x] Btrfs, XFS, ZFS (14)
- [x] Volúmenes, RAID, cifrado, ReFS (15)
- [x] Medios y escenarios que faltaban (16)
- [x] Auditoría de incongruencias y del código (17)
- [x] Corregir los críticos de la auditoría (C1–C5) y A1, A2, A5, A6, A9, A10, A12, A13, M4–M7, M9, M17
- [x] Conclusiones de 12–16: ajustar SPEC, plan y mapas

**Salida:** cada sistema tiene guía de implementación y no quedan contradicciones conocidas.

### Pendiente de la auditoría

| Id | Falta | Fase |
|---|---|---|
| A3, A4 | Usar discos físicos y comparar número de disco, no letra (módulo `io` con FFI) | F5 |
| A11, M15, M16 | Copia reanudable, sin releer sectores malos, parar si el disco desaparece, tamaño real, espacio libre | F5 |
| A7, A8 | Separar varias generaciones antiguas y deducir la geometría (hoy solo avisa) | F3 |
| A14, M1–M3 | Memoria y coste con millones de registros | F2 |
| M8, M10–M14 | Particiones extendidas y validaciones menores | F2 |
| 15 §13 | Avisar de miembro de RAID/LVM; BitLocker To Go se toma por FAT; `BlockSource` sin `sector_size` | F5 |

## P1. Experimentos (necesitan administrador y solo tocan discos virtuales nuevos)

Los mecanismos generales son conocidos; esto fija el detalle exacto y deja las imágenes de prueba del motor. No bloquea F1 ni F2; sus resultados se necesitan antes de cerrar F3.

- [ ] E1 Script que crea un disco virtual, lo llena con archivos conocidos y guarda sus SHA-256
- [ ] E2 Borrar (NTFS, exFAT, FAT32) y volcar antes y después
- [ ] E3 Formato rápido: mismo cluster, distinto cluster, cambio de sistema
- [ ] E4 Formato completo: confirmar ceros
- [ ] E5 Borrado de FAT32: palabra alta del cluster
- [ ] E6 Shadow copies: crear, borrar, recuperar
- [ ] E7 TRIM en SSD, pendrive y SD (hardware de prueba sin datos valiosos)
- [ ] E8 BitLocker: leer por volumen y por disco, y tras formatear
- [ ] E9 Anotar resultados en cada documento y quitar marcas

Detalle de cada experimento: final de [01](investigacion/01-ntfs.md), [02](investigacion/02-fat-exfat.md) y §19 de [05](investigacion/05-discos-y-windows.md).

**Salida:** tabla "qué sobrevive" medida, no supuesta.

## F1. Base

- [x] Licencias MIT y Apache-2.0, README
- [x] Workspace `core` y `cli` (`gui` llega en F7)
- [ ] `git init` y CI con `fmt`, `clippy`, `test`, `cargo-deny`
- [x] `BlockSource` para imágenes
- [ ] Estado por rango (ok, ilegible, no leído)
- [x] Lectura de MBR y GPT (512 y 4096) y `diagnose`
- [x] Particiones extendidas
- [ ] CRC y GPT de respaldo
- [ ] Generador de imágenes de prueba con manifiesto
- [ ] Sesión SQLite y registro de auditoría

**Salida:** `blueless diagnose imagen.img` lista particiones; el hash de la imagen no cambia.

## F2. NTFS borrados

Guía: "Especificación de implementación" en [01](investigacion/01-ntfs.md). Crates en [11](investigacion/11-stack-rust.md).

- [ ] Arranque y geometría como parámetro
- [x] Registros MFT con *fixups*; atributos; registros de extensión
- [x] *Data runs*, residentes, *sparse*, ADS
- [x] Rutas con secuencia y huérfanos
- [x] Papelera `$I`
- [x] Fechas originales
- [x] LZNT1
- [x] `scan` y `recover` con nombres saneados
- [ ] `show`, sesiones SQLite
- [ ] *Fuzzing* de cada parser

**Salida:** CA-01 en NTFS; 24 h de *fuzzing* sin *panic* en esos parsers.

## F3. NTFS formateado

- [x] Barrido de registros `FILE` (misma geometría)
- [ ] Barrido de `INDX`
- [ ] Hipótesis de geometría y puntuación
- [ ] Separación de generaciones y árbol

**Salida:** CA-03 en NTFS con formatos hechos desde Windows.

## F4. exFAT y FAT

Guía: "Especificación de implementación" en [02](investigacion/02-fat-exfat.md).

- [x] exFAT: conjuntos borrados, `NoFatChain`, cadenas
- [x] FAT12/16/32: nombres largos, candidatos de palabra alta (sin caso real que la pierda)
- [x] Carpetas huérfanas tras formato; tamaño de cluster anterior deducido de `.` (FAT; sin caso probado que lo exija)
- [x] Rearmado en dos trozos confirmado por suma de control
- [x] Apartar clusters ya comprobados y audio al rearmar
- [ ] Varios trozos que no se distingan así: resolutor global ([inventos](inventos.md))
- [ ] Geometría anterior en exFAT
- [ ] Volúmenes creados y borrados desde Windows (E2, E5)
- [x] Arranque principal dañado: usar la copia (FAT32 sector 6, exFAT 12)

**Salida:** CA-01 y CA-03 en ambos.

## F5. Discos reales

Guía: §18 de [05](investigacion/05-discos-y-windows.md).

- [x] Listado y lectura cruda en Windows (sin probar en discos reales)
- [x] Protección de destino por unidad y disco físico (faltan VHD, `subst`, Storage Spaces)
- [x] `image` básico con mapa (adelantado)
- [x] IM-01, IM-03, IM-05: reanudar, sector exacto, mapa
- [ ] IM-02 y IM-04: recorte, raspado, zonas lentas
- [ ] IM-06 con un disco dañado real
- [x] Clonado forense con SHA-256 (RF-22; sin registro de auditoría)
- [ ] Diagnóstico: TRIM, BitLocker, muestreo

**Salida:** RS-01, RS-02 probados. Primera prueba con un disco formateado real.

## F6. Validación y carving

Guía: §8 de [04](investigacion/04-carving.md).

- [ ] Interfaz de validador incremental
- [x] PNG, ZIP/OOXML, JPEG, PDF, MP4, MP3 sobre el archivo entero (hasta 512 MiB)
- [ ] Probar con archivos reales de cámaras, móviles y codificadores
- [ ] Reensamblar lo mezclado usando los validadores
- [x] Estados con motivo; carving contiguo; fusión sin duplicados

**Salida:** CA-02 y CA-06.

## F7. Interfaz

- [x] Origen, objetivo y búsqueda con resultados (falta diagnóstico como pantalla propia)
- [x] Resultados en vivo y filtro por nombre y tipo
- [ ] Vista previa y selección
- [x] Pingüino animado según eventos reales; "reducir movimiento"
- [ ] Español e inglés; teclado

**Salida:** CA-07 con cinco personas.

## F8. Publicar 0.1

- [ ] Casos de NIST y comparación pública
- [ ] Informe de resultados, también las derrotas
- [ ] Comprobar nombre; firma del ejecutable

**Salida:** CA-05 y versión publicada.

## F9. Clonado compacto y borrado (0.2)

- [x] "Solo datos en uso"
- [ ] Imagen compacta sin pérdida
- [x] `blueless-disk`: rápido, seguro y ceros (BO-01 a BO-03, BO-05 en ceros; sin probar)
- [ ] BO-04 y BO-06

**Salida:** verificado en discos virtuales; BO-02 y BO-03 probados.

## Después

0.2 a 1.x según [SPEC.md](../SPEC.md) §12.

## Cómo trabajar cada tarea

1. Leer el documento de investigación que corresponde.
2. Escribir primero la prueba con su imagen y hashes.
3. Implementar lo mínimo que la pasa.
4. *Fuzzing* si lee datos del disco.
5. Marcar aquí y anotar lo aprendido.
