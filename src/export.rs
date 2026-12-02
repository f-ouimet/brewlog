//! CSV and JSON export, and JSON backup import.

use crate::merge::{MergeStats, merge};
use crate::model::{Journal, fmt_num, fmt_ratio, fmt_time};
use crate::stats::summaries;
use crate::tips::days_off_roast;
use std::io;
use std::path::{Path, PathBuf};

fn local_time(ms: i64, fmt: &str) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format(fmt).to_string())
        .unwrap_or_default()
}

fn to_csv(header: &[&str], rows: Vec<Vec<String>>) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record(header).expect("in-memory write");
    for r in rows {
        w.write_record(&r).expect("in-memory write");
    }
    String::from_utf8(w.into_inner().expect("in-memory flush")).expect("utf8")
}

/// One row per live brew, with its coffee's details, newest first.
pub fn brews_csv(j: &Journal) -> String {
    let header = [
        "brewed_at", "coffee", "roaster", "variety", "producer", "farm", "station", "country", "region", "altitude",
        "process", "harvest", "density_g_l", "moisture_pct", "roast_level",
        "roast_date", "days_off_roast", "method", "grinder", "grind_clicks", "coffee_g", "water_temp_c",
        "water_ml", "ratio", "brew_time", "steps", "acid_bitter", "strength", "score", "advertised_notes",
        "my_notes", "coffee_id", "brew_id",
    ];
    let mut brews: Vec<_> = j.live_brews().collect();
    brews.sort_by_key(|b| std::cmp::Reverse(b.brewed_at));
    let rows = brews
        .into_iter()
        .filter_map(|b| {
            let c = j.coffee(&b.coffee_id)?;
            Some(vec![
                local_time(b.brewed_at, "%Y-%m-%d %H:%M"),
                c.title(),
                c.roaster.clone(),
                c.variety.clone(),
                c.producer.clone(),
                c.farm.clone(),
                c.station.clone(),
                c.country.clone(),
                c.region.clone(),
                c.altitude.clone(),
                c.process.clone(),
                c.harvest.clone(),
                fmt_num(c.density_gl),
                fmt_num(c.moisture_pct),
                c.roast_level.to_string(),
                c.roast_date.clone().unwrap_or_default(),
                days_off_roast(c.roast_date.as_deref(), b.brewed_at).map(|d| d.to_string()).unwrap_or_default(),
                b.method.clone(),
                b.grinder.clone(),
                fmt_num(b.grind_clicks),
                fmt_num(b.coffee_g),
                fmt_num(b.water_temp_c),
                fmt_num(b.water_ml),
                fmt_ratio(b.ratio()),
                fmt_time(b.brew_time_s),
                crate::model::fmt_steps(&b.steps),
                b.acid_bitter.to_string(),
                b.strength.to_string(),
                fmt_num(b.score),
                c.advertised_notes.clone(),
                b.my_notes.clone(),
                c.id.clone(),
                b.id.clone(),
            ])
        })
        .collect();
    to_csv(&header, rows)
}

/// One row per live coffee with its brew count and scores.
pub fn coffees_csv(j: &Journal) -> String {
    let header = [
        "coffee", "roaster", "name", "variety", "producer", "farm", "station", "country", "region", "altitude", "latitude",
        "longitude", "process", "harvest", "density_g_l", "moisture_pct", "roast_level",
        "roast_date", "advertised_notes", "brews", "avg_score", "best_score", "coffee_id",
    ];
    let sums = summaries(j);
    let rows = j
        .live_coffees()
        .map(|c| {
            let s = sums.iter().find(|s| s.coffee_id == c.id);
            vec![
                c.title(),
                c.roaster.clone(),
                c.name.clone(),
                c.variety.clone(),
                c.producer.clone(),
                c.farm.clone(),
                c.station.clone(),
                c.country.clone(),
                c.region.clone(),
                c.altitude.clone(),
                c.lat.map(|v| format!("{v:.5}")).unwrap_or_default(),
                c.lon.map(|v| format!("{v:.5}")).unwrap_or_default(),
                c.process.clone(),
                c.harvest.clone(),
                fmt_num(c.density_gl),
                fmt_num(c.moisture_pct),
                c.roast_level.to_string(),
                c.roast_date.clone().unwrap_or_default(),
                c.advertised_notes.clone(),
                s.map(|s| s.count).unwrap_or(0).to_string(),
                s.and_then(|s| s.avg).map(|a| fmt_num(Some((a * 100.0).round() / 100.0))).unwrap_or_default(),
                fmt_num(s.and_then(|s| s.best)),
                c.id.clone(),
            ]
        })
        .collect();
    to_csv(&header, rows)
}

/// Writes brews CSV, coffees CSV and a full JSON backup into `dir`.
pub fn write_exports(j: &Journal, dir: &Path) -> io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let stamp = local_time(crate::model::now_ms(), "%Y%m%d-%H%M%S");
    let files = [
        (format!("brewlog-brews-{stamp}.csv"), brews_csv(j)),
        (format!("brewlog-coffees-{stamp}.csv"), coffees_csv(j)),
        (format!("brewlog-backup-{stamp}.json"), serde_json::to_string_pretty(j).map_err(io::Error::other)?),
    ];
    let mut out = Vec::new();
    for (name, text) in files {
        let p = dir.join(name);
        std::fs::write(&p, text)?;
        out.push(p);
    }
    Ok(out)
}

/// `.json` files in `dirs`, newest first. Missing or unreadable folders are skipped.
pub fn import_candidates(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|(_, p)| p).collect()
}

