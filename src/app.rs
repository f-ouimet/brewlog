//! Connects the Slint UI to the core: owns the journal and settings,
//! refreshes the screens and handles every user action.

slint::include_modules!();

use crate::export::{import_candidates, import_file, write_exports};
use crate::geo;
use crate::merge::merge;
use crate::model::{Journal, now_ms};
use crate::paths::Paths;
use crate::stats::{GroupBy, SortBy, group};
use crate::store::{Settings, load_journal, load_settings, new_pairing_code, save_journal, save_settings};
use crate::sync::{SyncServer, lan_addresses, normalize_addr, ping, sync_with_stats};
use crate::tips::next_brew_tips;
use crate::view;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

struct Ctx {
    ui: Weak<AppWindow>,
    paths: Paths,
    journal: Arc<Mutex<Journal>>,
    settings: RefCell<Settings>,
    server: RefCell<Option<SyncServer>>,
    /// Pages opened on top of the current tab, most recent last.
    nav: RefCell<Vec<String>>,
    /// A half-filled new brew, kept while an existing brew is being edited.
    draft: RefCell<Option<BrewForm>>,
    /// Return to the brew tab with the new coffee selected after saving the coffee form.
    coffee_for_brew: RefCell<bool>,
    /// Map being prepared, map currently shown (keys from `map_key`), its link,
    /// and coffees whose place search is running.
    map_wanted: RefCell<String>,
    map_shown: RefCell<String>,
    map_url: RefCell<String>,
    map_lookups: RefCell<HashSet<String>>,
}

thread_local! {
    static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
}

fn with_ctx(f: impl FnOnce(&Rc<Ctx>, &AppWindow)) {
    let ctx = CTX.with(|c| c.borrow().clone());
    if let Some(ctx) = ctx
        && let Some(ui) = ctx.ui.upgrade()
    {
        f(&ctx, &ui);
    }
}

fn lock(j: &Mutex<Journal>) -> MutexGuard<'_, Journal> {
    j.lock().unwrap_or_else(|e| e.into_inner())
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn strings(v: Vec<String>) -> ModelRc<SharedString> {
    model(v.into_iter().map(SharedString::from).collect())
}

/// Desktop and Android entry point.
pub fn run(paths: Paths) -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let journal = load_journal(&paths.journal_file());
    let journal = if journal.coffees.is_empty() && std::env::var_os("BREWLOG_DEMO").is_some() {
        crate::demo::demo_journal()
    } else {
        journal
    };
    let settings = load_settings(&paths.settings_file());
    let _ = save_settings(&paths.settings_file(), &settings);

    let ctx = Rc::new(Ctx {
        ui: ui.as_weak(),
        paths,
        journal: Arc::new(Mutex::new(journal)),
        settings: RefCell::new(settings),
        server: RefCell::new(None),
        nav: RefCell::new(Vec::new()),
        draft: RefCell::new(None),
        coffee_for_brew: RefCell::new(false),
        map_wanted: RefCell::new(String::new()),
        map_shown: RefCell::new(String::new()),
        map_url: RefCell::new(String::new()),
        map_lookups: RefCell::new(HashSet::new()),
    });
    CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));

    wire(&ui);
    load_settings_into_ui(&ctx, &ui);
    refresh_all(&ctx, &ui);
    if ctx.settings.borrow().host_enabled {
        start_host(&ctx, &ui);
    }
    if !ctx.settings.borrow().remote_addr.trim().is_empty() {
        start_sync(&ctx, &ui, true);
    }
    let result = ui.run();
    if let Some(s) = ctx.server.borrow_mut().take() {
        s.stop();
    }
    result
}

fn save(ctx: &Ctx, ui: &AppWindow) {
    let res = save_journal(&ctx.paths.journal_file(), &lock(&ctx.journal));
    if let Err(e) = res {
        toast(ui, &format!("Couldn't save: {e}"));
    }
}

fn save_prefs(ctx: &Ctx) {
    let _ = save_settings(&ctx.paths.settings_file(), &ctx.settings.borrow());
}

/// Sets the brew form and the pour-steps total shown under it.
fn set_brew_form(ui: &AppWindow, form: BrewForm) {
    let st = ui.global::<AppState>();
    st.set_steps_total(view::steps_total(&form.steps, &form.water_ml).into());
    st.set_brew(form);
}

