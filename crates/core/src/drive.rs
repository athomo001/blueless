//! Unidad virtual de solo lectura con los hallazgos (RF-18): un WebDAV que solo escucha en
//! este equipo. Cada archivo se lee del origen cuando se abre; no se escribe nada.
// shortcut: un pedido a la vez, y lo ilegible llega como ceros: para mirar y elegir;
// lo que se quiera conservar se saca con `restore`, que lo anota.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::ImageFile;
use crate::session::{Item, export, hold, safe_name};

enum Node {
    Folder(BTreeMap<String, Node>),
    File(usize),
}

/// Las carpetas y archivos que se muestran, con los nombres que tendrían al recuperarlos.
fn tree(items: &[Item]) -> Node {
    let mut root = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        if ["sobrescrito", "no soportado", "incompleto"].contains(&item.state) {
            continue;
        }
        let mut parts: Vec<String> = item.path.split('/').map(safe_name).collect();
        let name = parts.pop().unwrap_or_default();
        let mut at = &mut root;
        for mut part in parts {
            // Un archivo y una carpeta con el mismo nombre: la carpeta cambia.
            while matches!(at.get(&part), Some(Node::File(_))) {
                part.push('_');
            }
            let next = at
                .entry(part)
                .or_insert_with(|| Node::Folder(BTreeMap::new()));
            let Node::Folder(inside) = next else {
                unreachable!("se acaba de comprobar que no es un archivo");
            };
            at = inside;
        }
        let mark = if item.state == "dudoso" {
            ".dudoso"
        } else {
            ""
        };
        let mut shown = format!("{name}{mark}");
        let mut n = 2;
        while at.contains_key(&shown) {
            shown = format!("({n}) {name}{mark}");
            n += 1;
        }
        at.insert(shown, Node::File(index));
    }
    Node::Folder(root)
}

fn decode(path: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = path.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

fn encode(name: &str) -> String {
    name.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Deja pasar solo los bytes pedidos y corta la lectura al completarlos.
struct Window<'a> {
    out: &'a mut dyn Write,
    skip: u64,
    left: u64,
}

impl Write for Window<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        let skipped = self.skip.min(data.len() as u64) as usize;
        self.skip -= skipped as u64;
        let n = self.left.min((data.len() - skipped) as u64) as usize;
        self.out.write_all(&data[skipped..skipped + n])?;
        self.left -= n as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// `bytes=a-b` o `bytes=a-` dentro de un archivo de `size`: inicio y cuántos.
fn range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (from, to) = value.strip_prefix("bytes=")?.split_once('-')?;
    let from: u64 = from.parse().ok()?;
    let to = match to {
        "" => size.checked_sub(1)?,
        t => t.parse::<u64>().ok()?.min(size.checked_sub(1)?),
    };
    (from <= to).then(|| (from, to - from + 1))
}

pub struct Drive {
    img: ImageFile,
    items: Vec<Item>,
    root: Node,
    token: String,
}

impl Drive {
    pub fn new(source: &Path, items: Vec<Item>) -> io::Result<Drive> {
        // La semilla de `RandomState` la da el sistema: otra cuenta no adivina la dirección.
        let random = || RandomState::new().build_hasher().finish();
        Ok(Drive {
            img: ImageFile::open(source)?,
            root: tree(&items),
            items,
            token: format!("{:016x}{:016x}", random(), random()),
        })
    }

    /// Lo que va detrás de `http://127.0.0.1:puerto`.
    pub fn path(&self) -> String {
        format!("/{}/", self.token)
    }

