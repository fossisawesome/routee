//! Artifacts: pages the agent made, shown beside the chat with their scripts running.
//!
//! They are served from memory by a small server on loopback. To Tauri that is an outside website,
//! so it refuses every routee command from them. Never move them to a custom URI scheme or the asset
//! protocol: Tauri counts those as the app itself.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Pages kept at once; the oldest goes first.
const KEEP: usize = 20;

/// No network, no forms, an origin of its own: also sent as `sandbox`, so the page stays walled even
/// if something opens its address outside routee's frame.
const CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; \
    style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; \
    connect-src 'none'; form-action 'none'; base-uri 'none'";

struct Page {
    token: String,
    mime: &'static str,
    body: String,
}

type Pages = Arc<Mutex<VecDeque<Page>>>;

#[derive(Default)]
pub struct Server {
    pages: Pages,
    port: tokio::sync::OnceCell<u16>,
}

impl Server {
    /// Keeps `content` and returns the address it can be framed from.
    pub async fn publish(&self, kind: &str, content: String) -> anyhow::Result<String> {
        let mime = match kind {
            "html" => "text/html; charset=utf-8",
            "svg" => "image/svg+xml; charset=utf-8",
            _ => anyhow::bail!("{kind} artifacts aren't served"),
        };
        anyhow::ensure!(content.len() <= MAX_BYTES, "too big to preview (over 2 MB)");
        let port = *self.port.get_or_try_init(|| listen(self.pages.clone())).await?;
        let mut pages = self.pages.lock().unwrap();
        // The same page again keeps its address, so its frame isn't reloaded.
        let token = match pages.iter().position(|p| p.mime == mime && p.body == content) {
            Some(i) => {
                let page = pages.remove(i).unwrap();
                let token = page.token.clone();
                pages.push_back(page);
                token
            }
            None => {
                let token = uuid::Uuid::new_v4().simple().to_string();
                pages.push_back(Page { token: token.clone(), mime, body: content });
                if pages.len() > KEEP {
                    pages.pop_front();
                }
                token
            }
        };
        Ok(format!("http://127.0.0.1:{port}/{token}"))
    }
}

async fn listen(pages: Pages) -> anyhow::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let pages = pages.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(10), answer(stream, port, pages)).await;
            });
        }
    });
    Ok(port)
}

async fn answer(mut stream: TcpStream, port: u16, pages: Pages) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await?;
        if n == 0 || head.len() > 8 * 1024 {
            return Ok(());
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let reply = reply(&String::from_utf8_lossy(&head), port, &pages.lock().unwrap());
    stream.write_all(&reply).await?;
    stream.shutdown().await
}

fn reply(head: &str, port: u16, pages: &VecDeque<Page>) -> Vec<u8> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    // A site that points its own name at 127.0.0.1 sends that name here, not this one.
    let host = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("host"))
        .map(|(_, v)| v.trim());
    let page = (method == "GET" && host == Some(format!("127.0.0.1:{port}").as_str()))
        .then(|| pages.iter().find(|p| path.strip_prefix('/') == Some(p.token.as_str())))
        .flatten();
    let Some(page) = page else {
        return b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
    };
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nContent-Security-Policy: {CSP}\r\n\
         X-Content-Type-Options: nosniff\r\nX-DNS-Prefetch-Control: off\r\nReferrer-Policy: no-referrer\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        page.mime,
        page.body.len(),
    )
    .into_bytes();
    out.extend_from_slice(page.body.as_bytes());
    out
}

/// An `.html`, `.svg` or `.md` file inside the chat's folder.
pub fn read_file(cwd: &str, path: &str) -> anyhow::Result<String> {
    anyhow::ensure!(!cwd.is_empty(), "this chat has no folder");
    // Resolved first, so neither `..` nor a link can step outside.
    let root = std::fs::canonicalize(cwd)?;
    let file = std::fs::canonicalize(crate::agent_tools::resolve(cwd, path))?;
    anyhow::ensure!(file.starts_with(&root), "that file is outside this chat's folder");
    let kind = Path::new(&file).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    anyhow::ensure!(matches!(kind.as_str(), "html" | "svg" | "md"), "only .html, .svg and .md files open here");
    anyhow::ensure!(std::fs::metadata(&file)?.len() <= MAX_BYTES as u64, "too big to preview (over 2 MB)");
    Ok(std::fs::read_to_string(file)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> VecDeque<Page> {
        VecDeque::from([Page { token: "abc".into(), mime: "text/html; charset=utf-8", body: "<p>hi</p>".into() }])
    }

    fn ask(request: &str) -> String {
        String::from_utf8(reply(request, 5000, &pages())).unwrap()
    }

    #[test]
    fn serves_a_page_walled_in() {
        let r = ask("GET /abc HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
        assert!(r.ends_with("<p>hi</p>"));
        for part in ["sandbox allow-scripts;", "default-src 'none'", "connect-src 'none'", "form-action 'none'"] {
            assert!(r.contains(part), "{part}");
        }
        assert!(!r.contains("allow-same-origin") && !r.contains("Access-Control"));
    }

    #[test]
    fn anything_else_gets_nothing() {
        for request in [
            "GET /abc HTTP/1.1\r\nHost: evil.test:5000\r\n\r\n",
            "GET /abc HTTP/1.1\r\nHost: localhost:5000\r\n\r\n",
            "GET /abc HTTP/1.1\r\n\r\n",
            "POST /abc HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n",
            "GET /abd HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n",
        ] {
            let r = ask(request);
            assert!(r.starts_with("HTTP/1.1 404") && !r.contains("hi"), "{request}: {r}");
        }
    }

    #[tokio::test]
    async fn a_published_page_comes_back_over_the_socket_at_one_address() {
        let server = Server::default();
        let url = server.publish("html", "<p>over the wire</p>".into()).await.unwrap();
        assert_eq!(server.publish("html", "<p>over the wire</p>".into()).await.unwrap(), url);
        let (host, token) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut s = TcpStream::connect(host).await.unwrap();
        s.write_all(format!("GET /{token} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).await.unwrap();
        let mut got = String::new();
        s.read_to_string(&mut got).await.unwrap();
        assert!(got.ends_with("<p>over the wire</p>"), "{got}");
        assert!(server.publish("md", "x".into()).await.is_err());
        assert!(server.publish("html", "x".repeat(MAX_BYTES + 1)).await.is_err());
    }

    #[test]
    fn reads_only_small_documents_inside_the_folder() {
        let base = std::env::temp_dir().join(format!("routee-artifact-{}", uuid::Uuid::new_v4()));
        let project = base.join("project");
        std::fs::create_dir_all(project.join("sub")).unwrap();
        std::fs::write(project.join("sub/a.html"), "<p>a</p>").unwrap();
        std::fs::write(project.join("key.txt"), "secret").unwrap();
        std::fs::write(project.join("big.md"), "x".repeat(MAX_BYTES + 1)).unwrap();
        std::fs::write(base.join("outside.html"), "no").unwrap();
        let cwd = project.to_str().unwrap();

        assert_eq!(read_file(cwd, "sub/a.html").unwrap(), "<p>a</p>");
        assert!(read_file(cwd, "../outside.html").is_err());
        assert!(read_file(cwd, base.join("outside.html").to_str().unwrap()).is_err());
        assert!(read_file(cwd, "key.txt").is_err());
        assert!(read_file(cwd, "big.md").is_err());
        assert!(read_file("", "sub/a.html").is_err());
        let _ = std::fs::remove_dir_all(base);
    }
}
