//! Summaries, grouping and the "what worked" insights.

use crate::model::{Brew, Journal, fmt_num, fmt_ratio, fmt_time, group_key, split_varieties};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct CoffeeSummary {
    pub coffee_id: String,
    pub title: String,
    pub roaster: String,
    pub country: String,
    pub region: String,
    pub variety: String,
    pub process: String,
    pub avg: Option<f64>,
    pub best: Option<f64>,
    /// Number of brews (scored or not).
    pub count: usize,
    /// Number of scored brews (weights group averages).
    pub scored: usize,
    pub last_brewed: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    Coffee,
    Roaster,
    Variety,
    Country,
    Region,
    Process,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Recent,
    Best,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// Empty when grouping by coffee.
    pub label: String,
    pub avg: Option<f64>,
    /// Number of coffees in the group.
    pub count: usize,
    pub items: Vec<CoffeeSummary>,
}

pub const UNKNOWN: &str = "Unknown";

/// One summary per live coffee, in journal order.
pub fn summaries(j: &Journal) -> Vec<CoffeeSummary> {
    let mut by_coffee: HashMap<&str, Vec<&Brew>> = HashMap::new();
    for b in j.live_brews() {
        by_coffee.entry(b.coffee_id.as_str()).or_default().push(b);
    }
    j.live_coffees()
        .map(|c| {
            let brews = by_coffee.get(c.id.as_str()).map(Vec::as_slice).unwrap_or(&[]);
            let scores: Vec<f64> = brews.iter().filter_map(|b| b.score).collect();
            CoffeeSummary {
                coffee_id: c.id.clone(),
                title: c.title(),
                roaster: c.roaster.trim().to_string(),
                country: c.country.trim().to_string(),
                region: c.region.trim().to_string(),
                variety: c.variety.trim().to_string(),
                process: c.process.trim().to_string(),
                avg: mean(&scores),
                best: scores.iter().cloned().fold(None, |m, s| Some(m.map_or(s, |m: f64| m.max(s)))),
                count: brews.len(),
                scored: scores.len(),
                last_brewed: brews.iter().map(|b| b.brewed_at).max(),
            }
        })
        .collect()
}