fn toast(ui: &AppWindow, msg: &str) {
    ui.global::<AppState>().set_toast(msg.into());
}

// ---------------------------------------------------------------- navigation

fn set_page(ctx: &Ctx, ui: &AppWindow, page: &str) {
    let mut nav = ctx.nav.borrow_mut();
    if nav.last().map(String::as_str) != Some(page) {
        nav.push(page.to_string());
    }
    ui.global::<AppState>().set_page(page.into());
}

fn go_back(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let left = ctx.nav.borrow_mut().pop();
    if left.as_deref() == Some("brew-edit")
        && let Some(d) = ctx.draft.borrow_mut().take()
    {
        set_brew_form(ui, d);
        st.set_brew_error("".into());
    }
    if left.as_deref() == Some("coffee-edit") {
        *ctx.coffee_for_brew.borrow_mut() = false;
    }
    let page = ctx.nav.borrow().last().cloned().unwrap_or_default();
    st.set_page(page.into());
    refresh_all(ctx, ui);
}

fn select_tab(ctx: &Ctx, ui: &AppWindow, tab: i32) {
    let st = ui.global::<AppState>();
    if st.get_page() == "brew-edit"
        && let Some(d) = ctx.draft.borrow_mut().take()
    {
        set_brew_form(ui, d);
    }
    ctx.nav.borrow_mut().clear();
    *ctx.coffee_for_brew.borrow_mut() = false;
    st.set_page("".into());
    st.set_tab(tab);
    refresh_all(ctx, ui);
}

// ---------------------------------------------------------------- refreshing

/// Makes every suggestion list ask Rust again.
fn bump_revision(ui: &AppWindow) {
    let b = ui.global::<Bridge>();
    b.set_revision(b.get_revision().wrapping_add(1));
}

fn refresh_all(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    bump_revision(ui);
    refresh_list(ctx, ui);
    let cid = st.get_coffee().id.to_string();
    if !cid.is_empty() {
        show_coffee(ctx, ui, &cid);
    }
    refresh_choices(ctx, ui);
    refresh_brew_tips(ctx, ui);
    refresh_insights(ctx, ui);
    refresh_imports(ctx, ui);
}

fn refresh_list(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let by = match st.get_group_by() {
        1 => GroupBy::Roaster,
        2 => GroupBy::Variety,
        3 => GroupBy::Country,
        4 => GroupBy::Region,
        5 => GroupBy::Process,
        _ => GroupBy::Coffee,
    };
    let sort = if st.get_sort_by() == 1 { SortBy::Best } else { SortBy::Recent };
    let j = lock(&ctx.journal);
    let groups = group(&j, by, sort, &st.get_query());
    st.set_coffee_rows(model(view::coffee_rows(&groups, now_ms())));
    st.set_coffee_total(j.live_coffees().count() as i32);
}

fn show_coffee(ctx: &Ctx, ui: &AppWindow, id: &str) {
    let st = ui.global::<AppState>();
    let s = ctx.settings.borrow();
    let j = lock(&ctx.journal);
    let now = now_ms();
    st.set_coffee(view::coffee_view(&j, id, now));
    st.set_coffee_brews(model(view::brew_rows(&j, id, now)));
    let method = j.brews_of(id).first().map(|b| b.method.clone()).unwrap_or_default();
    let tips = next_brew_tips(&j, id, &method, s.liked_threshold, s.coarser_is_higher, now);
    st.set_coffee_tips(model(view::tip_rows(&tips)));
    drop(j);
    drop(s);
    update_map(ctx, ui, id);
}

// ---------------------------------------------------------------- maps

fn map_key(c: &crate::model::Coffee) -> Option<String> {
    Some(format!("{}|{:.5}|{:.5}|{}", c.id, c.lat?, c.lon?, c.map_zoom.unwrap_or(8)))
}

fn hide_map(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    st.set_map_ready(false);
    st.set_map_status("".into());
    ctx.map_shown.borrow_mut().clear();
    ctx.map_wanted.borrow_mut().clear();
}

const MAP_OFFLINE: &str = "Map unavailable right now (no connection?)";

