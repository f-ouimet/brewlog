//! Maps: finding where a coffee comes from with OpenStreetMap's place search
//! (Nominatim), and drawing a small map from OpenStreetMap tiles.
//!
//! Usage policies: both services ask for an identifying User-Agent, light use
//! (one search per second at most) and caching. Brewlog searches once per
//! coffee and stores the result, caches tiles on disk for 30 days, and the
//! map shows "© OpenStreetMap contributors".

use crate::model::Coffee;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MAP_W: u32 = 768;
pub const MAP_H: u32 = 384;
pub const MIN_ZOOM: u8 = 2;
pub const MAX_ZOOM: u8 = 11;
const TILE: f64 = 256.0;
const TILE_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const USER_AGENT: &str = concat!("Brewlog/", env!("CARGO_PKG_VERSION"), " (+https://github.com/f-ouimet/brewlog)");

/// OpenStreetMap tile and search servers (overridable for tests).
pub fn tile_base() -> String {
    std::env::var("BREWLOG_TILE_URL").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "https://tile.openstreetmap.org".into())
}

pub fn search_base() -> String {
    std::env::var("BREWLOG_SEARCH_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "https://nominatim.openstreetmap.org".into())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub zoom: u8,
}

/// Searches to try, most specific first: station or farm with region and
/// country, then region and country, then country.
pub fn place_queries(c: &Coffee) -> Vec<String> {
    let join = |parts: &[&str]| -> String {
        parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
    };
    let mut out: Vec<String> = Vec::new();
    let mut push = |q: String| {
        if !q.is_empty() && !out.contains(&q) {
            out.push(q);
        }
    };
    let broad_given = !c.region.trim().is_empty() || !c.country.trim().is_empty();
    for specific in [&c.station, &c.farm] {
        if !specific.trim().is_empty() && broad_given {
            push(join(&[specific, &c.region, &c.country]));
        }
    }
    if !c.region.trim().is_empty() {
        push(join(&[&c.region, &c.country]));
    }
    push(join(&[&c.country]));
    out
}

/// Reads the first result of a Nominatim `format=jsonv2` search.
pub fn parse_search(json: &str) -> Option<Place> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let first = v.as_array()?.first()?;
    let num = |x: &serde_json::Value| -> Option<f64> {
        x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_f64())
    };
    let lat = num(first.get("lat")?)?;
    let lon = num(first.get("lon")?)?;
    let zoom = first
        .get("boundingbox")
        .and_then(|b| b.as_array())
        .and_then(|b| {
            let n: Vec<f64> = b.iter().filter_map(num).collect();
            (n.len() == 4).then(|| zoom_for_bbox(n[0], n[1], n[2], n[3]))
        })
        .unwrap_or(8);
    Some(Place { lat, lon, zoom })
}

/// Closest zoom at which the box (south, north, west, east) fits the map
/// with a margin, between MIN_ZOOM and MAX_ZOOM.
pub fn zoom_for_bbox(south: f64, north: f64, west: f64, east: f64) -> u8 {
    let mut best = MIN_ZOOM;
    for z in MIN_ZOOM..=MAX_ZOOM {
        let (x1, y1) = world_px(north, west, z);
        let (x2, y2) = world_px(south, east, z);
        if (x2 - x1).abs() <= MAP_W as f64 * 0.8 && (y2 - y1).abs() <= MAP_H as f64 * 0.8 {
            best = z;
        } else {
            break;
        }
    }
    best
}

/// Web-Mercator pixel position of a point at zoom `z` (256-px tiles).
pub fn world_px(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let n = TILE * f64::from(1u32 << z);
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

/// A tile to draw, and where its top-left corner goes in the map image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRef {
    pub z: u8,
    pub x: u32,
    pub y: u32,
    pub dst_x: i64,
    pub dst_y: i64,
}

/// Tiles covering a `w`×`h` image centred on (lat, lon).
pub fn tiles_for_view(lat: f64, lon: f64, z: u8, w: u32, h: u32) -> Vec<TileRef> {
    let n = 1i64 << z;
    let (cx, cy) = world_px(lat, lon, z);
    let left = cx - f64::from(w) / 2.0;
    let top = cy - f64::from(h) / 2.0;
    let tx0 = (left / TILE).floor() as i64;
    let tx1 = ((left + f64::from(w) - 1.0) / TILE).floor() as i64;
    let ty0 = ((top / TILE).floor() as i64).max(0);
    let ty1 = (((top + f64::from(h) - 1.0) / TILE).floor() as i64).min(n - 1);
    let mut out = Vec::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            out.push(TileRef {
                z,
                x: tx.rem_euclid(n) as u32,
                y: ty as u32,
                dst_x: (tx as f64 * TILE - left).round() as i64,
                dst_y: (ty as f64 * TILE - top).round() as i64,
            });
        }
    }
    out
}

