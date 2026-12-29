//! Una sesión de recuperación completa, la misma para la consola y la ventana.

use crate::container;
use crate::{lost_volumes, tr, trf};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};

use crate::audit;
use crate::lang::state_label;
use crate::ntfs::{self, Found, State, Times};
use crate::validate::{self, Verdict};
use crate::{
    BlockSource, FsKind, ImageFile, apfs, btrfs, carve, diagnose, ext, fat, hfs, image, linux,
    members, partitions, rebuild, salvage, title, xfs,
};

const TICK: Duration = Duration::from_millis(200);

pub enum Event {
    Progress {
        label: String,
        done: u64,
        total: u64,
    },
    Warning(String),
    File(Item),
}

// Con un alias, serde no intenta tomar el texto prestado del archivo de sesión.
type StateName = &'static str;

/// Todos los estados que puede tener un hallazgo.
const STATES: [&str; 9] = [
    "comprobado",
    "probable",
    "sin comprobar",
    "dudoso",
    "parcial",
    "dañado",
    "sobrescrito",
    "incompleto",
    "no soportado",
];

fn state_name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<StateName, D::Error> {
    let text = <String as serde::Deserialize>::deserialize(d)?;
    let known = STATES.into_iter().find(|s| *s == text);
    known.ok_or_else(|| serde::de::Error::custom("estado desconocido"))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Item {
    pub path: String,
    pub size: u64,
    #[serde(deserialize_with = "state_name")]
    pub state: StateName,
    pub note: String,
    pub sha256: String,
    /// De dónde sale, para verlo o recuperarlo sin volver a escanear.
    pub from: Origin,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    /// Encontrado por sus metadatos.
    Entry(Box<Found>),
    /// Encontrado por su contenido.
    Raw { offset: u64, len: u64 },
}

pub struct Options<'a> {
    /// `None`: solo listar.
    pub dest: Option<&'a Path>,
    /// Buscar además por contenido lo que ya no tiene nombre.
    pub deep: bool,
    /// Extensiones que interesan, en minúsculas; vacío es todo.
    pub only: &'a [&'a str],
}

impl Options<'_> {
    fn wants(&self, name: &str) -> bool {
        let ext = name.rsplit_once('.').map(|e| e.1.to_ascii_lowercase());
        self.only.is_empty() || ext.is_some_and(|x| self.only.contains(&x.as_str()))
    }
}

pub fn sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    loop {
        match file.read(&mut buf)? {
            0 => return Ok(hex(&hash.finalize())),
            n => hash.update(&buf[..n]),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Un nombre leído del disco no puede salir de la carpeta ni usar nombres reservados.
pub(crate) fn safe_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if s.len() > 200 {
        // Se recorta el nombre, no la extensión: sin ella el archivo no se abre.
        let ext = s
            .rfind('.')
            .filter(|&at| s.len() - at <= 16)
            .map_or(String::new(), |at| s.split_off(at));
        s.truncate(s.floor_char_boundary(200 - ext.len()));
        s.push_str(&ext);
    }
    let s = s.trim_end_matches(['.', ' ']);
    // Windows reserva estos nombres aunque lleven extensión o espacios antes de ella.
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n));
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str());
    if s.is_empty() || numbered || device {
        format!("_{s}")
    } else {
        s.into()
    }
}

/// Nunca sobrescribe: si el nombre existe, añade un número.
fn create_new(path: &Path) -> io::Result<(File, PathBuf)> {
    for n in 0..10_000 {
        let mut candidate = path.to_path_buf().into_os_string();
        if n > 0 {
            candidate.push(format!(".{n}"));
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            other => {
                return other.map(|f| {
                    linux::give_back(Path::new(&candidate));
                    (f, candidate.into())
                });
            }
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// `create_dir_all` que devuelve a su dueño las carpetas que crea.
fn make_dirs(path: &Path) -> io::Result<()> {
    let new: Vec<&Path> = path.ancestors().take_while(|a| !a.exists()).collect();
    fs::create_dir_all(path)?;
    new.into_iter().for_each(linux::give_back);
    Ok(())
}

/// Minutos que hay que sumar a UTC para tener la hora de este equipo.
// shortcut: la zona de hoy para todas las fechas; con horario de verano puede fallar en 1 h.
fn utc_offset() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        if !cfg!(windows) {
            return linux::utc_offset();
        }
        let script = "[int][TimeZoneInfo]::Local.GetUtcOffset([DateTime]::Now).TotalMinutes";
        powershell(script)
            .first()
            .and_then(|l| l.parse().ok())
            .unwrap_or(0)
    })
}

/// Devuelve a la copia sus fechas originales. Si el destino no deja, se queda sin ellas.
fn set_times(path: &Path, times: Times) {
    let fix = |t: Option<SystemTime>| {
        let t = t?;
        if !times.local {
            return Some(t);
        }
        let minutes = utc_offset();
        let shift = Duration::from_secs(minutes.unsigned_abs() * 60);
        if minutes < 0 {
            t.checked_add(shift)
        } else {
            t.checked_sub(shift)
        }
    };
    let (created, modified) = (fix(times.created), fix(times.modified));
    let mut new = fs::FileTimes::new();
    if let Some(t) = modified {
        new = new.set_modified(t);
    }
    #[cfg(windows)]
    if let Some(t) = created {
        new = std::os::windows::fs::FileTimesExt::set_created(new, t);
    }
    #[cfg(not(windows))]
    let _ = created;
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_times(new);
    }
}

/// Espacio libre en la unidad de `dir`, si se puede saber.
fn free_space(dir: &Path) -> Option<u64> {
    if !cfg!(windows) {
        return linux::free_space(dir);
    }
    let real = std::path::absolute(dir).ok()?;
    let letter = real.to_string_lossy().chars().next()?;
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let script = format!("(Get-Volume -DriveLetter {letter}).SizeRemaining");
    powershell(&script).first()?.parse().ok()
}

