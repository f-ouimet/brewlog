//! Rule-based suggestions for the next brew of a coffee.

use crate::model::{Brew, Journal, fmt_num, fmt_ratio, group_key};
use crate::stats::{fmt_range, recipe_line, what_worked};

#[derive(Debug, Clone, PartialEq)]
pub struct Tip {
    pub title: String,
    pub detail: String,
}

/// Recipe line plus the pour steps on a second line, when there are any.
fn recipe_with_steps(b: &Brew) -> String {
    if b.steps.is_empty() {
        recipe_line(b)
    } else {
        format!("{}\nPours: {}", recipe_line(b), crate::model::fmt_steps(&b.steps))
    }
}

fn tip(title: impl Into<String>, detail: impl Into<String>) -> Tip {
    Tip { title: title.into(), detail: detail.into() }
}

/// Highest-scored live brew of a coffee; ties go to the newest.
pub fn best_brew<'a>(j: &'a Journal, coffee_id: &str) -> Option<&'a Brew> {
    j.brews_of(coffee_id)
        .into_iter()
        .filter(|b| b.score.is_some())
        .max_by(|a, b| a.score.unwrap().total_cmp(&b.score.unwrap()).then(a.brewed_at.cmp(&b.brewed_at)))
}

/// Tips for the next brew of `coffee_id` with `method`. The first tip is the main one.
pub fn next_brew_tips(
    j: &Journal,
    coffee_id: &str,
    method: &str,
    threshold: f64,
    coarser_is_higher: bool,
    today_ms: i64,
) -> Vec<Tip> {
    let mut tips = Vec::new();
    let Some(coffee) = j.coffee(coffee_id) else { return tips };
    let brews = j.brews_of(coffee_id);
    let method_key = group_key(method);
    let latest = brews
        .iter()
        .find(|b| !method_key.is_empty() && group_key(&b.method) == method_key)
        .or(brews.first())
        .copied();

    match latest {
        None => tips.push(tip("First brew", first_brew_hint(&method_key))),
        Some(b) => {
            if let Some(t) = extraction_tip(b, coarser_is_higher) {
                tips.push(t);
            }
            if let Some(t) = strength_tip(b) {
                tips.push(t);
            }
            let balanced = b.acid_bitter.abs() <= 1 && b.strength.abs() <= 1;
            match b.score {
                Some(s) if balanced && s >= threshold => {
                    tips.push(tip("Nailed it: repeat this recipe", recipe_with_steps(b)));
                }
                Some(_) if balanced => tips.push(tip(
                    "Balanced but not loved",
                    "The extraction sounds right. To explore, change the ratio by 1 or the water by 2 °C. \
                     Or this coffee may simply not be your style.",
                )),
                _ => {}
            }
        }
    }

    if let Some(best) = best_brew(j, coffee_id) {
        let when = chrono::DateTime::from_timestamp_millis(best.brewed_at)
            .map(|d| d.with_timezone(&chrono::Local).format(" on %b %-d").to_string())
            .unwrap_or_default();
        tips.push(tip(
            format!("Best so far: {}/10{when}", fmt_num(best.score)),
            recipe_with_steps(best),
        ));
    }

    // For a blend, use the first of its varieties that has liked brews.
    let latest_grinder = latest.map(|b| group_key(&b.grinder)).unwrap_or_default();
    let worked = what_worked(j, threshold, method);
    let found = coffee.varieties().into_iter().find_map(|variety| {
        let mut matches: Vec<_> = worked.iter().filter(|w| group_key(&w.variety) == group_key(&variety)).collect();
        matches.sort_by_key(|w| group_key(&w.grinder) != latest_grinder);
        matches.first().map(|w| (variety, (*w).clone()))
    });
    {
        if let Some((variety, w)) = &found {
            let mut parts = Vec::new();
            if w.clicks.is_some() {
                let g = if w.grinder.is_empty() { String::new() } else { format!("{} ", w.grinder) };
                parts.push(format!("{g}{} clicks", fmt_range(w.clicks, |x| fmt_num(Some(x)))));
            }
            if let Some((a, b)) = w.ratio {
                parts.push(if (a - b).abs() < 0.05 { fmt_ratio(Some(a)) } else { format!("{} to {}", fmt_ratio(Some(a)), fmt_ratio(Some(b))) });
            }
            if w.temp.is_some() {
                parts.push(format!("{} °C", fmt_range(w.temp, |x| fmt_num(Some(x)))));
            }
            let brews = if w.brews == 1 { "1 liked brew".to_string() } else { format!("{} liked brews", w.brews) };
            let method_txt = if w.method.is_empty() { String::new() } else { format!(" ({})", w.method) };
            tips.push(tip(
                format!("What worked for {variety}{method_txt}"),
                format!("From {brews}: {}", if parts.is_empty() { w.best_recipe.clone() } else { parts.join(" · ") }),
            ));
        }
    }

    if let Some(days) = days_off_roast(coffee.roast_date.as_deref(), today_ms)
        && (0..=4).contains(&days)
    {
        let d = match days {
            0 => "roasted today".to_string(),
            1 => "1 day off roast".to_string(),
            _ => format!("{days} days off roast"),
        };
        tips.push(tip(
            format!("Very fresh ({d})"),
            "Fresh coffee is still releasing gas, which can make it taste sharp and brew unevenly. \
             It usually settles after about a week.",
        ));
    }
    tips
}

