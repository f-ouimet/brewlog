//! Converts core data into the structs the Slint UI shows, and parses the
//! forms back. No window needed, so all of this is unit-tested.

use crate::app::{
    BrewForm, BrewRow, CoffeeForm, CoffeeRow, CoffeeView, DetailRow, LikedRow, StepRow, TipRow, WorkedRow,
};
use crate::model::{
    Brew, BrewStep, Coffee, Journal, fmt_altitude, fmt_num, fmt_steps, fmt_time, group_key, join_varieties, parse_num,
    parse_time, split_varieties,
};
use crate::stats::{CoffeeSummary, Group, fmt_range, recipe_line, what_worked};
use crate::tips::{Tip, best_brew, days_off_roast};
use chrono::{Local, NaiveDateTime, TimeZone};
use slint::{Model, ModelRc, SharedString, VecModel};

pub const DAY: i64 = 86_400_000;
const WHEN_FMT: &str = "%Y-%m-%d %H:%M";

fn local(ms: i64) -> chrono::DateTime<Local> {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&Local)
}

fn s(v: impl Into<SharedString>) -> SharedString {
    v.into()
}

fn score_text(v: Option<f64>) -> SharedString {
    v.map(|x| fmt_num(Some((x * 10.0).round() / 10.0))).unwrap_or_default().into()
}

