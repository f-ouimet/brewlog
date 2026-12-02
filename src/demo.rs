//! Sample journal, loaded only when `BREWLOG_DEMO` is set and the journal is
//! empty. Used for screenshots and trying the app out.

use crate::model::{Brew, BrewStep, Coffee, Journal, now_ms};

const DAY: i64 = 86_400_000;

pub fn demo_journal() -> Journal {
    let mut j = Journal::default();
    let now = now_ms();
    let roast = |days: i64| {
        chrono::DateTime::from_timestamp_millis(now - days * DAY)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
    };
    // (roaster, name, varieties, producer, farm/co-op, station, country, region, process, roast, days since roast, notes)
    let coffees = [
        ("Onyx Coffee Lab", "Hambela Estate", "Heirloom", "", "Hambela Estate", "Dimtu", "Ethiopia", "Guji", "Natural", 3, 12, "Blueberry, jasmine, dark chocolate"),
        ("Sey", "La Palma Gesha", "Gesha", "Elías Roa", "Finca La Palma", "", "Colombia", "Huila", "Washed", 2, 20, "Bergamot, peach, honey"),
        ("Square Mile", "Kamwangi AA", "SL28, SL34", "", "New Ngariama Co-op", "Kamwangi Factory", "Kenya", "Kirinyaga", "Washed", 4, 9, "Blackcurrant, grapefruit, cane sugar"),
        ("Tim Wendelboe", "Finca Tamana", "Caturra", "Elías Roa", "Finca Tamana", "", "Colombia", "Huila", "Washed", 3, 30, "Red apple, caramel, cocoa"),
        ("Onyx Coffee Lab", "Southern Weather", "Bourbon, Caturra", "", "", "", "", "", "", 6, 6, "Milk chocolate, toffee, citrus"),
        ("Friedhats", "Daterra Sweet Collection", "Bourbon", "", "Daterra", "", "Brazil", "Cerrado Mineiro", "Natural", 5, 3, "Hazelnut, brown sugar, dried fig"),
    ];
    let mut ids = Vec::new();
    for (roaster, name, variety, producer, farm, station, country, region, process, level, days, notes) in coffees {
        ids.push(j.upsert_coffee(Coffee {
            roaster: roaster.into(),
            name: name.into(),
            variety: variety.into(),
            producer: producer.into(),
            farm: farm.into(),
            station: station.into(),
            country: country.into(),
            region: region.into(),
            process: process.into(),
            roast_level: level,
            roast_date: roast(days),
            advertised_notes: notes.into(),
            ..Coffee::default()
        }));
    }
    // (coffee, days ago, method, clicks, g, temp, ml, secs, acid_bitter, strength, score, notes)
    type Row = (usize, i64, &'static str, f64, f64, f64, f64, u32, i8, i8, f64, &'static str);
    let brews: [Row; 16] = [
        (0, 9, "V60", 26.0, 15.0, 93.0, 250.0, 165, -3, -1, 6.5, "Bright but thin, a bit sour at the end"),
        (0, 7, "V60", 24.0, 15.0, 94.0, 250.0, 180, -1, 0, 8.0, "Much sweeter. Blueberry is there"),
        (0, 5, "V60", 23.0, 15.0, 94.0, 245.0, 190, 0, 0, 9.0, "Jam-like, long chocolate finish"),
        (0, 1, "AeroPress", 16.0, 15.0, 88.0, 210.0, 120, 1, 2, 7.5, "Heavy, slightly drying"),
        (1, 15, "V60", 22.0, 15.0, 95.0, 250.0, 175, -2, -2, 7.0, "Delicate, tea-like, a touch sour"),
        (1, 12, "V60", 21.0, 16.0, 95.0, 250.0, 185, 0, 0, 9.5, "Peach and bergamot, super clean"),
        (1, 4, "Kalita Wave", 23.0, 16.0, 94.0, 250.0, 200, 0, -1, 8.5, "Sweet, a little muted"),
        (2, 6, "V60", 24.0, 15.0, 96.0, 250.0, 170, -4, 0, 5.5, "Very sour, grapefruit overload"),
        (2, 3, "V60", 22.0, 15.0, 96.0, 250.0, 185, -1, 0, 8.0, "Blackcurrant, juicy"),
        (3, 25, "French press", 34.0, 20.0, 95.0, 320.0, 240, 2, 1, 6.5, "Muddy and a bit bitter"),
        (3, 20, "V60", 25.0, 15.0, 93.0, 250.0, 175, 0, 0, 8.0, "Caramel apple, easy drinking"),
        (4, 4, "Espresso", 8.0, 18.0, 93.0, 38.0, 29, 3, 2, 6.0, "Too bitter, ashy finish"),
        (4, 2, "Espresso", 9.0, 18.0, 92.0, 40.0, 27, 1, 1, 7.5, "Better, toffee comes through"),
        (5, 2, "V60", 27.0, 15.0, 92.0, 250.0, 170, 0, -2, 6.5, "Nutty, flat, too weak"),
        (5, 1, "AeroPress", 15.0, 16.0, 90.0, 220.0, 110, 0, 0, 7.0, "Fine, hazelnut. Very fresh roast"),
        (2, 0, "V60", 21.0, 15.0, 96.0, 250.0, 195, 0, 0, 8.5, "Best so far for this one"),
    ];
    for (c, days, method, clicks, g, temp, ml, secs, ab, st, score, notes) in brews {
        // Pour-overs get a bloom plus two equal pours.
        let steps = if matches!(method, "V60" | "Kalita Wave") {
            let bloom = (g * 3.0 / 5.0).round() * 5.0;
            let pour = ((ml - bloom) / 2.0).round();
            vec![
                BrewStep { water_ml: Some(bloom), at_s: Some(0) },
                BrewStep { water_ml: Some(pour), at_s: Some(45) },
                BrewStep { water_ml: Some(ml - bloom - pour), at_s: Some(90) },
            ]
        } else {
            Vec::new()
        };
        j.upsert_brew(Brew {
            steps,
            coffee_id: ids[c].clone(),
            brewed_at: now - days * DAY - 3 * 3_600_000,
            method: method.into(),
            grinder: if method == "Espresso" { "Niche Zero".into() } else { "Comandante C40".into() },
            grind_clicks: Some(clicks),
            coffee_g: Some(g),
            water_temp_c: Some(temp),
            water_ml: Some(ml),
            brew_time_s: Some(secs),
            acid_bitter: ab,
            strength: st,
            score: Some(score),
            my_notes: notes.into(),
            ..Brew::default()
        });
    }
    j
}
