//! La pantalla de resultados: árbol de carpetas o tipos, miniaturas, vista previa
//! y selección de lo que se va a recuperar.

use blueless_core::{tr, trf};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use blueless_core::ImageFile;
use blueless_core::lang::state_label;
use blueless_core::session::{self, Item, Origin};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, StrokeKind, vec2};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use crate::theme::{self, BLUE, LINE, PALE, SOFT, SURFACE, TEXT};

const CARD: egui::Vec2 = vec2(148.0, 148.0);
const PICTURE: usize = 16 << 20;

#[derive(Default)]
struct Node {
    kids: BTreeMap<String, Node>,
    files: Vec<usize>,
    count: usize,
    marked: usize,
}

impl Node {
    fn insert(&mut self, folders: &[&str], index: usize) {
        self.count += 1;
        match folders.split_first() {
            Some((first, rest)) => self
                .kids
                .entry((*first).into())
                .or_default()
                .insert(rest, index),
            None => self.files.push(index),
        }
    }

    fn at(&self, path: &[String]) -> Option<&Node> {
        path.iter().try_fold(self, |n, name| n.kids.get(name))
    }

    fn all(&self, out: &mut Vec<usize>) {
        out.extend(&self.files);
        for kid in self.kids.values() {
            kid.all(out);
        }
    }

    fn recount(&mut self, checked: &[bool]) -> usize {
        let here = self.files.iter().filter(|&&i| checked[i]).count();
        self.marked = here
            + self
                .kids
                .values_mut()
                .map(|k| k.recount(checked))
                .sum::<usize>();
        self.marked
    }
}

fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, e)) if e.len() <= 5 && !e.contains('/') => e.to_ascii_lowercase(),
        _ => tr!("otros", "other").into(),
    }
}

fn category(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "heic" | "raw" | "cr2" | "cr3" | "nef" => {
            tr!("Imágenes", "Images")
        }
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "3gp" | "wmv" | "mpg" => tr!("Vídeos", "Videos"),
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "opus" | "wma" => tr!("Audio", "Audio"),
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pdf" | "odt" | "ods" | "odp"
        | "txt" | "csv" => tr!("Documentos", "Documents"),
        _ => tr!("Otros", "Other"),
    }
}

pub fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} KB", n as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

enum Seen {
    Picture(egui::ColorImage),
    Text(String),
    Nothing,
}

enum Shown {
    Picture(egui::TextureHandle),
    Text(String),
    Nothing,
}

/// Lee y decodifica fuera del hilo de la ventana.
struct Viewer {
    ask: Sender<(usize, bool, Item)>,
    answers: Receiver<(usize, bool, Seen)>,
    pending: HashSet<(usize, bool)>,
    cache: HashMap<(usize, bool), Shown>,
}

fn look_at(img: &mut ImageFile, item: &Item, large: bool) -> Seen {
    let ext = extension(&item.path);
    let picture = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "bmp");
    // En la cuadrícula: imágenes y la primera página de los PDF.
    if !(picture || large || ext == "pdf") || (picture && item.size > PICTURE as u64) {
        return Seen::Nothing;
    }
    let Ok(data) = session::preview(img, item, PICTURE) else {
        return Seen::Nothing;
    };
    if picture {
        let side = if large { 640 } else { 128 };
        match image::load_from_memory(&data) {
            Ok(full) => {
                let small = full.thumbnail(side, side).to_rgba8();
                let size = [small.width() as usize, small.height() as usize];
                Seen::Picture(egui::ColorImage::from_rgba_unmultiplied(size, &small))
            }
            Err(_) => Seen::Nothing,
        }
    } else if ext == "pdf" {
        // Un PDF hostil no debe llevarse por delante el hilo de las vistas.
        let side = if large { 900.0 } else { 128.0 };
        std::panic::catch_unwind(|| first_page(data, side))
            .ok()
            .flatten()
            .map_or(Seen::Nothing, Seen::Picture)
    } else {
        session::text_of(&item.path, &data).map_or(Seen::Nothing, Seen::Text)
    }
}