/// Days between the roast date (`YYYY-MM-DD`) and `today_ms` in local time.
pub fn days_off_roast(roast_date: Option<&str>, today_ms: i64) -> Option<i64> {
    let roast = chrono::NaiveDate::parse_from_str(roast_date?.trim(), "%Y-%m-%d").ok()?;
    let today = chrono::DateTime::from_timestamp_millis(today_ms)?.with_timezone(&chrono::Local).date_naive();
    Some((today - roast).num_days())
}

fn extraction_tip(b: &Brew, coarser_is_higher: bool) -> Option<Tip> {
    let ab = b.acid_bitter;
    if ab.abs() < 2 {
        return None;
    }
    let sour = ab < 0;
    let steps = if ab.abs() >= 4 { 2.0 } else { 1.0 };
    let mut ideas = Vec::new();
    let finer_coarser = if sour { "finer" } else { "coarser" };
    match b.grind_clicks {
        Some(c) => {
            // Going finer means fewer clicks when a higher number is coarser.
            let delta = if sour == coarser_is_higher { -steps } else { steps };
            ideas.push(format!("grind {finer_coarser}: try {} clicks (was {})", fmt_num(Some(c + delta)), fmt_num(Some(c))));
        }
        None => ideas.push(format!("grind a little {finer_coarser}")),
    }
    match b.water_temp_c {
        Some(t) if sour => ideas.push(format!("or use {} °C water", fmt_num(Some((t + 2.0).min(100.0))))),
        Some(t) => ideas.push(format!("or use {} °C water", fmt_num(Some(t - 2.0)))),
        None if sour => ideas.push("or use hotter water".into()),
        None => ideas.push("or use slightly cooler water".into()),
    }
    ideas.push(if sour { "or brew 15-30 s longer".into() } else { "or brew 15-30 s shorter".into() });
    let mut detail = ideas.join(", ");
    detail[..1].make_ascii_uppercase();
    detail.push_str(". Change one thing at a time.");
    Some(if sour {
        tip("Tasted sour: extract more", detail)
    } else {
        tip("Tasted bitter: extract less", detail)
    })
}

fn strength_tip(b: &Brew) -> Option<Tip> {
    let st = b.strength;
    if st.abs() < 2 {
        return None;
    }
    let weak = st < 0;
    let detail = match (b.ratio(), b.water_ml) {
        (Some(r), Some(w)) => {
            let new_r = if weak { r - 1.0 } else { r + 1.0 };
            let dose = (w / new_r * 10.0).round() / 10.0;
            format!("Try {} instead of {}: {} g of coffee for {} ml of water.", fmt_ratio(Some(new_r)), fmt_ratio(Some(r)), fmt_num(Some(dose)), fmt_num(Some(w)))
        }
        _ if weak => "Use more coffee for the same water (a lower ratio, like 1:15 instead of 1:16).".into(),
        _ => "Use less coffee for the same water (a higher ratio, like 1:17 instead of 1:16).".into(),
    };
    Some(if weak { tip("Tasted weak: use more coffee", detail) } else { tip("Tasted strong: use less coffee", detail) })
}