/// Shows the coffee's map: draws it when the place is known, otherwise looks
/// the place up first (once; the result is saved with the coffee and syncs).
fn update_map(ctx: &Ctx, ui: &AppWindow, coffee_id: &str) {
    let st = ui.global::<AppState>();
    let Some(c) = lock(&ctx.journal).coffee(coffee_id).cloned() else {
        hide_map(ctx, ui);
        return;
    };
    if !ctx.settings.borrow().show_maps {
        hide_map(ctx, ui);
        return;
    }
    if let Some(key) = map_key(&c) {
        if *ctx.map_shown.borrow() == key || *ctx.map_wanted.borrow() == key {
            return;
        }
        *ctx.map_wanted.borrow_mut() = key.clone();
        st.set_map_ready(false);
        st.set_map_status("Loading map…".into());
        let label = if c.location_source == "manual" {
            "Pinned location".to_string()
        } else {
            format!("Around {}", c.location_source)
        };
        let (lat, lon, zoom) = (c.lat.unwrap_or_default(), c.lon.unwrap_or_default(), c.map_zoom.unwrap_or(8));
        let cache = ctx.paths.data_dir.join("map-tiles");
        let url = geo::osm_link(lat, lon, zoom);
        std::thread::spawn(move || {
            let result = geo::render_map(lat, lon, zoom, &cache, &geo::tile_base());
            let _ = slint::invoke_from_event_loop(move || {
                with_ctx(|ctx, ui| {
                    if *ctx.map_wanted.borrow() != key {
                        return; // another coffee was opened meanwhile
                    }
                    let st = ui.global::<AppState>();
                    match result {
                        Ok(img) => {
                            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                &img.rgba, img.width, img.height,
                            );
                            st.set_map_image(slint::Image::from_rgba8(buf));
                            st.set_map_label(label.into());
                            st.set_map_status("".into());
                            st.set_map_ready(true);
                            *ctx.map_url.borrow_mut() = url;
                            *ctx.map_shown.borrow_mut() = key;
                        }
                        Err(_) => {
                            st.set_map_status(MAP_OFFLINE.into());
                            ctx.map_wanted.borrow_mut().clear();
                        }
                    }
                })
            });
        });
        return;
    }

    let queries = geo::place_queries(&c);
    if queries.is_empty() {
        hide_map(ctx, ui);
        return;
    }
    let not_found = format!("none: {}", queries[0]);
    if c.location_source == not_found {
        st.set_map_ready(false);
        st.set_map_status("Couldn't find this place on the map. You can type its coordinates in Edit.".into());
        return;
    }
    ctx.map_shown.borrow_mut().clear();
    ctx.map_wanted.borrow_mut().clear();
    st.set_map_ready(false);
    st.set_map_status(format!("Finding {} on the map…", queries[0]).into());
    if !ctx.map_lookups.borrow_mut().insert(c.id.clone()) {
        return; // already searching
    }
    let journal = ctx.journal.clone();
    let file = ctx.paths.journal_file();
    std::thread::spawn(move || {
        let result = geo::lookup(&c, &geo::search_base());
        if let Ok(found) = &result {
            let mut j = lock(&journal);
            // Store it unless the coffee changed meanwhile (edited origin, typed coordinates).
            if let Some(mut cur) = j.coffee(&c.id).cloned()
                && cur.lat.is_none()
                && geo::place_queries(&cur) == geo::place_queries(&c)
            {
                match found {
                    Some((p, q)) => {
                        cur.lat = Some(p.lat);
                        cur.lon = Some(p.lon);
                        cur.map_zoom = Some(p.zoom);
                        cur.location_source = q.clone();
                    }
                    None => cur.location_source = not_found,
                }
                j.upsert_coffee(cur);
                let _ = save_journal(&file, &j);
            }
        }
        let offline = result.is_err();
        let id = c.id;
        let _ = slint::invoke_from_event_loop(move || {
            with_ctx(|ctx, ui| {
                ctx.map_lookups.borrow_mut().remove(&id);
                let st = ui.global::<AppState>();
                if st.get_coffee().id != id {
                    return;
                }
                if offline {
                    st.set_map_status(MAP_OFFLINE.into());
                } else {
                    update_map(ctx, ui, &id);
                }
            })
        });
    });
}

fn refresh_choices(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let j = lock(&ctx.journal);
    st.set_coffee_choices(model(view::coffee_choices(&j, &st.get_choice_query(), now_ms())));
}

