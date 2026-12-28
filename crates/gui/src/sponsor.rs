//! Botón de patrocinio que se quita con un token firmado (sponsor-unlocker).
//! Es una cortesía, no una protección: la app nunca restringe nada.

use blueless_core::{tr, trf};
use std::io::{Error, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};

use crate::theme::{self, SOFT};

const PUBLIC_KEY: &str = "MCowBQYDK2VwAyEA+VPIqxu6viS7CNexXWsugDLbD0Yk6FBELpgJ1kLbXgA=";
const PROJECT: &str = "blueless";
const PREFIX: &str = "BLU1";
const URL: &str = "https://github.com/sponsors/athomo001";
const FILE: &str = "sponsor.txt";
// El rosa de GitHub Sponsors: se distingue del azul de las acciones.
const PINK: Color32 = Color32::from_rgb(0xD6, 0x2F, 0x86);

#[derive(Debug, Default, PartialEq)]
struct Sponsor {
    instance_id: String,
    failed_attempts: u32,
    /// Segundos Unix.
    locked_until: u64,
    unlocked: bool,
}

impl Sponsor {
    /// Solo lee: al arrancar no se escribe nada en el disco.
    fn read(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
        let mut lines = text.lines();
        let state = Self {
            instance_id: lines.next()?.into(),
            failed_attempts: lines.next()?.parse().ok()?,
            locked_until: lines.next()?.parse().ok()?,
            unlocked: lines.next()? == "1",
        };
        (state.instance_id.len() == 64).then_some(state)
    }

    /// La primera vez genera el identificador de instalación y lo guarda.
    fn load(dir: &Path) -> std::io::Result<Self> {
        if let Some(state) = Self::read(dir) {
            return Ok(state);
        }
        let state = Self {
            instance_id: new_instance_id()?,
            ..Self::default()
        };
        state.save(dir)?;
        Ok(state)
    }

    fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        blueless_core::linux::give_back(dir);
        // Aparte y luego renombrar: un corte a mitad no deja el archivo roto.
        let temp = dir.join("sponsor.tmp");
        let mut file = std::fs::File::create(&temp)?;
        write!(
            file,
            "{}\n{}\n{}\n{}\n",
            self.instance_id,
            self.failed_attempts,
            self.locked_until,
            u8::from(self.unlocked)
        )?;
        file.sync_all()?;
        blueless_core::linux::give_back(&temp);
        std::fs::rename(temp, dir.join(FILE))
    }

    /// Aplica el token. Fallos 1 a 3 esperan 1 minuto; desde el 4.º, 48 horas.
    fn unlock(&mut self, dir: &Path, token: &str, now: u64) -> Result<(), String> {
        let token = token.trim();
        if token.is_empty() {
            return Err(tr!("Pega el token", "Paste the token").into());
        }
        if now < self.locked_until {
            // Durante la espera no se mira la firma.
            let minutes = (self.locked_until - now).div_ceil(60);
            return Err(trf!(
                "Espera {minutes} min antes de reintentar",
                "Wait {minutes} min before trying again"
            ));
        }
        let valid = verify(&public_key(), &self.instance_id, token);
        if valid {
            self.unlocked = true;
            self.failed_attempts = 0;
            self.locked_until = 0;
        } else {
            self.failed_attempts = self.failed_attempts.saturating_add(1);
            let wait = if self.failed_attempts < 4 {
                60
            } else {
                48 * 3600
            };
            self.locked_until = now + wait;
        }
        self.save(dir).map_err(|e| e.to_string())?;
        match valid {
            true => Ok(()),
            false => Err(tr!(
                "Token no válido para esta instalación",
                "Token not valid for this installation"
            )
            .into()),
        }
    }
}

/// Los 32 bytes finales del DER son la clave Ed25519.
fn public_key() -> [u8; 32] {
    let der = STANDARD.decode(PUBLIC_KEY).unwrap_or_default();
    der.last_chunk().copied().unwrap_or_default()
}

fn verify(key: &[u8; 32], instance_id: &str, token: &str) -> bool {
    let Some((PREFIX, signature)) = token.split_once('.') else {
        return false;
    };
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .ok()
        .and_then(|bytes| Signature::from_slice(&bytes).ok());
    let (Some(signature), Ok(key)) = (signature, VerifyingKey::from_bytes(key)) else {
        return false;
    };
    let payload = format!("{PROJECT}:{instance_id}");
    key.verify_strict(payload.as_bytes(), &signature).is_ok()
}

/// 64 caracteres `[0-9A-Za-z]` sin sesgo.
fn new_instance_id() -> std::io::Result<String> {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut id = String::new();
    let mut bytes = [0u8; 64];
    while id.len() < 64 {
        getrandom::fill(&mut bytes)
            .map_err(|_| Error::other(tr!("sin generador aleatorio", "no random generator")))?;
        let chars = bytes
            .iter()
            .filter(|&&b| b < 248)
            .map(|&b| ALPHABET[usize::from(b) % 62] as char);
        id.extend(chars.take(64 - id.len()));
    }
    Ok(id)
}

