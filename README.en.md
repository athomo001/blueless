<p align="center">
  <img src="assets/logo/blueless-logo.png" alt="Detective penguin holding a magnifying glass" width="180">
</p>

<h1 align="center">Blueless</h1>

<p align="center"><a href="README.md">Español</a> · <b>English</b></p>

<p align="center">Free and open-source deleted file recovery for Windows and Linux.<br>
No paywall: whatever it finds, you can recover.</p>

<p align="center">
  <a href="https://github.com/athomo001/blueless/releases/latest"><img src="https://img.shields.io/github/v/release/athomo001/blueless?label=version&color=0552ff" alt="Latest version"></a>
  <a href="https://github.com/athomo001/blueless/actions/workflows/release.yml"><img src="https://github.com/athomo001/blueless/actions/workflows/release.yml/badge.svg" alt="Release status"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Linux-x86__64-FCC624?logo=linux&logoColor=black" alt="64-bit Linux">
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue" alt="MIT or Apache 2.0 license"></a>
</p>

<p align="center">
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-2024-000000?logo=rust&logoColor=white" alt="Made with Rust"></a>
  <a href="https://github.com/emilk/egui"><img src="https://img.shields.io/badge/UI-egui-1f6feb" alt="UI built with egui"></a>
  <a href="https://github.com/linebender/resvg"><img src="https://img.shields.io/badge/mascot-SVG%20%2B%20resvg-ffb13b?logo=svg&logoColor=white" alt="SVG mascot drawn with resvg"></a>
  <a href="https://github.com/LaurenzV/hayro"><img src="https://img.shields.io/badge/PDF-hayro-b31b1b" alt="PDF preview with hayro"></a>
  <a href="https://jrsoftware.org/isinfo.php"><img src="https://img.shields.io/badge/installer-Inno%20Setup-264b99" alt="Installer made with Inno Setup"></a>
</p>

<p align="center">
  <a href="https://github.com/sponsors/athomo001"><img src="https://img.shields.io/badge/%E2%99%A5%20Sponsor-GitHub%20Sponsors-d62f86?style=for-the-badge&logo=githubsponsors&logoColor=white" alt="Sponsor on GitHub Sponsors"></a>
</p>

> [!WARNING]
> **Early version barely tested on real disks.** Do not treat it as your only hope for data you cannot lose. Always recover to **a different disk**.

**Platform:** Windows 10 and 11, and 64-bit Linux (just added: not yet tried on real machines).

The window (GUI) is currently in Spanish only; the labels below are quoted as they appear.

## What it does

- **Recovers from NTFS, exFAT, FAT12/16/32 and ext2/3/4**, keeping folders and names (on ext, when the journal still holds them). On NTFS it also handles compressed files and restores the names of files that went through the Recycle Bin.
- **Searches by content** for files that no longer have a name, for example after a format: photos (JPEG, PNG, GIF, BMP, HEIC, TIFF, CR2, CR3, NEF), documents (PDF, old and new Word, Excel and PowerPoint, OpenDocument, EPUB), audio (MP3, WAV, M4A, OGG, Opus, WMA), video (MP4, MOV, 3GP, AVI, MKV, WebM, WMV), ZIP, 7z and SQLite databases. Videos, 7z and SQLite can be larger than 64 MiB; other types cannot. When a file stores its title (PDF, Office, OpenDocument, MP3) or the photo date (JPEG), it gets that name.
- **Reassembles** Office, ZIP and PNG files that are split or interleaved with music, only when checksums confirm it.
- **Inspects every file** so that two are not delivered glued together, and writes a report with each file's state and SHA-256.
- **Clones disks to an image**, resumable and with SHA-256: full (forensic) or only the data in use.
- **Never writes to the disk being recovered.**

## How to use it

1. **Source:** pick the drive, disk or image. To read a drive or disk, press "Reabrir como administrador" (reopen as administrator).
2. **Goal:** which file types you want. The **deep search** is for formatted disks.
3. **Results:** they appear while it searches. You can pause or stop, browse by folder or type, and preview.
4. **Recover:** tick what you want and choose a folder on another disk. Files with names keep their dates.

With "Guardar sesión…" (save session, to another disk) you can close and recover another day via "Abrir sesión guardada…", without scanning again. A search cut short cannot be resumed: the session keeps what was found up to then.

The deep search shows the fastest results first: the file table, the area of the previous table, files found by content and, last, the full sweep. On a large disk it takes hours, because it reads it twice.

Built-in preview: images, the first page of a PDF and the text of documents. Videos and everything else open in your own player through a temporary copy.

### If you have just lost data

- Stop using that disk: every write can overwrite what was deleted. Install nothing on it, including recovery software.
- Do not format it or run `chkdsk`.
- If the disk makes noises or has bad sectors, clone it to an image first and work on the copy.

## Installation

On Windows, the installer and portable zip of each version are in *Releases*, with their hashes in `SHA256.txt`. They are not code-signed yet, so Windows may warn you when opening them.

On Linux there are three packages, published alongside the Windows ones:

```
sudo apt install ./blueless_*.deb        # Debian, Ubuntu, Mint
sudo dnf install ./blueless-*.rpm        # Fedora and similar
chmod +x blueless-*.AppImage && ./blueless-*.AppImage            # any distribution, no install
./blueless-*.AppImage --consola list     # the command line from the AppImage
```

Reading a disk needs privileges: in the window, "Reabrir como administrador"; on the command line, `sudo`. The AppImage has no disk eraser; it needs FUSE (or `--appimage-extract-and-run`) and, as administrator, `zenity` to choose files.