fn refresh_brew_tips(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let form = st.get_brew();
    if form.coffee_id.is_empty() || !form.id.is_empty() {
        st.set_brew_tips(model(Vec::new()));
        return;
    }
    let s = ctx.settings.borrow();
    let j = lock(&ctx.journal);
    let tips = next_brew_tips(&j, &form.coffee_id, &form.method, s.liked_threshold, s.coarser_is_higher, now_ms());
    st.set_brew_tips(model(view::tip_rows(&tips)));
}

fn refresh_insights(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let threshold = ctx.settings.borrow().liked_threshold;
    let j = lock(&ctx.journal);
    st.set_liked_rows(model(view::liked_rows(&j, now_ms())));
    let methods = view::methods_used(&j);
    if !methods.iter().any(|m| m.as_str() == st.get_method_filter().as_str()) {
        st.set_method_filter("All".into());
    }
    st.set_methods_used(strings(methods));
    st.set_worked_rows(model(view::worked_rows(&j, threshold, &st.get_method_filter())));
}

fn refresh_imports(ctx: &Ctx, ui: &AppWindow) {
    let rows = import_candidates(&ctx.paths.import_dirs)
        .iter()
        .take(12)
        .map(|p| FileRow {
            name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into(),
            folder: p.parent().map(|d| d.display().to_string()).unwrap_or_default().into(),
            path: p.display().to_string().into(),
        })
        .collect();
    ui.global::<AppState>().set_import_files(model(rows));
}

fn load_settings_into_ui(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let s = ctx.settings.borrow();
    st.set_host_enabled(s.host_enabled);
    st.set_pairing_code(s.pairing_code.as_str().into());
    st.set_remote_addr(s.remote_addr.as_str().into());
    st.set_remote_code(s.remote_code.as_str().into());
    st.set_liked_threshold(s.liked_threshold as f32);
    st.set_coarser_is_higher(s.coarser_is_higher);
    st.set_show_maps(s.show_maps);
    st.set_can_open_links(cfg!(not(target_os = "android")));
    if !s.last_sync.is_empty() {
        st.set_sync_status(format!("Last sync: {}", s.last_sync).into());
    }
    let export_dir = ctx.paths.export_dir.display().to_string();
    st.set_export_dir(export_dir.into());
    st.set_data_location(ctx.paths.journal_file().display().to_string().into());
    st.set_version(env!("CARGO_PKG_VERSION").into());
    ui.global::<Theme>().set_mode(match s.theme.as_str() {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    });
    update_host_info(ctx, ui);
}

fn update_host_info(ctx: &Ctx, ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let port = ctx.settings.borrow().host_port;
    let running = ctx.server.borrow().is_some();
    let info = if !running {
        String::new()
    } else {
        let addrs = lan_addresses();
        if addrs.is_empty() {
            format!("No network found. Port {port}")
        } else {
            addrs.iter().map(|a| format!("{a}:{port}")).collect::<Vec<_>>().join("  or  ")
        }
    };
    st.set_host_info(info.into());
}

// ---------------------------------------------------------------- sync

fn start_host(ctx: &Ctx, ui: &AppWindow) {
    let (port, code) = {
        let s = ctx.settings.borrow();
        (s.host_port, s.pairing_code.clone())
    };
    let journal = ctx.journal.clone();
    let file = ctx.paths.journal_file();
    let on_change = Box::new(move || {
        let _ = save_journal(&file, &lock(&journal));
        let _ = slint::invoke_from_event_loop(|| {
            with_ctx(|ctx, ui| {
                refresh_all(ctx, ui);
                toast(ui, "Synced with another device");
            })
        });
    });
    match SyncServer::start(port, code, ctx.journal.clone(), on_change) {
        Ok(server) => *ctx.server.borrow_mut() = Some(server),
        Err(e) => {
            ui.global::<AppState>().set_host_enabled(false);
            toast(ui, &format!("Couldn't open port {port}: {e}"));
        }
    }
    update_host_info(ctx, ui);
}

fn stop_host(ctx: &Ctx, ui: &AppWindow) {
    if let Some(s) = ctx.server.borrow_mut().take() {
        s.stop();
    }
    update_host_info(ctx, ui);
}