pub fn tile_path(cache: &Path, z: u8, x: u32, y: u32) -> PathBuf {
    cache.join(z.to_string()).join(x.to_string()).join(format!("{y}.png"))
}

/// Percent-encodes a query string value (RFC 3986 unreserved kept).
pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Link to the place on openstreetmap.org.
pub fn osm_link(lat: f64, lon: f64, zoom: u8) -> String {
    format!("https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map={zoom}/{lat:.5}/{lon:.5}")
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into()
}

/// Finds a coffee's place: tries `place_queries` in order (one per second,
/// as Nominatim asks) and returns the first match with the query that found it.
/// `Ok(None)` means nothing matched; `Err` means the search couldn't be reached.
pub fn lookup(c: &Coffee, base: &str) -> Result<Option<(Place, String)>, String> {
    let agent = agent();
    for (i, q) in place_queries(c).into_iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(1100));
        }
        let url = format!("{base}/search?format=jsonv2&limit=1&q={}", encode(&q));
        let mut resp = agent
            .get(&url)
            .header("User-Agent", USER_AGENT)
            .header("Accept-Language", "en")
            .call()
            .map_err(|e| format!("Map search unavailable ({e})"))?;
        let body = resp.body_mut().read_to_string().map_err(|e| format!("Map search failed ({e})"))?;
        if let Some(p) = parse_search(&body) {
            return Ok(Some((p, q)));
        }
    }
    Ok(None)
}

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < TILE_MAX_AGE)
}

/// Makes sure a tile is in the cache (downloading it when missing or older
/// than 30 days). A stale tile is still used when the download fails.
pub fn fetch_tile(base: &str, cache: &Path, z: u8, x: u32, y: u32) -> Result<PathBuf, String> {
    let path = tile_path(cache, z, x, y);
    if fresh(&path) {
        return Ok(path);
    }
    let download = || -> Result<(), String> {
        let mut resp = agent()
            .get(&format!("{base}/{z}/{x}/{y}.png"))
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        resp.body_mut().as_reader().take(2_000_000).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(path.parent().expect("tile path has a parent")).map_err(|e| e.to_string())?;
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    };
    match download() {
        Ok(()) => Ok(path),
        Err(_) if path.exists() => Ok(path),
        Err(e) => Err(e),
    }
}

/// An RGBA image.
pub struct MapImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn decode_png(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let px = (w * h) as usize;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..px * 4].to_vec(),
        png::ColorType::Rgb => buf[..px * 3].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..px * 2].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((w, h, rgba))
}

