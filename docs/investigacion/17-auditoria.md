# 17. Auditoría de código y documentos

Fecha: 2026-12-26.

**Sobre qué versión.** El código cambió mientras se auditaba (`image`, `salvage`, copia del arranque, estado "sin comprobar"). Los hallazgos y las líneas corresponden a la versión de las 18:52, con las pruebas repetidas sobre ella. `cargo test` (12 pruebas) y `clippy` pasan.

**Cómo se confirmó.** Pruebas temporales sobre una copia del código, fuera del repo, con imágenes sintéticas. No se leyó ningún disco real. "Confirmado" = reproducido. "Confirmado por lectura" = se deduce del código sin ambigüedad. "Sospecha" = falta comprobarlo.

**Estado (2026-12-26, posterior a la auditoría).** Corregidos: C1–C5, A1 (falta comprobar el espacio libre del destino), A2, A5, A6, A9, A10, A12, A13, M4 (cuenta los omitidos; falta la opción para incluirlos), M5, M6, M7, M9 y M17. A7 y A8 solo en parte. El resto está en [PLAN](../PLAN.md). Los textos de abajo describen el código anterior.

**Resumen.** 5 críticos, 14 altos. Lo peor: varios caminos entregan archivos con contenido falso o vacío como recuperados, con código de salida 0; y una partición MBR que llega al final del disco hace que se ignore la tabla entera.

---

## Críticos

### C1. MBR con la última partición hasta el final del disco: todo el disco se toma como NTFS
- **Dónde:** `crates/core/src/lib.rs:180-189` (`boot_sector`), `:256` (`diagnose`).
- **Causa:** el sector 0 es un MBR (no se reconoce), así que se prueba "la copia" en el último sector del disco. Ahí está la copia del arranque de la última partición NTFS. Resultado: `tabla=ninguna, inicio=0, fs=Ntfs`.
- **Reproducir (confirmado):** imagen de 1 MiB, MBR con partición en el sector 64 hasta el final, arranque NTFS en el sector 64 y su copia en el último.
- **Efecto:** todos los clusters se leen desplazados; salida basura marcada "probable" o "sin comprobar". Regresión introducida con la copia del arranque.
- **Corrección:** buscar primero GPT y MBR; usar la copia solo por partición. Sobre el disco entero, solo si no hay tabla válida, y exigir que `total_sectors` de la copia cuadre con el tamaño.

### C2. Trabajar sobre la imagen convierte lo ilegible en ceros "buenos"
- **Dónde:** `crates/core/src/image.rs:12-44`, `crates/cli/src/main.rs:226-240`, `README.md:31`.
- **Causa:** `image` escribe ceros y un `.map`, pero nada vuelve a leer el `.map`. El README recomienda "primero `image`, y trabaja sobre la copia" y promete que los archivos tocados salen como `.parcial`. Sobre la copia no sale ninguno: salen como correctos, salida 0.
- **Estado:** confirmado por lectura.
- **Corrección:** `ImageFile::open` carga `<img>.map` si existe e informa esos tramos como ilegibles; añadir una prueba `image` → `recover`.

### C3. Fragmentos de extensión sin validar: contenido mezclado en silencio
- **Dónde:** `crates/core/src/ntfs.rs:408-431`.
- **Causa:** se añaden las extensiones de cualquier generación con el mismo número y secuencia compatible, se ordenan por VCN inicial y se concatenan los runs sin comprobar continuidad (`vcn_last` ni se lee). 01 §3.3 y E2 piden lo contrario.
- **Reproducir (confirmado):** archivo de 8 KiB (A, B) más un registro de extensión sobrante con VCN 1 → X. Sale A, X; `ok`. Basta un resto de otro formato, `$LogFile`, o un VHD guardado dentro del volumen.
- **Corrección:** guardar `vcn_first`/`vcn_last`; exigir cadena sin huecos ni solapes; preferir extensiones de la misma zona de MFT; si hay dos candidatas distintas, estado "dudoso".

