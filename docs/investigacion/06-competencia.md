# 06 · Competencia

Consultado el 2026-12-26. Precios en USD salvo que se indique; cambian a menudo.

**Cómo leer las citas**
- Sin marca: leído en la página citada (mediante un extractor automático que resume; comprobar antes de publicar cifras).
- **(res.)**: visto solo en el resumen del buscador, no abrí la página. Fiabilidad menor.
- **[sin verificar]**: de memoria o inferencia propia.

## 1. Resumen

- El modelo dominante es *escaneo gratis, pagar para guardar*: [R-Studio](https://www.r-studio.com/data-recovery-software/), [UFS Explorer](https://www.ufsexplorer.com/ufs-explorer-standard-recovery/), [Disk Drill](https://www.cleverfiles.com/disk-drill-windows.html), [EaseUS](https://www.easeus.com/data-recovery-wizard/free-data-recovery-software.htm), [Stellar](https://www.stellarinfo.com/windows-data-recovery-professional.php).
- Gratis sin tope de tamaño: PhotoRec/TestDisk (GPL), Windows File Recovery (línea de comandos) y Recuva Free. Ver límites abajo.
- Hueco para Blueless **[sin verificar: inferencia de esta investigación]**: ninguna de las revisadas combina gratis sin tope, GUI sencilla, árbol de carpetas tras formato y estado de contenido verificado antes de recuperar.
- Ya hay varios clones abiertos en Rust, muy jóvenes (§6). "Open source en Rust" no basta como diferencia.

## 2. Precios, límites y modelo de cobro

| Herramienta | Límite gratis | Precio de pago | Modelo | Plataforma |
|---|---|---|---|---|
| **Recuva** | Recuperación básica sin tope publicado [sin verificar] | Pro 24,95 ([macmyths](https://macmyths.com/recuva-free-vs-professional-what-you-actually-get/), dice tomarlo de CCleaner el 2026-10-07; duración no indicada). Digital Trends habla de 25 al año (res.) | Freemium | Windows ([Wikipedia](https://en.wikipedia.org/wiki/Recuva)) |
| **PhotoRec / TestDisk** | Sin límite | 0 | GPL v2+ ([PhotoRec](https://www.cgsecurity.org/wiki/PhotoRec), [TestDisk](https://www.cgsecurity.org/wiki/TestDisk)) | Multiplataforma |
| **Windows File Recovery** | Sin precio | 0 | Propietario de Microsoft, CLI ([Microsoft](https://support.microsoft.com/en-us/windows/experience/backup-recovery/windows-file-recovery)) | Windows |
| **DMDE** | Hasta 4000 archivos por operación, solo del panel actual; sin restaurar carpetas anidadas ([ediciones](https://dmde.com/manual/editions.html)) | Express 20 (1 año), Standard 48 (perpetua), Pro 95 / 133 ([compra](https://dmde.com/buy.html)) | Temporal o perpetua | Win, Linux, macOS, DOS ([descargas](https://dmde.com/download.html)) |
| **R-Studio** | Demo: solo archivos < 1024 KB; permite crear imágenes ([oficial](https://www.r-studio.com/data-recovery-software/)) | ~49,99 FAT, 59,99 NTFS, 79,99 completo, 179,99 Corporate, 899 Technician ([Capterra](https://www.capterra.com/p/33908/R-Studio/), res.) | Perpetua (terceros; algunos dicen mensual, contradictorio) | Win, macOS, Linux [sin verificar] |
| **UFS Explorer Standard** | Escaneo, vista previa e imagen sin límite; guardar solo archivos ≤ 256 KB ([oficial](https://www.ufsexplorer.com/ufs-explorer-standard-recovery/)) | Desde 69,95; Professional desde 699,95 ([pedido](https://www.ufsexplorer.com/order/), res.) | Perpetua, una licencia por SO | Win, macOS, Linux |
| **GetDataBack Pro** | La prueba permite previsualizar ([oficial](https://runtime.org/gdb.htm)); reseñas dicen que no guarda nada (res.) | 79, actualizaciones de por vida ([oficial](https://runtime.org/gdb.htm)) | Perpetua | Windows |
| **EaseUS DRW** | 2 GB según reseñas; la página oficial menciona un límite sin decir cuál ([oficial](https://www.easeus.com/data-recovery-wizard/free-data-recovery-software.htm)) | 69,95 mes · 99,95 año · 149,95 de por vida (2 PC); 39,95 semana ([compra](https://www.easeus.com/datarecoverywizardpro/drw-pro-buy.html), [producto](https://www.easeus.com/data-recovery-wizard/free-data-recovery-software.htm)). La página muestra además otra lista (89,95 / 119,95 / 169,95) | Temporal o perpetua; dice "sin cuotas de renovación" | Windows, macOS |
| **Disk Drill** | 100 MB en Windows ([oficial](https://www.cleverfiles.com/disk-drill-windows.html)); otras páginas dicen 500 MB (res.) | 59 año · 89 de por vida, 3 equipos ([Pro](https://www.cleverfiles.com/disk-drill-windows-pro.html)) | Suscripción con autorenovación o perpetua; sin reembolso salvo obligación legal | Windows, macOS |
| **Recoverit** | 100 o 500 MB, fuentes en conflicto (res.) | 99,95: mensual, anual o perpetua, 2 PC ([tienda](https://recoverit.wondershare.com/buy/store.html)) | Mensual y anual con autorenovación; la perpetua no incluye versiones mayores futuras; 7 días de garantía | Windows, macOS |
| **Stellar** | 1 GB ([oficial](https://www.stellarinfo.com/windows-data-recovery-professional.php)); otra página suya dice 2 GB compartiendo en redes (res.) | Standard 39,99 · Professional 69,99 · Technician 199 (oferta) ([oficial](https://www.stellarinfo.com/windows-data-recovery-professional.php)); otras páginas dan cifras distintas (res.) | Licencia por PC | Windows, macOS |

## 3. Funciones

✔ confirmado en fuente · ✖ confirmado que no · ? no comprobado (no significa que falte).

| Función | Recuva | PhotoRec | TestDisk | WinFR | DMDE | R-Studio | UFS Std | GetDataBack | Disk Drill |
|---|---|---|---|---|---|---|---|---|---|
| GUI | ✔ | ? | ✖ [sin verificar] | ✖ | ✔ | ✔ | ✔ | ✔ | ✔ |
| NTFS / exFAT / FAT | ✔ | ✔ (carving) | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| Conserva nombres y rutas | ✔ solo por metadatos | ✖ | ✔ borrados | ✔ modos NTFS | ✔ | ✔ | ✔ | ✔ | ✔ [sin verificar] |
| Carving por firmas | ✔ | ✔ 480+ extensiones | ✖ [sin verificar] | ✔ | ✔ [sin verificar] | ✔ | ✔ IntelliRAW | ? | ✔ |
| Imagen de disco | ✖ [sin verificar] | ? | ? | ✖ [sin verificar] | ✔ | ✔ | ✔ multipasada y mapa de sectores malos | ? | ✔ |
| Pausar y reanudar sesión | ? | ✔ [sin verificar] | ? | ✖ [sin verificar] | ? | ? | ✔ | ? | ? |
| RAID | ✖ [sin verificar] | ✖ [sin verificar] | ✖ [sin verificar] | ✖ | ✔ [sin verificar] | ✔ | ✖ (otra edición) | ✖ [sin verificar] | ? |
| Vista previa | ✔ miniaturas | ✖ [sin verificar] | ✖ [sin verificar] | ✖ | ✔ [sin verificar] | ✔ | ✔ | ✔ | ✔ |

Fuentes de la tabla: [Recuva](https://en.wikipedia.org/wiki/Recuva), [PhotoRec](https://www.cgsecurity.org/wiki/PhotoRec), [TestDisk](https://www.cgsecurity.org/wiki/TestDisk), [WinFR](https://support.microsoft.com/en-us/windows/experience/backup-recovery/windows-file-recovery), [DMDE](https://dmde.com/manual/editions.html), [R-Studio](https://www.r-studio.com/data-recovery-software/), [UFS](https://www.ufsexplorer.com/ufs-explorer-standard-recovery/), [GetDataBack](https://runtime.org/gdb.htm), [Disk Drill](https://www.cleverfiles.com/disk-drill-windows.html).

Extras de otras suites:
- EaseUS: recupera mientras escanea, filtros, repara MP4/MOV/JPEG, NAS, más de 1000 formatos, según su [propia página](https://www.easeus.com/data-recovery-wizard/free-data-recovery-software.htm).
- Stellar: imagen, SMART y reparación de foto/vídeo en Professional; RAID en Technician ([oficial](https://www.stellarinfo.com/windows-data-recovery-professional.php)).
- DMDE Professional: informes con sumas de verificación, exportar lista a HTML, lectura de E01, reanudar copias con log, flujos ADS de NTFS, uso comercial ([ediciones](https://dmde.com/manual/editions.html)).
- Disk Drill: indicador de probabilidad de recuperación, montar resultados como disco, "Recovery Vault" preventivo ([oficial](https://www.cleverfiles.com/disk-drill-windows.html)).

### Windows File Recovery, en detalle
- Modos `regular`, `extensive`, `ntfs`, `segment`, `signature`. En FAT/exFAT solo `extensive` y `signature` ([Microsoft](https://support.microsoft.com/en-us/windows/experience/backup-recovery/windows-file-recovery)).
- Origen y destino deben ser distintos; `regular` no se recomienda para discos formateados o corruptos (misma fuente).

### PhotoRec
- Lee sin usar el sistema de archivos, abre el origen en solo lectura; los archivos fragmentados pueden salir incompletos y descarta los menores de lo que indica su cabecera ([wiki](https://www.cgsecurity.org/wiki/PhotoRec)).
- No devuelve nombres ni carpetas; salida en `recup_dir.N` con nombres tipo `f0001234.jpg` ([documentación](https://www.cgsecurity.org/testdisk_doc/photorec.html), res.).

## 4. Quejas reales de usuarios

Son anécdotas; no miden frecuencia.

| Queja | Herramienta | Fuente |
|---|---|---|
| El escaneo profundo devuelve nombres numéricos sin carpetas, porque salta la MFT | Recuva | [foro Piriform](https://forum.piriform.com/topic/43106-recover-a-full-folder-structure/) (res.; la página falló al abrirla) |
| Lista archivos que luego no abren; en escaneo profundo solo recupera el primer fragmento | Recuva | [foro Piriform](https://forum.piriform.com/topic/40156-recuva-indicates-the-files-are-there-but-none-will-open/) (res.; falló al abrirla) |
| "Mostró 21.000 archivos" y tras pagar no recuperó nada; corruptos o de 0 bytes | EaseUS | [Rossmann](https://rossmanngroup.com/is-easeus-data-recovery-safe), cita a un usuario de Reddit. Ojo: Rossmann es un laboratorio competidor |
| Reembolso denegado culpando al hardware; renovaciones preseleccionadas y cancelaciones ignoradas | EaseUS | [misma fuente](https://rossmanngroup.com/is-easeus-data-recovery-safe) |
| Miniatura correcta, archivo gris al abrir | EaseUS | [SmartCustomer](https://www.smartcustomer.com/reviews/easeus.com) (res.) |
| Reembolso negado tras un escaneo de 2 h sin resultados | Disk Drill | [Trustpilot](https://es.trustpilot.com/review/diskdrill.com?page=2) (res.; nota media allí favorable, ~4,4) |
| No recuperó ni una imagen y el usuario pide reembolso | Stellar | [Capterra](https://www.capterra.com/p/170163/Stellar-Phoenix-Windows-Data-Recovery/reviews/) (res., 2023–2024) |
| Interfaz densa o anticuada, intimida al usuario doméstico | DMDE, R-Studio, UFS | [TechRadar sobre DMDE](https://www.techradar.com/reviews/dm-disk-editor-and-data-recovery-software) (res.) |

De aquí sale un principio de Blueless: *listar no es recuperar*.

## 5. Funciones profesionales que faltan en las gratuitas

Contraste entre Recuva Free, PhotoRec, TestDisk y WinFR frente a las de pago. Las ausencias en las gratuitas son **[sin verificar]** salvo lo citado en §3.

1. Árbol de carpetas reconstruido tras formato, combinando metadatos y carving.
2. Imagen del disco con mapa de sectores malos, multipasada, integrada en la GUI ([UFS](https://www.ufsexplorer.com/ufs-explorer-standard-recovery/) lo ofrece en su prueba; GNU [ddrescue](https://www.gnu.org/software/ddrescue/) lo hace por CLI).
3. Sesiones: guardar, reanudar, no reescanear.
4. Validación estructural y estado por archivo antes de recuperar.
5. Informe forense: hashes, log, exportación de lista (solo Pro en [DMDE](https://dmde.com/manual/editions.html)).
6. Imágenes E01 y discos virtuales VHD/VMDK (Recuva lo reserva a Pro según [macmyths](https://macmyths.com/recuva-free-vs-professional-what-you-actually-get/)).
7. BitLocker con clave ([UFS](https://www.ufsexplorer.com/ufs-explorer-standard-recovery/)).
8. RAID ([R-Studio](https://www.r-studio.com/data-recovery-software/)), ADS, compresión NTFS, particiones perdidas, SMART.
9. Reparación de vídeo/foto truncados ([EaseUS](https://www.easeus.com/data-recovery-wizard/free-data-recovery-software.htm)).

## 6. Proyectos open source recientes

Datos autodeclarados en cada README; no ejecuté ninguno.

| Proyecto | Qué declara | Licencia | Madurez vista |
|---|---|---|---|
| [mxbilal/recover](https://github.com/mxbilal/recover) | NTFS/FAT32/exFAT, carving 27 formatos, imagen tipo ddrescue, veredicto valid/suspect/corrupt, BLAKE3; GUI Tauri en curso | MIT | 0 estrellas, 14 commits, sin releases |
| [chukfinley/rescueforge](https://github.com/chukfinley/rescueforge) | ~30 firmas con validación estructural, undelete NTFS/FAT/ext4, `manifest.csv` de rechazados | MIT/Apache-2.0 | 0 estrellas, 4 commits |
| [EnyellValdez/Enyell-Recover](https://github.com/EnyellValdez/Enyell-Recover) | GUI+CLI Windows, NTFS/FAT/exFAT, 30+ formatos, particiones perdidas, SMART | Apache-2.0 | 0 estrellas; sin firma de código ni tasas publicadas |
| [ManethonSega/Unearth](https://github.com/ManethonSega/Unearth) (fork) | Undelete en FAT/exFAT/NTFS/ext/HFS+, carving 150+ formatos, imagen reanudable; asume contiguo | no confirmada | 0 estrellas, 670 commits |
| [ussoewwin/Windows-Burrow-Recover](https://github.com/ussoewwin/Windows-Burrow-Recover) (res.) | MFT, carving, instantáneas VSS | ? | ? |
| [tpt-solutions/tpt-usb-rescue](https://github.com/tpt-solutions/tpt-usb-rescue) (res.) | USB degradados, imagen con mapfile | ? | pre-alpha |

Referencias clásicas: [TestDisk](https://github.com/cgsecurity/testdisk), [The Sleuth Kit](https://github.com/sleuthkit/sleuthkit), [RecuperaBit](https://github.com/Lazza/RecuperaBit) (carpetas NTFS desde restos de MFT), [Scalpel](https://github.com/sleuthkit/scalpel). Revisar licencia antes de reutilizar código: GPL no es compatible con distribuir Blueless como MIT/Apache.

Ideas a revisar: VSS como fuente de recuperación (Burrow) y registro de candidatos rechazados con motivo (rescueforge).

## 7. UX: imitar y evitar

**Imitar**
- Asistente de pocos pasos y versión portátil desde USB (Recuva, [Digital Trends](https://www.digitaltrends.com/computing/recuva-professional-review/), res.).
- Miniaturas en cuadrícula ([Recuva](https://en.wikipedia.org/wiki/Recuva)).
- Resultados y recuperación mientras sigue el escaneo ([EaseUS](https://www.easeus.com/data-recovery-wizard/free-data-recovery-software.htm)).
- Indicador de probabilidad y filtros por tipo, fecha, tamaño ([Disk Drill](https://www.cleverfiles.com/disk-drill-windows.html)), pero con motivo verificable en lugar de porcentaje opaco.
- Escaneos en niveles ([GetDataBack](https://runtime.org/gdb.htm), 4 niveles).
- Guardar la sesión y recuperar sin reescanear ([GetDataBack](https://runtime.org/gdb.htm), [UFS](https://www.ufsexplorer.com/ufs-explorer-standard-recovery/)).

**Evitar**
- Enseñar miles de archivos sin haber leído su contenido (§4).
- Descubrir el límite al pulsar "Recuperar"; autorenovación; cifras de límite distintas según la página (§2).
- Dos escaneos con resultados incompatibles (rápido con nombres, profundo sin ellos): fusionarlos en un solo árbol.
- Estética de editor hexadecimal como pantalla principal.
- Modos que el usuario debe elegir sin saber qué es NTFS o "segment" (WinFR).

## 8. Evaluación comparativa

### NIST CFTT
- Separa dos problemas: recuperación por metadatos y *carving* sin ellos. Enlaces: [índice](https://www.nist.gov/itl/ssd/software-quality-group/computer-forensics-tool-testing-program-cftt/cftt-technical-0), [especificación de carving](https://www.nist.gov/document/cftt-ffc-forensic-file-carving-tool-specification-version-10), [plan de pruebas](https://www.nist.gov/document/cftt-fcc-forensic-file-carving-tool-test-assertions-and-test-plan-version-10), [imágenes CFReDS](https://cfreds-archive.nist.gov/filecarvingtestreports.html).
- Casos DFR-01 a DFR-17 ([Lyle 2013](https://www.nist.gov/system/files/documents/2017/05/08/aafs-2013-lyle-dfr.pdf)): 1 y 2+ fragmentos, nombres no ASCII, archivo grande, sobrescritos, 1000 archivos, directorios, actividad aleatoria, listados grandes y rutas profundas. **Usarlos como base de la batería de Blueless.**
- Resultados 2013, seis herramientas anonimizadas (misma fuente): sin sobrescritura, NTFS 273/273 en todas; exFAT entre 254 y 270 de 273; FAT 792–807 de 819. Con sobrescritura, las recuperaciones mezclan datos de varios archivos y algunas marcan como sobrescritos archivos intactos. En FAT, adivinar la continuación suele mezclar archivos.
- Informes DHS de 2015: [X-Ways](https://www.dhs.gov/sites/default/files/publications/508_Test%20Report_NIST_X-Ways%20Forensics%2016.0%20SR-4_August%202015_Final_1.pdf), [FTK](https://www.dhs.gov/sites/default/files/publications/508_Test%20Report_NIST_FTK%20v3%203%200%2033124%20(Revised)_August%202015_Final_0.pdf), [Sleuth Kit](https://www.dhs.gov/sites/default/files/publications/508_Test%20Report_The%20Sleuth%20Kit%203%202%202%20-%20Autopsy%202%2024%20Test%20Report_November%202015_Final.pdf) (res.). No encontré informes recientes.

### Gernot 2026 ([arXiv 2612.13225v2](https://arxiv.org/abs/2612.13225), prepublicación sin revisión por pares)
PhotoRec, Foremost, Scalpel, Scalpel3 y tsk_recover; 40 imágenes de 512 MiB (FAT32, exFAT, ext4, NTFS), 26.584 archivos ([PDF](https://arxiv.org/pdf/2612.13225)).
- El criterio de "recuperado" cambia el ranking: Scalpel es último exigiendo identidad exacta (0,064) y primero exigiendo 90 % de cobertura (0,931), con precisión 0,014 y 56 GB escritos por GB de imagen. PhotoRec lidera en exacto (0,757).
- En archivos borrados o sin metadatos: 51,2 % lo recuperan ambos métodos, 38,2 % solo carving, 0,1 % solo metadatos. **Hay que combinar los dos.**
- Fragmentados: PhotoRec baja de 0,974 (simple) a 0,520; con metadatos se recuperan enteros.
- Tras formato rápido: tsk_recover encontró entradas antiguas en FAT32 (0,898) y exFAT (0,467), y **nada en NTFS**. Los carvers: 0,635–0,751 sobre 0,754 aún presentes.
- Límites: formateado con herramientas Linux, no con Windows; sin SSD; imágenes pequeñas. El NTFS de Windows puede comportarse distinto: un parser que barra registros MFT huérfanos debería superar ese "nada", pero está por demostrar **[sin verificar]**.

## 9. Cómo puede Blueless ser superior

Priorizado. Las metas son propuestas, sin medir. Medir siempre con coincidencia **exacta (SHA-256)**, publicando además precisión y volumen escrito, contra Recuva, PhotoRec, WinFR, DMDE Free y tsk_recover.

| P | Ventaja | Cómo se mide |
|---|---|---|
| 1 | **Árbol tras formato rápido** (caso de referencia): barrer MFT/entradas huérfanas en todo el volumen | En imágenes formateadas con Windows: ≥ 90 % de los archivos contiguos con metadatos supervivientes, con ruta y SHA-256 correcto (CA-03); superar a Recuva y tsk_recover en las mismas imágenes |
| 2 | **Verdad antes de recuperar**: leer y validar contenido | ≥ 99 % de "Verificado" abren; < 1 % de intactos marcados "Sobrescrito" (fallo visto por NIST) |
| 3 | **Un solo resultado** que fusiona metadatos y carving sin duplicados | Recall ≥ el mayor de PhotoRec y tsk_recover en cada escenario; duplicados < 1 % |
| 4 | **Gratis sin topes**, sin cuenta, red ni renovación | 0 límites de tamaño o número; prueba: recuperar cientos de GB completos |
| 5 | **Fácil como Recuva** | Usuario sin conocimientos recupera una carpeta borrada en ≤ 4 pantallas y ≤ 2 min de interacción (sin contar escaneo); prueba con 5 personas |
| 6 | **Seguro**: origen solo lectura, destino en otro disco, imagen integrada con mapa de sectores | Hash del origen intacto; 100 % de intentos de guardar en el origen bloqueados |
| 7 | **Sesiones robustas** | Tras matar el proceso se pierde ≤ 10 s; reabrir resultados sin reescanear |
| 8 | **Benchmark público y reproducible** (casos DFR de NIST + formato real de Windows) | Script, imágenes y hashes publicados; se muestran también los casos perdidos |
| 9 | **Fragmentados sin metadatos** (JPEG/MP4 en 2 trozos), tras v0.1 | Superar el 0,520 de PhotoRec en el escenario fragmentado |
| 10 | **Informe profesional gratis** (CSV/JSON, hashes, motivos) | 100 % de recuperados con hash y motivo |

**No prometer:** recuperar datos sobrescritos, a ceros o descartados por TRIM; ni igualar a R-Studio/UFS en RAID en la v0.1.

Frente a los clones en Rust (§6), la diferencia tiene que ser resultados publicados, ejecutable firmado y reconstrucción tras formato probada en discos reales.

## 10. Fuentes que fallaron

| URL | Fallo |
|---|---|
| ccleaner.com/recuva | 403 (reportado al encargar la tarea) |
| https://www.ccleaner.com/knowledge/recuva-free-vs-professional | 403 |
| https://www.r-studio.com/Data_Recovery_Software.shtml | 404 |
| https://www.r-studio.com/Buy_Now.shtml | 404; precios de R-Studio sin fuente oficial |
| https://www.capterra.com/p/33908/R-Studio/pricing/ | 403 |
| https://www.nist.gov/itl/ssd/software-quality-group/computer-forensics-tool-testing-program-cftt/cftt-technical/deleted-file | 404 |
| https://arxiv.org/html/2612.13225 | 404 (se usó el PDF) |
| Dos hilos de forum.piriform.com (§4) | error TLS |

Pendiente: no probé ninguna herramienta; no revisé Reddit directamente; faltan MiniTool, ZAR, ReclaiMe y X-Ways (salvo su informe DHS).