/// Coffees filtered by `query`, grouped by `by`, groups sorted by label
/// ("Unknown" last), coffees inside each group sorted by `sort`.
pub fn group(j: &Journal, by: GroupBy, sort: SortBy, query: &str) -> Vec<Group> {
    let q = group_key(query);
    let matches: std::collections::HashSet<&str> = j
        .live_coffees()
        .filter(|c| {
            q.is_empty()
                || [
                    &c.roaster, &c.name, &c.variety, &c.producer, &c.farm, &c.station, &c.country, &c.region,
                    &c.process, &c.advertised_notes,
                ]
                    .iter()
                    .any(|f| group_key(f).contains(&q))
        })
        .map(|c| c.id.as_str())
        .collect();
    let items: Vec<CoffeeSummary> =
        summaries(j).into_iter().filter(|s| matches.contains(s.coffee_id.as_str())).collect();

    // A coffee can sit in several groups: a blend appears under each of its varieties.
    let values = |s: &CoffeeSummary| -> Vec<String> {
        let one = |v: &str| vec![v.split_whitespace().collect::<Vec<_>>().join(" ")];
        match by {
            GroupBy::Coffee => vec![String::new()],
            GroupBy::Roaster => one(&s.roaster),
            GroupBy::Variety => {
                let v = split_varieties(&s.variety);
                if v.is_empty() { vec![String::new()] } else { v }
            }
            GroupBy::Country => one(&s.country),
            GroupBy::Region => one(&s.region),
            GroupBy::Process => one(&s.process),
        }
    };

    // (key, spellings seen, coffees)
    let mut buckets: Vec<(String, Vec<String>, Vec<CoffeeSummary>)> = Vec::new();
    for s in items {
        for v in values(&s) {
            let key = group_key(&v);
            match buckets.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, spellings, list)) => {
                    spellings.push(v);
                    list.push(s.clone());
                }
                None => buckets.push((key, vec![v], vec![s.clone()])),
            }
        }
    }

    let mut groups: Vec<Group> = buckets
        .into_iter()
        .map(|(key, spellings, mut items)| {
            let label = if by == GroupBy::Coffee {
                String::new()
            } else if key.is_empty() {
                UNKNOWN.to_string()
            } else {
                most_common(spellings.into_iter())
            };
            let total: f64 = items.iter().filter_map(|s| s.avg.map(|a| a * s.scored as f64)).sum();
            let scored: usize = items.iter().map(|s| s.scored).sum();
            sort_items(&mut items, sort);
            Group { label, avg: (scored > 0).then(|| total / scored as f64), count: items.len(), items }
        })
        .collect();
    groups.sort_by(|a, b| {
        (a.label == UNKNOWN).cmp(&(b.label == UNKNOWN)).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    groups
}

/// Coffees with at least one scored brew, best average first.
pub fn liked(j: &Journal) -> Vec<CoffeeSummary> {
    let mut v: Vec<CoffeeSummary> = summaries(j).into_iter().filter(|s| s.avg.is_some()).collect();
    v.sort_by(|a, b| desc(a.avg, b.avg).then_with(|| desc(a.best, b.best)));
    v
}

/// The recipes behind liked brews, per (variety, method, grinder).
#[derive(Debug, Clone, PartialEq)]
pub struct WhatWorked {
    pub variety: String,
    pub method: String,
    pub grinder: String,
    pub brews: usize,
    pub clicks: Option<(f64, f64)>,
    pub ratio: Option<(f64, f64)>,
    pub temp: Option<(f64, f64)>,
    pub time: Option<(u32, u32)>,
    pub best_recipe: String,
    pub best_score: f64,
}

pub fn what_worked(j: &Journal, threshold: f64, method_filter: &str) -> Vec<WhatWorked> {
    let filter = group_key(method_filter);
    // (variety, method, grinder) keys → liked brews with their coffee's variety spelling.
    type Bucket<'a> = ((String, String, String), Vec<(&'a Brew, String)>);
    let mut buckets: Vec<Bucket> = Vec::new();
    for b in j.live_brews() {
        if b.score.is_none_or(|s| s < threshold) || (!filter.is_empty() && group_key(&b.method) != filter) {
            continue;
        }
        // A blend's brew counts towards each of its varieties.
        let mut varieties = j.coffee(&b.coffee_id).map(|c| c.varieties()).unwrap_or_default();
        if varieties.is_empty() {
            varieties.push(String::new());
        }
        for variety in varieties {
            let key = (group_key(&variety), group_key(&b.method), group_key(&b.grinder));
            match buckets.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push((b, variety)),
                None => buckets.push((key, vec![(b, variety)])),
            }
        }
    }
    let mut out: Vec<WhatWorked> = buckets
        .into_iter()
        .map(|(_, v)| {
            let best = v
                .iter()
                .map(|(b, _)| *b)
                .max_by(|a, b| a.score.partial_cmp(&b.score).unwrap().then(a.brewed_at.cmp(&b.brewed_at)))
                .unwrap();
            let variety = most_common(v.iter().map(|(_, var)| collapse(var)));
            WhatWorked {
                variety: if variety.is_empty() { "Unknown variety".into() } else { variety },
                method: most_common(v.iter().map(|(b, _)| collapse(&b.method))),
                grinder: most_common(v.iter().map(|(b, _)| collapse(&b.grinder))),
                brews: v.len(),
                clicks: range(v.iter().filter_map(|(b, _)| b.grind_clicks)),
                ratio: range(v.iter().filter_map(|(b, _)| b.ratio())),
                temp: range(v.iter().filter_map(|(b, _)| b.water_temp_c)),
                time: range(v.iter().filter_map(|(b, _)| b.brew_time_s.map(f64::from)))
                    .map(|(a, b)| (a as u32, b as u32)),
                best_recipe: recipe_line(best),
                best_score: best.score.unwrap_or_default(),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.variety.to_lowercase().cmp(&b.variety.to_lowercase()).then_with(|| b.best_score.total_cmp(&a.best_score))
    });
    out
}