/// Salida de una consulta de PowerShell de solo lectura, una línea por elemento.
pub(crate) fn powershell(script: &str) -> Vec<String> {
    let script = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {script}");
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    // Sin ventana negra parpadeando desde la interfaz.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let out = command.output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Unidades y discos como (ruta que se abre, descripción).
pub fn sources() -> Vec<(String, String)> {
    if !cfg!(windows) {
        return linux::sources();
    }
    let script = r#"
Get-Volume | Where-Object DriveLetter | ForEach-Object { "\\.\$($_.DriveLetter):`tUnidad $($_.DriveLetter): $($_.FileSystemLabel) ($($_.FileSystemType), $([math]::Round($_.Size/1GB,1)) GB)" }
Get-Disk | Sort-Object Number | ForEach-Object { "\\.\PhysicalDrive$($_.Number)`tDisco $($_.Number): $($_.FriendlyName) ($([math]::Round($_.Size/1GB,1)) GB)" }
"#;
    powershell(script)
        .iter()
        .filter_map(|l| l.split_once('\t'))
        .map(|(a, b)| (a.into(), linux::label(b)))
        .collect()
}

fn disk_of(letter: char) -> Option<u32> {
    let script = format!("(Get-Partition -DriveLetter {letter}).DiskNumber");
    powershell(&script).first()?.parse().ok()
}

/// BO-04: el candado de un disco (su número en Windows, su ruta en Linux). Una
/// búsqueda lo comparte; `blueless-disk` lo quiere para él solo. Se suelta solo
/// al cerrarse el proceso.
pub fn disk_lock(disk: &str) -> io::Result<File> {
    let name: String = disk
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = std::env::temp_dir().join(format!("blueless-uso-{name}.lock"));
    // Primero sin crear: con `sudo` no se deja reabrir con `O_CREAT` lo de otro.
    File::open(&path).or_else(|_| {
        File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
    })
}

/// El disco en el que está un origen; `None` si es una imagen.
fn disk_name(source: &Path) -> Option<String> {
    if cfg!(windows) {
        let device = source.to_str()?.strip_prefix(r"\\.\")?;
        return match device.strip_prefix("PhysicalDrive") {
            Some(n) => Some(n.into()),
            None => disk_of(device.chars().next()?).map(|n| n.to_string()),
        };
    }
    if !linux::is_block(source) {
        return None;
    }
    let chain = linux::chain(source.to_str()?);
    chain.into_iter().find(|d| d.1 == "disk").map(|d| d.0)
}

/// Candados de los discos que se están leyendo; mientras viva, no se pueden borrar.
#[derive(Default)]
pub struct Hold {
    _locks: Vec<File>,
}

pub fn hold(source: &Path) -> Hold {
    let locks = members(source)
        .iter()
        .filter_map(|m| {
            let lock = disk_lock(&disk_name(m)?).ok()?;
            lock.try_lock_shared().ok()?;
            Some(lock)
        })
        .collect();
    Hold { _locks: locks }
}

/// RS-02: no se guarda en la unidad ni en el disco que se están recuperando.
/// Ante la duda, es inseguro.
pub fn unsafe_destination(source: &Path, dest: &Path) -> bool {
    members(source).iter().any(|disk| unsafe_on(disk, dest))
}

fn unsafe_on(source: &Path, dest: &Path) -> bool {
    let source = source.to_string_lossy();
    let Some(device) = source.strip_prefix(r"\\.\") else {
        return linux::unsafe_destination(Path::new(source.as_ref()), dest);
    };
    // El destino puede no existir aún: se resuelve el primer antecesor que exista.
    let real = std::path::absolute(dest)
        .ok()
        .and_then(|d| d.ancestors().find_map(|a| a.canonicalize().ok()));
    let Some(real) = real else { return true };
    let real = real.to_string_lossy();
    let real = real.strip_prefix(r"\\?\").unwrap_or(&real);
    let mut chars = real.chars();
    let (Some(letter), Some(':')) = (chars.next(), chars.next()) else {
        return true;
    };
    let letter = letter.to_ascii_uppercase();
    if let Some(disk) = device.strip_prefix("PhysicalDrive") {
        return disk
            .parse()
            .map_or(true, |n: u32| disk_of(letter).is_none_or(|d| d == n));
    }
    let mut device = device.chars();
    match (device.next(), device.next(), device.next()) {
        (Some(from), Some(':'), None) => from.to_ascii_uppercase() == letter,
        _ => true,
    }
}

/// Contenido de un `$I` de la papelera: la ruta que tenía el archivo (16 §papelera).
fn original_path(info: &[u8]) -> Option<String> {
    let version = u64::from_le_bytes(info.get(..8)?.try_into().ok()?);
    let text = match version {
        1 => info.get(24..)?,
        2 => {
            let units = u32::from_le_bytes(info.get(24..28)?.try_into().ok()?) as usize;
            info.get(28..28usize.checked_add(units.checked_mul(2)?)?)?
        }
        _ => return None,
    };
    let units: Vec<u16> = text
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&u| u16::from_le_bytes(u))
        .take_while(|&u| u != 0)
        .collect();
    let path = String::from_utf16(&units).ok()?;
    // "C:\carpeta\nombre" → "carpeta/nombre"
    let rest = path
        .get(1..3)
        .filter(|c| *c == ":\\")
        .and_then(|_| path.get(3..))?;
    Some(rest.replace('\\', "/"))
}

/// Devuelve su nombre a lo que pasó por la papelera: `$Rxxxx` tiene un gemelo
/// `$Ixxxx` con la ruta original.
fn restore_recycled(img: &mut ImageFile, found: &mut [Found]) {
    let mut names = Vec::new();
    for f in found.iter() {
        let Some((folder, file)) = f.path.rsplit_once('/') else {
            continue;
        };
        let Some(id) = file.strip_prefix("$I") else {
            continue;
        };
        if !folder.contains("$Recycle.Bin") || f.size > 66_000 {
            continue;
        }
        let mut info = Vec::new();
        if ntfs::extract(img, f, &mut info).is_ok()
            && let Some(original) = original_path(&info)
        {
            names.push((format!("{folder}/$R{id}"), format!("_papelera/{original}")));
        }
    }
    for f in found {
        for (from, to) in &names {
            // El archivo, o lo que colgaba de una carpeta borrada entera.
            if let Some(rest) = f.path.strip_prefix(from.as_str())
                && (rest.is_empty() || rest.starts_with('/'))
            {
                f.path = format!("{to}{rest}");
                break;
            }
        }
    }
}

struct Run<'a> {
    img: ImageFile,
    options: Options<'a>,
    report: &'a mut dyn FnMut(Event),
    rows: Vec<Item>,
    /// Nombres que solo quedan en un índice: (tipo, tamaño) → nombre, si es único.
    names: HashMap<(String, u64), Option<String>>,
    /// Contenidos ya entregados, para no repetir lo hallado dos veces.
    seen: HashSet<String>,
    failed: usize,
}

/// Lo escrito de un hallazgo.
struct Saved {
    path: PathBuf,
    /// Nombre sin la marca, para cuando se rearme.
    good: PathBuf,
    state: &'static str,
    note: String,
    /// Falló la comprobación: candidato a rearmar.
    broken: bool,
}

impl Run<'_> {
    fn emit(&mut self, item: Item) {
        self.rows.push(item.clone());
        (self.report)(Event::File(item));
    }

    fn warn(&mut self, text: impl Into<String>) {
        (self.report)(Event::Warning(text.into()));
    }

    fn save(&mut self, f: &Found, dir: &Path) -> io::Result<Saved> {
        let mut parts: Vec<String> = f.path.split('/').map(safe_name).collect();
        let mut name = parts.pop().unwrap_or_default();
        if let Some(stream) = &f.stream {
            name = format!("{name}__{}", safe_name(stream));
        }
        // Una carpeta puede llamarse igual que un archivo ya recuperado.
        let mut folder = dir.to_path_buf();
        for part in parts {
            let mut next = folder.join(&part);
            while next.is_file() {
                next.as_mut_os_string().push("_carpeta");
            }
            folder = next;
        }
        make_dirs(&folder)?;
        let (mut file, path) = create_new(&folder.join(name))?;
        let result =
            ntfs::extract(&mut self.img, f, &mut file).and_then(|lost| file.flush().map(|()| lost));
        drop(file);
        set_times(&path, f.times);
        // Que no salgan dos archivos pegados: se relee lo escrito y se mira por dentro.
        // shortcut: hasta 512 MiB; lo mayor pide validadores incrementales.
        let verdict = match result {
            Ok(0) if f.stream.is_none() && f.size <= 512 << 20 => {
                validate::check(&f.path, &fs::read(&path)?)
            }
            _ => Verdict::Unknown,
        };
        let (state, mark, note, broken) = match result {
            Ok(0) if verdict == Verdict::Verified => ("comprobado", "", String::new(), false),
            Ok(0) if let Verdict::Broken(why) = verdict => ("dañado", ".dañado", why.into(), true),
            Ok(0) if f.state == State::Doubtful => {
                let why = tr!(
                    "ubicación supuesta o fragmentos contradictorios: revisar",
                    "guessed location or conflicting fragments: check it"
                );
                ("dudoso", ".dudoso", why.into(), false)
            }
            Ok(0) if f.state == State::Unverified => ("sin comprobar", "", String::new(), false),
            Ok(0) => ("probable", "", String::new(), false),
            Ok(lost) => {
                let why = trf!(
                    "{lost} bytes ilegibles quedaron a ceros",
                    "{lost} unreadable bytes were filled with zeros"
                );
                ("parcial", ".parcial", why, false)
            }
            Err(e) => ("incompleto", ".incompleto", e.to_string(), false),
        };
        let good = path.clone();
        let path = if mark.is_empty() {
            path
        } else {
            let mut marked = path.clone().into_os_string();
            marked.push(mark);
            // Reservar el nombre antes de renombrar: `rename` reemplaza lo que haya.
            let (_, marked) = create_new(Path::new(&marked))?;
            fs::rename(&path, &marked)?;
            marked
        };
        Ok(Saved {
            path,
            good,
            state,
            note,
            broken,
        })
    }

    fn files(&mut self, found: &[Found], dir: Option<&Path>) {
        // Primero todo lo directo; lo roto se intenta rearmar cuando ya se sabe
        // qué clusters pertenecen a archivos comprobados.
        let mut claimed = Vec::new();
        let mut broken = Vec::new();
        for (i, f) in found.iter().enumerate() {
            if crate::halted() {
                break;
            }
            (self.report)(Event::Progress {
                label: tr!("Recuperando", "Recovering").into(),
                done: i as u64 + 1,
                total: found.len() as u64,
            });
            let path = match &f.stream {
                Some(s) => format!("{}:{s}", f.path),
                None => f.path.clone(),
            };
            let mut item = Item {
                path,
                size: f.size,
                state: match f.state {
                    State::Probable => "probable",
                    State::Unverified => "sin comprobar",
                    State::Doubtful => "dudoso",
                    State::Overwritten => "sobrescrito",
                    State::Unsupported => "no soportado",
                    State::Incomplete => "incompleto",
                },
                note: String::new(),
                sha256: String::new(),
                from: Origin::Entry(Box::new(f.clone())),
            };
            if f.state == State::Incomplete && f.ranges().is_empty() && f.size > 0 {
                item.note = tr!(
                    "solo queda el nombre: se busca su contenido por tipo y tamaño",
                    "only the name is left: its content is searched by type and size"
                )
                .into();
                let name = f.path.rsplit('/').next().unwrap_or_default();
                if let Some((_, ext)) = name.rsplit_once('.') {
                    self.names
                        .entry((ext.to_ascii_lowercase(), f.size))
                        .and_modify(|old| {
                            if old.as_deref() != Some(name) {
                                *old = None;
                            }
                        })
                        .or_insert_with(|| Some(name.into()));
                }
            }
            let recoverable = matches!(
                f.state,
                State::Probable | State::Unverified | State::Doubtful
            );
            let Some(dir) = dir.filter(|_| recoverable) else {
                self.emit(item);
                continue;
            };
            match self.save(f, dir) {
                Ok(saved) => {
                    (item.state, item.note) = (saved.state, saved.note.clone());
                    item.sha256 = sha256(&saved.path).unwrap_or_default();
                    if saved.broken {
                        broken.push((f, saved, item));
                        continue;
                    }
                    if saved.state == "comprobado" {
                        claimed.extend(f.ranges());
                    }
                    // Si ya había salido sin nombre, sobra esa copia nuestra.
                    if !self.seen.insert(item.sha256.clone()) {
                        self.drop_unnamed(dir, &item.sha256);
                    }
                    self.emit(item);
                }
                Err(e) => {
                    item.note = e.to_string();
                    self.failed += 1;
                    self.emit(item);
                }
            }
        }
        // Cada archivo rearmado libera pistas para los demás: repetir mientras avance.
        loop {
            let before = broken.len();
            broken.retain_mut(|(f, saved, item)| {
                let Some(rebuilt) = rebuild::rebuild(&mut self.img, f, &claimed) else {
                    return true;
                };
                // Lo que ninguna suma confirma lleva su marca en el nombre.
                let mut name = saved.good.clone().into_os_string();
                if !rebuilt.proven {
                    name.push(".dudoso");
                }
                // Solo se reemplaza nuestra propia salida.
                let done = create_new(Path::new(&name)).and_then(|(mut file, path)| {
                    file.write_all(&rebuilt.bytes)?;
                    fs::remove_file(&saved.path)?;
                    Ok(path)
                });
                let Ok(path) = done else { return true };
                set_times(&path, f.times);
                item.sha256 = sha256(&path).unwrap_or_default();
                if rebuilt.proven {
                    item.state = "comprobado";
                    item.note = tr!("rearmado de sus trozos", "reassembled from its pieces").into();
                    claimed.extend(f.ranges());
                } else {
                    item.state = "dudoso";
                    item.note = tr!(
                        "rearmado por sus marcadores, sin suma que lo confirme: revisar",
                        "reassembled from its markers, no checksum confirms it: check it"
                    )
                    .into();
                }
                self.seen.insert(item.sha256.clone());
                self.emit(item.clone());
                false
            });
            if broken.len() == before {
                break;
            }
        }
        for (_, _, item) in broken {
            self.failed += 1;
            self.emit(item);
        }
    }

    fn drop_unnamed(&mut self, dir: &Path, hash: &str) {
        self.rows.retain(|r| {
            let unnamed = r.sha256 == hash && r.path.starts_with("_por_contenido/");
            if unnamed {
                let _ = fs::remove_file(dir.join(&r.path));
            }
            !unnamed
        });
    }

    fn carve(&mut self, start: u64, size: u64, skip: &[(u64, u64)], dir: Option<&Path>) {
        let dir = dir.map(|d| d.join("_por_contenido"));
        let seen = &mut self.seen;
        let rows = &mut self.rows;
        let names = &self.names;
        let options = &self.options;
        // Progreso y hallazgos salen en vivo por el mismo canal.
        let report = RefCell::new(&mut *self.report);
        let mut shown = Instant::now();
        let result = carve::carve(
            &mut self.img,
            start,
            size,
            skip,
            &mut |done, total| {
                if done == total || shown.elapsed() >= TICK {
                    shown = Instant::now();
                    (report.borrow_mut())(Event::Progress {
                        label: tr!("Buscando por contenido", "Searching by content").into(),
                        done,
                        total,
                    });
                }
            },
            &mut |c, src| {
                if !options.wants(&format!("a.{}", c.ext)) {
                    return Ok(());
                }
                // Con título o fecha dentro, ese es el nombre; la posición lo hace único.
                let listed = names.get(&(c.ext.to_string(), c.len)).cloned().flatten();
                let inside = c.data.as_ref().and_then(|d| title::title(c.ext, d));
                let name = match listed
                    .map(|n| n.rsplit_once('.').map_or(n.clone(), |x| x.0.into()))
                    .or(inside)
                {
                    Some(t) => safe_name(&format!("{t} [{:X}].{}", c.offset, c.ext)),
                    None => format!("{:012X}.{}", c.offset, c.ext),
                };
                let mut hash = c
                    .data
                    .as_ref()
                    .map_or(String::new(), |d| hex(&Sha256::digest(d)));
                if !hash.is_empty() && !seen.insert(hash.clone()) {
                    return Ok(());
                }
                let mut lost = 0;
                if let Some(dir) = &dir {
                    make_dirs(dir)?;
                    let (mut file, _) = create_new(&dir.join(&name))?;
                    match &c.data {
                        Some(data) => file.write_all(data)?,
                        None => (hash, lost) = copy_out(src, c.offset, c.len, &mut file)?,
                    }
                }
                let item = Item {
                    path: format!("_por_contenido/{name}"),
                    size: c.len,
                    state: match c.verdict {
                        _ if lost > 0 => "parcial",
                        Verdict::Verified => "comprobado",
                        _ => "probable",
                    },
                    note: tr!(
                        "encontrado por su contenido, sin nombre",
                        "found by its content, no name"
                    )
                    .into(),
                    sha256: hash,
                    from: Origin::Raw {
                        offset: c.offset,
                        len: c.len,
                    },
                };
                rows.push(item.clone());
                (report.borrow_mut())(Event::File(item));
                Ok(())
            },
        );
        if let Err(e) = result {
            self.warn(trf!(
                "Búsqueda por contenido interrumpida: {e}",
                "Content search interrupted: {e}"
            ));
            self.failed += 1;
        }
    }

    fn volumes(&mut self) -> io::Result<()> {
        let layout = diagnose(&mut self.img)?;
        let dest = self.options.dest;
        let mut usable = Vec::new();
        let mut locked = false;
        for v in layout.volumes {
            if v.fs.supported() {
                usable.push(v);
                continue;
            }
            let Some(why) = why_unsupported(v.fs) else {
                continue;
            };
            locked = true;
            self.warn(trf!(
                "Volumen en {}: {why}.",
                "Volume at {}: {why}.",
                v.offset
            ));
        }
        // Tabla borrada o dañada: las particiones pueden seguir donde estaban.
        if usable.is_empty() && !locked && self.options.deep {
            let report = &mut *self.report;
            usable = lost_volumes(&mut self.img, &mut |done, total| {
                report(Event::Progress {
                    label: tr!("Buscando particiones", "Looking for partitions").into(),
                    done,
                    total,
                });
            });
            usable.retain(|v| v.fs.supported());
            if !usable.is_empty() {
                self.warn(trf!(
                    "Sin tabla de particiones: se hallaron {} volúmenes por su arranque.",
                    "No partition table: {} volumes found by their boot sector.",
                    usable.len()
                ));
            }
        }
        if usable.is_empty() {
            if locked || !self.options.deep {
                return Err(io::Error::other(tr!(
                    "no hay volúmenes NTFS, exFAT, FAT o ext",
                    "no NTFS, exFAT, FAT or ext volumes"
                )));
            }
            self.warn(tr!(
                "No se reconoce el sistema de archivos: se busca solo por contenido.",
                "Unknown file system: searching by content only."
            ));
            let len = self.img.len();
            self.carve(0, len, &[], dest);
            return Ok(());
        }
        let many = usable.len() > 1;
        let deep = self.options.deep;
        for (n, v) in usable.iter().enumerate() {
            let dir = dest.map(|d| match many {
                true => d.join(format!("volumen{}", n + 1)),
                false => d.into(),
            });
            // Primero lo que está a mano; el recorrido entero, solo si se pidió.
            let mut done = HashSet::new();
            // 0: tabla vigente. 1: su zona (solo NTFS). 2: el volumen entero.
            let ntfs = v.fs == FsKind::Ntfs;
            // Fuera de NTFS y FAT una sola pasada lo ve todo.
            let single = !matches!(v.fs, FsKind::Ntfs | FsKind::Fat | FsKind::ExFat);
            let passes: &[u8] = match (deep && !single, ntfs) {
                (false, _) => &[0],
                (true, false) => &[0, 2],
                (true, true) => &[0, 1, 2],
            };
            let carve_after = passes[passes.len() - 2.min(passes.len())];
            for &pass in passes {
                if crate::halted() {
                    break;
                }
                let full = pass == 2;
                let reader = match (ntfs, pass) {
                    _ if v.fs == FsKind::Ext => ext::scan,
                    _ if v.fs == FsKind::Xfs => xfs::scan,
                    _ if v.fs == FsKind::Hfs => hfs::scan,
                    _ if v.fs == FsKind::Apfs => apfs::scan,
                    _ if v.fs == FsKind::Btrfs => btrfs::scan,
                    (true, 0) => ntfs::quick,
                    (true, 1) => ntfs::nearby,
                    (true, _) => ntfs::scan,
                    (false, 0) => fat::quick,
                    (false, _) => fat::scan,
                };
                let what = match pass {
                    0 => tr!("Leyendo la tabla de archivos", "Reading the file table"),
                    1 => tr!(
                        "Buscando la tabla anterior",
                        "Looking for the previous table"
                    ),
                    _ => tr!("Búsqueda profunda", "Deep search"),
                };
                let report = &mut *self.report;
                let mut shown = Instant::now();
                report(Event::Progress {
                    label: trf!("{what}, volumen {}", "{what}, volume {}", n + 1),
                    done: 0,
                    total: v.size,
                });
                let scan = reader(&mut self.img, v.offset, v.size, &mut |read, total| {
                    if read == total || shown.elapsed() >= TICK {
                        shown = Instant::now();
                        report(Event::Progress {
                            label: trf!("{what}, volumen {}", "{what}, volume {}", n + 1),
                            done: read,
                            total,
                        });
                    }
                });
                // Un volumen que falla no impide procesar los demás.
                let mut scan = match scan {
                    Ok(s) => s,
                    Err(e) => {
                        self.warn(trf!("Volumen {}: {e}", "Volume {}: {e}", n + 1));
                        self.failed += 1;
                        if deep && pass == carve_after {
                            self.carve(v.offset, v.size, &[], dir.as_deref());
                        }
                        continue;
                    }
                };
                if scan.unreadable > 0 {
                    self.warn(trf!(
                        "{} bytes ilegibles; puede faltar algún archivo.",
                        "{} unreadable bytes; some files may be missing.",
                        scan.unreadable
                    ));
                    self.failed += 1;
                }
                if scan.mft_unknown && pass != 1 {
                    self.warn(if full {
                        tr!("No se localizó la tabla de archivos; la lista puede incluir archivos no borrados.", "The file table was not found; the list may include files that were not deleted.")
                    } else {
                        tr!("No se pudo leer la tabla de archivos: hace falta la búsqueda profunda.", "The file table could not be read: a deep search is needed.")
                    });
                }
                if let Some(c) = scan.other_cluster.filter(|_| full) {
                    self.warn(trf!("Los restos usaban clusters de {c} bytes, distintos del actual: se leen con los suyos. Revisa lo que no salga como comprobado.", "The leftovers used {c}-byte clusters, unlike the current ones: they are read with their own. Check whatever is not marked verified."
                    ));
                }
                if v.fs == FsKind::Xfs && !scan.found.is_empty() {
                    self.warn(tr!(
                        "XFS no guarda el tamaño de lo borrado: los archivos salen redondeados al bloque, con ceros al final.",
                        "XFS does not keep the size of deleted files: they come out rounded up to the block, ending in zeros."
                    ));
                }
                restore_recycled(&mut self.img, &mut scan.found);
                // La profunda vuelve a ver lo de la rápida: no se entrega dos veces.
                let wanted: Vec<Found> = scan
                    .found
                    .iter()
                    .filter(|f| self.options.wants(&f.path))
                    .filter(|f| done.insert((f.path.clone(), f.stream.clone(), f.size, f.ranges())))
                    .cloned()
                    .collect();
                self.files(&wanted, dir.as_deref());
                // Por contenido antes que el recorrido: esto va saliendo en vivo.
                if deep && pass == carve_after {
                    let mut skip = scan.allocated;
                    let trusted = scan.found.iter().filter(|f| f.state == State::Probable);
                    skip.extend(trusted.flat_map(Found::ranges));
                    self.carve(v.offset, v.size, &skip, dir.as_deref());
                }
            }
        }
        Ok(())
    }

    /// RF-12: lo recuperado, con su estado y su huella.
    fn write_report(&self, source: &Path, dest: &Path) -> io::Result<()> {
        make_dirs(dest)?;
        let (mut file, csv) = create_new(&dest.join("blueless-reporte.csv"))?;
        // Un nombre que empiece por = no debe convertirse en fórmula al abrirlo.
        let quote = |s: &str| {
            let formula = s.starts_with(['=', '+', '-', '@']);
            let s = s.replace('"', "\"\"");
            format!("\"{}{s}\"", if formula { "'" } else { "" })
        };
        writeln!(
            file,
            "\u{FEFF}{}",
            tr!(
                "archivo,bytes,estado,nota,sha256",
                "file,bytes,state,note,sha256"
            )
        )?;
        for r in &self.rows {
            writeln!(
                file,
                "{},{},{},{},{}",
                quote(&r.path),
                r.size,
                state_label(r.state),
                quote(&r.note),
                r.sha256
            )?;
        }
        drop(file);
        let (mut json, _) = create_new(&dest.join("blueless-reporte.json"))?;
        json.write_all(to_json(&self.rows).as_bytes())?;
        let (mut page, _) = create_new(&dest.join("blueless-reporte.html"))?;
        page.write_all(html_report(source, &self.rows, self.failed).as_bytes())?;
        // FO-05: también las recuperaciones quedan en un registro encadenado.
        audit::append(
            &dest.join("blueless-auditoria.log"),
            &format!(
                "Recuperación: Blueless {}, origen {}, {} archivos, {} con problemas, {} SHA-256 {}",
                env!("CARGO_PKG_VERSION"),
                source.display(),
                self.rows.len(),
                self.failed,
                csv.file_name().unwrap_or_default().to_string_lossy(),
                sha256(&csv)?
            ),
        )?;
        Ok(())
    }
}

