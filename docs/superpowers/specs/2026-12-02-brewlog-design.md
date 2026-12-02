# Brewlog: coffee tasting journal (design)

Date: 2026-12-02
Status: approved 2026-12-02, with the user's change to Rust + Slint

## 1. Why

A personal journal for coffee brewing and tasting, used on a Linux computer and an Android phone, with the same data on both.

When the user looks back through the log, they want to find:

1. **Which coffees they liked.**
2. **What worked for a bean variety:** the grind settings and coffee:water ratios behind their best cups.
3. **How to make the next brew better:** concrete tips based on how the last one tasted.

Every insight feature below exists to answer one of those three questions.

## 2. Goals, non-goals, anti-goals

**Goals**
- Log coffees (one per bag) and brews quickly, on Linux and on Android.
- Every brew belongs to exactly one coffee, so brews of the same coffee always group together.
- Group coffees by roaster, bean variety, country of production (and process).
- Score each brew out of 10.
- Answer the three questions above inside the app.
- Easy export: CSV for spreadsheets, JSON for a full backup.
- Sync between the phone and the Linux app over home Wi-Fi.
- Lightweight: small language, small framework, no server or account.

**Non-goals (for now)**
- Cloud sync or accounts. No internet needed.
- Photos of bags, bean inventory or bag weight left, sharing with friends.
- Multiple users.
- Automatic discovery of the computer on the network (the phone gets the address typed in once).

**Anti-goals (would make it a failure even if it works)**
- Grouping split by typos ("Onyx" vs "onyx "). Prevent with pick lists of past values and case- and space-insensitive grouping.
- Sync that loses or duplicates entries.
- Logging that takes longer than the brew. Only the coffee is required, and a new brew starts prefilled from the last or best brew of that coffee.

## 3. Constraints

- The build workspace has Rust 1.97 and crates.io, but not rustup targets, GitHub, or Google's Android download servers. Consequences:
  - The Linux app is built, run and tested here (screenshots under a virtual display).
  - The Android APK cannot be built, type-checked or run here. It is built by a GitHub Actions workflow (included) or by the user locally with `cargo apk2`. Android-only code is kept small and isolated behind `#[cfg(target_os = "android")]`, and checked against the crate sources by hand.
- Android blocks plain-HTTP traffic by default; the manifest opts in (`uses_cleartext_traffic`), since LAN sync uses HTTP.
- A plain Rust Android app (NativeActivity, no Java code) cannot easily open the Android share sheet or system file picker. See section 9 for how export/import work on the phone instead.

## 4. Approaches considered

| Option | Trade-offs | Verdict |
|---|---|---|
| **Rust + Slint** | One codebase, UI declared in `.slint` markup with the Material style. Smallest, fastest binaries (a few MB). Slint draws its own UI, so the Linux build tested here behaves like the phone build. Android support is younger; share sheet / file picker would need JNI. | **Picked by the user** |
| Python + Kivy (KivyMD widgets) | One codebase, easy to tweak, mature Android path. Bigger APK and slower start. | My original pick; not chosen |
| Go + Fyne | One codebase, small binaries. Its libraries can't be downloaded in this workspace, so it could not be compiled or tested before delivery. | Ruled out |

Sync approaches:

| Option | Trade-offs | Verdict |
|---|---|---|
| **Direct Wi-Fi sync** (Linux app hosts, phone connects) | Self-contained, no third party. Both devices must be on the same network and the Linux app must be open. | **Picked** |
| Shared folder (Syncthing, Nextcloud) | Works away from home, but needs extra software and risks file conflicts. | Partly covered: JSON export/import merges safely, so a backup file can be moved any way the user likes. |

## 5. Data

All records have `id` (UUID4), `created_at`, `updated_at` (epoch ms) and `deleted` (tombstone for sync).

**Coffee** (the "About" section; one per bag)
| Field | Type | Notes |
|---|---|---|
| roaster | text, pick list | |
| name | text, optional | Name printed on the bag. Added. |
| variety | text, pick list | e.g. Gesha, SL28, "Bourbon/Caturra". Treated as one label. |
| producer | text | Farm, washing station or producer. |
| country | text, pick list | **Added** (needed for "group by country"). |
| process | pick list + free text | Washed, Natural, Honey, Anaerobic, Other. Added. |
| roast_level | 1-10 slider | Light → Dark. |
| roast_date | date, optional | Added. Gives "days off roast" on each brew. |
| advertised_notes | text | Stored on the coffee, shown and editable in every brew's Tasting section. |

**Brew**
| Field | Type | Notes |
|---|---|---|
| coffee_id | required | |
| brewed_at | datetime | Defaults to now; editable. |
| method | pick list + free text | V60, Kalita, Chemex, AeroPress, French press, Espresso, Moka, Cold brew, Other. Added. |
| grinder | text, pick list | |
| grind_clicks | number (decimals allowed) | |
| coffee_g | number | |
| water_temp_c | number | |
| water_ml | number | Hint for espresso: enter drink yield. |
| brew_time_s | seconds | Typed as m:ss, or filled by a built-in timer (added). |
| ratio | derived | Shown as 1:x = water / coffee. Not stored. |
| my_notes | text | |
| acid_bitter | -5…+5 | Acidic ← Balanced → Bitter. |
| strength | -5…+5 | Weak ← Just right → Strong. Added; makes ratio tips possible. |
| score | 0-10, 0.5 steps | |

## 6. Screens

Bottom tabs on phone and desktop (same UI; on a wide desktop window content is centered with a max width).