/// "15 g · 250 ml · 1:16.7 · Comandante 22 clicks · 94 °C · 2:45", skipping missing parts.
pub fn recipe_line(b: &Brew) -> String {
    let mut parts: Vec<String> = Vec::new();
    if b.coffee_g.is_some() {
        parts.push(format!("{} g", fmt_num(b.coffee_g)));
    }
    if b.water_ml.is_some() {
        parts.push(format!("{} ml", fmt_num(b.water_ml)));
    }
    if b.ratio().is_some() {
        parts.push(fmt_ratio(b.ratio()));
    }
    let grind = match (b.grinder.trim(), b.grind_clicks) {
        ("", None) => String::new(),
        (g, None) => g.to_string(),
        ("", c) => format!("{} clicks", fmt_num(c)),
        (g, c) => format!("{g} {} clicks", fmt_num(c)),
    };
    if !grind.is_empty() {
        parts.push(grind);
    }
    if b.water_temp_c.is_some() {
        parts.push(format!("{} °C", fmt_num(b.water_temp_c)));
    }
    if b.brew_time_s.is_some() {
        parts.push(fmt_time(b.brew_time_s));
    }
    parts.join(" · ")
}

/// Formats a (min, max) range: "20-24" or "20" when equal.
pub fn fmt_range(r: Option<(f64, f64)>, fmt: impl Fn(f64) -> String) -> String {
    match r {
        None => String::new(),
        Some((a, b)) if (a - b).abs() < 1e-9 => fmt(a),
        Some((a, b)) => format!("{}-{}", fmt(a), fmt(b)),
    }
}

fn sort_items(items: &mut [CoffeeSummary], sort: SortBy) {
    match sort {
        SortBy::Recent => items.sort_by_key(|s| std::cmp::Reverse(s.last_brewed)),
        SortBy::Best => items.sort_by(|a, b| desc(a.avg, b.avg).then_with(|| desc(a.best, b.best))),
    }
}