/// Syncs with the device in Settings on a worker thread. `quiet` hides
/// "can't reach" errors (used for the automatic sync at start-up).
fn start_sync(ctx: &Ctx, ui: &AppWindow, quiet: bool) {
    let st = ui.global::<AppState>();
    if st.get_syncing() {
        return;
    }
    let (addr, code) = {
        let s = ctx.settings.borrow();
        (s.remote_addr.clone(), s.remote_code.clone())
    };
    if addr.trim().is_empty() {
        st.set_sync_status("Enter the other device's address first".into());
        return;
    }
    st.set_syncing(true);
    st.set_sync_status(format!("Syncing with {}…", normalize_addr(&addr)).into());
    let journal = ctx.journal.clone();
    let file = ctx.paths.journal_file();
    std::thread::spawn(move || {
        let snapshot = lock(&journal).clone();
        let result = sync_with_stats(&addr, &code, &snapshot).map(|r| {
            let mut j = lock(&journal);
            let received = merge(&mut j, &r.journal);
            let _ = save_journal(&file, &j);
            (received, r.sent)
        });
        let _ = slint::invoke_from_event_loop(move || {
            with_ctx(|ctx, ui| {
                let st = ui.global::<AppState>();
                st.set_syncing(false);
                match result {
                    Ok((received, sent)) => {
                        let when = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
                        ctx.settings.borrow_mut().last_sync = when.clone();
                        save_prefs(ctx);
                        let what = sync_summary(received, sent);
                        st.set_sync_status(format!("Synced {when}: {what}").into());
                        refresh_all(ctx, ui);
                        if !quiet || received.changed() {
                            toast(ui, &format!("Synced: {what}"));
                        }
                    }
                    Err(e) => st.set_sync_status(if quiet { format!("Not synced: {e}") } else { e }.into()),
                }
            })
        });
    });
}

/// "received 3 new, sent 1 new" / "already up to date".
fn sync_summary(received: crate::merge::MergeStats, sent: crate::merge::MergeStats) -> String {
    let part = |verb: &str, s: crate::merge::MergeStats| -> Option<String> {
        match (s.added, s.updated) {
            (0, 0) => None,
            (a, 0) => Some(format!("{verb} {a} new")),
            (0, u) => Some(format!("{verb} {u} updated")),
            (a, u) => Some(format!("{verb} {a} new, {u} updated")),
        }
    };
    let parts: Vec<String> = [part("received", received), part("sent", sent)].into_iter().flatten().collect();
    if parts.is_empty() { "already up to date".into() } else { parts.join("; ") }
}

// ---------------------------------------------------------------- wiring