/// La primera página de un PDF, con el lado mayor de `side` puntos.
fn first_page(data: Vec<u8>, side: f32) -> Option<egui::ColorImage> {
    let pdf = Pdf::new(data).ok()?;
    let page = pdf.pages().first()?;
    let (width, height) = page.render_dimensions();
    let scale = side / width.max(height).max(1.0);
    let settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let drawn = hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &settings,
    );
    let size = [drawn.width().into(), drawn.height().into()];
    Some(egui::ColorImage::from_rgba_premultiplied(
        size,
        drawn.data_as_u8_slice(),
    ))
}

/// Carpeta de las copias para mirar; se borra al abrir otra y al salir.
pub const LOOK: &str = "blueless-vista";

/// Tipos que se pueden abrir con su programa: nunca ejecutables ni guiones.
fn openable(ext: &str) -> bool {
    category(ext) != tr!("Otros", "Other")
}

/// Copia un archivo a `folder` y lo abre.
fn open_copy(source: &Path, folder: &Path, item: &Item) -> std::io::Result<()> {
    // Un archivo recuperado puede ser malicioso: en Linux no se abre como root.
    if blueless_core::linux::caller().is_some() {
        return Err(std::io::Error::other(tr!(
            "con permisos de administrador no se abren archivos: recupéralo primero",
            "files are not opened with administrator rights: recover it first"
        )));
    }
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder)?;
    // Nombre fijo: el del disco es entrada hostil.
    let path = folder.join(format!("vista.{}", extension(&item.path)));
    let mut img = ImageFile::open(source)?;
    session::export(&mut img, item, &mut std::fs::File::create_new(&path)?)?;
    std::process::Command::new(crate::OPENER)
        .arg(&path)
        .spawn()?;
    Ok(())
}