/// Los hallazgos en JSON, sin lo que solo sirve para volver a leerlos.
pub fn to_json(items: &[Item]) -> String {
    let rows: Vec<_> = items
        .iter()
        .map(|i| {
            serde_json::json!({
                "path": i.path,
                "bytes": i.size,
                "state": crate::lang::state_english(i.state),
                "note": i.note,
                "sha256": i.sha256,
            })
        })
        .collect();
    serde_json::Value::Array(rows).to_string()
}

/// FO-09: informe legible. Los nombres vienen del disco: se escapan.
fn html_report(source: &Path, rows: &[Item], failed: usize) -> String {
    let safe = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut out = format!(
        "<!DOCTYPE html>\n<meta charset=\"utf-8\">\n<title>Blueless</title>\n\
         <style>body{{font-family:sans-serif}}td{{border-top:1px solid #ccc;padding:4px 8px}}</style>\n\
         <h1>Blueless {}</h1>\n<p>{}: {}</p>\n<p>{}</p>\n<p>{}</p>\n<table>\n",
        env!("CARGO_PKG_VERSION"),
        tr!("Origen", "Source"),
        safe(&source.display().to_string()),
        trf!(
            "{} archivos, {failed} con problemas",
            "{} files, {failed} with problems",
            rows.len()
        ),
        tr!(
            "Límites: solo aparece lo que se encontró. Lo sobrescrito, borrado por TRIM \
             o cifrado sin clave no se puede recuperar ni listar.",
            "Limits: only what was found is listed. Data overwritten, discarded by TRIM \
             or encrypted without the key can be neither recovered nor listed."
        ),
    );
    for r in rows {
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>\n",
            safe(&r.path),
            r.size,
            state_label(r.state),
            safe(&r.note),
            r.sha256
        ));
    }
    out.push_str("</table>\n");
    out
}

