//! Wi-Fi sync between devices on the same network.
//!
//! One device hosts (usually the Linux app): it runs a small HTTP server.
//! The other (usually the phone) sends its whole journal; the host merges it,
//! saves, and replies with the merged journal, which the phone merges too.

use crate::merge::{MergeStats, merge};
use crate::model::{Journal, SCHEMA};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 8765;
const MAX_BODY: usize = 20 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

pub struct SyncServer {
    server: Arc<tiny_http::Server>,
    thread: Option<JoinHandle<()>>,
}

impl SyncServer {
    /// Starts listening on `0.0.0.0:port` in a background thread.
    /// `on_change` runs (on that thread) after a sync that changed the journal.
    pub fn start(
        port: u16,
        code: String,
        journal: Arc<Mutex<Journal>>,
        on_change: Box<dyn Fn() + Send>,
    ) -> std::io::Result<SyncServer> {
        let server = tiny_http::Server::http(("0.0.0.0", port)).map_err(std::io::Error::other)?;
        let server = Arc::new(server);
        let s = server.clone();
        let thread = std::thread::spawn(move || {
            for req in s.incoming_requests() {
                handle(req, &code, &journal, on_change.as_ref());
            }
        });
        Ok(SyncServer { server, thread: Some(thread) })
    }

    pub fn stop(mut self) {
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn json_response(status: u16, body: String) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let header = tiny_http::Header::from_bytes("Content-Type", "application/json").expect("static header");
    tiny_http::Response::from_string(body).with_status_code(status).with_header(header)
}

fn handle(mut req: tiny_http::Request, code: &str, journal: &Mutex<Journal>, on_change: &dyn Fn()) {
    let path = req.url().split('?').next().unwrap_or("").to_string();
    let resp = match (req.method(), path.as_str()) {
        (tiny_http::Method::Get, "/api/ping") => {
            json_response(200, format!("{{\"app\":\"brewlog\",\"schema\":{SCHEMA}}}"))
        }
        (tiny_http::Method::Post, "/api/sync") => {
            let expected = format!("Bearer {code}");
            let authorized = req
                .headers()
                .iter()
                .any(|h| h.field.equiv("Authorization") && h.value.as_str() == expected);
            if !authorized {
                json_response(401, "{\"error\":\"wrong pairing code\"}".into())
            } else if req.body_length().is_some_and(|n| n > MAX_BODY) {
                json_response(413, "{\"error\":\"too large\"}".into())
            } else {
                let mut body = String::new();
                let read = req.as_reader().take(MAX_BODY as u64 + 1).read_to_string(&mut body);
                match read.ok().and_then(|_| serde_json::from_str::<Journal>(&body).ok()) {
                    None if body.len() > MAX_BODY => json_response(413, "{\"error\":\"too large\"}".into()),
                    None => json_response(400, "{\"error\":\"not a brewlog journal\"}".into()),
                    Some(incoming) => {
                        let (stats, merged) = {
                            let mut j = journal.lock().unwrap_or_else(|e| e.into_inner());
                            let stats = merge(&mut j, &incoming);
                            (stats, serde_json::to_string(&*j).unwrap_or_default())
                        };
                        if stats.changed() {
                            on_change();
                        }
                        let header = format!("{},{}", stats.added, stats.updated);
                        json_response(200, merged).with_header(
                            tiny_http::Header::from_bytes("X-Brewlog-Merged", header).expect("ascii header"),
                        )
                    }
                }
            }
        }
        _ => json_response(404, "{\"error\":\"not found\"}".into()),
    };
    let _ = req.respond(resp);
}

/// `"192.168.1.20"` → `"192.168.1.20:8765"`; strips `http://` and slashes.
pub fn normalize_addr(addr: &str) -> String {
    let a = addr.trim().trim_start_matches("http://").trim_end_matches('/');
    if a.contains(':') { a.to_string() } else { format!("{a}:{DEFAULT_PORT}") }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

fn unreachable(addr: &str) -> String {
    format!("Can't reach {addr}. Is Brewlog open there with phone sync on?")
}

/// What a sync returned: the host's merged journal, and what the host took from us.
pub struct SyncResult {
    pub journal: Journal,
    pub sent: MergeStats,
}

/// Sends `local` to the host and returns the host's merged journal.
/// The caller merges the result into its own journal and saves.
pub fn sync_with(addr: &str, code: &str, local: &Journal) -> Result<Journal, String> {
    sync_with_stats(addr, code, local).map(|r| r.journal)
}

/// Like [`sync_with`], also reporting how many of our records the host added or updated.
pub fn sync_with_stats(addr: &str, code: &str, local: &Journal) -> Result<SyncResult, String> {
    let addr = normalize_addr(addr);
    let mut resp = agent()
        .post(&format!("http://{addr}/api/sync"))
        .header("Authorization", &format!("Bearer {}", code.trim()))
        .send_json(local)
        .map_err(|_| unreachable(&addr))?;
    match resp.status().as_u16() {
        200 => {
            let sent = resp
                .headers()
                .get("X-Brewlog-Merged")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split_once(','))
                .map(|(a, u)| MergeStats { added: a.trim().parse().unwrap_or(0), updated: u.trim().parse().unwrap_or(0) })
                .unwrap_or_default();
            let journal = resp
                .body_mut()
                .with_config()
                .limit(MAX_BODY as u64 * 2)
                .read_json::<Journal>()
                .map_err(|_| format!("{addr} answered, but not like a Brewlog app"))?;
            Ok(SyncResult { journal, sent })
        }
        401 => Err("Wrong pairing code".into()),
        413 => Err("Journal too large to sync".into()),
        s => Err(format!("{addr} answered with error {s}")),
    }
}

/// Checks that a Brewlog host answers at `addr`.
pub fn ping(addr: &str) -> Result<(), String> {
    let addr = normalize_addr(addr);
    let mut resp = agent().get(&format!("http://{addr}/api/ping")).call().map_err(|_| unreachable(&addr))?;
    let body: serde_json::Value = resp
        .body_mut()
        .read_json()
        .map_err(|_| format!("{addr} answered, but not like a Brewlog app"))?;
    if body.get("app").and_then(|v| v.as_str()) == Some("brewlog") {
        Ok(())
    } else {
        Err(format!("{addr} answered, but not like a Brewlog app"))
    }
}

/// This device's LAN address (found without sending any packet), if online.
pub fn lan_addresses() -> Vec<String> {
    let probe = || -> Option<String> {
        let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.168.255.255:9").or_else(|_| s.connect("8.8.8.8:80")).ok()?;
        let ip = s.local_addr().ok()?.ip();
        (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
    };
    probe().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_adds_default_port() {
        assert_eq!(normalize_addr(" 192.168.1.20 "), "192.168.1.20:8765");
        assert_eq!(normalize_addr("http://10.0.0.2:9000/"), "10.0.0.2:9000");
    }
}