### C4. Falta el primer fragmento: archivo de 0 bytes "recuperado"
- **Dónde:** `ntfs.rs:418` y `:455-458` (tamaño tomado de `group[0]`).
- **Causa:** en un fragmento con VCN > 0 los campos de tamaño valen 0.
- **Reproducir (confirmado):** base con nombre y una extensión con `$DATA` VCN 5. Resultado `size=0`, `ok`, se crea un archivo vacío.
- **Corrección:** si `group[0].start_vcn != 0`, marcar incompleto y decirlo.

### C5. CompactOS/WOF (y otros *reparse*) se recuperan como ceros
- **Dónde:** `ntfs.rs:155-196` (no se lee `0xC0`), `:443`.
- **Reproducir (confirmado):** `$DATA` sin nombre *sparse* + `$DATA:WofCompressedData`. Sale un archivo del tamaño correcto, todo ceros, `ok`. 01 §11: "detectarlo siempre". Igual con deduplicación y marcadores de nube.
- **Corrección:** detectar el atributo `0xC0` o el flujo `WofCompressedData` y marcar "no soportado".

---

## Altos

### A1. Tamaño no validado: un registro dañado llena el disco destino
`ntfs.rs:270-281`. Los huecos *sparse* no se comprueban contra nada. **Confirmado:** en un volumen de 1 MiB, un registro declara 2^52 bytes; se habían escrito 256 MiB cuando la prueba lo cortó. **Corrección:** rechazar (o pedir confirmación) si el tamaño supera el volumen o el espacio libre del destino; exportar huecos como *sparse*. También afecta al `$UsnJrnl:$J` de un formato anterior, que se lista como archivo normal (sospecha).

### A2. `extract` no encuentra la copia del arranque en particiones
`ntfs.rs:477`: usa `src.len() - start` como tamaño; `scan` usa el de la partición. **Confirmado:** MBR, arranque principal borrado, copia al final de la partición (no del disco): `scan` halla el archivo y `extract` da `invalid data`. **Corrección:** guardar la geometría del `scan` en `Found` (y no releer el arranque por cada archivo).