    /// Atiende hasta que `stop` se active; para que lo note, hay que conectarse una vez.
    pub fn serve(
        &mut self,
        listener: &TcpListener,
        source: &Path,
        stop: &AtomicBool,
    ) -> io::Result<()> {
        let _hold = hold(source);
        for stream in listener.incoming() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            // Un cliente que corta no tumba la unidad.
            let _ = self.client(stream?);
        }
        Ok(())
    }

    fn client(&mut self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(60)))?;
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 16 << 10 {
                return Ok(());
            }
            stream.read_exact(&mut byte)?;
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        // El cuerpo de PROPFIND se lee y se descarta: cerrar antes corta la respuesta.
        let body = header(&head, "content-length").and_then(|v| v.parse::<u64>().ok());
        io::copy(
            &mut (&mut stream).take(body.unwrap_or(0).min(64 << 10)),
            &mut io::sink(),
        )?;
        self.answer(&head, &mut stream)
    }

    fn answer(&mut self, head: &str, out: &mut dyn Write) -> io::Result<()> {
        let mut words = head.split_whitespace();
        let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        if method == "OPTIONS" {
            return reply(
                out,
                "200 OK",
                "DAV: 1\r\nAllow: OPTIONS, PROPFIND, GET, HEAD\r\n",
                "",
            );
        }
        if !matches!(method, "PROPFIND" | "GET" | "HEAD") {
            return reply(out, "403 Forbidden", "", "");
        }
        // Windows pregunta por la raíz antes de entrar: se responde vacía.
        if target == "/" && method == "PROPFIND" {
            return multistatus(out, &[("/".into(), None)]);
        }
        let asked = target
            .strip_prefix('/')
            .and_then(|t| t.strip_prefix(self.token.as_str()))
            .filter(|rest| rest.is_empty() || rest.starts_with('/'));
        let Some(asked) = asked else {
            return reply(out, "404 Not Found", "", "");
        };
        let mut node = &self.root;
        let mut href = format!("/{}", self.token);
        for part in asked.split('/').filter(|p| !p.is_empty()) {
            let next = match (node, decode(part)) {
                (Node::Folder(inside), Some(name)) => inside.get(&name),
                _ => None,
            };
            let Some(next) = next else {
                return reply(out, "404 Not Found", "", "");
            };
            node = next;
            href = format!("{href}/{part}");
        }
        let size = |n: &Node| match n {
            Node::Folder(_) => None,
            Node::File(i) => Some(self.items[*i].size),
        };
        if method == "PROPFIND" {
            let mut rows = vec![(href.clone(), size(node))];
            if let Node::Folder(inside) = node
                && header(head, "depth") != Some("0")
            {
                rows.extend(
                    inside
                        .iter()
                        .map(|(name, kid)| (format!("{href}/{}", encode(name)), size(kid))),
                );
            }
            return multistatus(out, &rows);
        }
        let Node::File(index) = *node else {
            return reply(out, "403 Forbidden", "", "");
        };
        let total = self.items[index].size;
        let part = header(head, "range").and_then(|v| range(v, total));
        let (from, len) = part.unwrap_or((0, total));
        match part {
            Some(_) => write!(
                out,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{total}\r\n",
                from + len - 1
            )?,
            None => out.write_all(b"HTTP/1.1 200 OK\r\n")?,
        }
        write!(
            out,
            "Content-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\n\
             Content-Length: {len}\r\nConnection: close\r\n\r\n"
        )?;
        if method == "HEAD" || len == 0 {
            return Ok(());
        }
        let mut window = Window {
            out,
            skip: from,
            left: len,
        };
        match export(&mut self.img, &self.items[index], &mut window) {
            // Si salió menos de lo prometido, el cierre hace que el cliente lo note.
            Err(e) if e.kind() != io::ErrorKind::WriteZero => Err(e),
            _ => Ok(()),
        }
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn reply(out: &mut dyn Write, status: &str, headers: &str, body: &str) -> io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// `None` en el tamaño: es una carpeta.
fn multistatus(out: &mut dyn Write, rows: &[(String, Option<u64>)]) -> io::Result<()> {
    let mut body =
        String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\">");
    for (href, size) in rows {
        let name = href.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let name = xml(&decode(name).unwrap_or_default());
        let kind = match size {
            None => "<D:resourcetype><D:collection/></D:resourcetype>".to_string(),
            Some(n) => format!("<D:resourcetype/><D:getcontentlength>{n}</D:getcontentlength>"),
        };
        body += &format!(
            "<D:response><D:href>{}</D:href><D:propstat><D:prop>\
             <D:displayname>{name}</D:displayname>{kind}</D:prop>\
             <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
            xml(href)
        );
    }
    body += "</D:multistatus>";
    reply(
        out,
        "207 Multi-Status",
        "Content-Type: application/xml; charset=utf-8\r\n",
        &body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Origin;

    #[test]
    fn the_findings_are_listed_and_read_in_parts_but_nothing_is_written() {
        let file = std::env::temp_dir().join(format!("blueless-unidad-{}", std::process::id()));
        std::fs::write(&file, b"0123456789").unwrap();
        let item = |path: &str, state| Item {
            path: path.into(),
            size: 6,
            state,
            note: String::new(),
            sha256: String::new(),
            from: Origin::Raw { offset: 2, len: 6 },
        };
        let items = vec![
            item("Mis fotos/a&b.txt", "probable"),
            item("Mis fotos/roto.txt", "sobrescrito"),
        ];
        let mut drive = Drive::new(&file, items).unwrap();
        let base = drive.path();
        let mut ask = |request: String| {
            let mut out = Vec::new();
            drive.answer(&request, &mut out).unwrap();
            String::from_utf8(out).unwrap()
        };
        let list = ask(format!("PROPFIND {base}Mis%20fotos HTTP/1.1\r\n\r\n"));
        assert!(list.contains("a&amp;b.txt") && !list.contains("roto"));
        let get = format!("GET {base}Mis%20fotos/a%26b.txt HTTP/1.1\r\n");
        assert!(ask(format!("{get}\r\n")).ends_with("\r\n\r\n234567"));
        assert!(ask(format!("{get}Range: bytes=1-2\r\n\r\n")).ends_with("\r\n\r\n34"));
        assert!(ask(format!("DELETE {base} HTTP/1.1\r\n\r\n")).starts_with("HTTP/1.1 403"));
        assert!(ask("GET /otra/cosa HTTP/1.1\r\n\r\n".into()).starts_with("HTTP/1.1 404"));
        std::fs::remove_file(file).unwrap();
    }
}