/// Merges a Brewlog JSON backup into `j`. Never overwrites newer data.
pub fn import_file(j: &mut Journal, path: &Path) -> Result<MergeStats, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| format!("{} is not a JSON file", path.display()))?;
    if value.get("schema").is_none() {
        return Err(format!("{} is not a Brewlog backup", path.display()));
    }
    let incoming: Journal =
        serde_json::from_value(value).map_err(|e| format!("{} is not a Brewlog backup ({e})", path.display()))?;
    Ok(merge(j, &incoming))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Brew, Coffee, Journal};
    use std::path::PathBuf;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("brewlog-export-{name}-{}", crate::model::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Journal {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee { roaster: "Onyx".into(), variety: "Gesha".into(), advertised_notes: "jasmine, peach".into(), ..Coffee::default() });
        j.upsert_brew(Brew { coffee_id: c.clone(), coffee_g: Some(15.0), water_ml: Some(250.0), score: Some(8.5), my_notes: "he said \"wow\", then\nleft".into(), ..Brew::default() });
        let gone = j.upsert_brew(Brew { coffee_id: c.clone(), my_notes: "deleted one".into(), ..Brew::default() });
        j.delete_brew(&gone);
        j
    }

    fn read(csv_text: &str) -> (Vec<String>, Vec<Vec<String>>) {
        let mut r = csv::Reader::from_reader(csv_text.as_bytes());
        let h = r.headers().unwrap().iter().map(String::from).collect();
        let rows = r.records().map(|x| x.unwrap().iter().map(String::from).collect()).collect();
        (h, rows)
    }

    #[test]
    fn brews_csv_header_and_rows() {
        let (h, rows) = read(&brews_csv(&sample()));
        assert_eq!(h.join(","), "brewed_at,coffee,roaster,variety,producer,farm,station,country,region,altitude,process,harvest,density_g_l,moisture_pct,roast_level,roast_date,days_off_roast,method,grinder,grind_clicks,coffee_g,water_temp_c,water_ml,ratio,brew_time,steps,acid_bitter,strength,score,advertised_notes,my_notes,coffee_id,brew_id");
        assert_eq!(rows.len(), 1);
        let col = |name: &str| rows[0][h.iter().position(|x| x == name).unwrap()].clone();
        assert_eq!(col("ratio"), "1:16.7");
        assert_eq!(col("score"), "8.5");
        assert_eq!(col("roaster"), "Onyx");
    }

    #[test]
    fn notes_with_quotes_commas_newlines_stay_one_field() {
        let (h, rows) = read(&brews_csv(&sample()));
        let i = h.iter().position(|x| x == "my_notes").unwrap();
        assert_eq!(rows[0][i], "he said \"wow\", then\nleft");
        assert_eq!(rows[0].len(), h.len());
    }

    #[test]
    fn brews_csv_includes_steps() {
        let mut j = sample();
        let mut b = j.live_brews().next().unwrap().clone();
        b.steps = vec![crate::model::BrewStep { water_ml: Some(50.0), at_s: Some(0) }, crate::model::BrewStep { water_ml: Some(200.0), at_s: Some(40) }];
        j.upsert_brew(b);
        let (h, rows) = read(&brews_csv(&j));
        let i = h.iter().position(|x| x == "steps").expect("steps column");
        assert_eq!(h[i - 1], "brew_time");
        assert_eq!(rows[0][i], "50 ml at 0:00 · 200 ml at 0:40");
    }

    #[test]
    fn deleted_brews_not_exported() {
        assert!(!brews_csv(&sample()).contains("deleted one"));
    }

    #[test]
    fn coffees_csv_has_stats() {
        let (h, rows) = read(&coffees_csv(&sample()));
        assert_eq!(h.join(","), "coffee,roaster,name,variety,producer,farm,station,country,region,altitude,latitude,longitude,process,harvest,density_g_l,moisture_pct,roast_level,roast_date,advertised_notes,brews,avg_score,best_score,coffee_id");
        assert_eq!(rows.len(), 1);
        let col = |name: &str| rows[0][h.iter().position(|x| x == name).unwrap()].clone();
        assert_eq!(col("brews"), "1");
        assert_eq!(col("avg_score"), "8.5");
    }

    #[test]
    fn write_exports_creates_three_files() {
        let d = tmpdir("write").join("nested");
        let files = write_exports(&sample(), &d).unwrap();
        assert_eq!(files.len(), 3);
        assert!(files.iter().all(|f| f.exists()));
        assert!(files.iter().any(|f| f.to_string_lossy().ends_with(".json")));
    }

    #[test]
    fn import_backup_into_empty_journal() {
        let d = tmpdir("import");
        let files = write_exports(&sample(), &d).unwrap();
        let json = files.iter().find(|f| f.extension().unwrap() == "json").unwrap();
        let mut j = Journal::default();
        let s = import_file(&mut j, json).unwrap();
        assert_eq!(s.added, 3);
        assert_eq!(j.live_brews().count(), 1);
    }

    #[test]
    fn import_rejects_non_journal_json() {
        let d = tmpdir("bad");
        let p = d.join("other.json");
        std::fs::write(&p, r#"{"hello": "world"}"#).unwrap();
        let mut j = sample();
        let before = j.clone();
        assert!(import_file(&mut j, &p).is_err());
        assert_eq!(j, before);
    }

    #[test]
    fn import_candidates_lists_json_newest_first_and_skips_missing_dirs() {
        let d = tmpdir("cands");
        std::fs::write(d.join("a.json"), "{}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(d.join("b.json"), "{}").unwrap();
        std::fs::write(d.join("c.csv"), "").unwrap();
        let c = import_candidates(&[d.clone(), d.join("missing")]);
        let names: Vec<String> = c.iter().map(|p| p.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(names, vec!["b.json", "a.json"]);
    }
}