/// Descending order for optional scores, `None` last.
fn desc(a: Option<f64>, b: Option<f64>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn range(it: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    it.fold(None, |r, x| Some(r.map_or((x, x), |(a, b): (f64, f64)| (a.min(x), b.max(x)))))
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Most frequent spelling; ties go to the first seen.
fn most_common(it: impl Iterator<Item = String>) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for s in it {
        match counts.iter_mut().find(|(k, _)| *k == s) {
            Some((_, n)) => *n += 1,
            None => counts.push((s, 1)),
        }
    }
    let max = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    counts.into_iter().find(|(_, n)| *n == max).map(|(s, _)| s).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Brew, Coffee, Journal};

    fn add_coffee(j: &mut Journal, roaster: &str, variety: &str) -> String {
        j.upsert_coffee(Coffee { roaster: roaster.into(), variety: variety.into(), ..Coffee::default() })
    }

    fn add_brew(j: &mut Journal, coffee: &str, score: Option<f64>, clicks: Option<f64>, method: &str) -> String {
        j.upsert_brew(Brew {
            coffee_id: coffee.into(),
            score,
            grind_clicks: clicks,
            method: method.into(),
            grinder: "Comandante".into(),
            coffee_g: Some(15.0),
            water_ml: Some(250.0),
            ..Brew::default()
        })
    }

    #[test]
    fn summary_avg_best_count() {
        let mut j = Journal::default();
        let c = add_coffee(&mut j, "Onyx", "Gesha");
        add_brew(&mut j, &c, Some(7.0), None, "V60");
        add_brew(&mut j, &c, Some(8.5), None, "V60");
        add_brew(&mut j, &c, None, None, "V60");
        let s = &summaries(&j)[0];
        assert_eq!(s.avg, Some(7.75));
        assert_eq!(s.best, Some(8.5));
        assert_eq!(s.count, 3);
        assert!(s.last_brewed.is_some());
    }

    #[test]
    fn summary_ignores_deleted_brews() {
        let mut j = Journal::default();
        let c = add_coffee(&mut j, "Onyx", "Gesha");
        add_brew(&mut j, &c, Some(6.0), None, "V60");
        let gone = add_brew(&mut j, &c, Some(10.0), None, "V60");
        j.delete_brew(&gone);
        let s = &summaries(&j)[0];
        assert_eq!((s.avg, s.best, s.count), (Some(6.0), Some(6.0), 1));
    }

    #[test]
    fn group_by_roaster_merges_spellings_and_puts_unknown_last() {
        let mut j = Journal::default();
        add_coffee(&mut j, "Onyx ", "a");
        add_coffee(&mut j, "onyx", "b");
        add_coffee(&mut j, "Onyx", "c");
        add_coffee(&mut j, "", "d");
        add_coffee(&mut j, "Sey", "e");
        let g = group(&j, GroupBy::Roaster, SortBy::Recent, "");
        let labels: Vec<&str> = g.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, vec!["Onyx", "Sey", "Unknown"]);
        assert_eq!(g[0].count, 3);
    }

    #[test]
    fn group_by_coffee_is_one_flat_group() {
        let mut j = Journal::default();
        add_coffee(&mut j, "Onyx", "a");
        add_coffee(&mut j, "Sey", "b");
        let g = group(&j, GroupBy::Coffee, SortBy::Recent, "");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].label, "");
        assert_eq!(g[0].items.len(), 2);
    }

    #[test]
    fn group_sort_best_puts_highest_avg_first() {
        let mut j = Journal::default();
        let low = add_coffee(&mut j, "Onyx", "low");
        let high = add_coffee(&mut j, "Onyx", "high");
        add_brew(&mut j, &low, Some(5.0), None, "V60");
        add_brew(&mut j, &high, Some(9.0), None, "V60");
        let g = group(&j, GroupBy::Coffee, SortBy::Best, "");
        assert_eq!(g[0].items[0].coffee_id, high);
    }

    #[test]
    fn search_matches_variety_case_insensitively() {
        let mut j = Journal::default();
        add_coffee(&mut j, "Onyx", "Gesha");
        add_coffee(&mut j, "Sey", "SL28");
        let g = group(&j, GroupBy::Coffee, SortBy::Recent, "gesha");
        assert_eq!(g[0].items.len(), 1);
        assert_eq!(g[0].items[0].variety, "Gesha");
    }

    #[test]
    fn group_avg_weights_every_scored_brew() {
        let mut j = Journal::default();
        let a = add_coffee(&mut j, "Onyx", "a");
        let b = add_coffee(&mut j, "Onyx", "b");
        add_brew(&mut j, &a, Some(6.0), None, "V60");
        add_brew(&mut j, &a, Some(6.0), None, "V60");
        add_brew(&mut j, &b, Some(9.0), None, "V60");
        let g = group(&j, GroupBy::Roaster, SortBy::Recent, "");
        assert_eq!(g[0].avg, Some(7.0));
    }

    #[test]
    fn multi_variety_coffee_is_in_each_variety_group() {
        let mut j = Journal::default();
        add_coffee(&mut j, "Onyx", "Bourbon, Caturra");
        add_coffee(&mut j, "Sey", "caturra");
        let g = group(&j, GroupBy::Variety, SortBy::Recent, "");
        let labels: Vec<(&str, usize)> = g.iter().map(|g| (g.label.as_str(), g.count)).collect();
        assert_eq!(labels, vec![("Bourbon", 1), ("Caturra", 2)]);
    }

    #[test]
    fn group_by_region() {
        let mut j = Journal::default();
        j.upsert_coffee(Coffee { region: "Guji".into(), country: "Ethiopia".into(), ..Coffee::default() });
        j.upsert_coffee(Coffee { region: "guji ".into(), ..Coffee::default() });
        j.upsert_coffee(Coffee::default());
        let g = group(&j, GroupBy::Region, SortBy::Recent, "");
        let labels: Vec<(&str, usize)> = g.iter().map(|g| (g.label.as_str(), g.count)).collect();
        assert_eq!(labels, vec![("Guji", 2), ("Unknown", 1)]);
    }

    #[test]
    fn search_matches_origin_fields() {
        let mut j = Journal::default();
        j.upsert_coffee(Coffee { station: "Kamwangi Factory".into(), ..Coffee::default() });
        j.upsert_coffee(Coffee { farm: "Finca Tamana".into(), ..Coffee::default() });
        j.upsert_coffee(Coffee { region: "Huila".into(), ..Coffee::default() });
        for q in ["kamwangi", "tamana", "huila"] {
            assert_eq!(group(&j, GroupBy::Coffee, SortBy::Recent, q)[0].items.len(), 1, "{q}");
        }
    }

    #[test]
    fn what_worked_counts_a_blend_under_each_variety() {
        let mut j = Journal::default();
        let c = add_coffee(&mut j, "Onyx", "Bourbon, Caturra");
        add_brew(&mut j, &c, Some(9.0), Some(22.0), "V60");
        let w = what_worked(&j, 8.0, "");
        let varieties: Vec<&str> = w.iter().map(|w| w.variety.as_str()).collect();
        assert_eq!(varieties, vec!["Bourbon", "Caturra"]);
    }

    #[test]
    fn liked_ranks_by_average() {
        let mut j = Journal::default();
        let a = add_coffee(&mut j, "Onyx", "a");
        let b = add_coffee(&mut j, "Sey", "b");
        add_coffee(&mut j, "Unbrewed", "c");
        add_brew(&mut j, &a, Some(6.0), None, "V60");
        add_brew(&mut j, &b, Some(8.0), None, "V60");
        let l = liked(&j);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].coffee_id, b);
    }

    #[test]
    fn what_worked_ranges_only_liked_brews() {
        let mut j = Journal::default();
        let c1 = add_coffee(&mut j, "Onyx", "Gesha");
        let c2 = add_coffee(&mut j, "Sey", "gesha ");
        add_brew(&mut j, &c1, Some(8.0), Some(20.0), "V60");
        add_brew(&mut j, &c2, Some(9.0), Some(24.0), "v60");
        add_brew(&mut j, &c2, Some(6.0), Some(30.0), "V60");
        let w = what_worked(&j, 8.0, "");
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].brews, 2);
        assert_eq!(w[0].clicks, Some((20.0, 24.0)));
        assert_eq!(w[0].best_score, 9.0);
        assert!(w[0].best_recipe.contains("24 clicks"));
    }

    #[test]
    fn what_worked_method_filter() {
        let mut j = Journal::default();
        let c = add_coffee(&mut j, "Onyx", "Gesha");
        add_brew(&mut j, &c, Some(9.0), Some(20.0), "V60");
        add_brew(&mut j, &c, Some(9.0), Some(8.0), "Espresso");
        assert_eq!(what_worked(&j, 8.0, "espresso").len(), 1);
        assert_eq!(what_worked(&j, 8.0, "").len(), 2);
    }

    #[test]
    fn recipe_line_skips_missing_parts() {
        let b = Brew { coffee_g: Some(15.0), water_ml: Some(250.0), water_temp_c: Some(94.0), brew_time_s: Some(165), ..Brew::default() };
        assert_eq!(recipe_line(&b), "15 g · 250 ml · 1:16.7 · 94 °C · 2:45");
        let b = Brew { grind_clicks: Some(22.0), grinder: "Comandante".into(), ..Brew::default() };
        assert_eq!(recipe_line(&b), "Comandante 22 clicks");
        assert_eq!(recipe_line(&Brew::default()), "");
    }
}