impl Viewer {
    fn new(source: PathBuf, ctx: egui::Context) -> Self {
        let (ask, asked) = channel::<(usize, bool, Item)>();
        let (answer, answers) = channel();
        std::thread::spawn(move || {
            // Abrir un dispositivo cuesta: una sola vez para todas las vistas.
            let mut img = None;
            // Lo último pedido va primero: es lo que se está mirando ahora.
            let mut queue = Vec::new();
            loop {
                if queue.is_empty() {
                    match asked.recv() {
                        Ok(next) => queue.push(next),
                        Err(_) => break,
                    }
                }
                queue.extend(asked.try_iter());
                let Some((index, large, item)) = queue.pop() else {
                    continue;
                };
                if img.is_none() {
                    img = ImageFile::open(&source).ok();
                }
                let seen = match &mut img {
                    Some(img) => look_at(img, &item, large),
                    None => Seen::Nothing,
                };
                if answer.send((index, large, seen)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            ask,
            answers,
            pending: HashSet::new(),
            cache: HashMap::new(),
        }
    }

    fn get(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        large: bool,
        item: &Item,
    ) -> Option<&Shown> {
        while let Ok((i, big, seen)) = self.answers.try_recv() {
            self.pending.remove(&(i, big));
            // Tope de memoria: se vuelve a pedir lo que haga falta.
            if self.cache.len() > 2000 {
                self.cache.clear();
            }
            let shown = match seen {
                Seen::Picture(p) => Shown::Picture(ctx.load_texture(
                    format!("vista{i}{big}"),
                    p,
                    egui::TextureOptions::LINEAR,
                )),
                Seen::Text(t) => Shown::Text(t),
                Seen::Nothing => Shown::Nothing,
            };
            self.cache.insert((i, big), shown);
        }
        if !self.cache.contains_key(&(index, large)) && self.pending.insert((index, large)) {
            let _ = self.ask.send((index, large, item.clone()));
        }
        self.cache.get(&(index, large))
    }
}

#[derive(Default)]
pub struct Results {
    items: Vec<Item>,
    checked: Vec<bool>,
    places: Node,
    types: Node,
    by_type: bool,
    folder: Vec<String>,
    open: HashSet<String>,
    current: Option<usize>,
    filter: String,
    viewer: Option<Viewer>,
    source: PathBuf,
    /// Copia que se está preparando para abrir, o por qué falló.
    opening: Option<Receiver<Result<(), String>>>,
    problem: String,
    /// Carpetas y archivos a la vista; se rehace solo cuando algo cambia.
    shown: (Vec<String>, Vec<usize>),
    stale: bool,
    pub total_bytes: u64,
}

impl Results {
    pub fn new(source: PathBuf, ctx: egui::Context) -> Self {
        Self {
            viewer: Some(Viewer::new(source.clone(), ctx)),
            source,
            stale: true,
            ..Self::default()
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn push(&mut self, item: Item) {
        let index = self.items.len();
        let ext = extension(&item.path);
        let folders: Vec<&str> = match item.from {
            Origin::Raw { .. } => vec![
                tr!("Reconstruidos por contenido", "Rebuilt from content"),
                &ext,
            ],
            Origin::Entry(_) => {
                let mut parts: Vec<&str> = item.path.split('/').collect();
                parts.pop();
                parts.insert(0, tr!("Archivos del disco", "Files on disk"));
                parts
            }
        };
        self.places.insert(&folders, index);
        self.types.insert(&[category(&ext), &ext], index);
        self.total_bytes += item.size;
        self.items.push(item);
        self.checked.push(false);
        self.stale = true;
    }

    pub fn selected(&self) -> Vec<Item> {
        self.items
            .iter()
            .zip(&self.checked)
            .filter(|(_, c)| **c)
            .map(|(i, _)| i.clone())
            .collect()
    }

    pub fn selection(&self) -> (usize, u64) {
        self.items
            .iter()
            .zip(&self.checked)
            .filter(|(_, c)| **c)
            .fold((0, 0), |(n, b), (i, _)| (n + 1, b + i.size))
    }

    fn mark(&mut self, indexes: &[usize], on: bool) {
        for &i in indexes {
            self.checked[i] = on;
        }
        self.places.recount(&self.checked);
        self.types.recount(&self.checked);
    }

    fn root(&self) -> &Node {
        if self.by_type {
            &self.types
        } else {
            &self.places
        }
    }

    fn refresh(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let empty = Node::default();
        let node = self.root().at(&self.folder).unwrap_or(&empty);
        let filter = self.filter.to_lowercase();
        self.shown = if filter.is_empty() {
            (node.kids.keys().cloned().collect(), node.files.clone())
        } else {
            let mut all = Vec::new();
            node.all(&mut all);
            all.retain(|&i| self.items[i].path.to_lowercase().contains(&filter));
            (Vec::new(), all)
        };
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("arbol")
            .resizable(true)
            .default_size(240.0)
            .show(ui, |ui| self.tree_panel(ui));
        if self.current.is_some() {
            egui::Panel::right("vista")
                .resizable(true)
                .default_size(300.0)
                .show(ui, |ui| self.preview_panel(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.grid(ui));
    }

    fn tree_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (by_type, name) in [
                (false, tr!("Ubicación", "Location")),
                (true, tr!("Tipo de archivo", "File type")),
            ] {
                if ui.selectable_label(self.by_type == by_type, name).clicked() {
                    self.by_type = by_type;
                    self.folder.clear();
                    self.stale = true;
                }
            }
        });
        ui.separator();
        let mut chosen = None;
        let mut toggled = None;
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            let root = if self.by_type {
                &self.types
            } else {
                &self.places
            };
            let mut tree = Tree {
                current: &self.folder,
                open: &mut self.open,
                chosen: &mut chosen,
                toggled: &mut toggled,
            };
            tree.branch(ui, root, &mut Vec::new());
        });
        if let Some(path) = chosen {
            self.folder = path;
            self.stale = true;
        }
        if let Some((path, on)) = toggled {
            let mut all = Vec::new();
            if let Some(node) = self.root().at(&path) {
                node.all(&mut all);
            }
            self.mark(&all, on);
        }
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        self.refresh();
        // Lo que abarca «Seleccionar todo»: archivos y carpetas a la vista.
        let mut visible = self.shown.1.clone();
        if let Some(node) = self.root().at(&self.folder) {
            for name in &self.shown.0 {
                if let Some(kid) = node.kids.get(name) {
                    kid.all(&mut visible);
                }
            }
        }
        ui.horizontal(|ui| {
            let mut all = !visible.is_empty() && visible.iter().all(|&i| self.checked[i]);
            if ui
                .checkbox(&mut all, tr!("Seleccionar todo", "Select all"))
                .changed()
            {
                self.mark(&visible, all);
            }
            if !self.folder.is_empty() && ui.button(tr!("⬆ Subir", "⬆ Up")).clicked() {
                self.folder.pop();
                self.stale = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let edit = egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr!("Buscar archivo", "Find file"))
                    .desired_width(200.0);
                if ui.add(edit).changed() {
                    self.stale = true;
                }
            });
        });
        ui.label(RichText::new(self.folder.join("  ›  ")).color(SOFT));
        self.refresh();
        let folders = self.shown.0.clone();
        let total = folders.len() + self.shown.1.len();
        if total == 0 {
            ui.label(
                RichText::new(tr!("Todavía no hay nada aquí", "Nothing here yet")).color(SOFT),
            );
            return;
        }
        let columns = ((ui.available_width() / (CARD.x + 8.0)) as usize).max(1);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            CARD.y,
            total.div_ceil(columns),
            |ui, rows| {
                for row in rows {
                    ui.horizontal(|ui| {
                        for slot in row * columns..((row + 1) * columns).min(total) {
                            match folders.get(slot) {
                                Some(name) => self.folder_card(ui, name),
                                None => {
                                    // Entrar en una carpeta cambia la lista a mitad de fila.
                                    if let Some(&index) = self.shown.1.get(slot - folders.len()) {
                                        self.file_card(ui, index);
                                    }
                                }
                            }
                        }
                    });
                }
            },
        );
    }

    fn folder_card(&mut self, ui: &mut egui::Ui, name: &str) {
        let mut path = self.folder.clone();
        path.push(name.into());
        let Some(node) = self.root().at(&path) else {
            return;
        };
        let (count, mut all) = (node.count, node.marked == node.count);
        let (rect, response) = card(ui, false, name);
        let middle = rect.center_top() + vec2(0.0, 52.0);
        let icon = egui::Rect::from_center_size(middle, vec2(56.0, 40.0));
        let yellow = Color32::from_rgb(0xF7, 0xB5, 0x00);
        let tab = egui::Rect::from_min_size(icon.min - vec2(0.0, 6.0), vec2(24.0, 12.0));
        ui.painter().rect_filled(tab, 4, yellow);
        ui.painter().rect_filled(icon, 6, yellow);
        caption(ui, rect, name, &trf!("{count} archivos", "{count} files"));
        if check(ui, rect, &mut all) {
            let mut inside = Vec::new();
            if let Some(node) = self.root().at(&path) {
                node.all(&mut inside);
            }
            self.mark(&inside, all);
        } else if response.clicked() {
            self.folder = path;
            self.stale = true;
        }
    }

    fn file_card(&mut self, ui: &mut egui::Ui, index: usize) {
        let item = &self.items[index];
        let name = item.path.rsplit('/').next().unwrap_or_default();
        let (rect, response) = card(ui, self.current == Some(index), &item.path);
        let middle = rect.center_top() + vec2(0.0, 52.0);
        let area = egui::Rect::from_center_size(middle, vec2(128.0, 88.0));
        let thumb = if ui.is_rect_visible(rect) {
            self.viewer
                .as_mut()
                .and_then(|v| v.get(ui.ctx(), index, false, item))
        } else {
            None
        };
        match thumb {
            Some(Shown::Picture(texture)) => fit(ui, area, texture),
            _ => {
                let page = egui::Rect::from_center_size(area.center(), vec2(48.0, 60.0));
                ui.painter()
                    .rect(page, 6, PALE, Stroke::new(1.0, BLUE), StrokeKind::Inside);
                ui.painter().text(
                    page.center(),
                    Align2::CENTER_CENTER,
                    extension(&item.path).to_uppercase(),
                    theme::semi(12.0),
                    BLUE,
                );
            }
        }
        caption(ui, rect, name, &bytes(item.size));
        let (mark, color) = crate::look(item.state);
        ui.painter().text(
            rect.right_top() + vec2(-14.0, 14.0),
            Align2::CENTER_CENTER,
            mark,
            FontId::proportional(14.0),
            color,
        );
        let mut on = self.checked[index];
        if check(ui, rect, &mut on) {
            self.mark(&[index], on);
        } else if response.clicked() {
            self.current = Some(index);
        }
    }

    /// Con el reproductor o el programa del sistema: vale para vídeos y lo demás.
    fn open_outside(&mut self, index: usize, ctx: &egui::Context) {
        let mut folder = std::env::temp_dir().join(LOOK);
        // La copia no puede caer en lo que se está recuperando.
        if session::unsafe_destination(&self.source, &folder) {
            let Some(chosen) = rfd::FileDialog::new()
                .set_title(tr!(
                    "Carpeta en otro disco para la copia",
                    "Folder on another disk for the copy"
                ))
                .pick_folder()
            else {
                return;
            };
            folder = chosen.join(LOOK);
            if session::unsafe_destination(&self.source, &folder) {
                self.problem = tr!(
                    "Ahí no: está en lo que quieres recuperar",
                    "Not there: it is inside what you want to recover"
                )
                .into();
                return;
            }
        }
        let (send, receive) = channel();
        let (source, item, ctx) = (self.source.clone(), self.items[index].clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = open_copy(&source, &folder, &item).map_err(|e| e.to_string());
            let _ = send.send(result);
            ctx.request_repaint();
        });
        self.problem.clear();
        self.opening = Some(receive);
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.current else { return };
        let item = &self.items[index];
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Vista previa", "Preview")).font(theme::semi(15.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr!("Cerrar", "Close")).clicked() {
                    self.problem.clear();
                    self.current = None;
                }
            });
        });
        ui.add(egui::Label::new(&item.path).wrap());
        let (mark, color) = crate::look(item.state);
        let state = format!(
            "{mark} {}  ·  {}",
            state_label(item.state),
            bytes(item.size)
        );
        ui.colored_label(color, state);
        if !item.note.is_empty() {
            ui.label(RichText::new(&item.note).color(SOFT));
        }
        if openable(&extension(&item.path)) {
            if let Some(receive) = &self.opening {
                match receive.try_recv() {
                    Ok(result) => {
                        self.problem = result.err().unwrap_or_default();
                        self.opening = None;
                    }
                    Err(_) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr!("Preparando una copia…", "Preparing a copy…"));
                        });
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                }
            } else if ui
                .button(tr!("▶ Abrir para verlo", "▶ Open to view it"))
                .clicked()
            {
                self.open_outside(index, ui.ctx());
            }
            if !self.problem.is_empty() {
                ui.label(RichText::new(&self.problem).color(SOFT));
            }
        }
        let item = &self.items[index];
        ui.separator();
        match self
            .viewer
            .as_mut()
            .and_then(|v| v.get(ui.ctx(), index, true, item))
        {
            Some(Shown::Picture(texture)) => {
                let width = ui.available_width();
                ui.add(egui::Image::new(texture).max_width(width));
            }
            Some(Shown::Text(text)) => {
                egui::ScrollArea::vertical().show(ui, |ui| ui.label(text));
            }
            Some(Shown::Nothing) => {
                ui.label(
                    RichText::new(tr!(
                        "Sin vista previa para este tipo de archivo",
                        "No preview for this file type"
                    ))
                    .color(SOFT),
                );
            }
            None => {
                ui.spinner();
            }
        }
    }
}

