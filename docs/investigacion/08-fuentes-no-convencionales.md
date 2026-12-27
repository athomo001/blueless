# 08 — Fuentes de evidencia no convencionales

Consultado: 2026-12-26. Alcance: contenido, versiones, miniaturas, nombres, rutas y hashes de archivos perdidos en Windows. **Fuera de alcance:** credenciales y contraseñas.

## Cómo leer este documento

- Sin marca: página abierta y leída.
- `[vía buscador]`: resumen de resultados de búsqueda; la página no se abrió. No dar por cierto.
- `[sin verificar]`: de memoria, sin fuente.
- `[propuesta]`: idea nuestra.
- Las licencias hay que confirmarlas en el fichero LICENSE antes de reutilizar código.

## Aviso previo: en qué disco está cada fuente

Casi todas estas fuentes viven en el **perfil de usuario del volumen del sistema** (`%LOCALAPPDATA%`, `%APPDATA%`, `C:\ProgramData`, `C:\Windows`), no en el disco de datos `[sin verificar]`. Si se formateó un disco secundario de 2 TB, las miniaturas, el índice, los LNK y la nube hay que buscarlos en el **C: del equipo que usaba ese disco**, y en el propio disco solo quedan `$MFT`, `$UsnJrnl`, slack, `$RECYCLE.BIN` y temporales junto a los documentos. Por tanto Blueless debe aceptar **dos entradas**: volumen perdido y volumen(es) testigo `[propuesta]`.

## Resumen

| Fuente | Contenido | Nombre/ruta | Hash | Valor |
|---|---|---|---|---|
| MFT residente, `$I30`, `$UsnJrnl` | pequeños | sí | no | muy alto |
| thumbcache + Windows Search | miniatura, resumen de texto | sí | no | muy alto |
| Cachés de Office, AutoRecover, editores | versiones completas | parcial | no | muy alto |
| OneDrive / Drive / Dropbox | copia local o en la nube | sí | según cliente `[sin verificar]` | muy alto |
| File History, VSS, imagen de sistema | versiones completas | sí | no | muy alto |
| Papelera de Windows | completo | sí | no | alto |
| LNK, jump lists, Prefetch, Timeline | no | sí | no | medio (nombres) |
| Amcache | no | sí | SHA-1 parcial | medio |
| Cachés de navegador, Content.Outlook | copias de descargas/adjuntos | URL | no | medio |
| pagefile, hiberfil, slack | fragmentos | a veces | no | bajo y caro |

## 1. NTFS: lo que queda en el propio volumen

Detalle de estructuras en [01-ntfs.md](01-ntfs.md).