/// ¿El origen descarta de verdad lo borrado (SSD con TRIM)? Ante la duda, no se avisa.
fn has_trim(source: &Path) -> bool {
    let name = source.to_string_lossy();
    if !cfg!(windows) {
        return linux::is_block(source)
            && linux::lines("lsblk", &["-dnbo", "DISC-MAX", &name])
                .first()
                .is_some_and(|max| max.parse::<u64>().is_ok_and(|m| m > 0));
    }
    let Some(device) = name.strip_prefix(r"\\.\") else {
        return false;
    };
    let disk = match device.strip_prefix("PhysicalDrive") {
        Some(n) => n.parse().ok(),
        None => device
            .chars()
            .next()
            .filter(char::is_ascii_alphabetic)
            .and_then(disk_of),
    };
    disk.is_some_and(|n: u32| {
        let script = format!("(Get-PhysicalDisk | Where-Object DeviceId -eq '{n}').MediaType");
        powershell(&script).first().is_some_and(|t| t == "SSD")
    })
}

fn trim_warning() -> &'static str {
    tr!(
        "Es un SSD: si ya ejecutó TRIM, el contenido de lo borrado no está. Puede que solo queden nombres.",
        "This is an SSD: if TRIM has already run, deleted content is gone. Only names may remain."
    )
}