/// "today", "yesterday", "5 days ago", "3 weeks ago", "4 months ago".
pub fn fmt_ago(ms: i64, now: i64) -> String {
    let days = (local(now).date_naive() - local(ms).date_naive()).num_days();
    match days {
        i64::MIN..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=13 => format!("{days} days ago"),
        14..=59 => format!("{} weeks ago", days / 7),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

/// "Today 08:14", "Yesterday 19:02", "Mon 30 Nov 07:45", "30 Nov 2024".
pub fn fmt_when(ms: i64, now: i64) -> String {
    let (t, n) = (local(ms), local(now));
    let days = (n.date_naive() - t.date_naive()).num_days();
    match days {
        0 => t.format("Today %H:%M").to_string(),
        1 => t.format("Yesterday %H:%M").to_string(),
        _ if t.format("%Y").to_string() == n.format("%Y").to_string() => t.format("%a %-d %b %H:%M").to_string(),
        _ => t.format("%-d %b %Y").to_string(),
    }
}

fn join_nonempty(parts: &[&str], sep: &str) -> String {
    parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(sep)
}

fn coffee_row(sm: &CoffeeSummary, now: i64) -> CoffeeRow {
    let detail = if sm.count == 0 {
        "No brews yet".to_string()
    } else {
        let brews = if sm.count == 1 { "1 brew".to_string() } else { format!("{} brews", sm.count) };
        let best = sm.best.map(|b| format!(" · best {}", fmt_num(Some(b)))).unwrap_or_default();
        let last = sm.last_brewed.map(|l| format!(" · {}", fmt_ago(l, now))).unwrap_or_default();
        format!("{brews}{best}{last}")
    };
    CoffeeRow {
        is_header: false,
        label: SharedString::new(),
        coffee_id: s(sm.coffee_id.as_str()),
        title: s(sm.title.as_str()),
        subtitle: s(join_nonempty(&[&sm.roaster, &join_nonempty(&[&sm.region, &sm.country], ", "), &sm.variety], " · ")),
        avg: score_text(sm.avg),
        avg_value: sm.avg.unwrap_or_default() as f32,
        detail: s(detail),
    }
}

/// Flattens groups into list rows; a header row precedes each named group.
pub fn coffee_rows(groups: &[Group], now: i64) -> Vec<CoffeeRow> {
    let mut rows = Vec::new();
    for g in groups {
        if !g.label.is_empty() {
            let n = if g.count == 1 { "1 coffee".to_string() } else { format!("{} coffees", g.count) };
            let avg = g.avg.map(|a| format!("avg {} · ", fmt_num(Some((a * 10.0).round() / 10.0)))).unwrap_or_default();
            rows.push(CoffeeRow { is_header: true, label: s(g.label.as_str()), detail: s(format!("{avg}{n}")), ..CoffeeRow::default() });
        }
        rows.extend(g.items.iter().map(|sm| coffee_row(sm, now)));
    }
    rows
}

/// Rows for picking a coffee when starting a brew: most recently brewed first.
pub fn coffee_choices(j: &Journal, query: &str, now: i64) -> Vec<CoffeeRow> {
    let groups = crate::stats::group(j, crate::stats::GroupBy::Coffee, crate::stats::SortBy::Recent, query);
    let mut rows = coffee_rows(&groups, now);
    rows.truncate(30);
    rows
}

pub fn coffee_view(j: &Journal, id: &str, now: i64) -> CoffeeView {
    let Some(c) = j.coffee(id) else { return CoffeeView::default() };
    let sm = crate::stats::summaries(j).into_iter().find(|x| x.coffee_id == id);
    let facts: Vec<SharedString> = c.varieties().into_iter().map(s).collect();
    let density = c.density_gl.map(|d| format!("{} g/L", fmt_num(Some(d)))).unwrap_or_default();
    let moisture = c.moisture_pct.map(|m| format!("{}%", fmt_num(Some(m)))).unwrap_or_default();
    let details: Vec<DetailRow> = [
        ("Origin", join_nonempty(&[&c.region, &c.country], ", ")),
        ("Altitude", fmt_altitude(&c.altitude)),
        ("Cooperative / farm", c.farm.trim().to_string()),
        ("Washing station", c.station.trim().to_string()),
        ("Producer", c.producer.trim().to_string()),
        ("Process", c.process.trim().to_string()),
        ("Harvest", c.harvest.trim().to_string()),
        ("Density", density),
        ("Moisture", moisture),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .map(|(l, v)| DetailRow { label: s(l), value: s(v) })
    .collect();
    let roast_date = match (&c.roast_date, days_off_roast(c.roast_date.as_deref(), now)) {
        (Some(d), Some(0)) => format!("Roasted today ({d})"),
        (Some(d), Some(n)) if n > 0 => format!("Roasted {d} · {n} {} ago", if n == 1 { "day" } else { "days" }),
        (Some(d), _) => format!("Roasted {d}"),
        _ => String::new(),
    };
    CoffeeView {
        id: s(c.id.as_str()),
        title: s(c.title()),
        roaster: s(c.roaster.trim()),
        facts: ModelRc::new(VecModel::from(facts)),
        details: ModelRc::new(VecModel::from(details)),
        roast_level: c.roast_level.clamp(1, 10) as i32,
        roast_date: s(roast_date),
        advertised_notes: s(c.advertised_notes.trim()),
        avg: score_text(sm.as_ref().and_then(|x| x.avg)),
        avg_value: sm.as_ref().and_then(|x| x.avg).unwrap_or_default() as f32,
        best: score_text(sm.as_ref().and_then(|x| x.best)),
        best_value: sm.as_ref().and_then(|x| x.best).unwrap_or_default() as f32,
        count: sm.map(|x| x.count).unwrap_or(0) as i32,
    }
}

fn taste_line(b: &Brew) -> String {
    let ab = match b.acid_bitter {
        i8::MIN..=-2 => format!("acidic ({})", b.acid_bitter),
        -1 => "slightly acidic".into(),
        0 => "balanced".into(),
        1 => "slightly bitter".into(),
        _ => format!("bitter (+{})", b.acid_bitter),
    };
    let st = match b.strength {
        i8::MIN..=-2 => format!("weak ({})", b.strength),
        -1 => "a bit weak".into(),
        0 => String::new(),
        1 => "a bit strong".into(),
        _ => format!("strong (+{})", b.strength),
    };
    let mut t = join_nonempty(&[&ab, &st], ", ");
    if let Some(first) = t.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    t
}

pub fn brew_rows(j: &Journal, coffee_id: &str, now: i64) -> Vec<BrewRow> {
    j.brews_of(coffee_id)
        .into_iter()
        .map(|b| BrewRow {
            brew_id: s(b.id.as_str()),
            date: s(fmt_when(b.brewed_at, now)),
            score: score_text(b.score),
            score_value: b.score.unwrap_or_default() as f32,
            summary: s(join_nonempty(&[&b.method, &recipe_line(b)], " · ")),
            steps: s(if b.steps.is_empty() { String::new() } else { format!("Pours: {}", fmt_steps(&b.steps)) }),
            taste: s(taste_line(b)),
            notes: s(b.my_notes.trim()),
        })
        .collect()
}

pub fn tip_rows(tips: &[Tip]) -> Vec<TipRow> {
    tips.iter().map(|t| TipRow { title: s(t.title.as_str()), detail: s(t.detail.as_str()) }).collect()
}

fn fill_recipe(f: &mut BrewForm, b: &Brew) {
    f.method = s(b.method.as_str());
    f.grinder = s(b.grinder.as_str());
    f.clicks = s(fmt_num(b.grind_clicks));
    f.coffee_g = s(fmt_num(b.coffee_g));
    f.water_temp = s(fmt_num(b.water_temp_c));
    f.water_ml = s(fmt_num(b.water_ml));
    f.time = s(fmt_time(b.brew_time_s));
    f.steps = step_rows(&b.steps);
}

/// Editable rows for a brew's pour steps (always a `VecModel`, so rows can be added).
pub fn step_rows(steps: &[BrewStep]) -> ModelRc<StepRow> {
    let rows: Vec<StepRow> =
        steps.iter().map(|st| StepRow { water: s(fmt_num(st.water_ml)), at: s(fmt_time(st.at_s)) }).collect();
    ModelRc::new(VecModel::from(rows))
}

/// "Steps add up to 150 of 250 ml", or "" when no pour amounts are entered.
pub fn steps_total(steps: &ModelRc<StepRow>, water: &str) -> String {
    let total: f64 = steps.iter().filter_map(|r| parse_num(&r.water).ok().flatten()).sum();
    if total == 0.0 {
        return String::new();
    }
    match parse_num(water).ok().flatten() {
        Some(w) => format!("Steps add up to {} of {} ml", fmt_num(Some(total)), fmt_num(Some(w))),
        None => format!("Steps add up to {} ml", fmt_num(Some(total))),
    }
}

/// A new brew of `coffee_id`, prefilled from its last (mode 0) or best (mode 1)
/// brew. A coffee never brewed borrows equipment and recipe from the latest brew overall.
pub fn new_brew_form(j: &Journal, coffee_id: &str, mode: i32, now: i64) -> BrewForm {
    let Some(c) = j.coffee(coffee_id) else { return BrewForm::default() };
    let brews = j.brews_of(coffee_id);
    let template = if mode == 1 { best_brew(j, coffee_id).or(brews.first().copied()) } else { brews.first().copied() };
    let template = template.or_else(|| j.live_brews().max_by_key(|b| b.brewed_at));
    let mut f = BrewForm {
        coffee_id: s(c.id.as_str()),
        coffee_title: s(c.title()),
        coffee_subtitle: s(join_nonempty(&[&c.roaster, &c.variety], " · ")),
        has_history: !brews.is_empty(),
        start_mode: mode,
        brewed_at: s(local(now).format(WHEN_FMT).to_string()),
        advertised_notes: s(c.advertised_notes.as_str()),
        score: 5.0,
        steps: step_rows(&[]),
        ..BrewForm::default()
    };
    if let Some(t) = template {
        fill_recipe(&mut f, t);
    }
    f
}

/// The form for editing an existing brew.
pub fn edit_brew_form(j: &Journal, brew_id: &str) -> Option<BrewForm> {
    let b = j.brew(brew_id)?;
    let c = j.coffee(&b.coffee_id)?;
    let mut f = BrewForm {
        id: s(b.id.as_str()),
        coffee_id: s(c.id.as_str()),
        coffee_title: s(c.title()),
        coffee_subtitle: s(join_nonempty(&[&c.roaster, &c.variety], " · ")),
        has_history: true,
        brewed_at: s(local(b.brewed_at).format(WHEN_FMT).to_string()),
        advertised_notes: s(c.advertised_notes.as_str()),
        my_notes: s(b.my_notes.as_str()),
        acid_bitter: b.acid_bitter as f32,
        strength: b.strength as f32,
        score: b.score.unwrap_or(5.0) as f32,
        scored: b.score.is_some(),
        ..BrewForm::default()
    };
    fill_recipe(&mut f, b);
    Some(f)
}

fn field_num(label: &str, v: &str) -> Result<Option<f64>, String> {
    match parse_num(v) {
        Ok(Some(x)) if x < 0.0 => Err(format!("{label}: can't be negative")),
        Ok(x) => Ok(x),
        Err(e) => Err(format!("{label}: {e}")),
    }
}

/// Parses the brew form. `existing` keeps id and timestamps when editing.
pub fn brew_from_form(f: &BrewForm, existing: Option<&Brew>) -> Result<Brew, String> {
    if f.coffee_id.is_empty() {
        return Err("Pick a coffee first".into());
    }
    let brewed_at = if f.brewed_at.trim().is_empty() {
        crate::model::now_ms()
    } else {
        let naive = NaiveDateTime::parse_from_str(f.brewed_at.trim(), WHEN_FMT)
            .map_err(|_| "When: use the format YYYY-MM-DD HH:MM".to_string())?;
        Local
            .from_local_datetime(&naive)
            .earliest()
            .ok_or_else(|| "When: that time doesn't exist here".to_string())?
            .timestamp_millis()
    };
    let mut b = existing.cloned().unwrap_or_default();
    b.coffee_id = f.coffee_id.to_string();
    b.brewed_at = brewed_at;
    b.method = f.method.trim().to_string();
    b.grinder = f.grinder.trim().to_string();
    b.grind_clicks = field_num("Grinder clicks", &f.clicks)?;
    b.coffee_g = field_num("Coffee", &f.coffee_g)?;
    b.water_temp_c = field_num("Water temperature", &f.water_temp)?;
    b.water_ml = field_num("Water", &f.water_ml)?;
    b.brew_time_s = parse_time(&f.time).map_err(|e| format!("Brew time: {e}"))?;
    b.steps = Vec::new();
    for (i, row) in f.steps.iter().enumerate() {
        let step = BrewStep {
            water_ml: field_num(&format!("Step {}: water", i + 1), &row.water)?,
            at_s: parse_time(&row.at).map_err(|e| format!("Step {}: {e}", i + 1))?,
        };
        if step != BrewStep::default() {
            b.steps.push(step);
        }
    }
    b.my_notes = f.my_notes.trim().to_string();
    b.acid_bitter = f.acid_bitter.round().clamp(-5.0, 5.0) as i8;
    b.strength = f.strength.round().clamp(-5.0, 5.0) as i8;
    b.score = f.scored.then(|| ((f.score as f64) * 2.0).round().clamp(0.0, 20.0) / 2.0);
    Ok(b)
}

pub fn coffee_form(c: Option<&Coffee>) -> CoffeeForm {
    let d = Coffee::default();
    let c = c.unwrap_or(&d);
    CoffeeForm {
        id: s(c.id.as_str()),
        roaster: s(c.roaster.as_str()),
        name: s(c.name.as_str()),
        varieties: ModelRc::new(VecModel::from(c.varieties().into_iter().map(s).collect::<Vec<_>>())),
        variety_input: SharedString::new(),
        producer: s(c.producer.as_str()),
        farm: s(c.farm.as_str()),
        station: s(c.station.as_str()),
        country: s(c.country.as_str()),
        region: s(c.region.as_str()),
        altitude: s(c.altitude.as_str()),
        location: s(location_text(c)),
        process: s(c.process.as_str()),
        harvest: s(c.harvest.as_str()),
        density: s(fmt_num(c.density_gl)),
        moisture: s(fmt_num(c.moisture_pct)),
        roast_level: c.roast_level as f32,
        roast_date: s(c.roast_date.clone().unwrap_or_default()),
        advertised_notes: s(c.advertised_notes.as_str()),
    }
}

/// "2.50000, -75.60000", or "" when the coffee has no map location.
fn location_text(c: &Coffee) -> String {
    match (c.lat, c.lon) {
        (Some(lat), Some(lon)) => format!("{lat:.5}, {lon:.5}"),
        _ => String::new(),
    }
}

/// Parses "lat, lon" or "lat lon" (decimal degrees).
fn parse_location(t: &str) -> Result<(f64, f64), String> {
    let bad = || "Map location: use latitude, longitude, like 2.53, -75.45".to_string();
    let parts: Vec<f64> = t
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<f64>().map_err(|_| bad()))
        .collect::<Result<_, _>>()?;
    match parts[..] {
        [lat, lon] if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => Ok((lat, lon)),
        _ => Err(bad()),
    }
}

pub fn coffee_from_form(f: &CoffeeForm, existing: Option<&Coffee>) -> Result<Coffee, String> {
    let date = f.roast_date.trim();
    let roast_date = if date.is_empty() {
        None
    } else {
        chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
            .map_err(|_| "Roast date: use the format YYYY-MM-DD".to_string())?;
        Some(date.to_string())
    };
    let mut c = existing.cloned().unwrap_or_default();
    c.roaster = f.roaster.trim().to_string();
    c.name = f.name.trim().to_string();
    // Varieties added as chips, plus anything typed but not added yet.
    let mut varieties: Vec<String> = f.varieties.iter().map(|v| v.to_string()).collect();
    varieties.push(f.variety_input.to_string());
    c.variety = join_varieties(&varieties);
    c.producer = f.producer.trim().to_string();
    c.farm = f.farm.trim().to_string();
    c.station = f.station.trim().to_string();
    c.country = f.country.trim().to_string();
    c.region = f.region.trim().to_string();
    c.altitude = f.altitude.trim().to_string();
    c.harvest = f.harvest.trim().to_string();
    c.density_gl = field_num("Density", &f.density)?;
    c.moisture_pct = match field_num("Moisture", &f.moisture)? {
        Some(m) if m > 100.0 => return Err("Moisture: must be a percentage, 0 to 100".into()),
        m => m,
    };

    // Map location: typed coordinates are kept as "manual"; a place found by
    // the search is forgotten when the origin changes, so it's looked up again.
    let typed = f.location.trim();
    let before = existing.map(location_text).unwrap_or_default();
    let clear = |c: &mut Coffee| {
        c.lat = None;
        c.lon = None;
        c.map_zoom = None;
        c.location_source.clear();
    };
    if typed.is_empty() {
        clear(&mut c);
    } else if typed != before {
        let (lat, lon) = parse_location(typed)?;
        c.lat = Some(lat);
        c.lon = Some(lon);
        c.map_zoom = Some(c.map_zoom.unwrap_or(crate::geo::MAX_ZOOM));
        c.location_source = "manual".into();
    } else if c.location_source != "manual"
        && existing.is_some_and(|e| crate::geo::place_queries(e) != crate::geo::place_queries(&c))
    {
        clear(&mut c);
    }
    c.process = f.process.trim().to_string();
    c.roast_level = f.roast_level.round().clamp(1.0, 10.0) as u8;
    c.roast_date = roast_date;
    c.advertised_notes = f.advertised_notes.trim().to_string();
    Ok(c)
}

const PROCESSES: &[&str] = &["Washed", "Natural", "Honey", "Anaerobic", "Wet-hulled", "Carbonic maceration"];
const METHODS: &[&str] = &["V60", "Kalita Wave", "Chemex", "AeroPress", "French press", "Espresso", "Moka pot", "Cold brew", "Clever dripper", "Origami"];

/// Values typed before for a field (most used first), plus common defaults
/// for method and process. Filtered by what's typed; when the text already
/// matches a value exactly, the other values are offered instead.
pub fn suggestions(j: &Journal, kind: &str, typed: &str) -> Vec<String> {
    let values: Vec<String> = match kind {
        "roaster" => j.live_coffees().map(|c| c.roaster.clone()).collect(),
        "variety" => j.live_coffees().flat_map(|c| split_varieties(&c.variety)).collect(),
        "producer" => j.live_coffees().map(|c| c.producer.clone()).collect(),
        "farm" => j.live_coffees().map(|c| c.farm.clone()).collect(),
        "station" => j.live_coffees().map(|c| c.station.clone()).collect(),
        "country" => j.live_coffees().map(|c| c.country.clone()).collect(),
        "region" => j.live_coffees().map(|c| c.region.clone()).collect(),
        "process" => j.live_coffees().map(|c| c.process.clone()).collect(),
        "grinder" => j.live_brews().map(|b| b.grinder.clone()).collect(),
        "method" => j.live_brews().map(|b| b.method.clone()).collect(),
        _ => Vec::new(),
    };
    let defaults: &[&str] = match kind {
        "process" => PROCESSES,
        "method" => METHODS,
        _ => &[],
    };
    // (key, display, count, first-seen order)
    let mut counts: Vec<(String, String, usize)> = Vec::new();
    for v in values.iter().map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|v| !v.is_empty()) {
        let k = group_key(&v);
        match counts.iter_mut().find(|(key, _, _)| *key == k) {
            Some((_, _, n)) => *n += 1,
            None => counts.push((k, v, 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.2));
    for d in defaults {
        if !counts.iter().any(|(k, _, _)| *k == group_key(d)) {
            counts.push((group_key(d), d.to_string(), 0));
        }
    }
    let t = group_key(typed);
    let exact = counts.iter().any(|(k, _, _)| *k == t);
    counts
        .into_iter()
        .filter(|(k, _, _)| *k != t && (t.is_empty() || exact || k.contains(&t)))
        .map(|(_, d, _)| d)
        .take(10)
        .collect()
}

pub fn liked_rows(j: &Journal, now: i64) -> Vec<LikedRow> {
    crate::stats::liked(j)
        .iter()
        .take(25)
        .map(|sm| {
            let r = coffee_row(sm, now);
            LikedRow { coffee_id: r.coffee_id, title: r.title, subtitle: r.subtitle, avg: r.avg, avg_value: r.avg_value, detail: r.detail }
        })
        .collect()
}

pub fn methods_used(j: &Journal) -> Vec<String> {
    let mut v = vec!["All".to_string()];
    v.extend(suggestions(j, "method", "").into_iter().filter(|m| j.live_brews().any(|b| group_key(&b.method) == group_key(m))));
    v
}

pub fn worked_rows(j: &Journal, threshold: f64, method_filter: &str) -> Vec<WorkedRow> {
    let filter = if method_filter == "All" { "" } else { method_filter };
    what_worked(j, threshold, filter)
        .into_iter()
        .map(|w| {
            let mut ranges = Vec::new();
            if w.clicks.is_some() {
                ranges.push(format!("{} clicks", fmt_range(w.clicks, |x| fmt_num(Some(x)))));
            }
            if let Some((a, b)) = w.ratio {
                ranges.push(if (a - b).abs() < 0.05 { format!("1:{a:.1}") } else { format!("1:{a:.1} to 1:{b:.1}") });
            }
            if w.temp.is_some() {
                ranges.push(format!("{} °C", fmt_range(w.temp, |x| fmt_num(Some(x)))));
            }
            if let Some((a, b)) = w.time {
                ranges.push(if a == b { fmt_time(Some(a)) } else { format!("{} to {}", fmt_time(Some(a)), fmt_time(Some(b))) });
            }
            WorkedRow {
                heading: s(join_nonempty(&[&w.variety, &w.method, &w.grinder], " · ")),
                sub: s(if w.brews == 1 { "1 liked brew".to_string() } else { format!("{} liked brews", w.brews) }),
                ranges: s(ranges.join(" · ")),
                best: s(format!("Best ({}/10): {}", fmt_num(Some(w.best_score)), w.best_recipe)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Brew, BrewStep, Coffee, Journal};
    use crate::app::StepRow;
    use slint::Model;

    const NOW: i64 = 1_764_680_400_000; // 2025-12-02 13:00 UTC

    fn journal() -> (Journal, String) {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee { roaster: "Onyx".into(), name: "Guji".into(), variety: "Heirloom".into(), country: "Ethiopia".into(), advertised_notes: "peach".into(), ..Coffee::default() });
        j.upsert_brew(Brew { coffee_id: c.clone(), brewed_at: NOW - 3 * DAY, method: "V60".into(), grinder: "Comandante".into(), grind_clicks: Some(24.0), coffee_g: Some(15.0), water_ml: Some(250.0), water_temp_c: Some(93.0), brew_time_s: Some(170), score: Some(9.0), my_notes: "great".into(), ..Brew::default() });
        j.upsert_brew(Brew { coffee_id: c.clone(), brewed_at: NOW - DAY, method: "V60".into(), grinder: "Comandante".into(), grind_clicks: Some(26.0), coffee_g: Some(16.0), water_ml: Some(250.0), score: Some(6.0), acid_bitter: -3, ..Brew::default() });
        (j, c)
    }

    #[test]
    fn new_brew_from_last_copies_recipe_not_tasting() {
        let (j, c) = journal();
        let f = new_brew_form(&j, &c, 0, NOW);
        assert_eq!(f.clicks, "26");
        assert_eq!(f.coffee_g, "16");
        assert_eq!(f.method, "V60");
        assert_eq!(f.my_notes, "");
        assert_eq!(f.acid_bitter, 0.0);
        assert!(!f.scored);
        assert!(f.has_history);
        assert_eq!(f.advertised_notes, "peach");
        assert_eq!(f.id, "");
    }

    #[test]
    fn new_brew_from_best_uses_best_recipe() {
        let (j, c) = journal();
        let f = new_brew_form(&j, &c, 1, NOW);
        assert_eq!(f.clicks, "24");
        assert_eq!(f.time, "2:50");
        assert_eq!(f.start_mode, 1);
    }

    #[test]
    fn first_brew_of_new_coffee_borrows_equipment_from_last_brew() {
        let (mut j, _) = journal();
        let fresh = j.upsert_coffee(Coffee { roaster: "Sey".into(), ..Coffee::default() });
        let f = new_brew_form(&j, &fresh, 0, NOW);
        assert!(!f.has_history);
        assert_eq!(f.grinder, "Comandante");
        assert_eq!(f.method, "V60");
    }

    #[test]
    fn brew_from_form_parses_fields() {
        let (j, c) = journal();
        let mut f = new_brew_form(&j, &c, 0, NOW);
        f.coffee_g = "15,5".into();
        f.time = "3:05".into();
        f.score = 8.5;
        f.scored = true;
        f.acid_bitter = -2.0;
        let b = brew_from_form(&f, None).unwrap();
        assert_eq!(b.coffee_g, Some(15.5));
        assert_eq!(b.brew_time_s, Some(185));
        assert_eq!(b.score, Some(8.5));
        assert_eq!(b.acid_bitter, -2);
        assert_eq!(b.coffee_id, c);
    }

    #[test]
    fn brew_from_form_unscored_and_blank_fields() {
        let (j, c) = journal();
        let mut f = new_brew_form(&j, &c, 0, NOW);
        f.clicks = "".into();
        f.water_temp = " ".into();
        let b = brew_from_form(&f, None).unwrap();
        assert_eq!(b.score, None);
        assert_eq!(b.grind_clicks, None);
        assert_eq!(b.water_temp_c, None);
    }

    #[test]
    fn brew_from_form_names_the_bad_field() {
        let (j, c) = journal();
        let mut f = new_brew_form(&j, &c, 0, NOW);
        f.water_ml = "lots".into();
        assert!(brew_from_form(&f, None).unwrap_err().starts_with("Water"));
        f.water_ml = "-5".into();
        assert!(brew_from_form(&f, None).unwrap_err().starts_with("Water"));
        f.water_ml = "250".into();
        f.brewed_at = "yesterday".into();
        assert!(brew_from_form(&f, None).unwrap_err().starts_with("When"));
    }

    fn steps_model(rows: &[(&str, &str)]) -> slint::ModelRc<StepRow> {
        slint::ModelRc::new(slint::VecModel::from(rows.iter().map(|(w, a)| StepRow { water: (*w).into(), at: (*a).into() }).collect::<Vec<_>>()))
    }

    #[test]
    fn brew_from_form_parses_steps_and_skips_blank_rows() {
        let (j, c) = journal();
        let mut f = new_brew_form(&j, &c, 0, NOW);
        f.steps = steps_model(&[("50", "0:00"), ("", ""), ("100", "0:45")]);
        let b = brew_from_form(&f, None).unwrap();
        assert_eq!(b.steps, vec![BrewStep { water_ml: Some(50.0), at_s: Some(0) }, BrewStep { water_ml: Some(100.0), at_s: Some(45) }]);
    }

    #[test]
    fn brew_from_form_names_the_bad_step() {
        let (j, c) = journal();
        let mut f = new_brew_form(&j, &c, 0, NOW);
        f.steps = steps_model(&[("50", "0:00"), ("lots", "0:45")]);
        assert!(brew_from_form(&f, None).unwrap_err().starts_with("Step 2"));
        f.steps = steps_model(&[("50", "1:99")]);
        assert!(brew_from_form(&f, None).unwrap_err().starts_with("Step 1"));
    }

    #[test]
    fn new_brew_copies_steps_from_template() {
        let (mut j, c) = journal();
        let last = j.brews_of(&c)[0].clone();
        j.upsert_brew(Brew { steps: vec![BrewStep { water_ml: Some(60.0), at_s: Some(0) }], ..last });
        let f = new_brew_form(&j, &c, 0, NOW);
        assert_eq!(f.steps.row_count(), 1);
        assert_eq!(f.steps.row_data(0).unwrap().water, "60");
        assert_eq!(f.steps.row_data(0).unwrap().at, "0:00");
    }

    #[test]
    fn steps_total_text() {
        assert_eq!(steps_total(&steps_model(&[("50", ""), ("100,5", "")]), "250"), "Steps add up to 150.5 of 250 ml");
        assert_eq!(steps_total(&steps_model(&[("50", "")]), ""), "Steps add up to 50 ml");
        assert_eq!(steps_total(&steps_model(&[]), "250"), "");
    }

    #[test]
    fn brew_from_form_requires_coffee() {
        let f = BrewForm::default();
        assert!(brew_from_form(&f, None).is_err());
    }

    #[test]
    fn brewed_at_round_trips_through_form() {
        let (j, c) = journal();
        let f = new_brew_form(&j, &c, 0, NOW);
        let b = brew_from_form(&f, None).unwrap();
        assert!((b.brewed_at - NOW).abs() < 60_000);
    }

    #[test]
    fn edit_form_keeps_id_and_tasting() {
        let (j, c) = journal();
        let id = j.brews_of(&c)[1].id.clone();
        let f = edit_brew_form(&j, &id).unwrap();
        assert_eq!(f.id, id);
        assert_eq!(f.my_notes, "great");
        assert!(f.scored);
        assert_eq!(f.score, 9.0);
    }

    #[test]
    fn coffee_from_form_validates_roast_date() {
        let mut f = coffee_form(None);
        f.roaster = "Onyx".into();
        f.roast_date = "2025-11-30".into();
        f.roast_level = 4.0;
        let c = coffee_from_form(&f, None).unwrap();
        assert_eq!(c.roast_date.as_deref(), Some("2025-11-30"));
        assert_eq!(c.roast_level, 4);
        f.roast_date = "30/11".into();
        assert!(coffee_from_form(&f, None).unwrap_err().starts_with("Roast date"));
        f.roast_date = "".into();
        assert_eq!(coffee_from_form(&f, None).unwrap().roast_date, None);
    }

    #[test]
    fn coffee_form_round_trips_origin_fields_and_varieties() {
        let c = Coffee { variety: "Bourbon, Caturra".into(), farm: "Finca X".into(), station: "Beneficio Y".into(), region: "Huila".into(), ..Coffee::default() };
        let mut f = coffee_form(Some(&c));
        assert_eq!(f.varieties.row_count(), 2);
        assert_eq!(f.varieties.row_data(1).unwrap(), "Caturra");
        assert_eq!((f.farm.as_str(), f.station.as_str(), f.region.as_str()), ("Finca X", "Beneficio Y", "Huila"));
        f.variety_input = " Typica ".into(); // typed but not added yet: still saved
        let back = coffee_from_form(&f, None).unwrap();
        assert_eq!(back.variety, "Bourbon, Caturra, Typica");
        assert_eq!((back.farm.as_str(), back.station.as_str(), back.region.as_str()), ("Finca X", "Beneficio Y", "Huila"));
    }

    #[test]
    fn coffee_view_shows_origin_tags() {
        let mut j = Journal::default();
        let id = j.upsert_coffee(Coffee { variety: "Bourbon, Caturra".into(), region: "Huila".into(), country: "Colombia".into(), farm: "Finca X".into(), station: "Beneficio Y".into(), producer: "Ana".into(), ..Coffee::default() });
        let v = coffee_view(&j, &id, NOW);
        let facts: Vec<String> = v.facts.iter().map(|f| f.to_string()).collect();
        assert_eq!(facts, vec!["Bourbon", "Caturra"]);
        let details: Vec<(String, String)> = v.details.iter().map(|d| (d.label.to_string(), d.value.to_string())).collect();
        for (l, val) in [("Origin", "Huila, Colombia"), ("Cooperative / farm", "Finca X"), ("Washing station", "Beneficio Y"), ("Producer", "Ana")] {
            assert!(details.contains(&(l.to_string(), val.to_string())), "{l}: {val} not in {details:?}");
        }
    }

    fn huila() -> Coffee {
        Coffee {
            region: "Huila".into(), country: "Colombia".into(), altitude: "1800-2100".into(), harvest: "Dec 2025".into(),
            density_gl: Some(740.0), moisture_pct: Some(10.5), lat: Some(2.5), lon: Some(-75.6), map_zoom: Some(7),
            location_source: "Huila, Colombia".into(), ..Coffee::default()
        }
    }

    #[test]
    fn coffee_form_round_trips_bean_details() {
        let c = huila();
        let f = coffee_form(Some(&c));
        assert_eq!((f.altitude.as_str(), f.harvest.as_str(), f.density.as_str(), f.moisture.as_str()), ("1800-2100", "Dec 2025", "740", "10.5"));
        assert_eq!(f.location, "2.50000, -75.60000");
        let back = coffee_from_form(&f, Some(&c)).unwrap();
        assert_eq!((back.density_gl, back.moisture_pct), (Some(740.0), Some(10.5)));
        // Untouched location and origin: the found place is kept as it was.
        assert_eq!((back.lat, back.lon, back.location_source.as_str()), (Some(2.5), Some(-75.6), "Huila, Colombia"));
    }

    #[test]
    fn bean_numbers_are_validated() {
        let mut f = coffee_form(None);
        f.density = "dense".into();
        assert!(coffee_from_form(&f, None).unwrap_err().starts_with("Density"));
        f.density = "-1".into();
        assert!(coffee_from_form(&f, None).unwrap_err().starts_with("Density"));
        f.density = "".into();
        f.moisture = "150".into();
        assert!(coffee_from_form(&f, None).unwrap_err().starts_with("Moisture"));
    }

    #[test]
    fn typed_location_is_manual() {
        let mut f = coffee_form(None);
        f.location = "4.1234 -74.5".into();
        let c = coffee_from_form(&f, None).unwrap();
        assert_eq!((c.lat, c.lon, c.location_source.as_str(), c.map_zoom), (Some(4.1234), Some(-74.5), "manual", Some(11)));
        f.location = "somewhere".into();
        assert!(coffee_from_form(&f, None).unwrap_err().starts_with("Map location"));
        f.location = "95, 10".into();
        assert!(coffee_from_form(&f, None).unwrap_err().starts_with("Map location"));
    }

    #[test]
    fn changing_origin_forgets_a_found_place_but_not_a_typed_one() {
        let c = huila();
        let mut f = coffee_form(Some(&c));
        f.region = "Nariño".into();
        let moved = coffee_from_form(&f, Some(&c)).unwrap();
        assert_eq!((moved.lat, moved.location_source.as_str()), (None, ""));
        let manual = Coffee { location_source: "manual".into(), ..huila() };
        let mut f = coffee_form(Some(&manual));
        f.region = "Nariño".into();
        assert_eq!(coffee_from_form(&f, Some(&manual)).unwrap().lat, Some(2.5));
        let mut f = coffee_form(Some(&manual));
        f.location = " ".into();
        let cleared = coffee_from_form(&f, Some(&manual)).unwrap();
        assert_eq!((cleared.lat, cleared.location_source.as_str()), (None, ""));
    }

    #[test]
    fn coffee_view_shows_bean_details() {
        let mut j = Journal::default();
        let id = j.upsert_coffee(huila());
        let v = coffee_view(&j, &id, NOW);
        let details: Vec<(String, String)> = v.details.iter().map(|d| (d.label.to_string(), d.value.to_string())).collect();
        for (l, val) in [("Altitude", "1800–2100 m"), ("Harvest", "Dec 2025"), ("Density", "740 g/L"), ("Moisture", "10.5%")] {
            assert!(details.contains(&(l.to_string(), val.to_string())), "{l}: {val} not in {details:?}");
        }
        // Empty fields are left out.
        assert!(!details.iter().any(|(l, _)| l == "Producer"));
    }

    #[test]
    fn variety_suggestions_split_blends() {
        let mut j = Journal::default();
        j.upsert_coffee(Coffee { variety: "Bourbon, Caturra".into(), ..Coffee::default() });
        j.upsert_coffee(Coffee { variety: "Caturra".into(), ..Coffee::default() });
        assert_eq!(suggestions(&j, "variety", ""), vec!["Caturra", "Bourbon"]);
        j.upsert_coffee(Coffee { region: "Huila".into(), farm: "Finca X".into(), station: "Beneficio Y".into(), ..Coffee::default() });
        assert_eq!(suggestions(&j, "region", ""), vec!["Huila"]);
        assert_eq!(suggestions(&j, "farm", ""), vec!["Finca X"]);
        assert_eq!(suggestions(&j, "station", ""), vec!["Beneficio Y"]);
    }

    #[test]
    fn coffee_row_subtitle_includes_region() {
        let mut j = Journal::default();
        j.upsert_coffee(Coffee { roaster: "Onyx".into(), region: "Guji".into(), country: "Ethiopia".into(), variety: "Heirloom".into(), ..Coffee::default() });
        let rows = coffee_rows(&crate::stats::group(&j, crate::stats::GroupBy::Coffee, crate::stats::SortBy::Recent, ""), NOW);
        assert_eq!(rows[0].subtitle, "Onyx · Guji, Ethiopia · Heirloom");
    }

    #[test]
    fn suggestions_filter_and_rank() {
        let (mut j, _) = journal();
        j.upsert_coffee(Coffee { roaster: "Onyx".into(), ..Coffee::default() });
        j.upsert_coffee(Coffee { roaster: "Sey".into(), ..Coffee::default() });
        assert_eq!(suggestions(&j, "roaster", ""), vec!["Onyx", "Sey"]);
        assert_eq!(suggestions(&j, "roaster", "se"), vec!["Sey"]);
        // An exact match shows the alternatives, so a prefilled field can still be switched with one tap.
        assert_eq!(suggestions(&j, "roaster", "onyx"), vec!["Sey"]);
        assert!(suggestions(&j, "roaster", "zzz").is_empty());
        assert!(suggestions(&j, "process", "").contains(&"Washed".to_string()));
        assert!(suggestions(&j, "method", "aero").contains(&"AeroPress".to_string()));
    }

    #[test]
    fn coffee_view_says_roasted_today() {
        let mut j = Journal::default();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let c = j.upsert_coffee(Coffee { roast_date: Some(today.clone()), ..Coffee::default() });
        let v = coffee_view(&j, &c, crate::model::now_ms());
        assert_eq!(v.roast_date, format!("Roasted today ({today})"));
    }

    #[test]
    fn ago_and_when_are_human() {
        assert_eq!(fmt_ago(NOW - 2 * 3_600_000, NOW), "today");
        assert_eq!(fmt_ago(NOW - DAY - 3_600_000, NOW), "yesterday");
        assert_eq!(fmt_ago(NOW - 5 * DAY, NOW), "5 days ago");
        assert_eq!(fmt_ago(NOW - 21 * DAY, NOW), "3 weeks ago");
        assert!(fmt_when(NOW, NOW).starts_with("Today"));
    }

    #[test]
    fn coffee_rows_have_headers_when_grouped() {
        let (j, _) = journal();
        let groups = crate::stats::group(&j, crate::stats::GroupBy::Country, crate::stats::SortBy::Recent, "");
        let rows = coffee_rows(&groups, NOW);
        assert!(rows[0].is_header);
        assert_eq!(rows[0].label, "Ethiopia");
        assert!(!rows[1].is_header);
        assert_eq!(rows[1].avg, "7.5");
        let flat = coffee_rows(&crate::stats::group(&j, crate::stats::GroupBy::Coffee, crate::stats::SortBy::Recent, ""), NOW);
        assert!(!flat[0].is_header);
    }

    #[test]
    fn worked_rows_describe_ranges() {
        let (j, _) = journal();
        let rows = worked_rows(&j, 8.0, "All");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].heading.contains("Heirloom"));
        assert!(rows[0].ranges.contains("24 clicks"), "{}", rows[0].ranges);
        assert!(rows[0].best.contains("9/10"));
    }
}
