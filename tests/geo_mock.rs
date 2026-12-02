//! Map search and tile downloads against a fake OpenStreetMap server.
use brewlog::geo::{fetch_tile, lookup, render_map};
use brewlog::model::Coffee;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Fake {
    base: String,
    tile_hits: Arc<AtomicUsize>,
    queries: Arc<Mutex<Vec<String>>>,
    agents: Arc<Mutex<Vec<String>>>,
}

fn png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 256, 256);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&vec![120u8; 256 * 256 * 3]).unwrap();
    }
    out
}

/// Answers only the search "Huila, Colombia"; serves every tile.
fn fake_server() -> Fake {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let tile_hits = Arc::new(AtomicUsize::new(0));
    let queries = Arc::new(Mutex::new(Vec::new()));
    let agents = Arc::new(Mutex::new(Vec::new()));
    let (t, q, a) = (tile_hits.clone(), queries.clone(), agents.clone());
    let tile = png_bytes();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let url = req.url().to_string();
            if let Some(h) = req.headers().iter().find(|h| h.field.equiv("User-Agent")) {
                a.lock().unwrap().push(h.value.to_string());
            }
            let resp = if url.starts_with("/search") {
                q.lock().unwrap().push(url.clone());
                let body = if url.ends_with("q=Huila%2C%20Colombia") {
                    r#"[{"lat":"2.5","lon":"-75.6","boundingbox":["1.5","3.5","-76.6","-74.6"]}]"#
                } else {
                    "[]"
                };
                tiny_http::Response::from_data(body.as_bytes().to_vec())
            } else {
                t.fetch_add(1, Ordering::SeqCst);
                tiny_http::Response::from_data(tile.clone())
            };
            let _ = req.respond(resp);
        }
    });
    Fake { base, tile_hits, queries, agents }
}

#[test]
fn lookup_falls_back_to_broader_places_and_identifies_itself() {
    let f = fake_server();
    let c = Coffee { farm: "Finca Nowhere".into(), region: "Huila".into(), country: "Colombia".into(), ..Coffee::default() };
    let (place, query) = lookup(&c, &f.base).unwrap().expect("found");
    assert_eq!(query, "Huila, Colombia");
    assert!((place.lat - 2.5).abs() < 1e-9);
    assert_eq!(f.queries.lock().unwrap().len(), 2, "farm first, then region");
    assert!(f.agents.lock().unwrap().iter().all(|a| a.starts_with("Brewlog/")));
}

#[test]
fn lookup_reports_no_match() {
    let f = fake_server();
    let c = Coffee { country: "Atlantis".into(), ..Coffee::default() };
    assert_eq!(lookup(&c, &f.base).unwrap(), None);
}

#[test]
fn lookup_unreachable_is_an_error() {
    let c = Coffee { country: "Kenya".into(), ..Coffee::default() };
    assert!(lookup(&c, "http://127.0.0.1:9").is_err());
}

#[test]
fn tiles_are_downloaded_once_then_cached() {
    let f = fake_server();
    let cache = std::env::temp_dir().join(format!("brewlog-cache-{}", brewlog::model::new_id()));
    let p = fetch_tile(&f.base, &cache, 5, 9, 15).unwrap();
    assert!(p.ends_with("5/9/15.png") && p.exists());
    fetch_tile(&f.base, &cache, 5, 9, 15).unwrap();
    assert_eq!(f.tile_hits.load(Ordering::SeqCst), 1);
    let img = render_map(2.5, -75.6, 7, &cache, &f.base).unwrap();
    assert_eq!(img.rgba[0..4], [120, 120, 120, 255]);
}

#[test]
fn map_fails_cleanly_offline() {
    let cache = std::env::temp_dir().join(format!("brewlog-cache-{}", brewlog::model::new_id()));
    assert!(render_map(2.5, -75.6, 7, &cache, "http://127.0.0.1:9").is_err());
}