fn why_unsupported(fs: FsKind) -> Option<&'static str> {
    Some(match fs {
        FsKind::BitLocker => tr!(
            "BitLocker: desbloquéalo y elige la unidad abierta",
            "BitLocker: unlock it and choose the opened drive"
        ),
        FsKind::Luks => tr!(
            "cifrado LUKS: hay que abrirlo antes",
            "LUKS encrypted: open it first"
        ),
        FsKind::Lvm => tr!(
            "LVM con volúmenes repartidos en varios discos o tramos: esos no se saben ensamblar",
            "LVM volumes spread over several disks or segments: those cannot be assembled"
        ),
        FsKind::Raid => tr!(
            "miembro de un RAID de Linux que no es espejo: todavía no se sabe ensamblar",
            "member of a non-mirror Linux RAID: assembling is not supported yet"
        ),
        FsKind::Refs => tr!(
            "ReFS: todavía no se recupera; «blueless catalogo» lista sus nombres y Windows trae «refsutil salvage»",
            "ReFS: no recovery yet; «blueless catalogo» lists its names and Windows ships «refsutil salvage»"
        ),
        _ => return None,
    })
}

/// Lo que se sabe del origen antes de buscar.
pub fn diagnosis(source: &Path) -> io::Result<Vec<String>> {
    let layout = diagnose(&mut ImageFile::open(source)?)?;
    let mut out = Vec::new();
    if has_trim(source) {
        out.push(format!("⚠ {}", trim_warning()));
    }
    for (i, v) in layout.volumes.iter().enumerate() {
        let gb = v.size as f64 / f64::from(1 << 30);
        let detail = why_unsupported(v.fs).map_or_else(|| format!("{:?}", v.fs), Into::into);
        out.push(trf!(
            "Volumen {}: {detail}, {gb:.1} GB",
            "Volume {}: {detail}, {gb:.1} GB",
            i + 1
        ));
    }
    if layout.volumes.is_empty() {
        out.push(
            tr!(
                "No se reconoce ningún volumen: usa la búsqueda profunda",
                "No volume recognised: use the deep search"
            )
            .into(),
        );
    }
    Ok(out)
}

/// Copia un tramo grande sin cargarlo entero. Devuelve huella y bytes ilegibles.
fn copy_out(
    src: &mut dyn BlockSource,
    at: u64,
    len: u64,
    out: &mut dyn Write,
) -> io::Result<(String, u64)> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    let mut bad = Vec::new();
    let mut done = 0;
    while done < len {
        let n = (len - done).min(buf.len() as u64) as usize;
        buf[..n].fill(0);
        salvage(src, at + done, &mut buf[..n], &mut bad);
        out.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        done += n as u64;
    }
    Ok((hex(&hash.finalize()), bad.iter().map(|b| b.1).sum()))
}