fn first_brew_hint(method_key: &str) -> String {
    let start = if method_key.contains("espresso") {
        "1:2 (18 g in, 36 g out), 93 °C, 25-30 s"
    } else if method_key.contains("aeropress") {
        "1:14 (15 g, 210 ml), 85-90 °C, 2:00"
    } else if method_key.contains("french") || method_key.contains("press") {
        "1:15 (20 g, 300 ml), 95 °C, 4:00"
    } else if method_key.contains("moka") {
        "basket filled level, hot water up to the valve, off the heat as it gurgles"
    } else if method_key.contains("cold") {
        "1:8 concentrate, 12-18 h in the fridge, dilute to taste"
    } else {
        "1:16 (15 g, 250 ml), 93 °C, about 3:00"
    };
    format!("A good starting point: {start}. After tasting, move the sliders and the app will suggest what to change.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Brew, Coffee, Journal, now_ms};

    const DAY: i64 = 86_400_000;

    fn setup(acid_bitter: i8, strength: i8, score: Option<f64>, clicks: Option<f64>, temp: Option<f64>) -> (Journal, String) {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee { roaster: "Onyx".into(), variety: "Gesha".into(), ..Coffee::default() });
        j.upsert_brew(Brew {
            coffee_id: c.clone(),
            method: "V60".into(),
            grinder: "Comandante".into(),
            grind_clicks: clicks,
            water_temp_c: temp,
            coffee_g: Some(15.0),
            water_ml: Some(250.0),
            acid_bitter,
            strength,
            score,
            ..Brew::default()
        });
        (j, c)
    }

    fn all_text(t: &[Tip]) -> String {
        t.iter().map(|t| format!("{} {}", t.title, t.detail)).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn sour_suggests_finer_lower_number() {
        let (j, c) = setup(-3, 0, Some(6.0), Some(24.0), Some(93.0));
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].title.starts_with("Tasted sour"), "{t:?}");
        assert!(t[0].detail.contains("23 clicks"), "{}", t[0].detail);
        assert!(t[0].detail.contains("95 °C"), "{}", t[0].detail);
    }

    #[test]
    fn sour_with_reversed_grinder_suggests_higher_number() {
        let (j, c) = setup(-3, 0, Some(6.0), Some(24.0), None);
        let t = next_brew_tips(&j, &c, "V60", 8.0, false, now_ms());
        assert!(t[0].detail.contains("25 clicks"), "{}", t[0].detail);
    }

    #[test]
    fn very_bitter_suggests_two_steps_coarser() {
        let (j, c) = setup(4, 0, Some(5.0), Some(24.0), Some(99.0));
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].title.starts_with("Tasted bitter"), "{t:?}");
        assert!(t[0].detail.contains("26 clicks"), "{}", t[0].detail);
        assert!(t[0].detail.contains("97 °C"), "{}", t[0].detail);
    }

    #[test]
    fn hot_water_suggestion_is_capped_at_boiling() {
        let (j, c) = setup(-3, 0, Some(5.0), None, Some(99.0));
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].detail.contains("100 °C"), "{}", t[0].detail);
    }

    #[test]
    fn weak_suggests_lower_ratio_and_new_dose() {
        let (j, c) = setup(0, -2, Some(6.0), Some(24.0), None);
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].title.starts_with("Tasted weak"), "{t:?}");
        assert!(t[0].detail.contains("1:15.7"), "{}", t[0].detail);
        assert!(t[0].detail.contains("16 g"), "{}", t[0].detail);
    }

    #[test]
    fn strong_suggests_higher_ratio() {
        let (j, c) = setup(0, 3, Some(6.0), None, None);
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].title.starts_with("Tasted strong"), "{t:?}");
        assert!(t[0].detail.contains("1:17.7"), "{}", t[0].detail);
    }

    #[test]
    fn balanced_and_loved_says_repeat() {
        let (j, c) = setup(0, 1, Some(9.0), Some(24.0), Some(93.0));
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].title.to_lowercase().contains("repeat"), "{t:?}");
        assert!(t[0].detail.contains("24 clicks"));
    }

    #[test]
    fn balanced_but_not_loved_suggests_exploring() {
        let (j, c) = setup(1, 0, Some(6.0), None, None);
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        assert!(t[0].title.starts_with("Balanced but not loved"), "{t:?}");
    }

    #[test]
    fn tips_missing_values() {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee::default());
        j.upsert_brew(Brew { coffee_id: c.clone(), acid_bitter: -4, strength: -4, score: Some(3.0), ..Brew::default() });
        let t = next_brew_tips(&j, &c, "", 8.0, true, now_ms());
        assert!(t[0].title.starts_with("Tasted sour"));
        let text = all_text(&t);
        assert!(text.contains("Tasted weak"));
        for bad in ["NaN", "None", "inf", "Some("] {
            assert!(!text.contains(bad), "{bad} in {text}");
        }
    }

    #[test]
    fn best_so_far_is_shown() {
        let (mut j, c) = setup(-3, 0, Some(6.0), Some(24.0), None);
        j.upsert_brew(Brew { coffee_id: c.clone(), method: "V60".into(), grind_clicks: Some(21.0), score: Some(8.5), brewed_at: 1, ..Brew::default() });
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        let best = t.iter().find(|t| t.title.starts_with("Best so far")).expect("best tip");
        assert!(best.title.contains("8.5"));
        assert!(best.detail.contains("21 clicks"));
    }

    #[test]
    fn best_so_far_includes_pour_steps() {
        let (mut j, c) = setup(0, 0, Some(9.0), Some(24.0), None);
        let mut b = j.brews_of(&c)[0].clone();
        b.steps = vec![crate::model::BrewStep { water_ml: Some(50.0), at_s: Some(0) }];
        j.upsert_brew(b);
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        let best = t.iter().find(|t| t.title.starts_with("Best so far")).unwrap();
        assert!(best.detail.contains("Pours: 50 ml at 0:00"), "{}", best.detail);
        assert!(t[0].detail.contains("Pours: 50 ml at 0:00"), "{}", t[0].detail);
    }

    #[test]
    fn what_worked_for_variety_from_other_coffees() {
        let (mut j, c) = setup(0, 0, None, None, None);
        let other = j.upsert_coffee(Coffee { variety: "gesha".into(), ..Coffee::default() });
        j.upsert_brew(Brew { coffee_id: other, method: "V60".into(), grinder: "Comandante".into(), grind_clicks: Some(22.0), score: Some(9.0), ..Brew::default() });
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now_ms());
        let w = t.iter().find(|t| t.title.starts_with("What worked for Gesha")).expect("variety tip");
        assert!(w.detail.contains("22 clicks"), "{}", w.detail);
    }

    #[test]
    fn what_worked_matches_any_variety_of_a_blend() {
        let mut j = Journal::default();
        let blend = j.upsert_coffee(Coffee { variety: "Bourbon, Caturra".into(), ..Coffee::default() });
        let other = j.upsert_coffee(Coffee { variety: "Caturra".into(), ..Coffee::default() });
        j.upsert_brew(Brew { coffee_id: other, method: "V60".into(), grind_clicks: Some(25.0), score: Some(9.0), ..Brew::default() });
        let t = next_brew_tips(&j, &blend, "V60", 8.0, true, now_ms());
        let w = t.iter().find(|t| t.title.starts_with("What worked for Caturra")).expect("variety tip");
        assert!(w.detail.contains("25 clicks"), "{}", w.detail);
    }

    #[test]
    fn very_fresh_roast_is_flagged() {
        let mut j = Journal::default();
        let now = now_ms();
        let two_days_ago = chrono::DateTime::from_timestamp_millis(now - 2 * DAY).unwrap()
            .with_timezone(&chrono::Local).format("%Y-%m-%d").to_string();
        let c = j.upsert_coffee(Coffee { roast_date: Some(two_days_ago), ..Coffee::default() });
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now);
        assert!(t.iter().any(|t| t.title == "Very fresh (2 days off roast)"), "{t:?}");
    }

    #[test]
    fn roasted_today_reads_naturally() {
        let mut j = Journal::default();
        let now = now_ms();
        let today = chrono::DateTime::from_timestamp_millis(now).unwrap().with_timezone(&chrono::Local).format("%Y-%m-%d").to_string();
        let c = j.upsert_coffee(Coffee { roast_date: Some(today), ..Coffee::default() });
        let t = next_brew_tips(&j, &c, "V60", 8.0, true, now);
        assert!(t.iter().any(|t| t.title == "Very fresh (roasted today)"), "{t:?}");
    }

    #[test]
    fn no_brews_gives_starting_point() {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee::default());
        let t = next_brew_tips(&j, &c, "AeroPress", 8.0, true, now_ms());
        assert_eq!(t[0].title, "First brew");
        assert!(t[0].detail.contains("1:14"));
    }

    #[test]
    fn best_brew_prefers_highest_then_newest() {
        let mut j = Journal::default();
        let c = j.upsert_coffee(Coffee::default());
        j.upsert_brew(Brew { coffee_id: c.clone(), score: Some(8.0), brewed_at: 10, ..Brew::default() });
        let newer = j.upsert_brew(Brew { coffee_id: c.clone(), score: Some(8.0), brewed_at: 20, ..Brew::default() });
        j.upsert_brew(Brew { coffee_id: c.clone(), score: None, brewed_at: 30, ..Brew::default() });
        assert_eq!(best_brew(&j, &c).unwrap().id, newer);
    }
}