### 1.1 Datos residentes en la MFT
- **Ubicación/formato:** toda la información de un archivo, incluido el contenido, está en registros MFT o en espacio descrito por ellos ([Microsoft Learn](https://learn.microsoft.com/en-us/windows/win32/fileio/master-file-table)). Los archivos de unos cientos de bytes (≈700) caben dentro del registro ([Sygnia](https://www.sygnia.co/blog/the-forensic-value-of-mft-slack-space/)) `[vía buscador]`.
- **Aporta:** contenido exacto, nombre y fechas aunque los clusters se hayan reutilizado; el `$Bitmap` no interviene ([fuente](https://alexsta-cybersecurity.com/field-notes/what-happens-when-a-file-is-deleted/)) `[vía buscador]`. El slack del propio registro conserva restos ([Sygnia](https://www.sygnia.co/blog/the-forensic-value-of-mft-slack-space/)) `[vía buscador]`.
- **Parser:** crate `mft` en Rust, MIT/Apache-2.0 ([Cargo.toml](https://raw.githubusercontent.com/omerbenamram/mft/master/Cargo.toml)). Candidato directo a dependencia.

### 1.2 Slack de índices de directorio (`$I30`)
- **Aporta:** las entradas borradas no se eliminan de inmediato del árbol B, así que quedan nombres de archivos ya inexistentes ([SANS](https://www.sans.org/blog/ntfs-i30-index-attributes-evidence-of-deleted-and-overwritten-files)) `[vía buscador]`. Cada entrada lleva además tamaños y fechas `[sin verificar]`.
- **Parser:** INDXParse (`INDXParse.py -d`) ([SANS](https://www.sans.org/blog/ntfs-i30-index-attributes-evidence-of-deleted-and-overwritten-files)) `[vía buscador]`; licencia no encontrada.

### 1.3 `$UsnJrnl:$J` y `$LogFile`
- **Ubicación:** `$Extend\$UsnJrnl`, flujo `$J` `[sin verificar]`.
- **Formato/aporta:** registros `USN_RECORD_V2` con referencia del archivo, del padre, motivo (p. ej. `FILE_DELETE`) y nombre ([Microsoft Learn](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-usn_record_v2)) `[vía buscador]`. **No guarda contenido** y los registros antiguos se descartan ([Microsoft Learn](https://learn.microsoft.com/en-gb/windows/win32/fileio/change-journal-records)) `[vía buscador]`. Sirve para reconstruir rutas, renombrados y orden de borrado.
- **Parsers (Rust):** [usnjrnl-forensic](https://crates.io/crates/usnjrnl-forensic) (lee E01/raw, `$J`, `$MFT`, `$LogFile`, `$MFTMirr` y hace carving de registros) `[vía buscador]`; [ys-ntfs-parser](https://github.com/Yamato-Security/ys-ntfs-parser) (USN V2/V3/V4 y `$LogFile`) `[vía buscador]`; [RustyUsn](https://github.com/forensicmatt/RustyUsn). Licencias **no comprobadas**.

### 1.4 Slack de clusters
- El hueco entre el fin del archivo y el fin del cluster conserva datos anteriores; los residentes no tienen slack de cluster ([fuente](https://datarecoveryfix.com/slack-space/)) `[vía buscador]`.
- **Aporta:** colas de archivos borrados. Solo fragmentos, sin nombre; alimenta al carving ([04-carving.md](04-carving.md)).
- **Parser:** no hace falta; se calcula con la MFT.

## 2. Miniaturas e índice de búsqueda

### 2.1 Thumbcache
- **Ubicación:** `%LOCALAPPDATA%\Microsoft\Windows\Explorer\thumbcache_*.db` `[sin verificar]`.
- **Formato:** ficheros por tamaño (14 tipos en Windows 10/11, hasta 2560 px) con entradas `CMMM`: hash de entrada de 8 bytes (algoritmo desconocido, no único entre ficheros), identificador UTF-16 que puede ser el ThumbnailCacheId en hexadecimal, imagen y CRC-64 ([especificación libwtcdb](https://github.com/libyal/libwtcdb/blob/main/documentation/Windows%20Explorer%20Thumbnail%20Cache%20database%20format.asciidoc)).
- **Aporta:** imagen reducida de fotos, vídeos y documentos aunque el original no exista ([Forenza](https://forenza.io/filesystem-thumbcache/)) `[vía buscador]`. El hash de entrada **no es hash del contenido**.
- **Parser:** libwtcdb, LGPL-3.0-or-later ([README](https://raw.githubusercontent.com/libyal/libwtcdb/main/README)).

### 2.2 Windows Search
- **Ubicación:** `C:\ProgramData\Microsoft\Search\Data\Applications\Windows\` ([Forensic Focus](https://www.forensicfocus.com/articles/windows-search-forensics/)) `[vía buscador]`.
- **Formato:** `Windows.edb` (ESE) en Windows 10; en Windows 11 `Windows.db` y `Windows-gather.db` (SQLite con WAL), esquema no documentado ([comparativa](https://www.windowssearchparser.com/en/blog/windows-edb-vs-windows-db), fuente de un vendedor) `[vía buscador]`.
- **Aporta:** rutas, tamaños, fechas y `System.Search.AutoSummary`, un resumen automático del texto del documento ([Microsoft Learn](https://learn.microsoft.com/en-us/windows/win32/properties/props-system-search-autosummary)) `[vía buscador]`. Qué parte exacta del texto contiene: no documentado.
- **Unión con miniaturas:** el índice guarda `System.ThumbnailCacheId`, que coincide con la clave de thumbcache ([PR de DLEAPP](https://github.com/abrignoni/DLEAPP/pull/162)) `[vía buscador]`. **Una sola fuente: probar antes de depender de ello.**
- **Parsers:** [SIDR](https://github.com/strozfriedberg/sidr) (Rust, Apache-2.0) `[vía buscador]`; [libesedb](https://github.com/libyal/libesedb) (LGPL-3.0-or-later según [Homebrew](https://formulae.brew.sh/formula/libesedb), experimental) `[vía buscador]`. `Windows.db` se lee con SQLite. No se sabe si SIDR cubre todo el esquema de Windows 11.
- Los registros borrados podrían seguir en páginas libres de ESE/SQLite `[sin verificar]`.

## 3. Autorecuperación, temporales y editores

### 3.1 Office
- **AutoRecover:** `.asd` en `%APPDATA%\Microsoft\Word` (y carpetas equivalentes); borradores sin guardar en `%LOCALAPPDATA%\Microsoft\Office\UnsavedFiles`, borrados a los pocos días; Excel usa `.xlsb` ([HP](https://www.hp.com/us-en/tech-takes/software/how-to/recover-unsaved-word-excel-powerpoint-files.html)) `[vía buscador]`. `.wbk` son copias de seguridad de Word `[vía buscador]` (misma fuente agregada).
- **Ficheros `~$`:** bloqueo de propietario en la carpeta del documento; no contienen el documento, solo prueban que existió ([Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/4880956/locating-word-autorecovery-or-temporary-files?forum=msoffice-all)) `[vía buscador]`.
- **Office Document Cache:** `%LOCALAPPDATA%\Microsoft\Office\16.0\OfficeFileCache`; suele contener **varias versiones y documentos que ya no existen en otro sitio**, también dentro de VSS ([Arsenal Recon](https://arsenalrecon.com/insights/the-office-document-cache-and-introducing-odc-recon-part-i)) `[vía buscador]`. Ficheros FSD con contenido y `CentralTable.accdb` con metadatos en Office 2016 ([estudio UvA](https://rp.os3.nl/2017-2018/p14/report.pdf)) `[vía buscador]`. El formato cambia entre builds y parte puede estar cifrada con DPAPI ([CacheWeave](https://github.com/Finder16/CacheWeave)) `[vía buscador]`; **el descifrado queda fuera de alcance**.
- **Parsers:** [office-cachefiles](https://github.com/rickvg/office-cachefiles), [CacheWeave](https://github.com/Finder16/CacheWeave); licencias no comprobadas. Los `.asd`/`.wbk` se tratan como documentos Office/OLE `[sin verificar]`.

### 3.2 Bloc de notas de Windows 11
- **Ubicación:** `%LOCALAPPDATA%\Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\TabState` `[sin verificar]`.
- **Formato:** `*.bin`, `*.0.bin`, `*.1.bin`, ingeniería inversa documentada en [Notepad-State-Library](https://github.com/ogmini/Notepad-State-Library) `[vía buscador]`. Incluye texto no guardado ([Denoted](https://github.com/digitalsleuth/Denoted)) `[vía buscador]`.
- **Parsers:** Denoted, MIT ([LICENSE](https://raw.githubusercontent.com/digitalsleuth/Denoted/main/LICENSE)); [notepad_parser](https://github.com/AbdulRhmanAlfaifi/notepad_parser) en Rust, licencia no encontrada `[vía buscador]`.

### 3.3 Otros editores
- **VS Code Local History:** `%APPDATA%\Code\User\History`, con `entries.json` que apunta a la ruta original ([guía](https://bobbyhadz.com/blog/view-vscode-local-history)) `[vía buscador]`. Por defecto 256 KB por fichero y 50 versiones ([notas 1.66](https://code.visualstudio.com/updates/v1_66)) `[vía buscador]`; formato interno sin estabilidad garantizada ([issue](https://github.com/microsoft/vscode/issues/291688)) `[vía buscador]`. Parser: JSON + copia de archivos.
- **Notepad++:** `%APPDATA%\Notepad++\backup` `[sin verificar]`, texto plano.
- **Sublime Text:** `Session.sublime_session` (JSON con búferes sin guardar) `[sin verificar]`.
- **JetBrains:** LocalHistory en la carpeta `system` del IDE `[sin verificar]`.

### 3.4 Aplicaciones creativas
- **Photoshop:** `%APPDATA%\Adobe\Adobe Photoshop [versión]\AutoRecover` (`.psb`/`.tmp`); normalmente se limpia al cerrar bien ([Wondershare](https://recoverit.wondershare.com/file-recovery/photoshop-autosave-location.html), fuente débil) `[vía buscador]`.
- **Lightroom `Previews.lrdata`** (JPEG de vista previa aunque falte el original), **Premiere Auto-Save** (solo proyecto), **AutoCAD `.sv$`** `[sin verificar]`.

## 4. Huellas de uso: nombres, rutas, fechas

### 4.1 LNK
- **Ubicación:** `%APPDATA%\Microsoft\Windows\Recent` `[sin verificar]`.
- **Aporta:** ruta y fechas del destino, shell items, volumen o recurso de red, máquina y MAC ([LECmd](https://github.com/EricZimmerman/LECmd)). Tamaño del destino `[sin verificar]`.
- **Parsers:** LECmd, MIT ([repo](https://github.com/EricZimmerman/LECmd)); liblnk, LGPL-3.0-or-later, alfa ([repo](https://github.com/libyal/liblnk)).

### 4.2 Jump lists
- **Ubicación:** `Recent\AutomaticDestinations` y `CustomDestinations` ([guía](https://www.jumplistparser.com/en/blog/where-windows-stores-jump-list-files)) `[vía buscador]`.
- **Formato:** automáticas = OLE CF con flujo `DestList` (cabecera de 32 bytes, contadores y fechas de acceso) y flujos numerados tipo LNK; personalizadas = LNK incrustados ([dtformats](https://github.com/libyal/dtformats/blob/main/documentation/Jump%20lists%20format.asciidoc)) `[vía buscador]`.
- **Parsers:** JLECmd (MIT `[sin verificar]`); libolecf, LGPL-3.0-or-later ([README](https://raw.githubusercontent.com/libyal/libolecf/main/README)).

### 4.3 Prefetch
- **Ubicación/formato:** `C:\Windows\Prefetch\*.pf`; versiones 17, 23, 26, 30, 31; en Windows 10/11 comprimido (MAM, LZXPRESS Huffman) ([libscca](https://github.com/libyal/libscca/blob/main/documentation/Windows%20Prefetch%20File%20(PF)%20format.asciidoc)) `[vía buscador]`.
- **Aporta:** lista de ficheros referenciados con ruta de volumen. Solo programas y lo que cargan al arrancar.
- **Parsers:** libscca, LGPL-3.0-or-later ([repo](https://github.com/libyal/libscca)); [frnsc-prefetch](https://github.com/ForensicRS/frnsc-prefetch) (Rust puro, licencia no comprobada).

### 4.4 Amcache
- **Ubicación:** `C:\Windows\AppCompat\Programs\Amcache.hve` ([referencia](https://www.amcacheparser.com/en/blog/amcache-hve-reference)) `[vía buscador]`.
- **Aporta:** ruta, tamaño y SHA-1 **solo de los primeros 31.457.280 bytes**; `FileId` = `0000` + SHA-1 ([Securelist](https://securelist.com/amcache-forensic-artifact/117622/), [NVISO](https://blog.nviso.eu/2022/03/07/amcache-contains-sha-1-hash-it-depends/)) `[vía buscador]`. Es un artefacto de programas, no de documentos `[sin verificar]`.
- **Valor:** oráculo para validar un ejecutable reconstruido `[propuesta]`.
- **Parser:** AmcacheParser de Eric Zimmerman (MIT `[sin verificar]`).

### 4.5 Timeline y Zone.Identifier
- **ActivitiesCache.db:** SQLite (copiar también WAL/SHM) bajo `ConnectedDevicesPlatform` ([Group-IB](https://www.group-ib.com/blog/windows10-timeline-for-forensics/)) `[vía buscador]`; en Windows 11 puede ser un resto sin actividad nueva. Parsers: WxTCmd, [ActivitiesCacheParser](https://github.com/bolisettynihith/ActivitiesCacheParser).
- **Zone.Identifier** (flujo alternativo): `ZoneId` y a veces `HostUrl`/`ReferrerUrl` ([Digital Detective](https://www.digital-detective.net/forensic-analysis-of-zone-identifier-stream/)) `[vía buscador]`. Permite **volver a descargar** un archivo perdido `[propuesta]`.
- **Shellbags y RecentDocs** (registro): carpetas y documentos recientes `[sin verificar]`.

## 5. Memoria volcada a disco

### 5.1 pagefile.sys / swapfile.sys
- **Ubicación:** raíz del volumen del sistema ([artefacts.help](https://artefacts.help/windows_pagefilesys.html)) `[vía buscador]`.
- **Formato:** páginas sin estructura de ficheros. Desde Windows 10 puede haber páginas comprimidas; con `EncryptPagingFile` la clave no sobrevive al reinicio y esas páginas son irrecuperables ([artefacts.help](https://artefacts.help/windows_pagefilesys.html)) `[vía buscador]`. Comprobación: `fsutil behavior query EncryptPagingFile` ([gHacks](https://www.ghacks.net/2011/04/04/encrypt-your-windows-pagefile-to-improve-security/)) `[vía buscador]`.
- **Aporta:** fragmentos de documentos abiertos; solo carving y cadenas.

### 5.2 hiberfil.sys
- **Formato:** Xpress (LZ77) hasta Windows 7, Xpress Huffman desde Windows 8 ([ForensicXLab](https://www.forensicxlab.com/blog/hibernation)) `[vía buscador]`.
- **Aporta:** foto de la RAM: documentos en caché, nombres, `$MFT` en memoria `[sin verificar]`.
- **Parsers:** capa de hibernación de [Volatility 3](https://www.forensicxlab.com/blog/hibernation) `[vía buscador]`, licencia VSL 1.0, **copyleft** ([LICENSE](https://raw.githubusercontent.com/volatilityfoundation/volatility3/develop/LICENSE.txt)): invocar aparte, no enlazar. También Hibernation Recon y Hibr2Bin ([guía](https://www.windowsforensics.app/en/blog/windows-memory-forensics-volatility)) `[vía buscador]`. El soporte depende del build.

## 6. Navegadores, correo y nube

### 6.1 Cachés de navegador
- **Chromium (Chrome, Edge, WebView2):** bajo `User Data\<perfil>\Cache\Cache_Data` `[sin verificar]`. Formatos Simple (un fichero por entrada: clave, cuerpo, cabeceras) y blockfile ([Chromium](https://www.chromium.org/developers/design-documents/network-stack/disk-cache/very-simple-backend/), [dtformats](https://github.com/libyal/dtformats/blob/main/documentation/Chrome%20Cache%20file%20format.asciidoc)) `[vía buscador]`. Parser: [ccl_chromium_reader](https://github.com/cclgroupltd/ccl_chromium_reader), MIT según índice de terceros `[vía buscador]`.
- **Firefox cache2:** formato descrito en [Firefox Source Docs](https://firefox-source-docs.mozilla.org/networking/cache2/doc.html); parser [FirefoxCache2](https://github.com/JamesHabben/FirefoxCache2), licencia desconocida `[vía buscador]`.
- **Historial de descargas** (`History`, SQLite): ruta local, URL y tamaño `[sin verificar]`.
- **Aporta:** PDFs, imágenes y documentos vistos o descargados. No se deben leer cookies ni almacenes de contraseñas.

### 6.2 Adjuntos de Outlook
- `%LOCALAPPDATA%\Microsoft\Windows\INetCache\Content.Outlook\<aleatorio>\` ([Slipstick](https://www.slipstick.com/outlook/securetemp-files-folder/)) `[vía buscador]`. La persistencia tras cerrar varía según versión (fuentes en conflicto). Parser: ninguno, son archivos normales.

### 6.3 OneDrive
- **Ubicación:** `%LOCALAPPDATA%\Microsoft\OneDrive\settings\<cuenta>\` ([OneDriveExplorer](https://github.com/Beercow/OneDriveExplorer)) `[vía buscador]`.
- **Formato:** `SyncEngineDatabase.db` (SQLite) con archivos solo en la nube, tamaños, fechas y árbol; `SafeDelete.db` con borrados y proceso responsable; el esquema cambia entre versiones ([CyberEngage](https://www.cyberengage.org/post/advanced-onedrive-forensics-investigating-cloud-only-files-synchronization)) `[vía buscador]`. Campo de hash del archivo (`localHashDigest`, QuickXorHash) `[sin verificar]`.
- **Parser:** OneDriveExplorer, MIT ([LICENSE](https://raw.githubusercontent.com/Beercow/OneDriveExplorer/master/LICENSE)).
- **Antes de hacer carving:** revisar la papelera web de OneDrive y su historial de versiones `[sin verificar]`.

### 6.4 Google Drive para escritorio
- **Ubicación:** `%LOCALAPPDATA%\Google\DriveFS\<cuenta>\` `[sin verificar]`; `metadata_sqlite_db` (SQLite con campos protobuf) y `content_cache` con copias completas sin nombre, emparejables por metadatos ([CyberEngage](https://www.cyberengage.org/post/investigating-google-drive-for-desktop-a-forensic-guide)) `[vía buscador]`.
- **Parser:** [drivefs_forensic_extractor](https://github.com/bluecapesecurity/drivefs_forensic_extractor), licencia no comprobada `[vía buscador]`.

### 6.5 Dropbox
- `.dropbox.cache` en la carpeta sincronizada guarda temporales unos 3 días ([win-forensics](https://github.com/w00d33/win-forensics), guía de terceros) `[vía buscador]`.
- Las bases locales (`filecache.dbx` y sucesoras) van cifradas con DPAPI ([win-forensics](https://github.com/w00d33/win-forensics)) `[vía buscador]`: **no descifrar**; usar la caché y la restauración del servicio.

## 7. Copias que ya existen

### 7.1 Historial de archivos
- **Ubicación:** destino `FileHistory\<usuario>\<equipo>\Data` `[sin verificar]`; catálogo `Catalog1.edb`/`Catalog2.edb` (ESE) en `%LOCALAPPDATA%\Microsoft\Windows\FileHistory\Configuration` ([PSBits](https://github.com/gtworek/PSBits/blob/master/docs/filehistory.md)) `[vía buscador]`.
- **Aporta:** copias completas con sufijo `(AAAA_MM_DD hh_mm_ss UTC)` ([Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/2652562/how-do-i-remove-the-utc-timestamp-from-files-backe)) `[vía buscador]`; el catálogo recuerda archivos ya borrados.
- **Parser:** [Sootmark/filehistory](https://github.com/Sootmark/filehistory) (Rust, licencia no comprobada) `[vía buscador]`.

### 7.2 VSS
- **Ubicación:** `System Volume Information` `[sin verificar]`. Permite leer versiones anteriores de volúmenes y de todas las cachés de este documento.
- **Parser:** [libvshadow](https://github.com/libyal/libvshadow), LGPL-3.0-or-later según PyPI (otros listados discrepan; revisar `COPYING`), alfa `[vía buscador]`.

### 7.3 Imagen de sistema de Windows
- Carpeta `WindowsImageBackup` con un `.vhdx` por partición; se monta y se extraen archivos ([Redmondmag](https://redmondmag.com/articles/2025/07/18/restoring-a-file-from-a-windows-image-backup.aspx)) `[vía buscador]`. Parser: montaje nativo, sin dependencia.

## 8. Papeleras

### 8.1 Papelera de Windows
- `$Recycle.Bin\<SID>\`: `$I` (metadatos) y `$R` (contenido). `$I` v2: versión, tamaño (8 B), FILETIME (8 B), longitud y ruta UTF-16LE en 0x18 ([dtformats](https://github.com/libyal/dtformats/blob/main/documentation/Windows%20Recycle.Bin%20file%20formats.asciidoc)) `[vía buscador]`. Shift+Supr no escribe `$I` ([fuente](https://obscuraos.com/recycle)) `[vía buscador]`.
- **Parser:** [RBCmd](https://github.com/EricZimmerman/RBCmd) (MIT `[sin verificar]`). Son unas decenas de líneas en Rust: escribir el nuestro.

### 8.2 Papeleras de aplicaciones
Todo `[sin verificar]`: OneNote (`OneNote_RecycleBin` en el bloc), Outlook (Elementos eliminados / Recuperables en PST/OST; parsers libpff, LGPL), Thunderbird (mensajes marcados pero no compactados en mbox), Obsidian (`.trash`), Sticky Notes (`plum.sqlite`, con WAL), Lightroom (catálogo SQLite). Nube: papeleras web de OneDrive, Drive y Dropbox.

## Implicaciones de privacidad

- Estas fuentes revelan mucho más que el archivo pedido: historial de navegación, correo, portapapeles (Timeline, [cheat sheet](https://www.windowsforensics.app/en/artifacts/windows-timeline) `[vía buscador]`), memoria con datos de sesiones, archivos de **otros usuarios** del equipo y metadatos de máquina/red en LNK ([LECmd](https://github.com/EricZimmerman/LECmd)).
- `[propuesta]` Por defecto: solo el perfil del usuario actual; cada familia de fuentes es opt-in; pagefile, hiberfil, navegador y correo solo en modo forense con confirmación; nada sale del equipo; los índices temporales se borran al terminar salvo caso forense.
- `[propuesta]` Nunca leer almacenes de credenciales, cookies, tokens ni usar DPAPI. Filtrar esas rutas en el código, no solo en la interfaz.
- En modo forense: trabajar sobre imagen o copia; abrir SQLite con WAL modifica la evidencia, por eso OneDriveExplorer copia y hashea antes ([PR](https://github.com/Beercow/OneDriveExplorer/pull/23)) `[vía buscador]`.
- Reabrir documentos en Office puede borrar su caché ([CacheWeave](https://github.com/Finder16/CacheWeave)) `[vía buscador]`: no abrir nada antes de adquirir.

## Licencias y arquitectura

- Enlazable sin fricción: `mft` (MIT/Apache), SIDR (Apache), Denoted y OneDriveExplorer (MIT, pero .NET/Python: usar como especificación).
- libyal (LGPL-3.0+): compatible con un proyecto abierto, con obligaciones de relinkado al enlazar estáticamente desde Rust `[sin verificar]`. `[propuesta]` Reimplementar en Rust a partir de sus especificaciones (la documentación de libwtcdb es GFDL: no copiar su texto).
- Volatility 3 (VSL, copyleft): solo como herramienta externa.

## Ideas para Blueless

Todo `[propuesta]`.

1. **Catálogo de fantasmas:** antes del carving, construir la lista de "archivos que existieron" (MFT, `$I30`, USN, índice, LNK, jump lists, File History, nube) con nombre, ruta, tamaño, fechas y procedencia. El usuario busca sobre ella y la recuperación va dirigida.
2. **Dar nombre a lo tallado:** emparejar resultados del carving con el catálogo por tamaño exacto + tipo + fechas internas (EXIF, propiedades OOXML).
3. **Validación visual:** generar miniatura del archivo reconstruido y compararla (hash perceptual) con la de thumbcache. Distingue "recuperado bien" de "abre pero está mezclado". La mejor idea diferencial.
4. **Carving guiado por texto:** usar AutoSummary y fragmentos de pagefile para localizar en el volumen los clusters de un documento concreto.
5. **Reensamblado con versiones previas:** bloques iguales entre una versión antigua (VSS, Office cache, File History) y el espacio libre indican el orden de los fragmentos.
6. **Hashes como oráculo:** Amcache y hashes de nube (si se confirman) para certificar integridad.
7. **"Primero lo gratis":** al empezar, comprobar papelera, VSS, File History, imagen de sistema y nube; muchas veces no hace falta escanear.
8. **Volumen testigo:** dejar señalar el C: que usaba el disco formateado (ver aviso inicial).
9. **Informe de procedencia:** cada dato con su fuente, offset y confianza (observado / inferido).

Orden sugerido: MFT residente + papelera → USN/`$I30` → Windows Search + thumbcache → Office/editores → nube → memoria (último).

Experimentos previos a diseñar: (a) unión ThumbnailCacheId en Windows 11; (b) qué contiene AutoSummary; (c) cuánto sobrevive de estas fuentes tras formatear; (d) campos de hash de OneDrive.

## Fuentes fallidas y huecos

- WebFetch a `learn.microsoft.com` funcionó; `github.com/Beercow/OneDriveExplorer` falló la primera vez (dominio no verificable); se leyó la licencia vía `raw.githubusercontent.com`.
- 404: `notepad_parser/master/LICENSE`, `JLECmd/master/LICENSE` (rama o nombre distinto).
- Sin resultados útiles: hashes de OneDrive, licencia de INDXParse, documentación oficial de `~$`, Notepad++, Sublime, JetBrains, Lightroom, Premiere, AutoCAD, OneNote, libhibr.
- No buscado: papeleras de aplicaciones, shellbags, historial SQLite de Chrome, licencias de los crates USN, ccl (fichero LICENSE).
- Buena parte de las fuentes son blogs o páginas de vendedores de parsers.
- No se incluye Windows Recall: almacén cifrado y muy sensible `[sin verificar]`.
