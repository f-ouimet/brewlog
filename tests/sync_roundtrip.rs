use brewlog::merge::merge;
use brewlog::model::{Brew, Coffee, Journal};
use brewlog::sync::{SyncServer, ping, sync_with, sync_with_stats};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn sorted(mut j: Journal) -> Journal {
    j.coffees.sort_by(|a, b| a.id.cmp(&b.id));
    j.brews.sort_by(|a, b| a.id.cmp(&b.id));
    j
}

struct Host {
    server: Option<SyncServer>,
    journal: Arc<Mutex<Journal>>,
    changes: Arc<AtomicUsize>,
    addr: String,
}

fn host(journal: Journal) -> Host {
    let port = free_port();
    let journal = Arc::new(Mutex::new(journal));
    let changes = Arc::new(AtomicUsize::new(0));
    let c = changes.clone();
    let server = SyncServer::start(port, "123456".into(), journal.clone(), Box::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
    }))
    .unwrap();
    Host { server: Some(server), journal, changes, addr: format!("127.0.0.1:{port}") }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(s) = self.server.take() {
            s.stop();
        }
    }
}

#[test]
fn sync_exchanges_records_both_ways() {
    let mut server_j = Journal::default();
    server_j.upsert_coffee(Coffee { roaster: "Desktop roaster".into(), ..Coffee::default() });
    let h = host(server_j);

    let mut phone = Journal::default();
    let c = phone.upsert_coffee(Coffee { roaster: "Phone roaster".into(), ..Coffee::default() });
    phone.upsert_brew(Brew { coffee_id: c, score: Some(8.0), ..Brew::default() });

    let merged = sync_with(&h.addr, "123456", &phone).unwrap();
    merge(&mut phone, &merged);

    let server_now = h.journal.lock().unwrap().clone();
    assert_eq!(server_now.coffees.len(), 2);
    assert_eq!(server_now.brews.len(), 1);
    assert_eq!(sorted(phone), sorted(server_now));
}

#[test]
fn wrong_code_is_rejected() {
    let h = host(Journal::default());
    let err = sync_with(&h.addr, "000000", &Journal::default()).unwrap_err();
    assert_eq!(err, "Wrong pairing code");
}

#[test]
fn unreachable_host_fails_fast_with_message() {
    let port = free_port();
    let start = Instant::now();
    let err = sync_with(&format!("127.0.0.1:{port}"), "123456", &Journal::default()).unwrap_err();
    assert!(err.contains("Can't reach"), "{err}");
    assert!(start.elapsed() < Duration::from_secs(11));
}

#[test]
fn on_change_fires_only_when_something_changed() {
    let h = host(Journal::default());
    let mut phone = Journal::default();
    phone.upsert_coffee(Coffee::default());
    let merged = sync_with(&h.addr, "123456", &phone).unwrap();
    merge(&mut phone, &merged);
    assert_eq!(h.changes.load(Ordering::SeqCst), 1);
    sync_with(&h.addr, "123456", &phone).unwrap();
    assert_eq!(h.changes.load(Ordering::SeqCst), 1);
}

#[test]
fn ping_reaches_host() {
    let h = host(Journal::default());
    assert!(ping(&h.addr).is_ok());
    assert!(ping(&format!("127.0.0.1:{}", free_port())).unwrap_err().contains("Can't reach"));
}

#[test]
fn host_reports_what_it_received() {
    let h = host(Journal::default());
    let mut phone = Journal::default();
    let c = phone.upsert_coffee(Coffee::default());
    phone.upsert_brew(Brew { coffee_id: c, ..Brew::default() });
    let r = sync_with_stats(&h.addr, "123456", &phone).unwrap();
    assert_eq!(r.sent.added, 2);
    assert_eq!(r.journal.coffees.len(), 1);
    let again = sync_with_stats(&h.addr, "123456", &phone).unwrap();
    assert!(!again.sent.changed());
}