/// Tramos que necesita una copia de "solo datos en uso".
fn used_ranges(img: &mut ImageFile) -> io::Result<Vec<(u64, u64)>> {
    let len = img.len();
    // Sin abrir LVM ni RAID: sus metadatos también tienen que ir en la copia.
    let layout = partitions(img)?;
    // Tablas de particiones: principio del disco y copia GPT del final.
    let first = layout.volumes.iter().map(|v| v.offset).min().unwrap_or(len);
    let tail = len.saturating_sub(1 << 20);
    let mut out = vec![(0, first.min(1 << 20)), (tail, len - tail)];
    for v in layout.volumes {
        let used = match v.fs {
            FsKind::Ntfs => ntfs::in_use(img, v.offset, v.size),
            FsKind::ExFat | FsKind::Fat => fat::in_use(img, v.offset, v.size),
            _ => Err(io::ErrorKind::Unsupported.into()),
        };
        // Lo que no se sabe leer se copia entero.
        out.extend(used.unwrap_or_else(|_| vec![(v.offset, v.size)]));
    }
    out.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (at, n) in out {
        let end = at.saturating_add(n).min(len);
        match merged.last_mut() {
            Some((from, size)) if at <= *from + *size => {
                *size = (*size).max(end.saturating_sub(*from))
            }
            _ if end > at => merged.push((at, end - at)),
            _ => {}
        }
    }
    Ok(merged)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMode {
    /// Todos los sectores; el archivo ocupa lo mismo que el origen.
    Full,
    /// Todos los sectores, sin ocupar sitio con los ceros (archivo disperso).
    Compact,
    /// Solo lo ocupado: **lo borrado queda fuera**.
    UsedOnly,
}

/// Lo que se sabe al terminar una copia.
pub struct Copied {
    pub lost: u64,
    pub sha256: String,
    /// Última huella del registro de auditoría.
    pub audit: String,
}

fn beside(path: &Path, extension: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(extension);
    name.into()
}

/// Copia el origen a una imagen con su mapa; si ambos existen, continúa.
/// Deja junto a ella su huella (`.sha256`) y el registro de auditoría (`.audit.log`).
pub fn make_image(
    source: &Path,
    dest: &Path,
    mode: CopyMode,
    // Datos del caso para la auditoría (FO-06): número, operador, notas.
    case: &str,
    progress: &mut dyn FnMut(&str, u64, u64),
) -> io::Result<Copied> {
    if unsafe_destination(source, dest) {
        return Err(io::Error::other(tr!(
            "destino inseguro: está en lo que se está copiando",
            "unsafe target: it is inside what is being copied"
        )));
    }
    // Por la extensión del destino: comprimida, con todos los sectores y sin reanudar.
    if dest
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("e01"))
    {
        return make_e01(source, dest, case, progress);
    }
    let mut src = ImageFile::open(source)?;
    let total = src.len();
    let used_only = mode == CopyMode::UsedOnly;
    let map = beside(dest, ".map");
    let map = map.as_path();
    let resume = !used_only && dest.exists() && map.exists();
    // Mejor saberlo ahora que tras horas de copia. Los otros modos ocupan menos (dispersos).
    let folder = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !resume
        && mode == CopyMode::Full
        && let Some(free) = free_space(folder).filter(|&free| free < total)
    {
        return Err(io::Error::other(trf!(
            "no cabe: la imagen ocupa {total} bytes y quedan {free} libres",
            "it does not fit: the image takes {total} bytes and {free} are free"
        )));
    }
    let log = beside(dest, ".audit.log");
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(!resume)
        .open(dest)?;
    // Lo que falta por leer según el mapa; en una copia de solo datos, lo demás
    // queda marcado como no leído para que nunca pase por ceros reales.
    let mut skipped: Vec<image::Range> = Vec::new();
    let todo = if resume {
        if out.metadata()?.len() != total {
            return Err(io::Error::other(tr!(
                "esa imagen es de otro origen: el tamaño no coincide",
                "that image belongs to another source: the size differs"
            )));
        }
        image::unread(&fs::read_to_string(map)?)
    } else {
        // El mapa existe desde el principio: una copia cortada no pasa por completa.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(map)?
            .write_all(image::mapfile(total, &[(0, total, b'?')]).as_bytes())?;
        // Disperso: lo que no se escribe no ocupa sitio en NTFS.
        if mode != CopyMode::Full {
            #[cfg(windows)]
            if !Command::new("fsutil")
                .args(["sparse", "setflag"])
                .arg(dest)
                .output()
                .is_ok_and(|o| o.status.success())
            {
                progress(
                    tr!(
                        "Aviso: este destino no admite archivos dispersos",
                        "Warning: this target does not support sparse files"
                    ),
                    0,
                    total,
                );
            }
        }
        if used_only {
            let used = used_ranges(&mut src)?;
            let mut at = 0;
            for &(from, n) in used.iter().chain(&[(total, 0)]) {
                if from > at {
                    skipped.push((at, from - at, b'?'));
                }
                at = from + n;
            }
            used
        } else {
            vec![(0, total)]
        }
    };
    linux::give_back(dest);
    linux::give_back(map);
    out.set_len(total)?;
    let data = out.try_clone()?;
    let mut draft = map.as_os_str().to_owned();
    draft.push(".tmp");
    let program = std::env::current_exe().and_then(|exe| sha256(&exe));
    audit::append(
        &log,
        &format!(
            "{}: Blueless {} (binario {}), origen {}, {total} bytes, modo {mode:?}, caso: {case}",
            if resume { "Reanudada" } else { "Inicio" },
            env!("CARGO_PKG_VERSION"),
            program.as_deref().unwrap_or("desconocido"),
            source.display(),
        ),
    )?;
    let bad = image::copy(&mut src, &mut out, &todo, true, &mut |phase, done, left| {
        progress(phase, done, total);
        // Primero los datos, después el mapa que dice que están.
        data.sync_data()?;
        let mut all = [left, &skipped[..]].concat();
        all.sort_unstable();
        fs::write(&draft, image::mapfile(total, &all))?;
        linux::give_back(Path::new(&draft));
        fs::rename(&draft, map)
    });
    let bad = match bad {
        Ok(bad) => bad,
        Err(e) => {
            let stopped = e.kind() == io::ErrorKind::Interrupted;
            audit::append(&log, &format!("No terminada: {e}"))?;
            return Err(if stopped {
                io::Error::other(tr!(
                    "Copia detenida. Para continuar, repite con el mismo destino",
                    "Copy stopped. To resume, run it again with the same target"
                ))
            } else {
                e
            });
        }
    };
    let lost = bad.iter().map(|b| b.1).sum();
    let hash = sha256(dest)?;
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let sidecar = beside(dest, ".sha256");
    fs::write(&sidecar, format!("{hash}  {name}\n"))?;
    linux::give_back(&sidecar);
    let audit = audit::append(
        &log,
        &format!("Terminada: {lost} bytes ilegibles, SHA-256 {hash}"),
    )?;
    Ok(Copied {
        lost,
        sha256: hash,
        audit,
    })
}

/// FO-02: la imagen sigue igual que al copiarla y el registro no se alteró.
fn make_e01(
    source: &Path,
    dest: &Path,
    case: &str,
    progress: &mut dyn FnMut(&str, u64, u64),
) -> io::Result<Copied> {
    let mut src = ImageFile::open(source)?;
    let total = src.len();
    let mut out = OpenOptions::new().write(true).create_new(true).open(dest)?;
    let log = beside(dest, ".audit.log");
    audit::append(
        &log,
        &format!(
            "Inicio: Blueless {}, origen {}, {total} bytes, E01, caso: {case}",
            env!("CARGO_PKG_VERSION"),
            source.display(),
        ),
    )?;
    let lost = container::write_e01(&mut src, &mut out, &mut |done| {
        progress(tr!("Comprimiendo", "Compressing"), done, total);
    });
    let lost = match lost {
        Ok(lost) => lost,
        Err(e) => {
            audit::append(&log, &format!("No terminada: {e}"))?;
            return Err(e);
        }
    };
    out.sync_all()?;
    // Lo ilegible quedó a ceros: el mapa impide que pase por ceros reales.
    let ranges: Vec<image::Range> = lost.iter().map(|&(at, n)| (at, n, b'-')).collect();
    let map = beside(dest, ".map");
    fs::write(&map, image::mapfile(total.next_multiple_of(512), &ranges))?;
    let hash = sha256(dest)?;
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let sidecar = beside(dest, ".sha256");
    fs::write(&sidecar, format!("{hash}  {name}\n"))?;
    for path in [dest, &map, &sidecar, &log] {
        linux::give_back(path);
    }
    let lost = lost.iter().map(|r| r.1).sum();
    let audit = audit::append(
        &log,
        &format!("Terminada: {lost} bytes ilegibles, SHA-256 {hash}"),
    )?;
    Ok(Copied {
        lost,
        sha256: hash,
        audit,
    })
}

pub fn verify_image(image: &Path) -> io::Result<String> {
    let recorded = fs::read_to_string(beside(image, ".sha256"))?;
    let hash = sha256(image)?;
    if recorded.split_whitespace().next() != Some(hash.as_str()) {
        return Err(io::Error::other(tr!(
            "la imagen NO coincide con su SHA-256",
            "the image does NOT match its SHA-256"
        )));
    }
    if let Ok(log) = fs::read_to_string(beside(image, ".audit.log")) {
        audit::check(&log)?;
        if !log.contains(&hash) {
            return Err(io::Error::other(tr!(
                "el registro de auditoría es de otra imagen",
                "the audit log belongs to another image"
            )));
        }
    }
    Ok(hash)
}

/// Devuelve cuántos elementos quedaron incompletos o dañados.
pub fn recover(
    source: &Path,
    options: Options<'_>,
    report: &mut dyn FnMut(Event),
) -> io::Result<usize> {
    if options.dest.is_some_and(|d| unsafe_destination(source, d)) {
        return Err(io::Error::other(tr!(
            "destino inseguro: está en lo que se está recuperando",
            "unsafe target: it is inside what is being recovered"
        )));
    }
    let _hold = hold(source);
    let mut run = Run {
        img: ImageFile::open(source)?,
        options,
        report,
        rows: Vec::new(),
        names: HashMap::new(),
        seen: HashSet::new(),
        failed: 0,
    };
    if has_trim(source) {
        run.warn(trim_warning());
    }
    run.volumes()?;
    if let Some(dest) = run.options.dest {
        run.write_report(source, dest)?;
    }
    Ok(run.failed)
}

/// Fecha UTC a partir de segundos desde 1970.
fn date(seconds: u64) -> String {
    let (day, rest) = (seconds / 86_400, seconds % 86_400);
    // Calendario gregoriano con el año empezando en marzo.
    let z = day + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let d = doy - (153 * mp + 2) / 5 + 1;
    format!(
        "{year:04}-{month:02}-{d:02} {:02}:{:02}",
        rest / 3600,
        rest / 60 % 60
    )
}

