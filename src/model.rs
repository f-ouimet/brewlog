//! Core data types: coffees (one per bag), brews, and the journal holding both.
//! Also the small parsing/formatting helpers shared by the UI and exports.

use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 1;

/// A coffee: one bag from one roaster. Holds the "About" section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Coffee {
    pub id: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted: bool,
    pub roaster: String,
    pub name: String,
    pub variety: String,
    /// Person or estate behind the coffee.
    pub producer: String,
    /// Cooperative or farm.
    pub farm: String,
    /// Washing station / mill.
    pub station: String,
    pub country: String,
    /// Region within the country (terroir).
    pub region: String,
    /// Altitude in metres, as written: "1900" or "1800-2100".
    pub altitude: String,
    /// When it was harvested, as written: "Dec 2025", "2025/26".
    pub harvest: String,
    /// Green-bean density in g/L.
    pub density_gl: Option<f64>,
    /// Green-bean moisture (humidity) in %.
    pub moisture_pct: Option<f64>,
    /// Map location (WGS84), found by the place search or typed in.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// Map zoom level for that location (higher = closer).
    pub map_zoom: Option<u8>,
    /// Where the location came from: the place-search query that found it,
    /// "manual", or "none: <query>" when the search found nothing.
    pub location_source: String,
    pub process: String,
    /// 1 (light) to 10 (dark).
    pub roast_level: u8,
    /// `YYYY-MM-DD`.
    pub roast_date: Option<String>,
    pub advertised_notes: String,
}

impl Default for Coffee {
    fn default() -> Self {
        Coffee {
            id: String::new(),
            created_at: 0,
            updated_at: 0,
            deleted: false,
            roaster: String::new(),
            name: String::new(),
            variety: String::new(),
            producer: String::new(),
            farm: String::new(),
            station: String::new(),
            country: String::new(),
            region: String::new(),
            altitude: String::new(),
            harvest: String::new(),
            density_gl: None,
            moisture_pct: None,
            lat: None,
            lon: None,
            map_zoom: None,
            location_source: String::new(),
            process: String::new(),
            roast_level: 5,
            roast_date: None,
            advertised_notes: String::new(),
        }
    }
}

impl Coffee {
    /// Display name: bag name, else "<producer, farm or station> <variety>",
    /// else "<roaster> coffee".
    pub fn title(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.to_string();
        }
        let origin = [&self.producer, &self.farm, &self.station]
            .into_iter()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
            .unwrap_or("");
        let pv = format!("{origin} {}", self.variety.trim());
        let pv = pv.trim();
        if !pv.is_empty() {
            return pv.to_string();
        }
        if !self.roaster.trim().is_empty() {
            return format!("{} coffee", self.roaster.trim());
        }
        "Unnamed coffee".to_string()
    }
}

impl Coffee {
    /// The coffee's varieties: one, or several for blends ("Bourbon, Caturra").
    pub fn varieties(&self) -> Vec<String> {
        split_varieties(&self.variety)
    }
}

/// "1800-2100" → "1800–2100 m", "1900" → "1900 m"; text with units is kept.
pub fn fmt_altitude(a: &str) -> String {
    let t = a.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.chars().any(|c| c.is_alphabetic()) {
        return t.to_string();
    }
    let parts: Vec<&str> = t.split(['-', '–']).map(str::trim).filter(|p| !p.is_empty()).collect();
    format!("{} m", parts.join("–"))
}

/// Splits "Bourbon, Caturra / SL28" into its varieties. Separators: , / + &
pub fn split_varieties(s: &str) -> Vec<String> {
    s.split([',', '/', '+', '&'])
        .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|v| !v.is_empty())
        .collect()
}

/// Joins varieties as "Bourbon, Caturra", trimming and dropping repeats.
pub fn join_varieties(varieties: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    for v in varieties.iter().flat_map(|v| split_varieties(v)) {
        if !out.iter().any(|o| group_key(o) == group_key(&v)) {
            out.push(v);
        }
    }
    out.join(", ")
}

/// One pour: how much water, starting when (seconds from the start).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrewStep {
    pub water_ml: Option<f64>,
    pub at_s: Option<u32>,
}

