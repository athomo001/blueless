//! La ventana: origen, objetivo, búsqueda y resultados.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod penguin;
mod results;
mod sponsor;
mod theme;
mod wipe;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use blueless_core::session::{self, CopyMode, Event, Options};
use eframe::egui::{self, Color32, RichText};
use penguin::{HEIGHT, Mood, Penguin, WIDTH};
use results::{Results, bytes};
use theme::{AMBER, BLUE, GREEN, RED, SOFT, TEAL};

/// Qué se busca, como el asistente de Recuva.
const KINDS: [(&str, &[&str]); 5] = [
    ("Todo", &[]),
    (
        "Fotos",
        &[
            "jpg", "jpeg", "png", "gif", "heic", "raw", "cr2", "cr3", "nef", "bmp", "tif",
        ],
    ),
    (
        "Documentos",
        &[
            "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "odt", "ods", "odp", "txt",
        ],
    ),
    (
        "Música",
        &["mp3", "wav", "flac", "m4a", "ogg", "opus", "wma"],
    ),
    (
        "Vídeos",
        &["mp4", "mov", "avi", "mkv", "webm", "3gp", "wmv", "mpg"],
    ),
];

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

const TASKS: [(Task, &str, &[&str]); 3] = [
    (
        Task::Recover,
        "Recuperar",
        &["Origen", "Objetivo", "Resultados"],
    ),
    (Task::Clone, "Clonar", &["Origen", "Destino", "Copia"]),
    (Task::Wipe, "Borrar", &["Disco", "Borrado"]),
];