/// Lo que existió en el origen, línea a línea, y el resumen (RF-21).
pub fn catalog(
    source: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<(Vec<String>, String)> {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .collect()
    };
    let layout = diagnose(&mut ImageFile::open(source)?)?;
    if layout.volumes.iter().any(|v| v.fs == FsKind::Refs) {
        let lines: Vec<String> = crate::refs::names(source, progress)?
            .iter()
            .map(|e| format!("{}{}", clean(&e.name), if e.folder { "/" } else { "" }))
            .collect();
        let count = lines.len();
        let summary = trf!(
            "{count} nombres, de ahora y de antes; sin ruta ni fecha",
            "{count} names, current and old; without path or date"
        );
        return Ok((lines, summary));
    }
    let lines: Vec<String> = crate::usn::catalog(source, progress)?
        .iter()
        .map(|g| format!("{}  {}", date(g.when), clean(&g.path)))
        .collect();
    let count = lines.len();
    Ok((
        lines,
        trf!("{count} borrados anotados", "{count} recorded deletions"),
    ))
}

/// Hasta `cap` bytes del contenido, para mirarlo antes de recuperarlo.
pub fn preview(img: &mut ImageFile, item: &Item, cap: usize) -> io::Result<Vec<u8>> {
    /// Deja de escribir al llenarse.
    struct Head(Vec<u8>, usize);
    impl Write for Head {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let room = self.1 - self.0.len();
            if room == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            let n = room.min(data.len());
            self.0.extend_from_slice(&data[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut head = Head(Vec::new(), cap);
    match export(img, item, &mut head) {
        Err(e) if e.kind() != io::ErrorKind::WriteZero => Err(e),
        _ => Ok(head.0),
    }
}

/// Escribe el contenido de un hallazgo, sin cargarlo entero.
pub fn export(img: &mut ImageFile, item: &Item, out: &mut dyn Write) -> io::Result<()> {
    match &item.from {
        Origin::Raw { offset, len } => copy_out(img, *offset, *len, out).map(|_| ()),
        Origin::Entry(f) => ntfs::extract(img, f, out).map(|_| ()),
    }
}

/// Guarda lo elegido de un escaneo anterior. Devuelve cuántos tuvieron problemas.
pub fn restore(
    source: &Path,
    items: &[Item],
    dest: &Path,
    report: &mut dyn FnMut(Event),
) -> io::Result<usize> {
    if unsafe_destination(source, dest) {
        return Err(io::Error::other(tr!(
            "destino inseguro: está en lo que se está recuperando",
            "unsafe target: it is inside what is being recovered"
        )));
    }
    let need: u64 = items
        .iter()
        .filter(|i| !["sobrescrito", "no soportado", "incompleto"].contains(&i.state))
        .fold(0, |sum, i| sum.saturating_add(i.size));
    if let Some(free) = free_space(dest).filter(|&free| free < need) {
        return Err(io::Error::other(trf!(
            "no cabe: hacen falta {} MiB y en el destino quedan {} MiB",
            "it does not fit: {} MiB needed and the target has {} MiB free",
            need.div_ceil(1 << 20),
            free >> 20
        )));
    }
    let _hold = hold(source);
    let mut run = Run {
        img: ImageFile::open(source)?,
        options: Options {
            dest: Some(dest),
            deep: false,
            only: &[],
        },
        report,
        rows: Vec::new(),
        names: HashMap::new(),
        seen: HashSet::new(),
        failed: 0,
    };
    let found: Vec<Found> = items
        .iter()
        .filter_map(|i| match &i.from {
            Origin::Entry(f) => Some((**f).clone()),
            Origin::Raw { .. } => None,
        })
        .collect();
    run.files(&found, Some(dest));
    let folder = dest.join("_por_contenido");
    for (n, item) in items.iter().enumerate() {
        let Origin::Raw { offset, len } = item.from else {
            continue;
        };
        if crate::halted() {
            break;
        }
        (run.report)(Event::Progress {
            label: tr!("Recuperando", "Recovering").into(),
            done: n as u64 + 1,
            total: items.len() as u64,
        });
        let name = item.path.rsplit('/').next().unwrap_or_default();
        let mut item = item.clone();
        let saved = make_dirs(&folder)
            .and_then(|()| create_new(&folder.join(safe_name(name))))
            .and_then(|(mut file, _)| copy_out(&mut run.img, offset, len, &mut file));
        match saved {
            Ok((hash, lost)) => {
                item.sha256 = hash;
                if lost > 0 {
                    item.state = "parcial";
                    item.note = trf!(
                        "{lost} bytes ilegibles quedaron a ceros",
                        "{lost} unreadable bytes were filled with zeros"
                    );
                    run.failed += 1;
                }
            }
            Err(e) => {
                item.state = "incompleto";
                item.note = e.to_string();
                run.failed += 1;
            }
        }
        run.emit(item);
    }
    run.write_report(source, dest)?;
    Ok(run.failed)
}

fn identity(source: &Path) -> io::Result<(u64, String)> {
    let mut img = ImageFile::open(source)?;
    let mut head = vec![0; img.len().min(1 << 20) as usize];
    salvage(&mut img, 0, &mut head, &mut Vec::new());
    Ok((img.len(), hex(&Sha256::digest(&head))))
}

/// Guarda lo encontrado para recuperarlo otro día sin volver a escanear.
pub fn save_session(file: &Path, source: &Path, items: &[Item]) -> io::Result<()> {
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if unsafe_destination(source, file) || same(source, file) {
        return Err(io::Error::other(tr!(
            "destino inseguro: está en lo que se está recuperando",
            "unsafe target: it is inside what is being recovered"
        )));
    }
    let (len, print) = identity(source)?;
    // Primero aparte: un corte no debe destrozar la sesión anterior.
    let mut temp = file.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    match fs::remove_file(&temp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    store(&temp, source, len, &print, items).map_err(io::Error::other)?;
    File::options().write(true).open(&temp)?.sync_all()?;
    linux::give_back(&temp);
    fs::rename(&temp, file)
}

fn store(
    file: &Path,
    source: &Path,
    len: u64,
    print: &str,
    items: &[Item],
) -> rusqlite::Result<()> {
    let mut db = rusqlite::Connection::open(file)?;
    let all = db.transaction()?;
    all.execute_batch(
        "CREATE TABLE source(version INTEGER, path TEXT, size INTEGER, fingerprint TEXT);
         CREATE TABLE finding(id INTEGER PRIMARY KEY, path TEXT, size INTEGER, state TEXT,
                              note TEXT, sha256 TEXT, origin TEXT);",
    )?;
    all.execute(
        "INSERT INTO source VALUES (1, ?1, ?2, ?3)",
        (source.to_string_lossy(), len as i64, print),
    )?;
    {
        let mut add = all.prepare(
            "INSERT INTO finding(path, size, state, note, sha256, origin)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for i in items {
            let origin = serde_json::to_string(&i.from)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            add.execute((&i.path, i.size as i64, i.state, &i.note, &i.sha256, origin))?;
        }
    }
    all.commit()
}

type Loaded = (u32, PathBuf, u64, String, Vec<Item>);

/// La sesión es un archivo ajeno: se abre de solo lectura y sin confiar en su esquema.
fn stored(file: &Path) -> rusqlite::Result<Loaded> {
    let db =
        rusqlite::Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA trusted_schema = OFF;")?;
    let (version, path, len, print) = db.query_row(
        "SELECT version, path, size, fingerprint FROM source",
        [],
        |r| {
            Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        },
    )?;
    let mut query =
        db.prepare("SELECT path, size, state, note, sha256, origin FROM finding ORDER BY id")?;
    let items = query
        .query_map([], |r| {
            let state: String = r.get(2)?;
            let origin: String = r.get(5)?;
            let bad = |column| {
                rusqlite::Error::InvalidColumnType(column, "?".into(), rusqlite::types::Type::Text)
            };
            Ok(Item {
                path: r.get(0)?,
                size: r.get::<_, i64>(1)? as u64,
                state: STATES
                    .into_iter()
                    .find(|s| *s == state)
                    .ok_or_else(|| bad(2))?,
                note: r.get(3)?,
                sha256: r.get(4)?,
                from: serde_json::from_str(&origin).map_err(|_| bad(5))?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((version, path.into(), len as u64, print, items))
}

/// Devuelve el origen y lo que se había encontrado en él.
pub fn load_session(file: &Path) -> io::Result<(PathBuf, Vec<Item>)> {
    let damaged = || {
        io::Error::other(tr!(
            "sesión dañada o de otra versión",
            "damaged session or from another version"
        ))
    };
    let (version, source, len, print, items) = stored(file).map_err(|_| damaged())?;
    let sane = |i: &Item| match &i.from {
        Origin::Entry(f) => f.sane(),
        Origin::Raw { offset, len: n } => offset.checked_add(*n).is_some_and(|e| e <= len),
    };
    if version != 1 || !items.iter().all(sane) {
        return Err(damaged());
    }
    if identity(&source)? != (len, print) {
        return Err(io::Error::other(tr!(
            "el origen ya no es el mismo que cuando se guardó la sesión",
            "the source is no longer the same as when the session was saved"
        )));
    }
    Ok((source, items))
}

/// Texto legible de un documento, para la vista previa.
pub fn text_of(name: &str, data: &[u8]) -> Option<String> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let raw = match ext.as_str() {
        "txt" | "csv" | "log" | "md" | "json" | "xml" | "html" | "ini" => {
            let head = &data[..data.len().min(8000)];
            return Some(String::from_utf8_lossy(head).into_owned());
        }
        "docx" => member(data, "word/document.xml")?,
        "xlsx" => member(data, "xl/sharedStrings.xml")?,
        "pptx" => member(data, "ppt/slides/slide1.xml")?,
        _ => return None,
    };
    // Sin etiquetas; cada párrafo o celda, en su línea.
    let mut out = String::new();
    for piece in String::from_utf8_lossy(&raw).split('<') {
        let (tag, text) = piece.split_once('>').unwrap_or(("", piece));
        if (tag == "/w:p" || tag == "/si" || tag == "/a:p") && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(text);
        if out.len() > 8000 {
            break;
        }
    }
    Some(out)
}

/// Un archivo de dentro de un ZIP, según su directorio central.
pub(crate) fn member(d: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let le16 = |at: usize| Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?) as usize);
    let le32 = |at: usize| Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize);
    let end = d.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let mut at = le32(end + 16)?;
    for _ in 0..le16(end + 10)? {
        let name = le16(at + 28)?;
        if d.get(at + 46..at + 46 + name)? == wanted.as_bytes() {
            let local = le32(at + 42)?;
            let start = local + 30 + le16(local + 26)? + le16(local + 28)?;
            let body = d.get(start..start.checked_add(le32(at + 20)?)?)?;
            return match le16(at + 10)? {
                0 => Some(body.to_vec()),
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(body, 8 << 20).ok(),
                _ => None,
            };
        }
        at += 46 + name + le16(at + 30)? + le16(at + 32)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_names_keep_their_extension_and_avoid_devices() {
        let long = safe_name(&format!("{}.jpg", "a".repeat(300)));
        assert!(long.len() == 200 && long.ends_with(".jpg"));
        for name in ["CON .txt", "com¹", "conin$", "LPT1.log"] {
            assert!(safe_name(name).starts_with('_'), "{name}");
        }
        assert_eq!(safe_name("compra.txt"), "compra.txt");
    }

    #[test]
    fn a_disk_being_searched_cannot_be_taken_for_erasing() {
        let name = format!("prueba{}", std::process::id());
        let reading = disk_lock(&name).unwrap();
        reading.try_lock_shared().unwrap();
        assert!(disk_lock(&name).unwrap().try_lock().is_err());
        drop(reading);
        assert!(disk_lock(&name).unwrap().try_lock().is_ok());
    }

    #[test]
    fn recycle_bin_info_gives_the_original_path() {
        let mut info = 2u64.to_le_bytes().to_vec();
        info.extend([0; 16]);
        let path: Vec<u16> = "C:\\Fotos\\a.jpg\0".encode_utf16().collect();
        info.extend((path.len() as u32).to_le_bytes());
        info.extend(path.iter().flat_map(|u| u.to_le_bytes()));
        assert_eq!(original_path(&info).as_deref(), Some("Fotos/a.jpg"));
        assert_eq!(original_path(&info[..20]), None);
    }

    /// De punta a punta: imagen FAT16 con un borrado, recuperar y clonar.
    #[test]
    fn a_whole_session_on_a_small_image() {
        let dir = std::env::temp_dir().join(format!("blueless-sesion-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let doc = crate::validate::tests::zip_of(&[b'w'; 1800]);
        let mut img = crate::fat::tests::fat16(&[(b"A       ZIP", 10, doc.len() as u32)]).0;
        let at = (1 + 16 + 1 + 8) * 512;
        img[at..at + doc.len()].copy_from_slice(&doc);
        let source = dir.join("disco.img");
        fs::write(&source, &img).unwrap();

        let out = dir.join("salida");
        let options = Options {
            dest: Some(&out),
            deep: true,
            only: &[],
        };
        let mut names = Vec::new();
        let failed = recover(&source, options, &mut |e| {
            if let Event::File(f) = e {
                names.push((f.path, f.state));
            }
        })
        .unwrap();
        assert_eq!((failed, names), (0, vec![("_.ZIP".into(), "comprobado")]));
        assert_eq!(fs::read(out.join("_.ZIP")).unwrap(), doc);
        assert!(out.join("blueless-reporte.csv").exists());
        assert!(out.join("blueless-reporte.json").exists());

        // La sesión guardada recupera lo mismo, con su fecha, sin escanear otra vez.
        let mut items = Vec::new();
        let listing = Options {
            dest: None,
            deep: false,
            only: &[],
        };
        recover(&source, listing, &mut |e| {
            if let Event::File(f) = e {
                items.push(f);
            }
        })
        .unwrap();
        let session = dir.join("sesion.blueless");
        save_session(&session, &source, &items).unwrap();
        let (from, loaded) = load_session(&session).unwrap();
        assert_eq!((from.as_path(), loaded.len()), (source.as_path(), 1));
        let again = dir.join("otra");
        restore(&from, &loaded, &again, &mut |_| {}).unwrap();
        assert_eq!(fs::read(again.join("_.ZIP")).unwrap(), doc);
        assert!(save_session(&source, &source, &items).is_err());

        let copy = dir.join("copia.img");
        let done = make_image(
            &source,
            &copy,
            CopyMode::Compact,
            "n.º 1",
            &mut |_, _, _| {},
        )
        .unwrap();
        assert_eq!((done.lost, done.sha256), (0, sha256(&source).unwrap()));
        assert_eq!(verify_image(&copy).unwrap(), sha256(&source).unwrap());
        fs::write(&copy, b"cambiada").unwrap();
        assert!(verify_image(&copy).is_err());
        // Solo datos: lo borrado no viaja.
        let used = dir.join("usado.img");
        make_image(&source, &used, CopyMode::UsedOnly, "", &mut |_, _, _| {}).unwrap();
        assert_ne!(sha256(&used).unwrap(), sha256(&source).unwrap());
        assert_eq!(fs::read(&source).unwrap(), img);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_from_disk_are_harmless() {
        for (raw, safe) in [
            ("..", "_"),
            ("a/b\\c:d", "a_b_c_d"),
            ("con.txt", "_con.txt"),
            ("LPT1", "_LPT1"),
            ("fin. ", "fin"),
            ("ñandú.jpg", "ñandú.jpg"),
        ] {
            assert_eq!(safe_name(raw), safe);
        }
    }

    #[test]
    fn never_saves_on_the_source_drive() {
        if !cfg!(windows) {
            return; // en Linux lo prueba pruebas/linux_real.py con discos de verdad
        }
        let here = std::env::current_dir().unwrap();
        let letter = here.to_string_lossy().chars().next().unwrap();
        let source = PathBuf::from(format!(r"\\.\{letter}:"));
        assert!(unsafe_destination(&source, Path::new("salida")));
        assert!(!unsafe_destination(
            Path::new("disco.img"),
            Path::new("salida")
        ));
        assert!(unsafe_destination(
            Path::new(r"\\.\raro"),
            Path::new("salida")
        ));
    }
}