### A3. No se puede usar un disco físico con `recover` ni con `image`
`main.rs:77-79`. Con `\\.\PhysicalDriveN` `same_drive` devuelve siempre `true`. **Confirmado:** `image \\.\PhysicalDrive99 x.img` → salida 4. Es el caso principal (RAW, partición perdida, disco dañado; SPEC §3). **Corrección:** comparar números de disco (`IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, 05 §2); eso requiere un módulo `io` con `unsafe` acotado.

### A4. RS-02 solo compara la letra
`main.rs:64-80`. Guardar en `D:` cuando `D:` y `E:` son particiones del mismo disco está permitido, igual que un VHD alojado en el origen o Storage Spaces. SPEC RS-02 exige otro disco **físico** y bloquear si no se sabe. **Confirmado por lectura.** Además `//./E:` y `\\?\E:` no casan con el prefijo y saltan la protección (sospecha: falta ver si llegan a abrirse bien). Misma corrección que A3.

### A5. Comprobación de sobrescritura muda cuando falla el arranque del MFT
`ntfs.rs:328-341`. Sin fallback a `$MFTMirr` (01 E2 `arranque_MFT`). Con el registro 0 dañado, **todos los archivos vivos se listan como perdidos** (y duplicados). **Confirmado.** Lo mismo con `$MFT` fragmentado mediante `$ATTRIBUTE_LIST` (habitual en volúmenes grandes muy usados): los registros de los tramos no descritos por el registro 0 cuentan como restos. **Confirmado.** **Corrección:** usar el mirror; unir las extensiones del registro 0 antes de `mark_current`; si no hay MFT fiable, avisar.

### A6. Nombre en un registro de extensión: el archivo desaparece
`ntfs.rs:405`: se descarta si el registro base no tiene `$FILE_NAME`, aunque una extensión lo tenga. **Confirmado** (0 hallazgos). Ocurre con muchos enlaces duros o ADS. Las extensiones cuyo registro base ya no existe también se pierden sin aviso (01 §3.3). **Corrección:** tomar el nombre de las extensiones; listar huérfanas. Actualizar PLAN F2 ("registros de extensión" marcado hecho).

### A7. Se mezclan generaciones en las rutas
`ntfs.rs:344-371`. `by_number` junta todas las generaciones y gana la primera por posición. **Confirmado:** `viejo.txt` de `carpeta_vieja` sale como `carpeta_nueva/viejo.txt`. Viola SPEC §8. **Corrección:** agrupar por zona de MFT/generación y resolver padres dentro del grupo.

### A8. Geometría tomada solo del arranque actual
`ntfs.rs:69-94`. Si el formato nuevo cambió el cluster, los runs viejos apuntan a otro sitio y salen archivos falsos "probable" (01 §16; el README lo advierte, el programa no). Contradice SPEC §6 "nunca se toma solo del sector de arranque". Los registros de otro tamaño (1024/4096) además se descartan. **Confirmado por lectura.** **Corrección:** 01 §20; como mínimo, comprobar `asignado / (VCN_final+1) == cluster` sobre los registros y avisar.

### A9. Nombres que chocan hacen perder archivos
`main.rs:204-206`. Un archivo borrado `a` y una carpeta borrada `a` (de épocas distintas): los hijos no se guardan (`os error 183`). **Confirmado.** **Corrección:** añadir sufijo también a las carpetas.

### A10. El renombrado a `.parcial`/`.incompleto` sobrescribe
`main.rs:219-221`. `fs::rename` en Windows reemplaza el destino. **Confirmado** (el primitivo). Una segunda ejecución, o un archivo recuperado que ya se llame `x.parcial`, se pierde; contradice "Nunca sobrescribe" (RF-11). **Corrección:** reservar el nombre marcado con `create_new`.

### A11. `image`: disco desconectado o muy dañado
`image.rs:21-44`, `lib.rs:158-177`.
- Si el dispositivo desaparece, sigue bisecando todo lo que queda, sector a sector, y entrega una imagen de ceros. 05 §18.4-18.5 pide parar y guardar el mapa. (Confirmado por lectura.)
- Un sector malo se toca **14 veces** (bisección más "un solo reintento"). **Confirmado.** Con ~90 s por lectura mala (05 §10.3), son ~20 min por sector. Contradice RF-04 "sin reintentos" y el comentario de `salvage`.
- Sin salto exponencial (05 §15.3).
- El mapa solo se escribe al final: si se interrumpe, queda una imagen sin mapa, con ceros indistinguibles, y no se puede reanudar (RF-04, SPEC §6).

**Corrección:** distinguir códigos de error; mapa incremental y reanudable; no releer los padres de un sector ya fallado; saltar tras errores.

### A12. El escaneo calla lo que no pudo leer
`ntfs.rs:241` descarta la lista de `salvage`. Si parte de la MFT es ilegible, faltan archivos y no se dice. **Confirmado por lectura.** FO-04. **Corrección:** devolver los tramos e informar bytes ilegibles.

### A13. Un sector ilegible en la zona GPT aborta todo
`lib.rs:265`, `:274` (`?`). **Confirmado:** sector 1 ilegible → `diagnose` falla aunque haya un MBR válido. No se usa la GPT de respaldo. **Corrección:** tratar el error como "no hay cabecera" y seguir.

### A14. Memoria
`ntfs.rs:235-250`, `:408-431`. **Medido:** 500 000 registros con 600 bytes residentes → 947 MB. La meta es < 512 MB con 4 TB (SPEC §11); un volumen así puede tener varios millones de registros. **Corrección:** guardar posición y releer bajo demanda; no clonar datos residentes; sesión en disco.

---

## Medios

| Id | Dónde | Hallazgo | Estado | Corrección |
|---|---|---|---|---|
| M1 | `ntfs.rs:354-360` | Rutas en O(n²) con muchos registros del mismo número: 20 000 → 0,5 s, 40 000 → 1,8 s; 1 M serían minutos u horas | Confirmado | Índice por (número, secuencia) y memorizar rutas |
| M2 | `ntfs.rs:433-440` | `taken` recorre bit a bit; muchos registros con runs enormes cuelgan el programa | Sospecha | Comparar por palabras de 64 bits; fusionar intervalos |
| M3 | `ntfs.rs:339`, `:358` | Coste de `mark_current` = registros × runs de la MFT | Sospecha | Intervalos ordenados y búsqueda binaria |
| M4 | `main.rs:139-141` | Los "sobrescrito" y "no soportado" se omiten sin contarlos: salida 0 aunque no se recupere nada, y no hay forma de forzarlos (SPEC §9 `--state`). Un solo cluster ocupado basta | Confirmado | Resumen de omitidos; opción para incluirlos |
| M5 | `main.rs:125-137` | Nombres del disco impresos sin filtrar: secuencias ANSI controlan la consola (RS-03) | Confirmado | Sustituir caracteres de control al imprimir |
| M6 | `main.rs` (`println!`) | Cerrar la tubería (`scan img \| more`, salir) provoca *panic*, salida 101; en `recover` corta la recuperación | Confirmado | `writeln!` e ignorar `BrokenPipe` en la salida |
| M7 | `main.rs:236` | `fs::write` sobrescribe un `<destino>.map` existente | Confirmado | `create_new` |
| M8 | `lib.rs:274-283` | Sin particiones extendidas; MBR solo con sector de 512 (RF-02 pide 512 y 4096) | Confirmado por lectura | EBR con conjunto de visitados; probar 4096 |
| M9 | `main.rs:117-123` | Un volumen NTFS que falla (`?`) impide procesar los siguientes | Confirmado por lectura | Informar y continuar |
| M10 | `ntfs.rs:201-204` | Registro con un fixup roto se descarta entero; 01 §2.1 pide marcarlo y conservar lo sano | Confirmado por lectura | Parcial con confianza baja |
| M11 | `ntfs.rs:123-137`, `:213-224` | Menos validación que 01 E2/E3: se aceptan runs de longitud 0 y sin terminador; no se usa `used` del registro | Confirmado (runs) | Aplicar la tabla E3 |
| M12 | `ntfs.rs:112-116` | Nombres con *surrogates* sueltos pasan a U+FFFD (01 §3) | Confirmado por lectura | WTF-16 con `OsString::from_wide` |
| M13 | `main.rs:168-172` | El corte a 200 bytes se come la extensión; nombre + `__` + flujo puede pasar de 255 | Confirmado (corte) | Cortar conservando extensión; limitar el total |
| M14 | `main.rs:171-172` | No trata `CONIN$`, `CONOUT$`, `COM¹`, `CON .txt` | Confirmado que pasan; efecto en Windows 11 sin probar | Ampliar la lista y recortar el *stem* |
| M15 | `lib.rs:48-71` | El tamaño de dispositivo se estima leyendo: redondea a 4 KiB (se pierden los últimos sectores, donde va la copia del arranque) y una zona mala en un punto de sondeo puede acortarlo. En `\\.\X:` la copia queda además fuera sin `FSCTL_ALLOW_EXTENDED_DASD_IO` (05 E-01) | Lectura / sospecha | `IOCTL_DISK_GET_LENGTH_INFO` |
| M16 | `image.rs`, `main.rs:228` | No comprueba espacio libre ni límite de 4 GiB de FAT32 antes de horas de copia | Confirmado por lectura | Comprobar al empezar |
| M17 | `Cargo.toml` | Sin `overflow-checks` en *release* (11 §10): un desbordamiento pasa en silencio | Confirmado | Activarlo |

Bajo: `create_new` pone el número tras la extensión (`foto.jpg.1`); profundidad de ruta 128 frente a 1024 de 01; errores de escritura en el destino con `PermissionDenied` dicen "ejecutar como administrador" (salida 3); los flujos `__nombre` no se distinguen de un archivo real con ese nombre; lectura sin orden físico (saltos en HDD).

**Sin pánicos en los parsers:** 3 millones de registros mutados sin fallo. No es el *fuzzing* de 24 h de CA-05.

---

## Requisitos incumplidos o imposibles

| Requisito | Situación |
|---|---|
| RS-02 | No se cumple (A3, A4). Imposible sin FFI: `unsafe_code = "forbid"` está a nivel de workspace; 11 prevé permitirlo solo en `io` |
| SPEC §6 "cero y no leído nunca se confunden" | No se cumple (C2, A11, A12) |
| SPEC §6 geometría como parámetro | No (A8) |
| SPEC §8 no mezclar generaciones | No (A7, C3) |
| RF-04 | Parcial: no reanudable, reintenta (A11) |
| RF-11 | Sin fechas; puede sobrescribir (A10) |
| RS-03 | Sin `unsafe` ni pánicos hallados; faltan límites (A1, A14, M1) y *fuzzing* |
| SPEC §10 (v0.1) SHA-256, `verify`, auditoría | Nada todavía |
| Meta de RAM | No (A14) |

---

## Promesas de README y PLAN

- `README.md:9` "incluidos fragmentados y carpetas borradas": falla en C3, C4, A6, A9.
- `README.md:11` "Nunca escribe en el origen": el origen no se abre para escribir, pero `recover` e `image` pueden escribir en el mismo disco físico (A4).
- `README.md:31` "Los archivos tocados salen como `.parcial`": falso sobre la imagen (C2).
- `docs/PLAN.md:8` dice "no se programa hasta cerrar P0.5", y se está programando (`image`, marcado como adelantado).
- `docs/PLAN.md:9` no menciona `image` ni el rescate de sectores.
- PLAN F1 tiene `git init` dos veces y "licencias, README" sin marcar aunque existen; el directorio aún no es un repositorio git.
- PLAN: "No se pasa de fase sin cumplir su salida", pero F2 y F3 avanzan con F1 sin cerrar.
- PLAN F2 "[x] registros de extensión" y "[x] *sparse*": ver C3, C4, A6, A1.

## Contradicciones entre documentos

1. `SPEC.md:192` CA-07 "≤ 4 pantallas"; `diseno-visual.md:41-47` y PLAN F7 definen cinco.
2. 01 "Implicaciones" 8 sitúa geometría, `INDX` y formateados en v0.2; SPEC §2/§3 los pone en 0.1. SPEC no menciona LZNT1 ni papelera, que 01 pone en 0.1.
3. `SPEC.md:30` da "0.3 – 0.5" para ext4/RAID; §12 no define 0.5. §12 tampoco recoge RF-18, RF-19 ni RF-20 en sus versiones.
4. 02 ("Implicaciones" 4) y 04 (§5, implicaciones 3, 4 y 7) citan secciones de un SPEC anterior (§8, §9, §10, §12, §19) que ya no corresponden.
5. 05 §15.6 y §15.9 piden corregir textos del SPEC que ya no están.
6. Estados: SPEC §7 (seis), 01 "Implicaciones" 6 (otros seis) y el código (cuatro, con "sin comprobar" que ningún documento define).
7. 11 §10 propone `blueless-core/`, `rust-version` y perfil *release*; el código usa `crates/core` y no tiene los otros dos.
8. SPEC §10 numera RS-07 entre RS-02 y RS-03.
9. `docs/README.md:14` una línea vacía parte la tabla; no lista 00 en su fila de forma clara ni 12-16.

## No auditado

- Documentos 12-16 (aparecieron durante la auditoría) y contradicciones de estos con el resto.
- Comportamiento en dispositivos reales y como administrador.
- `pruebas/dftt_ntfs.py` no se ejecutó (descarga de red).
- `assets/` y `docs/mapas/`.

## Orden propuesto

1. C1, C2 (poco código, evitan resultados falsos).
2. C3, C4, C5, A1, A6 (integridad del contenido).
3. A2, A9, A10, M7, M4, M6.
4. A3/A4 (módulo `io` de Windows), A11, A13.
5. A5, A7, A8, A14.