/// El botón y su ventana.
pub struct Panel {
    dir: PathBuf,
    state: Option<Sponsor>,
    open: bool,
    token: String,
    message: String,
}

impl Default for Panel {
    fn default() -> Self {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join(PROJECT);
        Self {
            state: Sponsor::read(&dir),
            dir,
            open: false,
            token: String::new(),
            message: String::new(),
        }
    }
}

impl Panel {
    /// Crece con cada token fallido y desaparece para siempre con uno válido.
    pub fn button(&mut self, ui: &mut egui::Ui) {
        if self.state.as_ref().is_some_and(|s| s.unlocked) {
            return;
        }
        let level = self.state.as_ref().map_or(0, |s| s.failed_attempts.min(4)) as f32;
        let text = RichText::new(tr!("♥  Patrocinar", "♥  Sponsor"))
            .font(theme::semi(16.0 + 2.0 * level))
            .color(Color32::WHITE);
        let size = egui::vec2(160.0 + 16.0 * level, 40.0 + 6.0 * level);
        let button = egui::Button::new(text)
            .fill(PINK)
            .stroke(Stroke::new(3.0, PINK.gamma_multiply(0.35)))
            .corner_radius(CornerRadius::same(20))
            .min_size(size);
        if ui
            .add(button)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            self.open = true;
            match Sponsor::load(&self.dir) {
                Ok(state) => self.state = Some(state),
                Err(e) => self.message = e.to_string(),
            }
        }
    }

    pub fn window(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("patrocinio")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(tr!("Patrocinar", "Sponsor"));
            ui.label(
                tr!(
                    "Blueless funciona completo sin pagar. Si patrocinas, envía este identificador y recibirás un token que quita el botón.",
                    "Blueless works fully without paying. If you sponsor it, send this identifier and you will get a token that removes the button."
                ),
            );
            ui.hyperlink_to(tr!("Patrocinar en GitHub", "Sponsor on GitHub"), URL);
            if let Some(state) = &mut self.state {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&state.instance_id).monospace()).wrap());
                if ui.button(tr!("Copiar identificador", "Copy identifier")).clicked() {
                    ui.ctx().copy_text(state.instance_id.clone());
                }
                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.token)
                        .hint_text(tr!("Pega aquí tu token", "Paste your token here"))
                        .desired_width(f32::INFINITY),
                );
                if ui.add(theme::primary(tr!("Quitar el botón", "Remove the button"))).clicked() {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    self.message = match state.unlock(&self.dir, &self.token, now) {
                        Ok(()) => tr!("¡Gracias por patrocinar!", "Thanks for sponsoring!").into(),
                        Err(e) => e,
                    };
                }
            }
            if !self.message.is_empty() {
                ui.label(RichText::new(&self.message).color(SOFT));
            }
            ui.button(tr!("Cerrar", "Close")).clicked()
        });
        if modal.inner || modal.should_close() {
            self.open = false;
            self.message.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn accepts_only_its_own_signature() {
        let pair = SigningKey::from_bytes(&[7; 32]);
        let key = pair.verifying_key().to_bytes();
        let token = |prefix: &str, payload: &str| {
            let signature = pair.sign(payload.as_bytes()).to_bytes();
            format!("{prefix}.{}", URL_SAFE_NO_PAD.encode(signature))
        };
        assert!(verify(&key, "abc", &token("BLU1", "blueless:abc")));
        assert!(!verify(&key, "abd", &token("BLU1", "blueless:abc")));
        assert!(!verify(&key, "abc", &token("BLU1", "pudu:abc")));
        assert!(!verify(&key, "abc", &token("PUD1", "blueless:abc")));
        assert_ne!(public_key(), [0; 32]);
    }

    #[test]
    fn failures_wait_longer_and_persist() {
        let dir = std::env::temp_dir().join(format!("blueless-sponsor-{}", std::process::id()));
        assert_eq!(Sponsor::read(&dir), None);
        let mut state = Sponsor::load(&dir).unwrap();
        assert!(state.instance_id.bytes().all(|b| b.is_ascii_alphanumeric()));
        for attempt in 1..=4 {
            let now = state.locked_until;
            assert!(state.unlock(&dir, "BLU1.no", now).is_err());
            assert_eq!(state.failed_attempts, attempt);
            let wait = if attempt < 4 { 60 } else { 172_800 };
            assert_eq!(state.locked_until - now, wait);
        }
        // Durante la espera no cuenta otro fallo.
        assert!(state.unlock(&dir, "BLU1.no", 0).is_err());
        assert_eq!(Sponsor::read(&dir), Some(state));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