struct App {
    screen: Screen,
    task: Task,
    wipe: wipe::Wipe,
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
    /// Disco de destino al clonar de disco a disco: (ruta, descripción).
    onto: Option<(String, String)>,
    sponsor: sponsor::Panel,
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
            onto: None,
            sponsor: sponsor::Panel::default(),
        }
    }

    /// Solo busca: lo que se guarda se elige después, sin escanear otra vez.
    fn start(&mut self, ctx: &egui::Context) {
        let Some((source, _)) = self.source.clone() else {
            return;
        };
        let only = KINDS[self.kind].1;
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
            self.warnings
                .push("Ahí no: está en lo que quieres recuperar. Usa otro disco".into());
            return;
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
            .add_filter("Sesión de Blueless", &["blueless"])
            .set_file_name("busqueda.blueless")
            .save_file()
        else {
            return;
        };
        match session::save_session(&file, &source, self.results.items()) {
            Ok(()) => self.status = "Sesión guardada".into(),
            Err(e) => self.warnings.push(explain(e)),
        }
    }

    fn open_session(&mut self, ctx: &egui::Context) {
        let Some(file) = rfd::FileDialog::new()
            .add_filter("Sesión de Blueless", &["blueless"])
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
        self.status = "Sesión abierta. Marca lo que quieras recuperar".into();
        self.screen = Screen::Scan;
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
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = session::make_image(&source, &dest, mode, &mut |phase, done, total| {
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
        self.status = "Empezando…".into();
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
                        Ok(c) => format!(
                            "Imagen creada. Ilegible: {} bytes.\nSHA-256: {}\nAuditoría: {}",
                            c.lost, c.sha256, c.audit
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
                        Ok(0) if self.restoring => {
                            "Recuperado. El detalle está en blueless-reporte.csv".into()
                        }
                        Ok(n) if self.restoring => {
                            format!("Recuperado, con {n} elementos con problemas")
                        }
                        Ok(_) if !self.carve => {
                            "Listo. ¿Falta algo? Repite con la búsqueda profunda".into()
                        }
                        Ok(_) => "Búsqueda terminada. Marca lo que quieras recuperar".into(),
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

    fn source_screen(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (task, name, _) in TASKS {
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
                "¿Dónde estaban los archivos?",
                "Blueless solo lee el origen. Para leer una unidad, ábrelo como administrador",
            ),
            Task::Clone => (
                "¿Qué quieres copiar?",
                "Copia a un archivo de imagen. El origen solo se lee",
            ),
            Task::Wipe => (
                "¿Qué quieres borrar?",
                "Destruye datos. Necesita abrirse como administrador",
            ),
        };
        ui.heading(title);
        ui.label(RichText::new(help).color(SOFT));
        self.mascot(ui);
        for warning in &self.warnings {
            ui.colored_label(AMBER, format!("⚠ {warning}"));
        }
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 48.0)
            .show(ui, |ui| {
                for (path, label) in &self.sources {
                    if theme::drive(ui, label) {
                        chosen = Some((PathBuf::from(path), label.clone()));
                    }
                }
                if self.sources.is_empty() {
                    ui.label("No se pudieron listar los discos. Puedes abrir una imagen");
                }
            });
        ui.horizontal(|ui| {
            if self.task != Task::Wipe
                && ui.button("Abrir imagen de disco…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Imagen", &["img", "dd", "raw", "bin"])
                    .add_filter("Cualquier archivo", &["*"])
                    .pick_file()
            {
                let label = path.display().to_string();
                chosen = Some((path, label));
            }
            if self.task == Task::Recover && ui.button("Abrir sesión guardada…").clicked() {
                self.open_session(ui.ctx());
            }
            if ui.button("Actualizar lista").clicked() {
                self.sources = session::sources();
            }
            if ui.button("Reabrir como administrador").clicked() {
                elevate(ui.ctx());
            }
        });
        if chosen.is_some() {
            self.source = chosen;
            self.dest = None;
            self.wipe = wipe::Wipe::default();
            self.onto = None;
            self.screen = Screen::Goal;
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
                let back = ui.add_enabled(!self.wipe.busy(), egui::Button::new("Volver"));
                if back.clicked() {
                    // Lo borrado cambia la lista.
                    self.sources = session::sources();
                    self.wipe = wipe::Wipe::default();
                    self.screen = Screen::Source;
                }
                return;
            }
        }
        ui.heading("¿Qué quieres recuperar?");
        ui.label(RichText::new(label).color(SOFT));
        ui.add_space(8.0);
        theme::panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                for (i, (name, _)) in KINDS.iter().enumerate() {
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
                "Búsqueda profunda: también formateos y archivos sin nombre (puede tardar horas)",
            );
        });
        ui.label(
            RichText::new(
                "Antes de empezar, ¿miraste la papelera, la nube y las versiones anteriores?",
            )
            .color(SOFT),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(theme::primary("Buscar")).clicked() {
                self.start(ui.ctx());
            }
            if ui.button("Volver").clicked() {
                self.screen = Screen::Source;
            }
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new("¿El disco falla? Cópialo primero con «Clonar» y busca en la copia")
                .color(SOFT),
        );
    }

    fn clone_screen(&mut self, ui: &mut egui::Ui, path: &str, label: &str) {
        ui.heading("¿Cómo quieres la copia?");
        ui.label(RichText::new(label).color(SOFT));
        ui.add_space(8.0);
        let busy = self.wipe.busy();
        theme::panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(!busy, |ui| {
                for (mode, text) in [
                    (
                        CopyMode::Full,
                        "Forense: todos los sectores, también lo borrado",
                    ),
                    (
                        CopyMode::Compact,
                        "Compacta: igual de completa, sin ocupar sitio con las zonas a ceros",
                    ),
                    (
                        CopyMode::UsedOnly,
                        "Solo datos en uso: NO copia lo borrado ni lo formateado",
                    ),
                ] {
                    ui.radio_value(&mut self.mode, mode, text);
                }
            });
            ui.label(
                RichText::new(
                    "Junto a la imagen quedan el mapa, el SHA-256 y el registro de auditoría",
                )
                .color(SOFT),
            );
        });
        ui.add_space(8.0);
        for warning in &self.warnings {
            ui.colored_label(AMBER, format!("⚠ {warning}"));
        }
        ui.horizontal(|ui| {
            let button = theme::primary("Copiar a una imagen…");
            if ui.add_enabled(!busy, button).clicked()
                && let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("disco.img")
                    .save_file()
            {
                self.copy(ui.ctx(), dest, self.mode);
            }
            if ui.add_enabled(!busy, egui::Button::new("Volver")).clicked() {
                self.sources = session::sources();
                self.wipe = wipe::Wipe::default();
                self.screen = Screen::Source;
            }
        });
        ui.add_space(16.0);
        ui.label(
            RichText::new("O de disco a disco (el destino se sobrescribe entero)")
                .font(theme::semi(16.0)),
        );
        ui.add_enabled_ui(!busy, |ui| {
            let chosen = self
                .onto
                .as_ref()
                .map_or("Elige el disco de destino", |d| &d.1);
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
        self.wipe
            .run(ui, order, "Revisar y clonar…", "Sobrescribir el destino");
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
            ui.label(format!(
                "{}  ·  {} de {}  ·  {}",
                self.status,
                bytes(self.done),
                bytes(self.total),
                clock(self.took.unwrap_or_else(|| self.started.elapsed()))
            ));
            ui.checkbox(&mut self.still, "Reducir movimiento");
        });
        if self.finished.is_none() {
            if ui
                .button("⏹ Detener (se puede continuar después)")
                .clicked()
            {
                blueless_core::stop();
            }
        } else if ui.add(theme::primary("Empezar otra vez")).clicked() {
            self.restart();
        }
    }

    fn restart(&mut self) {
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
                        "calculando".into()
                    };
                    ui.label(format!(
                        "{} de {}  ·  {}/s  ·  quedan {left} en este paso",
                        bytes(self.done),
                        bytes(self.total),
                        bytes(speed as u64),
                    ));
                }
                ui.label(
                    RichText::new(format!(
                        "Encontrados {} archivos ({})  ·  tiempo {}",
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
                ui.horizontal(|ui| {
                    let text = format!("Recuperar {count} ({})", bytes(size));
                    if ui
                        .add_enabled(!running && count > 0, theme::primary(&text))
                        .on_disabled_hover_text("Marca archivos y espera o detén la búsqueda")
                        .clicked()
                    {
                        self.restore(ui.ctx());
                    }
                    if running {
                        let label = if self.paused {
                            "▶ Seguir"
                        } else {
                            "⏸ Pausar"
                        };
                        if ui.button(label).clicked() {
                            self.paused = !self.paused;
                            blueless_core::pause(self.paused);
                            self.penguin
                                .set(if self.paused { Mood::Sleep } else { Mood::Walk });
                        }
                        if ui.button("⏹ Detener").clicked() {
                            blueless_core::stop();
                            self.paused = false;
                            self.penguin.set(Mood::Walk);
                        }
                    } else {
                        if let Some(dest) = &self.dest
                            && ui.button("Abrir la carpeta").clicked()
                        {
                            let _ = std::process::Command::new(OPENER).arg(dest).spawn();
                        }
                        if ui.button("Empezar otra vez").clicked() {
                            self.restart();
                        }
                    }
                    if ui
                        .add_enabled(self.results.len() > 0, egui::Button::new("Guardar sesión…"))
                        .on_hover_text("Para recuperar otro día sin volver a escanear")
                        .clicked()
                    {
                        self.save_session();
                    }
                    ui.checkbox(&mut self.still, "Reducir movimiento");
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
                let steps = TASKS
                    .iter()
                    .find(|t| t.0 == self.task)
                    .map_or(&[][..], |t| t.2);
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
            });
        });
        self.sponsor.window(ui.ctx());
        ui.separator();
        ui.add_space(8.0);
    }
}

fn explain(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied if cfg!(windows) => {
            "Sin permiso: cierra Blueless y ábrelo con «Ejecutar como administrador»".into()
        }
        std::io::ErrorKind::PermissionDenied => {
            "Sin permiso: pulsa «Reabrir como administrador»".into()
        }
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