/// "50 ml at 0:00 · 100 ml at 0:45".
pub fn fmt_steps(steps: &[BrewStep]) -> String {
    steps
        .iter()
        .map(|st| match (st.water_ml, st.at_s) {
            (Some(_), Some(_)) => format!("{} ml at {}", fmt_num(st.water_ml), fmt_time(st.at_s)),
            (Some(_), None) => format!("{} ml", fmt_num(st.water_ml)),
            (None, Some(_)) => format!("at {}", fmt_time(st.at_s)),
            (None, None) => String::new(),
        })
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// One brew of a coffee, with its recipe and tasting.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Brew {
    pub id: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted: bool,
    pub coffee_id: String,
    /// Epoch milliseconds.
    pub brewed_at: i64,
    pub method: String,
    pub grinder: String,
    pub grind_clicks: Option<f64>,
    pub coffee_g: Option<f64>,
    pub water_temp_c: Option<f64>,
    pub water_ml: Option<f64>,
    pub brew_time_s: Option<u32>,
    /// Pour schedule, in order.
    pub steps: Vec<BrewStep>,
    pub my_notes: String,
    /// -5 (acidic/sour) … 0 (balanced) … +5 (bitter).
    pub acid_bitter: i8,
    /// -5 (weak) … 0 (just right) … +5 (strong).
    pub strength: i8,
    /// 0-10 in 0.5 steps; `None` = not scored.
    pub score: Option<f64>,
}

