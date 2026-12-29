//! Borrado y clonado a disco. Aquí no hay código que escriba en discos (BO-01): se llama a
//! `blueless-disk`, que comprueba el disco y exige confirmar, y se muestra lo que dice.

use blueless_core::{tr, trf};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{self, RichText};

use crate::theme::{self, AMBER, GREEN, RED, SOFT};

/// (orden de `blueless-disk`, nombre, qué pasa, necesita el disco entero)
fn modes() -> [(&'static str, &'static str, &'static str, bool); 3] {
    [
        (
            "rapido",
            tr!("Formato rápido", "Quick format"),
            tr!(
                "Deja la unidad vacía, pero LO BORRADO SE PUEDE RECUPERAR.",
                "Empties the drive, but DELETED DATA CAN BE RECOVERED."
            ),
            false,
        ),
        (
            "seguro",
            tr!("Formato seguro", "Secure format"),
            tr!(
                "Escribe ceros en toda la unidad y la formatea.",
                "Writes zeros over the whole drive and formats it."
            ),
            false,
        ),
        (
            "ceros",
            tr!("Ceros en todo el disco", "Zero the whole disk"),
            tr!(
                "Borra el disco entero, particiones incluidas. Elige un «Disco», no una «Unidad».",
                "Erases the whole disk, partitions included. Choose a «Disk», not a «Drive»."
            ),
            true,
        ),
    ]
}

/// Así termina la pregunta de `blueless-disk`.
const PROMPT: &[u8] = "»: ".as_bytes();

struct Running {
    child: Child,
    /// Se cierra al responder; cerrarlo sin escribir cancela.
    input: Option<ChildStdin>,
    output: Receiver<Vec<u8>>,
}

#[derive(Default)]
pub struct Wipe {
    mode: usize,
    typed: String,
    said: Vec<u8>,
    running: Option<Running>,
    ok: Option<bool>,
}

/// Lo que se le pasa a `blueless-disk`; `None` si ese modo no sirve para lo elegido.
fn target(path: &str, label: &str, whole_disk: bool) -> Option<String> {
    let is_disk = label.starts_with("Disco ") || label.starts_with("Disk ");
    if whole_disk != is_disk && (whole_disk || path.starts_with(r"\\.\")) {
        return None;
    }
    match path.strip_prefix(r"\\.\") {
        Some(device) => Some(
            device
                .strip_prefix("PhysicalDrive")
                .unwrap_or(device)
                .into(),
        ),
        // Linux: un disco sin particiones también se puede formatear.
        None => path.starts_with("/dev/").then(|| path.into()),
    }
}

/// Lo último de cada línea: el avance se reescribe con `\r`.
fn readable(said: &[u8]) -> String {
    String::from_utf8_lossy(said)
        .lines()
        .filter_map(|l| l.rsplit('\r').find(|part| !part.trim().is_empty()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn forward(mut from: impl Read + Send + 'static, to: Sender<Vec<u8>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if to.send(buf[..n].to_vec()).is_err() {
                break;
            }
            ctx.request_repaint();
        }
        ctx.request_repaint();
    });
}

/// El disco de Windows se nombra por su número; el origen, tal cual.
pub fn clone_order(source: &str, onto: &str) -> Vec<String> {
    let number = onto.strip_prefix(r"\\.\PhysicalDrive").unwrap_or(onto);
    vec!["clonar".into(), source.into(), number.into()]
}

fn launch(order: &[String], ctx: &egui::Context) -> std::io::Result<Running> {
    // Solo el que viene junto a la ventana: nunca uno buscado en el PATH.
    let exe = std::env::current_exe()?
        .with_file_name(format!("blueless-disk{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(exe);
    command
        .env("BLUELESS_LANG", blueless_core::lang::code())
        .args(order)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command.spawn()?;
    let (send, output) = channel();
    if let Some(out) = child.stdout.take() {
        forward(out, send.clone(), ctx.clone());
    }
    if let Some(err) = child.stderr.take() {
        forward(err, send, ctx.clone());
    }
    Ok(Running {
        input: child.stdin.take(),
        child,
        output,
    })
}

impl Wipe {
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    fn receive(&mut self) {
        let Some(running) = &mut self.running else {
            return;
        };
        loop {
            match running.output.try_recv() {
                Ok(chunk) => self.said.extend(chunk),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        self.ok = Some(running.child.wait().is_ok_and(|s| s.success()));
        self.running = None;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, path: &str, label: &str) {
        self.receive();
        ui.heading(tr!("Borrar", "Erase"));
        ui.label(RichText::new(label).color(SOFT));
        ui.add_space(8.0);
        let (order, _, effect, whole_disk) = modes()[self.mode];
        let chosen = target(path, label, whole_disk);
        theme::panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(!self.busy(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, (_, name, ..)) in modes().iter().enumerate() {
                        let tile = egui::Button::selectable(self.mode == i, *name)
                            .frame_when_inactive(true)
                            .min_size([180.0, 48.0].into());
                        if ui.add(tile).clicked() {
                            self.mode = i;
                            self.said.clear();
                            self.ok = None;
                        }
                    }
                });
            });
            ui.label(effect);
            ui.colored_label(
                AMBER,
                tr!(
                    "⚠ En SSD, pendrives y tarjetas, sobrescribir no garantiza el borrado.",
                    "⚠ On SSDs, flash drives and cards, overwriting does not guarantee erasure."
                ),
            );
        });
        ui.add_space(8.0);
        let order = chosen.map(|target| vec![order.to_string(), target]);
        self.run(
            ui,
            order,
            tr!("Revisar y borrar…", "Review and erase…"),
            tr!("Borrar definitivamente", "Erase permanently"),
        );
    }

    /// Lanza `blueless-disk`, muestra lo que dice y contesta a su pregunta.
    pub fn run(&mut self, ui: &mut egui::Ui, order: Option<Vec<String>>, start: &str, sure: &str) {
        self.receive();
        if !self.said.is_empty() {
            ui.monospace(readable(&self.said));
        }
        let asking = self.said.ends_with(PROMPT);
        match &mut self.running {
            Some(running) if asking && running.input.is_some() => {
                let answer = ui.add(egui::TextEdit::singleline(&mut self.typed));
                if ui.memory(|m| m.focused().is_none()) {
                    answer.request_focus();
                }
                ui.horizontal(|ui| {
                    let go = egui::Button::new(RichText::new(sure).color(RED));
                    if ui.add_enabled(!self.typed.is_empty(), go).clicked()
                        && let Some(mut input) = running.input.take()
                    {
                        // Si falla, el programa lee el cierre y cancela.
                        let _ = writeln!(input, "{}", self.typed);
                        self.said.push(b'\n');
                    }
                    if ui.button(tr!("Cancelar", "Cancel")).clicked() {
                        running.input = None;
                        self.said.push(b'\n');
                    }
                });
            }
            Some(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!(
                        "Trabajando. No desconectes el disco ni cierres Blueless",
                        "Working. Do not unplug the disk or close Blueless"
                    ));
                });
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            None => {
                match self.ok {
                    Some(true) => ui.colored_label(GREEN, tr!("✔ Terminado", "✔ Finished")),
                    Some(false) => {
                        ui.colored_label(RED, tr!("✖ No se completó", "✖ Not completed"))
                    }
                    None => ui.label(
                        RichText::new(tr!(
                            "Antes de tocar nada verás qué se va a hacer y tendrás que confirmar",
                            "Before anything changes you will see what will be done and have to confirm"
                        ))
                        .color(SOFT),
                    ),
                };
                let button = theme::primary(start);
                if ui.add_enabled(order.is_some(), button).clicked()
                    && let Some(order) = &order
                {
                    self.typed.clear();
                    self.said.clear();
                    self.ok = None;
                    match launch(order, ui.ctx()) {
                        Ok(running) => self.running = Some(running),
                        Err(e) => {
                            self.said = trf!(
                                "No se pudo abrir blueless-disk: {e}",
                                "Could not start blueless-disk: {e}"
                            )
                            .into_bytes();
                            self.ok = Some(false);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_gets_only_what_it_can_erase() {
        let volume = (r"\\.\E:", "Unidad E: x (NTFS, 1 GB)");
        let disk = (r"\\.\PhysicalDrive2", "Disco 2: x (1 GB)");
        assert_eq!(target(volume.0, volume.1, false), Some("E:".into()));
        assert_eq!(target(volume.0, volume.1, true), None);
        assert_eq!(target(disk.0, disk.1, true), Some("2".into()));
        assert_eq!(target(disk.0, disk.1, false), None);
        let linux = "Disco /dev/sdb: x (1 GB)";
        assert_eq!(target("/dev/sdb", linux, false), Some("/dev/sdb".into()));
        assert_eq!(target("copia.img", "copia.img", false), None);
        assert_eq!(readable(b"a\n1%\r2%   \r"), "a\n2%   ");
    }
}
