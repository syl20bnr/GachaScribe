//! Capability-protected, same-origin loopback bridge. Never binds the LAN.
use crate::{database, dictionary};
use anyhow::{Context, Result, ensure};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
/// The reader beside the installed application, or in its macOS bundle.
fn installed_reader() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let folder = executable.parent()?;
    ["web", "../Resources/web"]
        .into_iter()
        .map(|reader| folder.join(reader))
        .find(|reader| reader.join("index.html").is_file())
}
pub struct Server {
    pub url: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Server {
    pub fn start(root: PathBuf) -> Result<Self> {
        let dist = std::env::var_os("GACHASCRIBE_WEB_DIR")
            .map(PathBuf::from)
            .or_else(installed_reader)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("web/dist"));
        Self::start_at(root, dist)
    }
    fn start_at(root: PathBuf, dist: PathBuf) -> Result<Self> {
        ensure!(
            [
                "index.html",
                "app.js",
                "gachascribe_web.js",
                "gachascribe_web_bg.wasm"
            ]
            .iter()
            .all(|name| dist.join(name).is_file()),
            "SPA non construite. Exécutez xtask web build avant d’ouvrir les carnets."
        );
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .context("Ouverture de l’API locale 127.0.0.1 refusée")?;
        listener.set_nonblocking(true)?;
        let host = listener.local_addr()?.to_string();
        let origin = format!("http://{host}");
        let token = uuid::Uuid::new_v4().simple().to_string();
        let url = format!("{origin}/#{token}");
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut client, peer)) => {
                        if !peer.ip().is_loopback() {
                            continue;
                        }
                        let _ = client.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = client.set_write_timeout(Some(Duration::from_secs(2)));
                        if let Err(error) =
                            handle(&mut client, &root, &dist, &host, &origin, &token)
                        {
                            let _ = respond(
                                &mut client,
                                400,
                                "text/plain; charset=utf-8",
                                format!("Requête locale refusée : {error:#}").as_bytes(),
                            );
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            url,
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn handle(
    client: &mut TcpStream,
    root: &std::path::Path,
    dist: &std::path::Path,
    host: &str,
    origin: &str,
    token: &str,
) -> Result<()> {
    let mut bytes = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let _split = loop {
        ensure!(bytes.len() < 16384, "En-tête trop grand");
        let mut b = [0u8; 1];
        read_exact(client, &mut b, deadline)?;
        bytes.push(b[0]);
        if bytes.ends_with(b"\r\n\r\n") {
            break bytes.len();
        }
    };
    let header = std::str::from_utf8(&bytes)?;
    let mut lines = header.split("\r\n");
    let mut request = lines.next().context("Requête absente")?.split_whitespace();
    let method = request.next().context("Méthode absente")?;
    let path = request.next().context("Chemin absent")?;
    ensure!(request.next() == Some("HTTP/1.1"), "HTTP invalide");
    ensure!(request.next().is_none(), "Ligne HTTP invalide");
    let mut headers = std::collections::HashMap::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let (k, v) = line.split_once(':').context("En-tête invalide")?;
        ensure!(
            headers.insert(k.to_ascii_lowercase(), v.trim()).is_none(),
            "En-tête dupliqué"
        );
    }
    ensure!(headers.get("host") == Some(&host), "Hôte invalide");
    ensure!(
        !headers.contains_key("transfer-encoding"),
        "Encodage non pris en charge"
    );
    if let Some(value) = headers.get("origin") {
        ensure!(*value == origin, "Origine externe interdite");
    }
    if path.starts_with("/api/") {
        if headers.get("authorization").copied() != Some(format!("Bearer {token}").as_str()) {
            return respond(client, 403, "text/plain", b"Session locale requise");
        }
        if let Some(site) = headers.get("sec-fetch-site") {
            ensure!(
                matches!(*site, "same-origin" | "none"),
                "Site externe interdit"
            );
        }
        match (method, path) {
            ("GET", "/api/library") => {
                let library = database::with(root, |s| s.library())?;
                respond(
                    client,
                    200,
                    "application/json",
                    &serde_json::to_vec(&library)?,
                )
            }
            ("POST", "/api/dictionary") => {
                ensure!(
                    headers
                        .get("content-type")
                        .is_some_and(|v| v.starts_with("application/json")),
                    "JSON requis"
                );
                let len: usize = headers
                    .get("content-length")
                    .context("Taille absente")?
                    .parse()?;
                ensure!(len <= 65536, "Corps trop grand");
                let mut body = vec![0u8; len];
                read_exact(client, &mut body, deadline)?;
                let save: gachascribe_domain::SaveWord = serde_json::from_slice(&body)?;
                let (word, language, source) = database::with(root, |s| s.selected_word(&save))?;
                let mut words = dictionary::Dictionary::load(root)?;
                let added = words.insert(root, &word, &language, source)?;
                respond(
                    client,
                    200,
                    "application/json",
                    serde_json::to_string(&serde_json::json!({"added":added}))?.as_bytes(),
                )
            }
            _ => respond(client, 404, "text/plain", b"Route absente"),
        }
    } else {
        ensure!(method == "GET", "Lecture seulement");
        let (file, mime) = match path {
            "/" => ("index.html", "text/html; charset=utf-8"),
            "/app.js" => ("app.js", "text/javascript"),
            "/gachascribe_web.js" => ("gachascribe_web.js", "text/javascript"),
            "/gachascribe_web_bg.wasm" => ("gachascribe_web_bg.wasm", "application/wasm"),
            _ => return respond(client, 404, "text/plain", b"Fichier absent"),
        };
        respond(client, 200, mime, &std::fs::read(dist.join(file))?)
    }
}
fn read_exact(
    client: &mut TcpStream,
    mut bytes: &mut [u8],
    deadline: std::time::Instant,
) -> Result<()> {
    while !bytes.is_empty() {
        let remaining = deadline
            .checked_duration_since(std::time::Instant::now())
            .context("Délai local dépassé")?;
        client.set_read_timeout(Some(remaining))?;
        let n = client.read(bytes)?;
        ensure!(n > 0, "Requête incomplète");
        bytes = &mut bytes[n..];
    }
    Ok(())
}
fn respond(client: &mut TcpStream, status: u16, mime: &str, body: &[u8]) -> Result<()> {
    write!(
        client,
        "HTTP/1.1 {status} {}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'\r\n\r\n",
        if status == 200 { "OK" } else { "Rejected" },
        body.len()
    )?;
    client.write_all(body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Server) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("data");
        database::initialize(&root, None).unwrap();
        let dist = tmp.path().join("dist");
        std::fs::create_dir(&dist).unwrap();
        for file in [
            "index.html",
            "app.js",
            "gachascribe_web.js",
            "gachascribe_web_bg.wasm",
        ] {
            std::fs::write(dist.join(file), b"fixture static content").unwrap();
        }
        let server = Server::start_at(root, dist).unwrap();
        (tmp, server)
    }
    fn call(
        server: &Server,
        method: &str,
        path: &str,
        auth: bool,
        extra: &str,
        body: &str,
    ) -> String {
        let (url, token) = server.url.split_once('#').unwrap();
        let host = url.trim_start_matches("http://").trim_end_matches('/');
        let mut client = TcpStream::connect(host).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let authorization = if auth {
            format!("Authorization: Bearer {token}\r\n")
        } else {
            String::new()
        };
        write!(client,"{method} {path} HTTP/1.1\r\nHost: {host}\r\n{authorization}Content-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n{body}",body.len()).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        reply
    }
    #[test]
    fn local_capability_origin_static_boundaries_and_persistent_dictionary() {
        let (tmp, server) = fixture();
        assert!(server.url.starts_with("http://127.0.0.1:"));
        assert!(call(&server, "GET", "/api/library", false, "", "").starts_with("HTTP/1.1 403"));
        assert!(
            call(
                &server,
                "GET",
                "/api/library",
                true,
                "Origin: https://external.example\r\n",
                ""
            )
            .starts_with("HTTP/1.1 400")
        );
        assert!(
            call(
                &server,
                "GET",
                "/api/library",
                true,
                "Sec-Fetch-Site: cross-site\r\n",
                ""
            )
            .starts_with("HTTP/1.1 400")
        );
        assert!(
            call(
                &server,
                "GET",
                "/api/library",
                true,
                "Host: attacker\r\n",
                ""
            )
            .starts_with("HTTP/1.1 400")
        );
        assert!(
            call(&server, "GET", "/../settings.json", false, "", "").starts_with("HTTP/1.1 404")
        );
        let html = call(&server, "GET", "/", false, "", "");
        assert!(html.starts_with("HTTP/1.1 200"));
        assert!(html.contains("X-Frame-Options: DENY"));
        assert!(html.contains("Referrer-Policy: no-referrer"));
        let reply = call(&server, "GET", "/api/library", true, "", "");
        let lib: gachascribe_domain::Library =
            serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(lib.phrases.len(), 20);
        let phrase = lib
            .phrases
            .iter()
            .find(|p| !p.entry.vocabulary.is_empty())
            .unwrap();
        let raw = serde_json::to_string(&gachascribe_domain::SaveWord {
            phrase_id: phrase.id.clone(),
            position: 0,
            vocabulary: false,
        })
        .unwrap();
        assert!(
            call(&server, "POST", "/api/dictionary", true, "", &raw).starts_with("HTTP/1.1 400")
        );
        let raw = serde_json::to_string(&gachascribe_domain::SaveWord {
            phrase_id: phrase.id.clone(),
            position: 0,
            vocabulary: true,
        })
        .unwrap();
        assert!(
            call(&server, "POST", "/api/dictionary", true, "", &raw).contains("\"added\":true")
        );
        assert!(
            call(&server, "POST", "/api/dictionary", true, "", &raw).contains("\"added\":false")
        );
        let words = dictionary::Dictionary::load(&tmp.path().join("data")).unwrap();
        assert_eq!(words.words.len(), 1);
        assert_eq!(words.words[0].sources.len(), 1);
        assert!(words.words[0].sources[0].audio.as_os_str().is_empty());
        drop(server);
        let words = dictionary::Dictionary::load(&tmp.path().join("data")).unwrap();
        assert_eq!(
            words.words[0].translation,
            phrase.entry.vocabulary[0].translation
        );
    }
}