fn wire(ui: &AppWindow) {
    let st = ui.global::<AppState>();
    let bridge = ui.global::<Bridge>();

    bridge.on_suggest(|kind, typed, _rev| {
        let mut out = Vec::new();
        with_ctx(|ctx, ui| {
            out = view::suggestions(&lock(&ctx.journal), &kind, &typed);
            if kind == "variety" {
                // Don't offer varieties already added to the coffee being edited.
                let added: Vec<String> = ui
                    .global::<AppState>()
                    .get_coffee_form()
                    .varieties
                    .iter()
                    .map(|v| crate::model::group_key(&v))
                    .collect();
                out.retain(|v| !added.contains(&crate::model::group_key(v)));
            }
        });
        strings(out)
    });
    bridge.on_ratio_text(|coffee, water| {
        let b = crate::model::Brew {
            coffee_g: crate::model::parse_num(&coffee).ok().flatten(),
            water_ml: crate::model::parse_num(&water).ok().flatten(),
            ..Default::default()
        };
        crate::model::fmt_ratio(b.ratio()).into()
    });

    st.on_select_tab(|tab| with_ctx(|ctx, ui| select_tab(ctx, ui, tab)));
    st.on_back(|| with_ctx(|ctx, ui| go_back(ctx, ui)));
    st.on_refresh_list(|| with_ctx(|ctx, ui| refresh_list(ctx, ui)));
    st.on_refresh_choices(|| with_ctx(|ctx, ui| refresh_choices(ctx, ui)));
    st.on_refresh_brew_tips(|| with_ctx(|ctx, ui| refresh_brew_tips(ctx, ui)));
    st.on_refresh_insights(|| with_ctx(|ctx, ui| refresh_insights(ctx, ui)));
    st.on_refresh_imports(|| with_ctx(|ctx, ui| refresh_imports(ctx, ui)));

    st.on_open_map(|| {
        with_ctx(|ctx, _| {
            let url = ctx.map_url.borrow().clone();
            if !url.is_empty() {
                // Desktop only (the button is hidden on Android).
                let _ = std::process::Command::new("xdg-open").arg(url).spawn();
            }
        })
    });

    st.on_open_coffee(|id| {
        with_ctx(|ctx, ui| {
            show_coffee(ctx, ui, &id);
            set_page(ctx, ui, "coffee");
        })
    });

    // ---- coffees
    st.on_new_coffee(|| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            *ctx.coffee_for_brew.borrow_mut() = st.get_page().is_empty() && st.get_tab() == 1;
            st.set_coffee_form(view::coffee_form(None));
            st.set_coffee_form_error("".into());
            bump_revision(ui);
            set_page(ctx, ui, "coffee-edit");
        })
    });
    st.on_edit_coffee(|id| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let form = view::coffee_form(lock(&ctx.journal).coffee(&id));
            st.set_coffee_form(form);
            st.set_coffee_form_error("".into());
            bump_revision(ui);
            set_page(ctx, ui, "coffee-edit");
        })
    });
    st.on_fill_today(|| {
        with_ctx(|_, ui| {
            let st = ui.global::<AppState>();
            let mut f = st.get_coffee_form();
            f.roast_date = chrono::Local::now().format("%Y-%m-%d").to_string().into();
            st.set_coffee_form(f);
        })
    });
    st.on_add_variety(|typed| {
        with_ctx(|_, ui| {
            let st = ui.global::<AppState>();
            let mut f = st.get_coffee_form();
            let mut current: Vec<String> = f.varieties.iter().map(|v| v.to_string()).collect();
            current.push(typed.to_string());
            // join + split normalises spacing, splits "Bourbon, Caturra" and drops repeats.
            let all = crate::model::split_varieties(&crate::model::join_varieties(&current));
            f.varieties = model(all.into_iter().map(SharedString::from).collect());
            f.variety_input = SharedString::new();
            st.set_coffee_form(f);
            bump_revision(ui);
        })
    });
    st.on_remove_variety(|i| {
        with_ctx(|_, ui| {
            let st = ui.global::<AppState>();
            let mut f = st.get_coffee_form();
            let mut list: Vec<SharedString> = f.varieties.iter().collect();
            if (i as usize) < list.len() {
                list.remove(i as usize);
            }
            f.varieties = model(list);
            st.set_coffee_form(f);
            bump_revision(ui);
        })
    });
    st.on_save_coffee(|| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let form = st.get_coffee_form();
            let result = {
                let mut j = lock(&ctx.journal);
                let existing = j.coffee(&form.id).cloned();
                view::coffee_from_form(&form, existing.as_ref()).map(|c| j.upsert_coffee(c))
            };
            match result {
                Err(e) => st.set_coffee_form_error(e.into()),
                Ok(id) => {
                    save(ctx, ui);
                    let for_brew = std::mem::take(&mut *ctx.coffee_for_brew.borrow_mut());
                    ctx.nav.borrow_mut().pop();
                    if for_brew {
                        let form = view::new_brew_form(&lock(&ctx.journal), &id, 0, now_ms());
                        set_brew_form(ui, form);
                        st.set_page("".into());
                        ctx.nav.borrow_mut().clear();
                    } else if form.id.is_empty() {
                        show_coffee(ctx, ui, &id);
                        set_page(ctx, ui, "coffee");
                    } else {
                        let page = ctx.nav.borrow().last().cloned().unwrap_or_default();
                        st.set_page(page.into());
                    }
                    if !st.get_brew().coffee_id.is_empty() && st.get_brew().coffee_id == id {
                        let mut b = st.get_brew();
                        let j = lock(&ctx.journal);
                        if let Some(c) = j.coffee(&id) {
                            b.coffee_title = c.title().into();
                            b.advertised_notes = c.advertised_notes.as_str().into();
                        }
                        set_brew_form(ui, b);
                    }
                    refresh_all(ctx, ui);
                    toast(ui, "Coffee saved");
                }
            }
        })
    });

    // ---- brews
    st.on_choose_coffee(|id| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let form = view::new_brew_form(&lock(&ctx.journal), &id, 0, now_ms());
            set_brew_form(ui, form);
            st.set_brew_error("".into());
            st.set_choice_query("".into());
            refresh_brew_tips(ctx, ui);
        })
    });
    st.on_start_brew(|id, mode| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let mut form = view::new_brew_form(&lock(&ctx.journal), &id, mode, now_ms());
            let current = st.get_brew();
            if current.id.is_empty() && current.coffee_id == form.coffee_id {
                // Switching last/best keeps what was already tasted.
                form.my_notes = current.my_notes;
                form.acid_bitter = current.acid_bitter;
                form.strength = current.strength;
                form.score = current.score;
                form.scored = current.scored;
            }
            set_brew_form(ui, form);
            st.set_brew_error("".into());
            if st.get_page() == "brew-edit" {
                ctx.draft.borrow_mut().take();
            }
            select_tab(ctx, ui, 1);
        })
    });
    st.on_edit_brew(|id| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let Some(form) = view::edit_brew_form(&lock(&ctx.journal), &id) else { return };
            if st.get_page() != "brew-edit" {
                *ctx.draft.borrow_mut() = Some(st.get_brew());
            }
            set_brew_form(ui, form);
            st.set_brew_error("".into());
            set_page(ctx, ui, "brew-edit");
            refresh_brew_tips(ctx, ui);
        })
    });
    st.on_save_brew(|| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let form = st.get_brew();
            let result = {
                let mut j = lock(&ctx.journal);
                let existing = j.brew(&form.id).cloned();
                view::brew_from_form(&form, existing.as_ref()).map(|b| {
                    let coffee_id = b.coffee_id.clone();
                    let id = j.upsert_brew(b);
                    // Advertised notes belong to the coffee.
                    if let Some(mut c) = j.coffee(&coffee_id).cloned()
                        && c.advertised_notes != form.advertised_notes.trim()
                    {
                        c.advertised_notes = form.advertised_notes.trim().to_string();
                        j.upsert_coffee(c);
                    }
                    (id, coffee_id)
                })
            };
            match result {
                Err(e) => st.set_brew_error(e.into()),
                Ok((_, coffee_id)) => {
                    save(ctx, ui);
                    st.set_brew_error("".into());
                    let editing = !form.id.is_empty();
                    if editing {
                        go_back(ctx, ui);
                    } else {
                        set_brew_form(ui, BrewForm::default());
                        ctx.nav.borrow_mut().clear();
                        st.set_tab(0);
                        show_coffee(ctx, ui, &coffee_id);
                        set_page(ctx, ui, "coffee");
                    }
                    refresh_all(ctx, ui);
                    toast(ui, if editing { "Brew updated" } else { "Brew saved. Tips for next time are below." });
                }
            }
        })
    });

    // ---- pour steps
    st.on_add_step(|| {
        with_ctx(|_, ui| {
            let mut b = ui.global::<AppState>().get_brew();
            match b.steps.as_any().downcast_ref::<VecModel<StepRow>>() {
                Some(rows) => rows.push(StepRow::default()),
                None => {
                    b.steps = model(vec![StepRow::default()]);
                    set_brew_form(ui, b);
                }
            }
        })
    });
    st.on_remove_step(|i| {
        with_ctx(|_, ui| {
            let b = ui.global::<AppState>().get_brew();
            if let Some(rows) = b.steps.as_any().downcast_ref::<VecModel<StepRow>>()
                && (i as usize) < rows.row_count()
            {
                rows.remove(i as usize);
            }
            set_brew_form(ui, b);
        })
    });
    st.on_steps_changed(|| {
        with_ctx(|_, ui| {
            let b = ui.global::<AppState>().get_brew();
            ui.global::<AppState>().set_steps_total(view::steps_total(&b.steps, &b.water_ml).into());
        })
    });

    // ---- deleting
    st.on_confirmed(|kind, id| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            {
                let mut j = lock(&ctx.journal);
                if kind == "coffee" {
                    j.delete_coffee(&id);
                } else {
                    j.delete_brew(&id);
                }
            }
            save(ctx, ui);
            if kind == "coffee" {
                if st.get_brew().coffee_id == id {
                    set_brew_form(ui, BrewForm::default());
                }
                ctx.draft.borrow_mut().take();
                ctx.nav.borrow_mut().clear();
                st.set_coffee(CoffeeView::default());
                st.set_page("".into());
                st.set_tab(0);
                toast(ui, "Coffee deleted");
            } else {
                go_back(ctx, ui);
                toast(ui, "Brew deleted");
            }
            refresh_all(ctx, ui);
        })
    });

    // ---- settings
    st.on_set_host(|on| {
        with_ctx(|ctx, ui| {
            ctx.settings.borrow_mut().host_enabled = on;
            save_prefs(ctx);
            if on {
                start_host(ctx, ui);
            } else {
                stop_host(ctx, ui);
            }
        })
    });
    st.on_new_code(|| {
        with_ctx(|ctx, ui| {
            let code = new_pairing_code();
            ctx.settings.borrow_mut().pairing_code = code.clone();
            save_prefs(ctx);
            ui.global::<AppState>().set_pairing_code(code.into());
            if ctx.server.borrow().is_some() {
                stop_host(ctx, ui);
                start_host(ctx, ui);
            }
        })
    });
    fn remember_remote(ctx: &Ctx, ui: &AppWindow) {
        let st = ui.global::<AppState>();
        let mut s = ctx.settings.borrow_mut();
        s.remote_addr = st.get_remote_addr().trim().to_string();
        s.remote_code = st.get_remote_code().trim().to_string();
        drop(s);
        save_prefs(ctx);
    }
    st.on_test_remote(|| {
        with_ctx(|ctx, ui| {
            remember_remote(ctx, ui);
            let addr = ctx.settings.borrow().remote_addr.clone();
            ui.global::<AppState>().set_sync_status(format!("Looking for {}…", normalize_addr(&addr)).into());
            std::thread::spawn(move || {
                let r = ping(&addr);
                let _ = slint::invoke_from_event_loop(move || {
                    with_ctx(|_, ui| {
                        let msg = match r {
                            Ok(()) => format!("Found Brewlog at {}. Tap Sync now.", normalize_addr(&addr)),
                            Err(e) => e,
                        };
                        ui.global::<AppState>().set_sync_status(msg.into());
                    })
                });
            });
        })
    });
    st.on_sync_now(|| {
        with_ctx(|ctx, ui| {
            remember_remote(ctx, ui);
            start_sync(ctx, ui, false);
        })
    });
    st.on_export_all(|| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let j = lock(&ctx.journal).clone();
            let mut result = write_exports(&j, &ctx.paths.export_dir);
            if result.is_err()
                && let Some(fallback) = &ctx.paths.export_fallback_dir
            {
                result = write_exports(&j, fallback);
            }
            match result {
                Ok(files) => {
                    let dir = files.first().and_then(|f| f.parent()).map(|d| d.display().to_string()).unwrap_or_default();
                    let names: Vec<String> =
                        files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                    st.set_export_status(format!("Saved to {dir}:\n{}", names.join("\n")).into());
                    toast(ui, "Exported 3 files");
                }
                Err(e) => st.set_export_status(format!("Couldn't export: {e}").into()),
            }
            refresh_imports(ctx, ui);
        })
    });
    st.on_import_file(|path| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            let p = std::path::PathBuf::from(path.trim());
            if path.trim().is_empty() {
                st.set_import_status("Pick a file or type its path".into());
                return;
            }
            let result = import_file(&mut lock(&ctx.journal), &p);
            match result {
                Ok(stats) => {
                    save(ctx, ui);
                    st.set_import_status(
                        format!("Imported {}: {} new, {} updated", p.display(), stats.added, stats.updated).into(),
                    );
                    refresh_all(ctx, ui);
                    toast(ui, "Backup imported");
                }
                Err(e) => st.set_import_status(e.into()),
            }
        })
    });
    st.on_save_prefs(|| {
        with_ctx(|ctx, ui| {
            let st = ui.global::<AppState>();
            {
                let mut s = ctx.settings.borrow_mut();
                s.liked_threshold = ((st.get_liked_threshold() as f64) * 2.0).round() / 2.0;
                s.coarser_is_higher = st.get_coarser_is_higher();
                s.show_maps = st.get_show_maps();
                s.theme = match ui.global::<Theme>().get_mode() {
                    1 => "light",
                    2 => "dark",
                    _ => "system",
                }
                .into();
            }
            save_prefs(ctx);
            refresh_all(ctx, ui);
        })
    });
}