From source, with [Rust](https://rustup.rs) 1.92 or later:

```
cargo build --release
```

On Linux you also need the development libraries (on Debian and Ubuntu: `libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev`).

`target/release` will contain the window (`blueless-gui`), the console tool (`blueless`) and the disk eraser (`blueless-disk`).

## Command line

Options keep their Spanish names.

```
blueless list
blueless diagnose <source>
blueless scan     <source> [--rapido]
blueless recover  <source> <folder-on-another-disk> [--rapido]
blueless image    <source> <target.img> [--solo-datos]
blueless hash     <file>
blueless check    <file>
```

`<source>` is an image, a drive such as `\\.\E:` or a disk such as `\\.\PhysicalDrive1` (as administrator). On Linux, `/dev/sdb1` or `/dev/sdb` (with `sudo`). `--rapido` (quick) looks only at the file table.

**Cloning:** `image` reads the healthy areas first, rescues the damaged ones at the end and writes a map (`<target.img>.map`) that must stay next to the image. If interrupted, run the same command again to resume. Recovering leaves a report (`blueless-reporte.html` and `.csv`) and an audit log in the target folder. The SHA-256 and a hash-chained audit log are kept next to the image; `blueless verify <target.img>` checks them, and `--caso "…"` records case details in the log. With `--compacta` zero areas take no space. `--solo-datos` (data only) takes less space, but **does not copy anything deleted or formatted**.

## File states

The report and the window show the Spanish name.

| State | Meaning |
|---|---|
| comprobado (verified) | The format's checksums match |
| probable (likely) | The space is free, but the content was not verified |
| sin comprobar (unchecked) | The free space map could not be read |
| dudoso (doubtful) | Some fragments contradict each other |
| parcial (partial) | Part could not be read and was filled with zeros |
| dañado (damaged) | Fails the check for its format |
| sobrescrito (overwritten) | Another file occupies its place: not saved |
| incompleto (incomplete) | Fragments are missing: not saved |
| no soportado (unsupported) | Encrypted, CompactOS or cloud-only: not saved |

Checksums (modern Office, ZIP, PNG) give certainty. For MP3, JPEG, PDF and MP4 only the structure is checked, which catches most mix-ups, not all.

## Known limits

- Content search only finds files stored in a single contiguous run.
- On SSDs with TRIM, deleted data usually no longer exists.
- BitLocker volumes must be unlocked.

## What is missing

None of this is done yet.

**Usability**

- English user interface.
- Video thumbnails and preview of legacy `.doc` and `.xls`.

**Recovery**

- Content search for FLAC, RAR, MPG and RAW formats other than CR2, CR3 and NEF (they are already recovered by name).
- APFS, HFS+, ReFS, RAID and LVM: today they are detected and reported.
- On ext4: fast commits, tiny files stored inside the inode and `meta_bg` volumes.
- Reassembling files split into many fragments; today only some two-fragment cases.
- Telling apart several generations of earlier formats and inferring their geometry.
- Recovering from Windows shadow copies.
- A faster deep search: today it reads the disk twice.

**Damaged disks**

- While cloning, trimming and scraping bad areas and leaving slow ones for last.

**Quality and distribution**

- Testing on really damaged disks, volumes created by Windows and files from cameras and phones.
- Fuzzing the on-disk parsers.
- A public comparison using the NIST test cases.
- Code signing for the installer and executables.
- Testing the Linux version on real machines and disks.

## Erasing disks

The program is in Spanish and English: it follows the system, can be switched on the first screen, and `BLUELESS_LANG=en` forces it.

In the window: the **Erase** tab. It runs this same program, so it asks for the same confirmations. Cloning has its own tab.

Disk-to-disk cloning, verified by reading back (**the target is overwritten completely**):

```
blueless-disk clonar \\.\PhysicalDrive1 2    Windows: source and target disk number
sudo blueless-disk clonar /dev/sdb /dev/sdc
```

`blueless-disk` is a separate program that destroys data. It needs administrator rights, shows the disk, requires you to type its serial number and refuses to touch the Windows disk.

```
blueless-disk rapido E:    quick format: deleted data can be recovered
blueless-disk seguro E:    zeros over the whole volume, then format
blueless-disk ceros  2     zeros over the whole of disk 2, with verification
```

On Linux you pass the device (see `lsblk`); it refuses the system disk and anything mounted. The serial number is shown on screen right before it is asked for.

```
sudo blueless-disk rapido /dev/sdb1
sudo blueless-disk seguro /dev/sdb1
sudo blueless-disk ceros  /dev/sdb
```

> [!CAUTION]
> There is no undo. On SSDs, USB sticks and memory cards, overwriting does not guarantee erasure.

## Sponsor

Blueless works in full without paying. If it helped you, you can [sponsor it on GitHub](https://github.com/sponsors/athomo001). In the window, "♥ Patrocinar" shows your installation ID: send it and you will get a token that removes the button. It unlocks no features, because none are locked.

## Development

| Folder | Contents |
|---|---|
| `crates/core` | Engine: file systems, content search, validation, cloning |
| `crates/gui` | Window |
| `crates/cli` | Command line |
| `crates/disk` | Disk eraser |
| `pruebas/` | End-to-end tests |

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
python pruebas/dftt_ntfs.py   # public forensic image: 9 deleted files must come out identical
python pruebas/fat_real.py    # Linux: creates FAT and exFAT volumes and deletes files
python pruebas/ext_real.py    # Linux: the same with ext2, ext3 and ext4
python pruebas/linux_real.py  # Linux: disk list, safe destination and erasing
```

**Versions:** every code push to `main` runs the tests and, if they pass, publishes a new version. Changes that only touch documentation (`*.md`, `docs/`) do not create one. The patch number goes up automatically; to change series (0.1, 1.0), edit `version` in `Cargo.toml`.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. Ideas taken from GPL projects are reimplemented: their code is not copied.
