//! La ventana: origen, objetivo, búsqueda y resultados.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod penguin;
mod results;
mod sponsor;
mod theme;
mod wipe;

use blueless_core::{tr, trf};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use blueless_core::session::{self, CopyMode, Event, Options};
use blueless_core::{drive, lang, luks, mp4fix, shadow};
use eframe::egui::{self, Color32, RichText};
use penguin::{HEIGHT, Mood, Penguin, WIDTH};
use results::{Results, bytes};
use theme::{AMBER, BLUE, GREEN, RED, SOFT, TEAL};

/// Qué se busca, como el asistente de Recuva.
fn kinds() -> [(&'static str, &'static [&'static str]); 5] {
    [
        (tr!("Todo", "All"), &[]),
        (
            tr!("Fotos", "Photos"),
            &[
                "jpg", "jpeg", "png", "gif", "heic", "raw", "cr2", "cr3", "nef", "bmp", "tif",
            ],
        ),
        (
            tr!("Documentos", "Documents"),
            &[
                "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "odt", "ods", "odp", "txt",
            ],
        ),
        (
            tr!("Música", "Music"),
            &["mp3", "wav", "flac", "m4a", "ogg", "opus", "wma"],
        ),
        (
            tr!("Vídeos", "Videos"),
            &["mp4", "mov", "avi", "mkv", "webm", "3gp", "wmv", "mpg"],
        ),
    ]
}

/// Icono y color: el estado nunca se dice solo con color.
fn look(state: &str) -> (&'static str, Color32) {
    match state {
        "comprobado" => ("✔", GREEN),
        "probable" | "sin comprobar" => ("?", TEAL),
        "dudoso" | "parcial" | "dañado" => ("◐", AMBER),
        _ => ("✖", RED),
    }
}

enum Message {
    Engine(Event),
    Copied(Result<session::Copied, String>),
    Finished(Result<usize, String>),
}

#[derive(PartialEq)]
enum Screen {
    Source,
    Goal,
    Scan,
}

/// Qué se viene a hacer, con el nombre de sus pasos.
#[derive(Clone, Copy, PartialEq)]
enum Task {
    Recover,
    Clone,
    Wipe,
}

fn tasks() -> [(Task, &'static str, Vec<&'static str>); 3] {
    [
        (
            Task::Recover,
            tr!("Recuperar", "Recover"),
            vec![
                tr!("Origen", "Source"),
                tr!("Objetivo", "Goal"),
                tr!("Resultados", "Results"),
            ],
        ),
        (
            Task::Clone,
            tr!("Clonar", "Clone"),
            vec![
                tr!("Origen", "Source"),
                tr!("Destino", "Target"),
                tr!("Copia", "Copy"),
            ],
        ),
        (
            Task::Wipe,
            tr!("Borrar", "Erase"),
            vec![tr!("Disco", "Disk"), tr!("Borrado", "Erase")],
        ),
    ]
}

struct App {
    screen: Screen,
    task: Task,
    wipe: wipe::Wipe,
    /// La contraseña que se está tecleando para un volumen LUKS.
    passphrase: String,
    /// Mientras haya resultados de un disco, que nada lo borre (BO-04).
    hold: session::Hold,
    sources: Vec<(String, String)>,
    source: Option<(PathBuf, String)>,
    dest: Option<PathBuf>,
    kind: usize,
    carve: bool,
    still: bool,
    penguin: Penguin,
    picture: Option<egui::TextureHandle>,
    logo: Option<egui::TextureHandle>,
    engine: Option<Receiver<Message>>,
    status: String,
    done: u64,
    total: u64,
    /// Cuándo empezó la búsqueda y la fase actual; la duración al terminar.
    started: Instant,
    phase: Instant,
    took: Option<Duration>,
    paused: bool,
    restoring: bool,
    results: Results,
    warnings: Vec<String>,
    finished: Option<Result<usize, String>>,
    copying: bool,
    mode: CopyMode,
    /// Número de caso, operador y notas para la auditoría.
    case: [String; 3],
    /// Disco de destino al clonar de disco a disco: (ruta, descripción).
    onto: Option<(String, String)>,
    sponsor: sponsor::Panel,
    /// Respuesta pendiente de una consulta lenta, y lo que contestó la última.
    asking: Option<Receiver<Vec<String>>>,
    answer: Vec<String>,
    /// Orden de `blueless-disk` para el arranque («arranque» o «deshacer») y su diario.
    repair: Option<(&'static str, PathBuf)>,
    /// La unidad de solo lectura abierta: su dirección, y cómo cerrarla.
    drive: Option<(String, SocketAddr, Arc<AtomicBool>)>,
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/logo/icono-256.png"))
        .unwrap_or_default()
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        theme::apply(ctx);
        let icon = icon();
        let logo = (icon.width > 0).then(|| {
            let size = [icon.width as usize, icon.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
            ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
        });
        Self {
            screen: Screen::Source,
            task: Task::Recover,
            wipe: wipe::Wipe::default(),
            hold: Default::default(),
            passphrase: String::new(),
            sources: session::sources(),
            source: None,
            dest: None,
            kind: 0,
            carve: true,
            still: false,
            penguin: Penguin::default(),
            picture: None,
            logo,
            engine: None,
            status: String::new(),
            done: 0,
            total: 0,
            started: Instant::now(),
            phase: Instant::now(),
            took: None,
            paused: false,
            restoring: false,
            results: Results::default(),
            warnings: Vec::new(),
            finished: None,
            copying: false,
            mode: CopyMode::Full,
            case: Default::default(),
            onto: None,
            sponsor: sponsor::Panel::default(),
            asking: None,
            answer: Vec::new(),
            repair: None,
            drive: None,
        }
    }

    /// Solo busca: lo que se guarda se elige después, sin escanear otra vez.
    fn start(&mut self, ctx: &egui::Context) {
        let Some((source, _)) = self.source.clone() else {
            return;
        };
        self.hold = session::hold(&source);
        let only = kinds()[self.kind].1;
        let deep = self.carve;
        let results = Results::new(source.clone(), ctx.clone());
        self.spawn(ctx, move |report| {
            let options = Options {
                dest: None,
                deep,
                only,
            };
            Message::Finished(session::recover(&source, options, report).map_err(explain))
        });
        self.results = results;
        self.dest = None;
        self.restoring = false;
    }

    fn restore(&mut self, ctx: &egui::Context) {
        let Some((source, _)) = self.source.clone() else {
            return;
        };
        let Some(dest) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        if session::unsafe_destination(&source, &dest) {
            self.warnings.push(
                tr!(
                    "Ahí no: está en lo que quieres recuperar. Usa otro disco",
                    "Not there: it is inside what you want to recover. Use another disk"
                )
                .into(),
            );
            return;
        }
        // Una sesión guardada de un origen cifrado llega sin contraseña.
        if !self.passphrase.is_empty() {
            luks::set_passphrase(&std::mem::take(&mut self.passphrase));
        }
        let items = self.results.selected();
        self.dest = Some(dest.clone());
        self.spawn(ctx, move |report| {
            Message::Finished(session::restore(&source, &items, &dest, report).map_err(explain))
        });
        self.restoring = true;
    }

    /// Guardar en otro disco lo encontrado, para no tener que escanear otra vez.
    fn save_session(&mut self) {
        let Some((source, _)) = self.source.clone() else {
            return;
        };
        let Some(file) = rfd::FileDialog::new()
            .add_filter(tr!("Sesión de Blueless", "Blueless session"), &["blueless"])
            .set_file_name("busqueda.blueless")
            .save_file()
        else {
            return;
        };
        match session::save_session(&file, &source, self.results.items()) {
            Ok(()) => self.status = tr!("Sesión guardada", "Session saved").into(),
            Err(e) => self.warnings.push(explain(e)),
        }
    }

    fn open_session(&mut self, ctx: &egui::Context) {
        let Some(file) = rfd::FileDialog::new()
            .add_filter(tr!("Sesión de Blueless", "Blueless session"), &["blueless"])
            .pick_file()
        else {
            return;
        };
        let (source, items) = match session::load_session(&file) {
            Ok(loaded) => loaded,
            Err(e) => {
                self.warnings = vec![explain(e)];
                return;
            }
        };
        let mut results = Results::new(source.clone(), ctx.clone());
        for item in items {
            results.push(item);
        }
        self.source = Some((source.clone(), source.display().to_string()));
        self.hold = session::hold(&source);
        self.results = results;
        self.dest = None;
        self.engine = None;
        self.restoring = false;
        self.copying = false;
        self.paused = false;
        self.warnings.clear();
        self.penguin = Penguin::default();
        self.penguin.set(Mood::Done);
        (self.done, self.total) = (1, 1);
        self.took = Some(Duration::ZERO);
        self.finished = Some(Ok(0));
        self.status = tr!(
            "Sesión abierta. Marca lo que quieras recuperar",
            "Session opened. Tick what you want to recover"
        )
        .into();
        self.screen = Screen::Scan;
    }

    /// Sirve lo marcado (o todo) como unidad de solo lectura en este equipo.
    fn open_drive(&mut self) {
        let Some((source, _)) = self.source.clone() else {
            return;
        };
        let mut items = self.results.selected();
        if items.is_empty() {
            items = self.results.items().to_vec();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (send, receive) = channel();
        let stopped = stop.clone();
        // La imagen abierta no puede cambiar de hilo: la unidad nace en el suyo.
        std::thread::spawn(move || {
            let open = || {
                let drive = drive::Drive::new(&source, items)?;
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
                let address = listener.local_addr()?;
                Ok::<_, std::io::Error>((drive, listener, address))
            };
            match open() {
                Ok((mut drive, listener, address)) => {
                    let _ = send.send(Ok((format!("http://{address}{}", drive.path()), address)));
                    let _ = drive.serve(&listener, &source, &stopped);
                }
                Err(e) => {
                    let _ = send.send(Err(explain(e)));
                }
            }
        });
        match receive.recv() {
            Ok(Ok((url, address))) => self.drive = Some((url, address, stop)),
            Ok(Err(e)) => self.warnings.push(e),
            Err(e) => self.warnings.push(e.to_string()),
        }
    }

    fn close_drive(&mut self) {
        if let Some((_, address, stop)) = self.drive.take() {
            stop.store(true, Ordering::Relaxed);
            // Despierta al hilo, que está esperando una conexión.
            let _ = TcpStream::connect(address);
        }
    }

    /// Escribe en un archivo de texto lo que existió en el origen.
    fn list_gone(&mut self, ctx: &egui::Context, source: PathBuf) {
        let Some(file) = rfd::FileDialog::new()
            .set_file_name("existieron.txt")
            .add_filter(tr!("Texto", "Text"), &["txt"])
            .save_file()
        else {
            return;
        };
        self.ask(ctx, move || {
            if session::unsafe_destination(&source, &file) {
                return vec![
                    tr!(
                        "Ahí no: está en lo que quieres recuperar. Usa otro disco",
                        "Not there: it is inside what you want to recover. Use another disk"
                    )
                    .into(),
                ];
            }
            let done = session::catalog(&source, &mut |_, _| {}).and_then(|(lines, summary)| {
                std::fs::write(&file, lines.join("\n") + "\n")?;
                Ok(summary)
            });
            vec![match done {
                Ok(summary) => format!("✔ {summary}: {}", file.display()),
                Err(e) => format!("✖ {}", explain(e)),
            }]
        });
    }

    /// Pide el vídeo cortado, uno sano de la misma cámara y dónde dejar el nuevo.
    fn repair_video(&mut self, ctx: &egui::Context) {
        let video = |title: &str| {
            rfd::FileDialog::new()
                .set_title(title)
                .add_filter(tr!("Vídeo", "Video"), &["mp4", "mov", "m4v"])
        };
        let Some(broken) = video(tr!("El vídeo cortado", "The cut video")).pick_file() else {
            return;
        };
        let Some(good) = video(tr!(
            "Uno sano de la misma cámara",
            "A good one from the same camera"
        ))
        .pick_file() else {
            return;
        };
        let Some(new) = video(tr!("Guardar el nuevo como", "Save the new one as")).save_file()
        else {
            return;
        };
        self.ask(ctx, move || {
            vec![match mp4fix::repair(&broken, &good, &new) {
                Ok(frames) => trf!(
                    "✔ Vídeo reconstruido: {frames} fotogramas, sin audio.",
                    "✔ Video rebuilt: {frames} frames, no audio."
                ),
                Err(e) => format!("✖ {e}"),
            }]
        });
    }

    /// Lanza el motor en su hilo.
    fn spawn(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce(&mut dyn FnMut(Event)) -> Message + Send + 'static,
    ) {
        blueless_core::resume();
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = work(&mut |event| {
                let _ = send.send(Message::Engine(event));
                ctx.request_repaint();
            });
            let _ = send.send(result);
            ctx.request_repaint();
        });
        self.follow(receive);
    }

    /// Clonar a una imagen, con la misma pantalla del pingüino.
    fn copy(&mut self, ctx: &egui::Context, dest: PathBuf, mode: CopyMode) {
        let Some((source, _)) = self.source.clone() else {
            return;
        };
        blueless_core::resume();
        let [number, operator, notes] = &self.case;
        let case = format!("{number} / {operator} / {notes}");
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result =
                session::make_image(&source, &dest, mode, &case, &mut |phase, done, total| {
                    let _ = send.send(Message::Engine(Event::Progress {
                        label: phase.into(),
                        done,
                        total,
                    }));
                    ctx.request_repaint();
                });
            let _ = send.send(Message::Copied(result.map_err(explain)));
            ctx.request_repaint();
        });
        self.follow(receive);
        self.copying = true;
    }

    fn follow(&mut self, engine: Receiver<Message>) {
        self.engine = Some(engine);
        self.screen = Screen::Scan;
        self.status = tr!("Empezando…", "Starting…").into();
        (self.done, self.total) = (0, 0);
        (self.started, self.phase) = (Instant::now(), Instant::now());
        self.took = None;
        self.paused = false;
        self.warnings.clear();
        self.finished = None;
        self.copying = false;
        self.penguin = Penguin::default();
        self.penguin.set(Mood::Walk);
    }

    fn running(&self) -> bool {
        self.screen == Screen::Scan && self.finished.is_none()
    }

    fn receive(&mut self) {
        let Some(engine) = &self.engine else { return };
        for message in engine.try_iter() {
            match message {
                Message::Engine(Event::Progress { label, done, total }) => {
                    if label != self.status {
                        self.phase = Instant::now();
                    }
                    self.status = label;
                    (self.done, self.total) = (done, total);
                    if self.penguin.mood == Mood::Idle {
                        self.penguin.set(Mood::Walk);
                    }
                }
                Message::Engine(Event::Warning(text)) => {
                    self.penguin.set(Mood::Damaged);
                    self.warnings.push(text);
                }
                Message::Engine(Event::File(item)) => {
                    self.penguin.set(Mood::Found);
                    // Al guardar, los archivos ya están en la lista.
                    if !self.restoring {
                        self.results.push(item);
                    }
                }
                Message::Copied(result) => {
                    self.status = match &result {
                        Ok(c) => trf!(
                            "Imagen creada. Ilegible: {} bytes.\nSHA-256: {}\nAuditoría: {}",
                            "Image created. Unreadable: {} bytes.\nSHA-256: {}\nAudit: {}",
                            c.lost,
                            c.sha256,
                            c.audit
                        ),
                        Err(e) => e.clone(),
                    };
                    self.penguin.set(match result {
                        Ok(_) => Mood::Done,
                        Err(_) => Mood::Damaged,
                    });
                    self.done = self.total;
                    self.finished = Some(Ok(0));
                }
                Message::Finished(result) => {
                    self.status = match &result {
                        Ok(0) if self.restoring => tr!(
                            "Recuperado. El detalle está en blueless-reporte.csv",
                            "Recovered. Details are in blueless-reporte.csv"
                        )
                        .into(),
                        Ok(n) if self.restoring => {
                            trf!(
                                "Recuperado, con {n} elementos con problemas",
                                "Recovered, with {n} items with problems"
                            )
                        }
                        Ok(_) if !self.carve => tr!(
                            "Listo. ¿Falta algo? Repite con la búsqueda profunda",
                            "Done. Something missing? Repeat with the deep search"
                        )
                        .into(),
                        Ok(_) => tr!(
                            "Búsqueda terminada. Marca lo que quieras recuperar",
                            "Search finished. Tick what you want to recover"
                        )
                        .into(),
                        Err(e) => e.clone(),
                    };
                    self.took = Some(self.started.elapsed());
                    self.penguin.set(match result {
                        Ok(_) => Mood::Done,
                        Err(_) => Mood::Damaged,
                    });
                    self.done = self.total;
                    self.finished = Some(result);
                }
            }
        }
    }

    /// El pingüino sobre su tira de sectores.
    fn mascot(&self, ui: &mut egui::Ui) {
        if let Some(picture) = &self.picture {
            let width = ui.available_width().min(WIDTH as f32);
            let size = [width, width * HEIGHT as f32 / WIDTH as f32];
            ui.add(egui::Image::new((picture.id(), size.into())));
        }
    }

    /// Pregunta algo lento sin congelar la ventana.
    fn ask(&mut self, ctx: &egui::Context, work: impl FnOnce() -> Vec<String> + Send + 'static) {
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(work());
            ctx.request_repaint();
        });
        self.answer.clear();
        self.asking = Some(receive);
    }

    fn answer_lines(&mut self, ui: &mut egui::Ui) {
        if let Some(receive) = &self.asking {
            match receive.try_recv() {
                Ok(lines) => (self.answer, self.asking) = (lines, None),
                Err(_) => {
                    ui.spinner();
                }
            }
        }
        for line in &self.answer {
            ui.label(line);
        }
    }

    fn source_screen(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (task, name, _) in tasks() {
                let tile = egui::Button::selectable(self.task == task, name)
                    .frame_when_inactive(true)
                    .min_size([144.0, 40.0].into());
                if ui.add(tile).clicked() {
                    self.task = task;
                }
            }
        });
        let (title, help) = match self.task {
            Task::Recover => (
                tr!("¿Dónde estaban los archivos?", "Where were the files?"),
                tr!(
                    "Blueless solo lee el origen. Para leer una unidad, ábrelo como administrador",
                    "Blueless only reads the source. To read a drive, run it as administrator"
                ),
            ),
            Task::Clone => (
                tr!("¿Qué quieres copiar?", "What do you want to copy?"),
                tr!(
                    "Copia a un archivo de imagen. El origen solo se lee",
                    "Copies to an image file. The source is only read"
                ),
            ),
            Task::Wipe => (
                tr!("¿Qué quieres borrar?", "What do you want to erase?"),
                tr!(
                    "Destruye datos. Necesita abrirse como administrador",
                    "Destroys data. It must run as administrator"
                ),
            ),
        };
        ui.heading(title);
        ui.label(RichText::new(help).color(SOFT));
        self.mascot(ui);
        for warning in &self.warnings {
            ui.colored_label(AMBER, format!("⚠ {warning}"));
        }
        if self.task != Task::Wipe {
            self.answer_lines(ui);
        }
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 96.0)
            .show(ui, |ui| {
                for (path, label) in &self.sources {
                    if theme::drive(ui, label) {
                        chosen = Some((PathBuf::from(path), label.clone()));
                    }
                }
                if self.sources.is_empty() {
                    ui.label(tr!(
                        "No se pudieron listar los discos. Puedes abrir una imagen",
                        "The disks could not be listed. You can open an image"
                    ));
                }
            });
        ui.horizontal_wrapped(|ui| {
            if self.task != Task::Wipe
                && ui
                    .button(tr!("Abrir imagen de disco…", "Open disk image…"))
                    .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        tr!("Imagen", "Image"),
                        &[
                            "img", "dd", "raw", "bin", "vhd", "vhdx", "vmdk", "qcow2", "vdi", "e01",
                        ],
                    )
                    .add_filter(tr!("Cualquier archivo", "Any file"), &["*"])
                    .pick_file()
            {
                let label = path.display().to_string();
                chosen = Some((path, label));
            }
            if self.task == Task::Recover
                && ui
                    .button(tr!(
                        "Varios discos (RAID o LVM)…",
                        "Several disks (RAID or LVM)…"
                    ))
                    .clicked()
                && let Some(images) = rfd::FileDialog::new().pick_files()
            {
                let names: Vec<String> = images.iter().map(|p| p.display().to_string()).collect();
                let source = format!("conjunto:{}", names.join(","));
                chosen = Some((PathBuf::from(&source), source));
            }
            if self.task == Task::Recover
                && ui
                    .button(tr!("Abrir sesión guardada…", "Open saved session…"))
                    .clicked()
            {
                self.open_session(ui.ctx());
            }
            if self.task == Task::Clone
                && ui
                    .button(tr!("Comprobar una imagen…", "Check an image…"))
                    .clicked()
                && let Some(image) = rfd::FileDialog::new().pick_file()
            {
                self.ask(ui.ctx(), move || {
                    vec![match session::verify_image(&image) {
                        Ok(hash) => {
                            trf!("✔ Coincide. SHA-256: {hash}", "✔ Match. SHA-256: {hash}")
                        }
                        Err(e) => format!("✖ {e}"),
                    }]
                });
            }
            if self.task == Task::Recover
                && ui
                    .button(tr!("Reparar un vídeo cortado…", "Repair a cut video…"))
                    .clicked()
            {
                self.repair_video(ui.ctx());
            }
            if ui.button(tr!("Actualizar lista", "Refresh list")).clicked() {
                self.sources = session::sources();
            }
            if ui
                .button(tr!("Reabrir como administrador", "Reopen as administrator"))
                .clicked()
            {
                elevate(ui.ctx());
            }
        });
        if chosen.is_some() {
            self.source = chosen;
            // El de la búsqueda anterior ya no se está mirando.
            self.hold = Default::default();
            self.dest = None;
            self.wipe = wipe::Wipe::default();
            self.onto = None;
            self.repair = None;
            self.close_drive();
            self.screen = Screen::Goal;
            self.answer.clear();
            self.asking = None;
            if let (Task::Recover, Some((path, _))) = (self.task, self.source.clone()) {
                self.ask(ui.ctx(), move || {
                    session::diagnosis(&path).unwrap_or_else(|e| vec![explain(e)])
                });
            }
        }
    }

    fn goal_screen(&mut self, ui: &mut egui::Ui) {
        let Some((path, label)) = self.source.clone() else {
            self.screen = Screen::Source;
            return;
        };
        match self.task {
            Task::Recover => {}
            Task::Clone => return self.clone_screen(ui, &path.to_string_lossy(), &label),
            Task::Wipe => {
                self.wipe.ui(ui, &path.to_string_lossy(), &label);
                ui.add_space(8.0);
                let back =
                    ui.add_enabled(!self.wipe.busy(), egui::Button::new(tr!("Volver", "Back")));
                if back.clicked() {
                    // Lo borrado cambia la lista.
                    self.sources = session::sources();
                    self.wipe = wipe::Wipe::default();
                    self.screen = Screen::Source;
                }
                return;
            }
        }
        ui.heading(tr!(
            "¿Qué quieres recuperar?",
            "What do you want to recover?"
        ));
        ui.label(RichText::new(label).color(SOFT));
        self.answer_lines(ui);
        // Si el diagnóstico vio cifrado LUKS, se puede abrir aquí mismo.
        let locked = self.answer.iter().any(|l| l.contains("LUKS"));
        if locked {
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut self.passphrase)
                    .password(true)
                    .hint_text(tr!("Contraseña del cifrado", "Encryption passphrase"));
                ui.add(field);
                let open = egui::Button::new(tr!("Abrir cifrado", "Unlock"));
                if ui.add_enabled(!self.passphrase.is_empty(), open).clicked() {
                    luks::set_passphrase(&std::mem::take(&mut self.passphrase));
                    // Al reintentar, el origen ya lleva el prefijo.
                    let shown = path.display().to_string();
                    let inner = format!("luks:{}", shown.trim_start_matches("luks:"));
                    let opened = PathBuf::from(&inner);
                    self.source = Some((opened.clone(), inner));
                    self.ask(ui.ctx(), move || {
                        session::diagnosis(&opened).unwrap_or_else(|e| vec![explain(e)])
                    });
                }
            });
        }
        ui.add_space(8.0);
        theme::panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                for (i, (name, _)) in kinds().iter().enumerate() {
                    let tile = egui::Button::selectable(self.kind == i, *name)
                        .frame_when_inactive(true)
                        .min_size([112.0, 48.0].into());
                    if ui.add(tile).clicked() {
                        self.kind = i;
                    }
                }
            });
            ui.checkbox(
                &mut self.carve,
                tr!("Búsqueda profunda: también formateos y archivos sin nombre (puede tardar horas)", "Deep search: also formatted disks and nameless files (may take hours)"),
            );
        });
        ui.label(
            RichText::new(tr!(
                "Antes de empezar, ¿miraste la papelera, la nube y las versiones anteriores?",
                "Before you start, did you check the recycle bin, the cloud and previous versions?"
            ))
            .color(SOFT),
        );
        ui.add_space(8.0);
        let busy = self.wipe.busy();
        ui.horizontal_wrapped(|ui| {
            let search = theme::primary(tr!("Buscar", "Search"));
            if ui.add_enabled(!busy, search).clicked() {
                self.start(ui.ctx());
            }
            let gone = egui::Button::new(tr!("Lo que existió…", "What existed…"));
            let why = tr!(
                "NTFS: qué se borró y cuándo. ReFS: qué nombres hubo",
                "NTFS: what was deleted and when. ReFS: which names it had"
            );
            if ui
                .add_enabled(self.asking.is_none() && !busy, gone)
                .on_hover_text(why)
                .clicked()
            {
                self.list_gone(ui.ctx(), path.clone());
            }
            // Solo las unidades de Windows tienen instantáneas.
            let drive = path.to_string_lossy();
            let drive = drive.strip_prefix(r"\\.\").filter(|d| d.ends_with(':'));
            if let Some(drive) = drive {
                let button = egui::Button::new(tr!("Versiones anteriores…", "Previous versions…"));
                if ui.add_enabled(self.asking.is_none(), button).clicked()
                    && let Some(dest) = rfd::FileDialog::new().pick_folder()
                {
                    let drive = drive.to_string();
                    self.ask(ui.ctx(), move || {
                        match shadow::recover(&drive, &dest, &mut |_| {}) {
                            Ok((copied, failed)) => vec![trf!(
                                "Recuperados {copied} archivos de las instantáneas; {failed} no se pudieron leer.",
                                "Recovered {copied} files from snapshots; {failed} could not be read."
                            )],
                            Err(e) => vec![e.to_string()],
                        }
                    });
                }
            }
            let back = egui::Button::new(tr!("Volver", "Back"));
            if ui.add_enabled(!busy, back).clicked() {
                self.screen = Screen::Source;
            }
        });
        ui.add_space(8.0);
        ui.collapsing(
            tr!(
                "El volumen no abre: reponer su arranque",
                "The volume will not open: restore its boot sector"
            ),
            |ui| self.boot_repair(ui, &path.to_string_lossy()),
        );
        ui.label(
            RichText::new(tr!(
                "¿El disco falla? Cópialo primero con «Clonar» y busca en la copia",
                "Is the disk failing? Copy it first with «Clone» and search the copy"
            ))
            .color(SOFT),
        );
    }

    /// Lo hace `blueless-disk`, que confirma y guarda un diario para deshacerlo.
    fn boot_repair(&mut self, ui: &mut egui::Ui, path: &str) {
        ui.label(tr!(
            "Escribe en el volumen. Antes, si puedes, clónalo. El diario va en otro disco.",
            "This writes to the volume. Clone it first if you can. The journal goes on another disk."
        ));
        ui.add_enabled_ui(!self.wipe.busy(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let journal = || rfd::FileDialog::new().set_file_name("arranque.diario");
                if ui
                    .button(tr!(
                        "Reponer: crear el diario…",
                        "Restore: create the journal…"
                    ))
                    .clicked()
                    && let Some(file) = journal().save_file()
                {
                    self.repair = Some(("arranque", file));
                    self.wipe = wipe::Wipe::default();
                }
                if ui
                    .button(tr!("Deshacer: abrir un diario…", "Undo: open a journal…"))
                    .clicked()
                    && let Some(file) = journal().pick_file()
                {
                    self.repair = Some(("deshacer", file));
                    self.wipe = wipe::Wipe::default();
                }
            });
        });
        let Some((order, file)) = &self.repair else {
            return;
        };
        ui.label(file.display().to_string());
        let order = vec![
            order.to_string(),
            path.to_string(),
            file.display().to_string(),
        ];
        self.wipe.run(
            ui,
            Some(order),
            tr!("Revisar…", "Review…"),
            tr!("Escribir en el volumen", "Write to the volume"),
        );
    }

    fn clone_screen(&mut self, ui: &mut egui::Ui, path: &str, label: &str) {
        ui.heading(tr!("¿Cómo quieres la copia?", "What kind of copy?"));
        ui.label(RichText::new(label).color(SOFT));
        ui.add_space(8.0);
        let busy = self.wipe.busy();
        theme::panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(!busy, |ui| {
                for (mode, text) in [
                    (
                        CopyMode::Full,
                        tr!(
                            "Forense: todos los sectores, también lo borrado",
                            "Forensic: every sector, deleted data too"
                        ),
                    ),
                    (
                        CopyMode::Compact,
                        tr!(
                            "Compacta: igual de completa, sin ocupar sitio con las zonas a ceros",
                            "Compact: just as complete, zero areas take no space"
                        ),
                    ),
                    (
                        CopyMode::UsedOnly,
                        tr!(
                            "Solo datos en uso: NO copia lo borrado ni lo formateado",
                            "Data in use only: does NOT copy deleted or formatted data"
                        ),
                    ),
                ] {
                    ui.radio_value(&mut self.mode, mode, text);
                }
            });
            ui.label(
                RichText::new(tr!(
                    "Junto a la imagen quedan el mapa, el SHA-256 y el registro de auditoría",
                    "The map, the SHA-256 and the audit log are kept next to the image"
                ))
                .color(SOFT),
            );
            ui.collapsing(
                tr!(
                    "Datos del caso (opcional, quedan en la auditoría)",
                    "Case details (optional, kept in the audit log)"
                ),
                |ui| {
                    let hints = [
                        tr!("Número de caso", "Case number"),
                        tr!("Operador", "Operator"),
                        tr!("Notas: serie, custodia…", "Notes: serial, custody…"),
                    ];
                    for (value, hint) in self.case.iter_mut().zip(hints) {
                        ui.add(egui::TextEdit::singleline(value).hint_text(hint));
                    }
                },
            );
        });
        ui.add_space(8.0);
        for warning in &self.warnings {
            ui.colored_label(AMBER, format!("⚠ {warning}"));
        }
        ui.horizontal(|ui| {
            let button = theme::primary(tr!("Copiar a una imagen…", "Copy to an image…"));
            if ui.add_enabled(!busy, button).clicked()
                && let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("disco.img")
                    .add_filter(tr!("Imagen", "Image"), &["img", "dd"])
                    .add_filter(tr!("Comprimida (E01)", "Compressed (E01)"), &["E01"])
                    .save_file()
            {
                self.copy(ui.ctx(), dest, self.mode);
            }
            if ui
                .add_enabled(!busy, egui::Button::new(tr!("Volver", "Back")))
                .clicked()
            {
                self.sources = session::sources();
                self.wipe = wipe::Wipe::default();
                self.screen = Screen::Source;
            }
        });
        ui.add_space(16.0);
        ui.label(
            RichText::new(tr!(
                "O de disco a disco (el destino se sobrescribe entero)",
                "Or disk to disk (the target is overwritten completely)"
            ))
            .font(theme::semi(16.0)),
        );
        ui.add_enabled_ui(!busy, |ui| {
            let chosen = self.onto.as_ref().map_or(
                tr!("Elige el disco de destino", "Choose the target disk"),
                |d| &d.1,
            );
            egui::ComboBox::from_id_salt("destino")
                .width(400.0)
                .selected_text(chosen)
                .show_ui(ui, |ui| {
                    for disk in &self.sources {
                        if disk.1.starts_with("Disco ") && disk.0 != path {
                            ui.selectable_value(&mut self.onto, Some(disk.clone()), &disk.1);
                        }
                    }
                });
        });
        let onto = self.onto.as_ref().filter(|d| d.0 != path);
        let order = onto.map(|d| wipe::clone_order(path, &d.0));
        self.wipe.run(
            ui,
            order,
            tr!("Revisar y clonar…", "Review and clone…"),
            tr!("Sobrescribir el destino", "Overwrite the target"),
        );
    }

    fn progress(&self) -> f32 {
        (self.done as f64 / self.total.max(1) as f64) as f32
    }

    /// Solo la copia a imagen; los resultados de una búsqueda van en `found_screen`.
    fn copy_screen(&mut self, ui: &mut egui::Ui) {
        theme::panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.mascot(ui);
            ui.add(
                egui::ProgressBar::new(self.progress())
                    .desired_height(8.0)
                    .fill(BLUE),
            );
            ui.label(trf!(
                "{}  ·  {} de {}  ·  {}",
                "{}  ·  {} of {}  ·  {}",
                self.status,
                bytes(self.done),
                bytes(self.total),
                clock(self.took.unwrap_or_else(|| self.started.elapsed()))
            ));
            ui.checkbox(&mut self.still, tr!("Reducir movimiento", "Reduce motion"));
        });
        if self.finished.is_none() {
            if ui
                .button(tr!(
                    "⏹ Detener (se puede continuar después)",
                    "⏹ Stop (you can resume later)"
                ))
                .clicked()
            {
                blueless_core::stop();
            }
        } else if ui
            .add(theme::primary(tr!("Empezar otra vez", "Start again")))
            .clicked()
        {
            self.restart();
        }
    }

    fn restart(&mut self) {
        self.close_drive();
        self.warnings.clear();
        self.screen = Screen::Source;
        self.engine = None;
        self.results = Results::default();
        self.penguin = Penguin::default();
    }

    /// Barra inferior: avance, totales y qué hacer con lo marcado.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        let (count, size) = self.results.selection();
        ui.add(
            egui::ProgressBar::new(self.progress())
                .desired_height(8.0)
                .fill(BLUE),
        );
        ui.horizontal(|ui| {
            if let Some(picture) = &self.picture {
                let width = 360.0;
                let size = [width, width * HEIGHT as f32 / WIDTH as f32];
                ui.add(egui::Image::new((picture.id(), size.into())));
            }
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.1} %  ·  {}",
                        self.progress() * 100.0,
                        self.status
                    ))
                    .font(theme::semi(16.0)),
                );
                // Los pasos de búsqueda se miden en bytes; guardar, en archivos.
                if running && self.total > 1 << 20 {
                    let spent = self.phase.elapsed().as_secs_f64().max(0.1);
                    let speed = self.done as f64 / spent;
                    let left = if self.done > 0 {
                        clock(Duration::from_secs_f64(
                            (self.total - self.done) as f64 / speed,
                        ))
                    } else {
                        tr!("calculando", "calculating").into()
                    };
                    ui.label(trf!(
                        "{} de {}  ·  {}/s  ·  quedan {left} en este paso",
                        "{} of {}  ·  {}/s  ·  {left} left in this step",
                        bytes(self.done),
                        bytes(self.total),
                        bytes(speed as u64),
                    ));
                }
                ui.label(
                    RichText::new(trf!(
                        "Encontrados {} archivos ({})  ·  tiempo {}",
                        "Found {} files ({})  ·  time {}",
                        self.results.len(),
                        bytes(self.results.total_bytes),
                        clock(self.took.unwrap_or_else(|| self.started.elapsed()))
                    ))
                    .color(SOFT),
                );
                for warning in self.warnings.iter().rev().take(2) {
                    ui.colored_label(AMBER, format!("⚠ {warning}"));
                }
                // En su propia fila: a la derecha del texto lo tapaban.
                ui.horizontal_wrapped(|ui| {
                    let encrypted = self
                        .source
                        .as_ref()
                        .is_some_and(|(path, _)| path.to_string_lossy().starts_with("luks:"));
                    if encrypted {
                        // Solo hace falta si la sesión se abrió sin haber descifrado antes.
                        let field = egui::TextEdit::singleline(&mut self.passphrase)
                            .password(true)
                            .desired_width(160.0)
                            .hint_text(tr!("Contraseña del cifrado", "Encryption passphrase"));
                        ui.add(field);
                    }
                    let text = trf!(
                        "Recuperar {count} ({})",
                        "Recover {count} ({})",
                        bytes(size)
                    );
                    if ui
                        .add_enabled(!running && count > 0, theme::primary(&text))
                        .on_disabled_hover_text(tr!(
                            "Marca archivos y espera o detén la búsqueda",
                            "Tick files and wait for or stop the search"
                        ))
                        .clicked()
                    {
                        self.restore(ui.ctx());
                    }
                    if running {
                        let label = if self.paused {
                            tr!("▶ Seguir", "▶ Resume")
                        } else {
                            tr!("⏸ Pausar", "⏸ Pause")
                        };
                        if ui.button(label).clicked() {
                            self.paused = !self.paused;
                            blueless_core::pause(self.paused);
                            self.penguin
                                .set(if self.paused { Mood::Sleep } else { Mood::Walk });
                        }
                        if ui.button(tr!("⏹ Detener", "⏹ Stop")).clicked() {
                            blueless_core::stop();
                            self.paused = false;
                            self.penguin.set(Mood::Walk);
                        }
                    } else {
                        if let Some(dest) = &self.dest
                            && ui
                                .button(tr!("Abrir la carpeta", "Open the folder"))
                                .clicked()
                        {
                            let _ = std::process::Command::new(OPENER).arg(dest).spawn();
                        }
                        if ui.button(tr!("Empezar otra vez", "Start again")).clicked() {
                            self.restart();
                        }
                    }
                    if let Some((url, ..)) = &self.drive {
                        let copy = tr!("Copiar dirección de la unidad", "Copy the drive address");
                        if ui.button(copy).on_hover_text(url).clicked() {
                            ui.ctx().copy_text(url.clone());
                        }
                        if ui
                            .button(tr!("Cerrar la unidad", "Close the drive"))
                            .clicked()
                        {
                            self.close_drive();
                        }
                    } else if ui
                        .add_enabled(
                            !running && self.results.len() > 0,
                            egui::Button::new(tr!("Ver como unidad", "Browse as a drive")),
                        )
                        .on_hover_text(tr!(
                            "Solo lectura y solo en este equipo. Conéctala con «Conectar a unidad de red» o «net use»",
                            "Read-only and this computer only. Connect it with «Map network drive» or «net use»"
                        ))
                        .clicked()
                    {
                        self.open_drive();
                    }
                    if ui
                        .add_enabled(
                            self.results.len() > 0,
                            egui::Button::new(tr!("Guardar sesión…", "Save session…")),
                        )
                        .on_hover_text(tr!(
                            "Para recuperar otro día sin volver a escanear",
                            "To recover another day without scanning again"
                        ))
                        .clicked()
                    {
                        self.save_session();
                    }
                    ui.checkbox(&mut self.still, tr!("Reducir movimiento", "Reduce motion"));
                });
            });
        });
    }

    fn found_screen(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("estado").show(ui, |ui| self.status_bar(ui));
        if self.screen == Screen::Scan {
            self.results.ui(ui);
        }
    }

    /// Logo y en qué paso se está.
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), [40.0, 40.0].into())));
            }
            ui.label(RichText::new("Blueless").font(theme::semi(24.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let now = match self.screen {
                    Screen::Source => 0,
                    Screen::Goal => 1,
                    Screen::Scan => 2,
                };
                // De derecha a izquierda: se añaden al revés.
                let steps = tasks()
                    .into_iter()
                    .find(|t| t.0 == self.task)
                    .map(|t| t.2)
                    .unwrap_or_default();
                for (i, name) in steps.iter().enumerate().rev() {
                    let text = RichText::new(format!("{}  {name}", i + 1));
                    ui.label(if i == now {
                        text.font(theme::semi(14.0)).color(BLUE)
                    } else {
                        text.size(14.0).color(SOFT)
                    });
                    ui.add_space(8.0);
                }
                ui.add_space(16.0);
                self.sponsor.button(ui);
                // Solo en el primer paso: lo ya encontrado no cambia de idioma.
                let other = tr!("English", "Español");
                if self.screen == Screen::Source && ui.button(other).clicked() {
                    lang::set_english(!lang::english());
                    self.sources = session::sources();
                }
            });
        });
        self.sponsor.window(ui.ctx());
        ui.separator();
        ui.add_space(8.0);
    }
}

