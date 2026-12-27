# Herramientas open source de la investigación inicial

Consultado el 2026-12-26 leyendo las páginas enlazadas. No se ejecutó ninguna herramienta.

| Herramienta | Licencia | Estado | Qué aporta | Límites |
|---|---|---|---|---|
| [GNU ddrescue](https://www.gnu.org/software/ddrescue/) | GPL v2+ | Activo: 1.30 (2026-01-02, [FTP](https://ftp.gnu.org/gnu/ddrescue/)) | Mapa persistente, reanudación, primero lo sano. Fases en [05](05-discos-y-windows.md) §10 | Por bloques, no entiende archivos |
| [safecopy](https://safecopy.sourceforge.net/) | GPL v2+ | Última versión 1.7 (2012) | Localiza los límites de zonas malas; simulador de dispositivo para pruebas | Orientado a Linux |
| [smartmontools](https://github.com/smartmontools/smartmontools) | GPL-2.0 | Activo: 7.5 (2025-04-30) | Salud SMART de ATA, SCSI y NVMe | No recupera |
| [TestDisk / PhotoRec](https://github.com/cgsecurity/testdisk) | GPL-2.0+ | Estable 7.2 (2024); 7.3 en beta | Particiones; carving que deduce el tamaño de bloque y usa el tamaño de la cabecera ([wiki](https://www.cgsecurity.org/wiki/PhotoRec)) | PhotoRec ignora el sistema de archivos; supone poca fragmentación |
| [Scalpel](https://github.com/sleuthkit/scalpel) | Apache-2.0 | Sin mantenimiento | Carving por cabecera y pie, E/S asíncrona | No lee dispositivos de Windows |
| [Foremost](https://foremost.sourceforge.net/) | No indicada en la página | Sin datos | Carving con estructuras internas | Antiguo |
| [The Sleuth Kit](https://github.com/sleuthkit/sleuthkit) | Mixta (IBM, CPL, GPL, MIT/BSD) | Activo | Capas: bloques no asignados, metadatos, nombres | Conjunto de utilidades forenses |
| [Autopsy](https://github.com/sleuthkit/autopsy) | Apache-2.0 | Activo | Flujo e interfaz forense | Java, para peritos |
| [RecuperaBit](https://github.com/Lazza/RecuperaBit) | GPL-3.0 | No archivado | Reconstruye NTFS formateado o sin tabla de particiones; grupo "Archivos perdidos"; guarda el escaneo | Solo NTFS, sin compresión |
| [extundelete](https://extundelete.sourceforge.net/) | No indicada en la página | 0.2.4 (2013) | Recupera desde el journal de ext | Solo ext |
| [ext4magic](https://sourceforge.net/projects/ext4magic/) | GPL-2.0 | Abandonado; su autor pide no usarlo | Nada aprovechable | |
| [libewf](https://github.com/libyal/libewf) | LGPL-3.0+ | Experimental | Imágenes E01 | Revisar licencia antes de enlazar |
| [plaso](https://github.com/log2timeline/plaso) | Apache-2.0 | Activo | Líneas de tiempo | No recupera |
| [YARA](https://github.com/VirusTotal/yara) | BSD-3 | Modo mantenimiento; sucesor YARA-X | Reglas de firmas | Para firmas simples basta `aho-corasick` |
| [crate `ntfs`](https://github.com/ColinFinck/ntfs) | MIT / Apache-2.0 | 0.4.0 | `Ntfs::file()` no rechaza registros borrados ([código](https://raw.githubusercontent.com/ColinFinck/ntfs/master/src/file.rs)); sin `unsafe` | Sin compresión, cifrado ni reparse points; parte de un volumen sano |

**Regla de licencias:** Blueless es MIT / Apache-2.0. De lo GPL se toman ideas y hechos de formato, nunca código.