/// Draws a MAP_W×MAP_H map centred on (lat, lon), downloading missing tiles.
/// Tiles that can't be had are left light grey; fails only if none could.
pub fn render_map(lat: f64, lon: f64, z: u8, cache: &Path, base: &str) -> Result<MapImage, String> {
    let (w, h) = (MAP_W, MAP_H);
    let mut rgba: Vec<u8> = [0xE5, 0xE3, 0xDF, 0xFF].repeat((w * h) as usize);
    let mut drawn = 0;
    let mut last_err = String::new();
    for t in tiles_for_view(lat, lon, z, w, h) {
        let tile = match fetch_tile(base, cache, t.z, t.x, t.y) {
            Ok(path) => decode_png(&path),
            Err(e) => {
                last_err = e;
                None
            }
        };
        let Some((tw, th, px)) = tile else { continue };
        drawn += 1;
        for ty in 0..th as i64 {
            let y = t.dst_y + ty;
            if y < 0 || y >= h as i64 {
                continue;
            }
            for tx in 0..tw as i64 {
                let x = t.dst_x + tx;
                if x < 0 || x >= w as i64 {
                    continue;
                }
                let src = ((ty * tw as i64 + tx) * 4) as usize;
                let dst = ((y * w as i64 + x) * 4) as usize;
                rgba[dst..dst + 4].copy_from_slice(&px[src..src + 4]);
            }
        }
    }
    if drawn == 0 {
        return Err(if last_err.is_empty() { "No map images".into() } else { format!("Map images unavailable ({last_err})") });
    }
    Ok(MapImage { width: w, height: h, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Coffee;

    #[test]
    fn place_queries_go_from_specific_to_broad() {
        let c = Coffee { station: "Kamwangi Factory".into(), farm: "New Ngariama".into(), region: "Kirinyaga".into(), country: "Kenya".into(), ..Coffee::default() };
        assert_eq!(place_queries(&c), vec!["Kamwangi Factory, Kirinyaga, Kenya", "New Ngariama, Kirinyaga, Kenya", "Kirinyaga, Kenya", "Kenya"]);
        let c = Coffee { country: "Brazil".into(), ..Coffee::default() };
        assert_eq!(place_queries(&c), vec!["Brazil"]);
        assert!(place_queries(&Coffee::default()).is_empty());
    }

    #[test]
    fn parses_place_search_result() {
        let json = r#"[{"lat":"2.5000","lon":"-75.6000","boundingbox":["1.5","3.5","-76.6","-74.6"],"display_name":"Huila, Colombia"}]"#;
        let p = parse_search(json).unwrap();
        assert!((p.lat - 2.5).abs() < 1e-9 && (p.lon + 75.6).abs() < 1e-9);
        assert!((6..=8).contains(&p.zoom), "zoom {}", p.zoom);
        assert!(parse_search("[]").is_none());
        assert!(parse_search("not json").is_none());
    }

    #[test]
    fn zoom_fits_the_place() {
        // A country-sized box zooms out, a farm-sized box zooms in (capped).
        let country = zoom_for_bbox(-33.7, 5.3, -73.9, -34.8);
        let farm = zoom_for_bbox(2.50, 2.51, -75.61, -75.60);
        assert!(country <= 5, "country zoom {country}");
        assert_eq!(farm, MAX_ZOOM);
    }

    #[test]
    fn web_mercator_pixels() {
        let (x, y) = world_px(0.0, 0.0, 0);
        assert!((x - 128.0).abs() < 1e-9 && (y - 128.0).abs() < 1e-9);
        let (x, _) = world_px(0.0, 180.0, 1);
        assert!((x - 512.0).abs() < 1e-9);
    }

    #[test]
    fn view_covers_the_image_and_wraps_longitude() {
        let tiles = tiles_for_view(0.0, 179.9, 3, MAP_W, MAP_H);
        let n = 1 << 3;
        assert!(tiles.iter().all(|t| t.x < n && t.y < n));
        assert!(tiles.iter().any(|t| t.x == 0), "should wrap past 180°");
        // Every image pixel is covered by some tile.
        for (px, py) in [(0, 0), (MAP_W as i64 - 1, MAP_H as i64 - 1), (MAP_W as i64 / 2, MAP_H as i64 / 2)] {
            assert!(tiles.iter().any(|t| t.dst_x <= px && px < t.dst_x + 256 && t.dst_y <= py && py < t.dst_y + 256));
        }
    }

    #[test]
    fn query_strings_are_percent_encoded() {
        assert_eq!(encode("Elías Roa, Huila & co"), "El%C3%ADas%20Roa%2C%20Huila%20%26%20co");
    }

    #[test]
    fn osm_link_points_at_the_marker() {
        assert_eq!(osm_link(2.5, -75.6, 8), "https://www.openstreetmap.org/?mlat=2.50000&mlon=-75.60000#map=8/2.50000/-75.60000");
    }

    #[test]
    fn renders_map_from_cached_tiles() {
        let dir = std::env::temp_dir().join(format!("brewlog-tiles-{}", crate::model::new_id()));
        // Fill the cache with solid tiles: the tile under the centre is red, others blue.
        let (lat, lon, z) = (10.0, 20.0, 4);
        let (cx, cy) = world_px(lat, lon, z);
        let (center_x, center_y) = ((cx / 256.0) as u32, (cy / 256.0) as u32);
        for t in tiles_for_view(lat, lon, z, MAP_W, MAP_H) {
            let color = if (t.x, t.y) == (center_x, center_y) { [255, 0, 0] } else { [0, 0, 255] };
            write_test_tile(&tile_path(&dir, t.z, t.x, t.y), color);
        }
        let img = render_map(lat, lon, z, &dir, "http://127.0.0.1:9/unused").unwrap();
        assert_eq!((img.width, img.height), (MAP_W, MAP_H));
        let i = ((MAP_H / 2 * MAP_W + MAP_W / 2) * 4) as usize;
        assert_eq!(&img.rgba[i..i + 4], &[255, 0, 0, 255]);
    }

    fn write_test_tile(path: &std::path::Path, rgb: [u8; 3]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(path).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), 256, 256);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let data: Vec<u8> = (0..256 * 256).flat_map(|_| rgb).collect();
        w.write_image_data(&data).unwrap();
    }
}