1. **Coffees**
   - Group-by chips: *Coffee · Roaster · Variety · Country · Process*. Sort: *Recent · Best*. Search box.
   - Coffee cards: title (name or "producer variety"), roaster · country, average score, best score, brew count, last brewed.
   - Group headers (when grouped) show the group's average score and count.
   - Tap a coffee → **Coffee page**: about details, advertised notes, stats, **Best recipe** card, **Next brew tips**, brew history (date, score, ratio, clicks). Actions: Brew this, Edit, Delete (deletes its brews too, after confirming).
   - Tap a brew → edit or delete it.
2. **Brew** (new brew form)
   - Pick a coffee or create one inline.
   - Start from: *Last brew* or *Best brew* of that coffee (prefills Brew fields).
   - Tips for this coffee shown at the top.
   - Sections: Brew (grinder, clicks, coffee g, temp, water, time + timer, live ratio), Tasting (advertised notes, my notes, acid/bitter, strength, score). Save.
3. **Insights**
   - *Coffees you liked:* ranked by average score, with best score and brew count.
   - *What worked by variety:* for each variety, the brews scoring at or above the "liked" threshold, summarised per method + grinder: clicks range, ratio range, temperature range, time range, plus the single best recipe. Filter by method.
   - *Dial-in guide:* short static reference (sour → extract more, bitter → extract less, weak/strong → ratio).
4. **Settings**
   - Sync (below), export/import, "liked" threshold (default 8/10), "higher click number = coarser" (default on), light/dark theme.

## 7. Next-brew tips (rules)

Based on the latest brew of that coffee with the same method. One change at a time is recommended; the first tip is the main one.

- acid_bitter ≤ -2 (sour, under-extracted): grind finer (suggested clicks: 1 step for -2/-3, 2 steps for -4/-5), or +2 °C (max 100), or +15-30 s.
- acid_bitter ≥ +2 (bitter, over-extracted): the opposite.
- strength ≤ -2 (weak): lower the ratio by 1 (e.g. 1:17 → 1:16) and show the new dose for the same water.
- strength ≥ +2 (strong): raise the ratio by 1.
- Balanced and score ≥ threshold: "Repeat this recipe."
- Balanced but score below threshold: suggest exploring ratio or temperature, and note it may simply not be their style.
- Always show the best recipe so far for this coffee, and what worked for the same variety across other coffees.
- Roast date known and fewer than 5 days off roast: note the coffee may still be degassing.

Click direction follows the "higher = coarser" setting.

## 8. Sync

- Merge rule: per record id, the copy with the larger `updated_at` wins; ties broken deterministically. Deletes are tombstones, so they sync too.
- Linux app: "Allow phone sync" switch starts an HTTP server (default port 8765). The screen shows the computer's LAN address(es) and a 6-digit pairing code (regenerable).
- Phone: Settings → Sync: enter address + code once, "Test" and "Sync now". Also syncs quietly on app start/resume when set up.
- Protocol: `POST /api/sync` with `Authorization: Bearer <code>`, body `{device_id, coffees, brews}`. The host merges, saves, and replies with the full merged set; the phone merges and saves. `GET /api/ping` for testing. Full exchange each time (the data is small), so clock differences only matter when the same record was edited on both devices between syncs.
- Any device can host (phone-to-phone works the same way).
- Plain HTTP on the home network; the code stops casual access. Not meant for public Wi-Fi.

## 9. Storage, export, import

- One JSON file (`brewlog.json`, with a schema version) in the app's private data folder. Atomic save (temp file + rename) and a `.bak` of the previous version.
- Export:
  - `brews.csv`: one row per brew, coffee columns included, plus ratio and days off roast.
  - `coffees.csv`: one row per coffee with average score, best score, brew count.
  - `brewlog-backup.json`: everything.
  - Linux: written to `~/Documents/Brewlog/` with a timestamp; path shown.
  - Android: written to `Download/Brewlog/` (visible in the Files app; works without permissions on Android 11+), falling back to the app's own folder `Android/data/<app id>/files/` if that fails. Path shown.
- Import: a JSON backup, merged with the same rule as sync (never overwrites newer data).
  - Linux: pick a file from a list of `.json` files in `~/Documents/Brewlog/` and `~/Downloads/`, or type a path.
  - Android: the same list, from `Download/Brewlog/` and the app's own folder. Android 13+ may hide files made by other apps; the reliable way to bring data onto the phone is to sync with the Linux app.

## 10. Delivery

- Source code with unit tests for everything outside the UI (models, merge, insights, tips, export, sync round trip).
- Linux: a standalone x86_64 binary built here, plus `cargo build --release` and an install script that adds a desktop menu entry.
- Android: `[package.metadata.android]` in `Cargo.toml` for `cargo apk2`, and a GitHub Actions workflow that builds the APK (and the Linux binary) on push; README steps for building locally instead. Signing uses a keystore stored as a GitHub secret (script included), because an APK signed with a different key can't update the installed app.
- Verified here: tests, Linux app running, screenshots of each screen. Not verified here: the Android build and running on a phone.

## 11. Left to the builder

- Visual details: colors (coffee-brown theme), spacing, icons, exact widgets.
- Code layout, as long as the non-UI core stays testable without Kivy.

## 12. Calls made without asking (for the user to check)

1. Rust + Slint (the user's choice), Material style. Pick lists are a text box with tappable suggestion chips of past values.
2. Advertised notes live on the coffee and appear in each brew's Tasting section.
3. Added fields: bag name, country, process, roast date, brew method, strength slider, brew timer, computed ratio.
4. "Liked" means a score of 8 or more (changeable in Settings).
5. Sync over home Wi-Fi with a pairing code; the Linux app has to be open to sync.
6. Data stored in one JSON file, which is also the backup format.