struct Tree<'a> {
    current: &'a [String],
    open: &'a mut HashSet<String>,
    chosen: &'a mut Option<Vec<String>>,
    toggled: &'a mut Option<(Vec<String>, bool)>,
}

impl Tree<'_> {
    /// Las filas de un nivel y, si están abiertas, las de debajo.
    fn branch(&mut self, ui: &mut egui::Ui, node: &Node, path: &mut Vec<String>) {
        for (name, kid) in &node.kids {
            path.push(name.clone());
            let key = path.join("/");
            let mut expanded = self.open.contains(&key);
            ui.horizontal(|ui| {
                ui.add_space(14.0 * (path.len() - 1) as f32);
                let arrow = match (kid.kids.is_empty(), expanded) {
                    (true, _) => " ",
                    (_, true) => "▼",
                    _ => "►",
                };
                let button = egui::Button::new(arrow)
                    .frame(false)
                    .min_size(vec2(16.0, 24.0));
                if ui.add(button).clicked() {
                    expanded = !expanded;
                    if expanded {
                        self.open.insert(key.clone());
                    } else {
                        self.open.remove(&key);
                    }
                }
                let mut all = kid.marked == kid.count;
                if ui.checkbox(&mut all, "").changed() {
                    *self.toggled = Some((path.clone(), all));
                }
                let text = format!("{name}  ({})", kid.count);
                if ui
                    .selectable_label(self.current == path.as_slice(), text)
                    .clicked()
                {
                    *self.chosen = Some(path.clone());
                }
            });
            if expanded {
                self.branch(ui, kid, path);
            }
            path.pop();
        }
    }
}