impl Brew {
    /// Water per gram of coffee (the x in 1:x).
    pub fn ratio(&self) -> Option<f64> {
        match (self.coffee_g, self.water_ml) {
            (Some(c), Some(w)) if c > 0.0 && w > 0.0 => Some(w / c),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    pub schema: u32,
    #[serde(default)]
    pub coffees: Vec<Coffee>,
    #[serde(default)]
    pub brews: Vec<Brew>,
}

impl Default for Journal {
    fn default() -> Self {
        Journal { schema: SCHEMA, coffees: Vec::new(), brews: Vec::new() }
    }
}

impl Journal {
    pub fn live_coffees(&self) -> impl Iterator<Item = &Coffee> {
        self.coffees.iter().filter(|c| !c.deleted)
    }

    pub fn live_brews(&self) -> impl Iterator<Item = &Brew> {
        let live: std::collections::HashSet<&str> =
            self.live_coffees().map(|c| c.id.as_str()).collect();
        self.brews.iter().filter(move |b| !b.deleted && live.contains(b.coffee_id.as_str()))
    }

    pub fn coffee(&self, id: &str) -> Option<&Coffee> {
        self.live_coffees().find(|c| c.id == id)
    }

    pub fn brew(&self, id: &str) -> Option<&Brew> {
        self.live_brews().find(|b| b.id == id)
    }

    /// Live brews of a coffee, newest first.
    pub fn brews_of(&self, coffee_id: &str) -> Vec<&Brew> {
        let mut v: Vec<&Brew> = self.live_brews().filter(|b| b.coffee_id == coffee_id).collect();
        v.sort_by(|a, b| b.brewed_at.cmp(&a.brewed_at).then_with(|| b.created_at.cmp(&a.created_at)));
        v
    }

    /// Insert or replace by id; assigns an id when empty. Returns the id.
    pub fn upsert_coffee(&mut self, mut c: Coffee) -> String {
        let now = now_ms();
        if c.id.is_empty() {
            c.id = new_id();
        }
        let id = c.id.clone();
        match self.coffees.iter_mut().find(|x| x.id == c.id) {
            Some(existing) => {
                c.created_at = existing.created_at;
                c.updated_at = now.max(existing.updated_at + 1);
                *existing = c;
            }
            None => {
                c.created_at = now;
                c.updated_at = now;
                self.coffees.push(c);
            }
        }
        id
    }

    /// Insert or replace by id; assigns an id when empty. Returns the id.
    pub fn upsert_brew(&mut self, mut b: Brew) -> String {
        let now = now_ms();
        if b.id.is_empty() {
            b.id = new_id();
        }
        if b.brewed_at == 0 {
            b.brewed_at = now;
        }
        let id = b.id.clone();
        match self.brews.iter_mut().find(|x| x.id == b.id) {
            Some(existing) => {
                b.created_at = existing.created_at;
                b.updated_at = now.max(existing.updated_at + 1);
                *existing = b;
            }
            None => {
                b.created_at = now;
                b.updated_at = now;
                self.brews.push(b);
            }
        }
        id
    }

    /// Tombstone a coffee and all its brews.
    pub fn delete_coffee(&mut self, id: &str) {
        let now = now_ms();
        for c in self.coffees.iter_mut().filter(|c| c.id == id && !c.deleted) {
            c.deleted = true;
            c.updated_at = now.max(c.updated_at + 1);
        }
        for b in self.brews.iter_mut().filter(|b| b.coffee_id == id && !b.deleted) {
            b.deleted = true;
            b.updated_at = now.max(b.updated_at + 1);
        }
    }

    pub fn delete_brew(&mut self, id: &str) {
        let now = now_ms();
        for b in self.brews.iter_mut().filter(|b| b.id == id && !b.deleted) {
            b.deleted = true;
            b.updated_at = now.max(b.updated_at + 1);
        }
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Key used to group free-text values: trimmed, single spaces, lower case.
pub fn group_key(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Parses a number typed by the user. Accepts `,` or `.` as decimal separator.
pub fn parse_num(s: &str) -> Result<Option<f64>, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(None);
    }
    match t.replace(',', ".").parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(Some(v)),
        _ => Err(format!("\"{t}\" is not a number")),
    }
}

/// Parses a brew time typed as `m:ss` or as plain seconds.
pub fn parse_time(s: &str) -> Result<Option<u32>, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let bad = || format!("\"{t}\" is not a time (use m:ss, like 2:45)");
    match t.split_once(':') {
        Some((m, sec)) => {
            let m: u32 = m.trim().parse().map_err(|_| bad())?;
            let sec: u32 = sec.trim().parse().map_err(|_| bad())?;
            if sec >= 60 {
                return Err(bad());
            }
            Ok(Some(m * 60 + sec))
        }
        None => t.parse::<u32>().map(Some).map_err(|_| bad()),
    }
}

pub fn fmt_time(s: Option<u32>) -> String {
    match s {
        Some(s) => format!("{}:{:02}", s / 60, s % 60),
        None => String::new(),
    }
}

/// Formats an optional number without a trailing `.0`.
pub fn fmt_num(v: Option<f64>) -> String {
    match v {
        None => String::new(),
        Some(v) if v.fract() == 0.0 => format!("{v:.0}"),
        Some(v) => {
            let s = format!("{v:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }
}

pub fn fmt_ratio(r: Option<f64>) -> String {
    match r {
        Some(r) => format!("1:{r:.1}"),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brew(coffee_g: Option<f64>, water_ml: Option<f64>) -> Brew {
        Brew { coffee_g, water_ml, ..Brew::default() }
    }

    #[test]
    fn parse_num_accepts_comma_decimal() {
        assert_eq!(parse_num("15,5"), Ok(Some(15.5)));
        assert_eq!(parse_num(" 94 "), Ok(Some(94.0)));
    }

    #[test]
    fn parse_num_blank_is_none() {
        assert_eq!(parse_num("  "), Ok(None));
    }

    #[test]
    fn parse_num_rejects_text() {
        assert!(parse_num("abc").is_err());
        assert!(parse_num("12g").is_err());
    }

    #[test]
    fn parse_time_accepts_mss_and_seconds() {
        assert_eq!(parse_time("2:45"), Ok(Some(165)));
        assert_eq!(parse_time("90"), Ok(Some(90)));
        assert_eq!(parse_time(""), Ok(None));
    }

    #[test]
    fn parse_time_rejects_bad_seconds() {
        assert!(parse_time("2:75").is_err());
        assert!(parse_time("x:10").is_err());
    }

    #[test]
    fn fmt_time_pads_seconds() {
        assert_eq!(fmt_time(Some(125)), "2:05");
        assert_eq!(fmt_time(None), "");
    }

    #[test]
    fn fmt_num_trims_trailing_zero() {
        assert_eq!(fmt_num(Some(15.0)), "15");
        assert_eq!(fmt_num(Some(15.5)), "15.5");
        assert_eq!(fmt_num(None), "");
    }

    #[test]
    fn ratio_formats_one_decimal() {
        assert_eq!(fmt_ratio(brew(Some(15.0), Some(250.0)).ratio()), "1:16.7");
    }

    #[test]
    fn ratio_hidden_for_zero_or_missing_dose() {
        assert_eq!(brew(Some(0.0), Some(250.0)).ratio(), None);
        assert_eq!(brew(None, Some(250.0)).ratio(), None);
        assert_eq!(brew(Some(15.0), None).ratio(), None);
        assert_eq!(fmt_ratio(None), "");
    }

    #[test]
    fn group_key_normalises_case_and_spaces() {
        assert_eq!(group_key("  Onyx   Coffee "), "onyx coffee");
        assert_eq!(group_key("ONYX"), group_key("onyx "));
    }

    #[test]
    fn title_fallbacks() {
        let mut c = Coffee { name: "Guji Hambela".into(), producer: "Ana".into(), variety: "Heirloom".into(), roaster: "Onyx".into(), ..Coffee::default() };
        assert_eq!(c.title(), "Guji Hambela");
        c.name.clear();
        assert_eq!(c.title(), "Ana Heirloom");
        c.producer.clear();
        c.variety.clear();
        assert_eq!(c.title(), "Onyx coffee");
        c.roaster.clear();
        assert_eq!(c.title(), "Unnamed coffee");
    }

    #[test]
    fn varieties_split_on_common_separators() {
        let c = Coffee { variety: "Bourbon, Caturra / SL28 + Typica & Gesha".into(), ..Coffee::default() };
        assert_eq!(c.varieties(), vec!["Bourbon", "Caturra", "SL28", "Typica", "Gesha"]);
        assert!(Coffee::default().varieties().is_empty());
    }

    #[test]
    fn join_varieties_trims_and_drops_duplicates() {
        let v = vec![" Bourbon ".to_string(), "caturra".into(), "".into(), "BOURBON".into()];
        assert_eq!(join_varieties(&v), "Bourbon, caturra");
    }

    #[test]
    fn title_falls_back_to_farm_then_station() {
        let c = Coffee { farm: "Hambela".into(), variety: "Heirloom".into(), ..Coffee::default() };
        assert_eq!(c.title(), "Hambela Heirloom");
        let c = Coffee { station: "Kamwangi".into(), ..Coffee::default() };
        assert_eq!(c.title(), "Kamwangi");
    }

    #[test]
    fn old_coffees_without_origin_fields_still_load() {
        let c: Coffee = serde_json::from_str(r#"{"id":"x","roaster":"Onyx","variety":"Gesha"}"#).unwrap();
        assert_eq!((c.farm.as_str(), c.station.as_str(), c.region.as_str()), ("", "", ""));
        assert_eq!((c.altitude.as_str(), c.harvest.as_str()), ("", ""));
        assert_eq!((c.density_gl, c.moisture_pct, c.lat, c.lon), (None, None, None, None));
    }

    #[test]
    fn altitude_reads_naturally() {
        assert_eq!(fmt_altitude("1900"), "1900 m");
        assert_eq!(fmt_altitude("1800-2100"), "1800–2100 m");
        assert_eq!(fmt_altitude(" 1800 - 2100 "), "1800–2100 m");
        assert_eq!(fmt_altitude("1900 masl"), "1900 masl");
        assert_eq!(fmt_altitude(""), "");
    }

    #[test]
    fn delete_coffee_tombstones_its_brews() {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee { roaster: "Onyx".into(), ..Coffee::default() });
        let b1 = j.upsert_brew(Brew { coffee_id: c.clone(), ..Brew::default() });
        let other = j.upsert_coffee(Coffee::default());
        j.upsert_brew(Brew { coffee_id: other.clone(), ..Brew::default() });
        j.delete_coffee(&c);
        assert!(j.coffee(&c).is_none());
        assert_eq!(j.live_coffees().count(), 1);
        assert_eq!(j.live_brews().count(), 1);
        assert!(j.brews.iter().find(|b| b.id == b1).unwrap().deleted);
    }

    #[test]
    fn upsert_sets_ids_and_timestamps() {
        let mut j = Journal::default();
        let id = j.upsert_coffee(Coffee::default());
        let c = j.coffee(&id).unwrap();
        assert_eq!(c.id.len(), 36);
        assert!(c.updated_at > 0 && c.created_at > 0);
        let before = c.updated_at;
        let mut edited = c.clone();
        edited.roaster = "Onyx".into();
        std::thread::sleep(std::time::Duration::from_millis(2));
        j.upsert_coffee(edited);
        assert_eq!(j.coffees.len(), 1);
        assert!(j.coffee(&id).unwrap().updated_at > before);
    }

    #[test]
    fn fmt_steps_lists_pours() {
        let steps = vec![
            BrewStep { water_ml: Some(50.0), at_s: Some(0) },
            BrewStep { water_ml: Some(100.0), at_s: Some(45) },
            BrewStep { water_ml: None, at_s: Some(90) },
        ];
        assert_eq!(fmt_steps(&steps), "50 ml at 0:00 · 100 ml at 0:45 · at 1:30");
        assert_eq!(fmt_steps(&[]), "");
    }

    #[test]
    fn old_brews_without_steps_still_load() {
        let b: Brew = serde_json::from_str(r#"{"id":"x","coffee_id":"c"}"#).unwrap();
        assert!(b.steps.is_empty());
    }

    #[test]
    fn brews_of_is_newest_first_and_live_only() {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee::default());
        j.upsert_brew(Brew { coffee_id: c.clone(), brewed_at: 1000, ..Brew::default() });
        let gone = j.upsert_brew(Brew { coffee_id: c.clone(), brewed_at: 3000, ..Brew::default() });
        j.upsert_brew(Brew { coffee_id: c.clone(), brewed_at: 2000, ..Brew::default() });
        j.delete_brew(&gone);
        let times: Vec<i64> = j.brews_of(&c).iter().map(|b| b.brewed_at).collect();
        assert_eq!(times, vec![2000, 1000]);
    }
}