fn explain(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied if cfg!(windows) => tr!(
            "Sin permiso: cierra Blueless y ábrelo con «Ejecutar como administrador»",
            "No permission: close Blueless and open it with «Run as administrator»"
        )
        .into(),
        std::io::ErrorKind::PermissionDenied => tr!(
            "Sin permiso: pulsa «Reabrir como administrador»",
            "No permission: press «Reopen as administrator»"
        )
        .into(),
        _ => e.to_string(),
    }
}

/// Con qué se abre una carpeta o un archivo.
const OPENER: &str = if cfg!(windows) {
    "explorer"
} else {
    "xdg-open"
};

/// Windows pregunta y abre otra copia con permisos; esta se cierra si acepta.
/// En Linux pregunta `pkexec`, y esta se minimiza: si se cancela, sigue ahí.
fn elevate(ctx: &egui::Context) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if !cfg!(windows) {
        // Dentro de un AppImage, root no puede entrar en el montaje: se abre el archivo.
        let exe = std::env::var_os("APPIMAGE").map_or(exe, Into::into);
        // `pkexec` borra el entorno: sin estas variables no se puede abrir la ventana.
        let keep = [
            "DISPLAY",
            "XAUTHORITY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "XDG_CURRENT_DESKTOP",
            "HOME",
            "BLUELESS_LANG",
        ];
        let vars = keep
            .iter()
            .filter_map(|k| std::env::var(k).ok().map(|v| format!("{k}={v}")));
        let started = std::process::Command::new("pkexec")
            .arg("env")
            .args(vars)
            .arg(exe)
            .spawn();
        if started.is_ok() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        return;
    }
    // La ruta va por variable de entorno: nada que escapar en el guion.
    let started = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Start-Process $env:BLUELESS_EXE -Verb RunAs",
        ])
        .env("BLUELESS_EXE", exe)
        .status()
        .is_ok_and(|s| s.success());
    if started {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.receive();
        // Cerrar a medias dejaría el borrado sin informe.
        if self.wipe.busy() && ui.input(|i| i.viewport().close_requested()) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        // Teclado: Escape vuelve al paso anterior.
        if self.screen == Screen::Goal
            && !self.wipe.busy()
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.screen = Screen::Source;
        }
        if self.screen != Screen::Goal {
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            self.penguin.advance(dt, self.running());
            // Minimizada no se dibuja nada: la animación no le quita tiempo al escaneo.
            let progress = if self.screen == Screen::Scan {
                self.progress()
            } else {
                0.0
            };
            if let Some(pixels) = self.penguin.pixels(self.still, progress) {
                let size = [WIDTH as usize, HEIGHT as usize];
                let image = egui::ColorImage::from_rgba_premultiplied(size, &pixels);
                match &mut self.picture {
                    Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        self.picture = Some(ui.ctx().load_texture(
                            "pinguino",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
            }
            if !self.still
                && (self.screen == Screen::Source
                    || self.running()
                    || self.penguin.mood != Mood::Idle)
            {
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(24))
            .show(ui, |ui| {
                // Los resultados usan todo el ancho; el asistente, una columna.
                if self.screen == Screen::Scan && !self.copying {
                    self.header(ui);
                    self.found_screen(ui);
                    return;
                }
                let mut column = ui.available_rect_before_wrap();
                let side = ((column.width() - 760.0) / 2.0).max(0.0);
                column = column.shrink2(egui::vec2(side, 0.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                    self.header(ui);
                    match self.screen {
                        Screen::Source => self.source_screen(ui),
                        Screen::Goal => {
                            egui::ScrollArea::vertical().show(ui, |ui| self.goal_screen(ui));
                        }
                        Screen::Scan => self.copy_screen(ui),
                    }
                });
            });
    }
}

fn main() -> eframe::Result {
    lang::detect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([900.0, 600.0])
            .with_icon(icon()),
        ..Default::default()
    };
    let done = eframe::run_native(
        "Blueless",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    );
    // Las copias para mirar no se quedan en el equipo.
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(results::LOOK));
    done
}