fn card(ui: &mut egui::Ui, current: bool, label: &str) -> (egui::Rect, egui::Response) {
    let (rect, response) = ui.allocate_exact_size(CARD, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let lit = current || response.hovered() || response.has_focus();
    ui.painter().rect(
        rect,
        10,
        if current { PALE } else { SURFACE },
        Stroke::new(1.0, if lit { BLUE } else { LINE }),
        StrokeKind::Inside,
    );
    (rect, response)
}

fn caption(ui: &egui::Ui, rect: egui::Rect, name: &str, detail: &str) {
    let clip = ui.painter().with_clip_rect(rect.shrink(6.0));
    let mut short: String = name.chars().take(20).collect();
    if short.len() < name.len() {
        short.push('…');
    }
    let lines = [
        (112.0, short.as_str(), 13.0, TEXT),
        (132.0, detail, 12.0, SOFT),
    ];
    for (y, text, size, color) in lines {
        clip.text(
            egui::pos2(rect.center().x, rect.top() + y),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(size),
            color,
        );
    }
}

/// La casilla de la esquina; `true` si se acaba de cambiar.
fn check(ui: &mut egui::Ui, rect: egui::Rect, on: &mut bool) -> bool {
    let place = egui::Rect::from_min_size(rect.min + vec2(4.0, 2.0), vec2(24.0, 24.0));
    // `place` y no `put`: `put` mueve el cursor y las tarjetas se montan.
    ui.place(place, egui::Checkbox::without_text(on)).changed()
}

fn fit(ui: &egui::Ui, area: egui::Rect, texture: &egui::TextureHandle) {
    let size = texture.resolution_vec2();
    let scale = (area.width() / size.x).min(area.height() / size.y).min(1.0);
    let place = egui::Rect::from_center_size(area.center(), size * scale);
    let all = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter().image(texture.id(), place, all, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_counts_and_marks_whole_folders() {
        let mut root = Node::default();
        root.insert(&["a", "b"], 0);
        root.insert(&["a"], 1);
        assert_eq!(root.kids["a"].count, 2);
        assert_eq!(root.recount(&[true, false]), 1);
        let mut all = Vec::new();
        root.all(&mut all);
        assert_eq!(all, [1, 0]);
    }
}
