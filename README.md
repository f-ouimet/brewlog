# Brewlog

A coffee tasting journal for Linux and Android. Log each coffee and every brew
of it, score your cups, and let Brewlog tell you what worked and what to
change next time. The phone and the computer keep each other up to date over
your home Wi-Fi. No account or cloud service needed.

Written in Rust with the [Slint](https://slint.dev) UI toolkit: one codebase,
a small native app on both platforms.

| Coffees | A coffee | Brewing | Insights |
|---|---|---|---|
| ![](docs/screenshots/coffees.png) | ![](docs/screenshots/coffee.png) | ![](docs/screenshots/brew.png) | ![](docs/screenshots/insights.png) |

## What it does

- **Coffees** (one per bag): roaster, name, bean varieties (several for
  blends), country, region (terroir), altitude, cooperative / farm, washing
  station, producer, process, harvest, green-bean density (g/L) and moisture
  (%), light-to-dark roast slider, roast date and the roaster's advertised notes.
- **Map** of where each coffee comes from, from OpenStreetMap (see below).
- **Brews**, always linked to a coffee, so every brew of the same bag stays
  together: method, grinder, grinder clicks, coffee (g), water temperature
  (°C), water (mL), brew time with a built-in timer, the coffee:water ratio,
  and **pour steps** (how much water and when, one row per pour).
- **Tasting**: advertised notes, your notes, an acidic ↔ bitter slider, a
  weak ↔ strong slider and a score out of 10.
- **Grouping**: list coffees by roaster, bean variety, country, region or process
  (a blend shows up under each of its varieties), sorted
  by most recent or best score, with search.
- **Next-brew tips**: based on how the last brew tasted, for example "Tasted sour:
  grind finer, try 23 clicks (was 24)" or "Tasted weak: try 1:15.7, 16 g of
  coffee for 250 ml". Also shows your best recipe so far, what worked for the
  same bean variety, and warns when a roast is very fresh.
- **Insights**: the coffees you liked most, and the grind / ratio /
  temperature / time ranges behind your liked brews (8/10 or more by default),
  per variety, method and grinder.
- **Export**: brews and coffees as CSV (opens in any spreadsheet) plus a full
  JSON backup. **Import** a JSON backup at any time: it merges and never
  overwrites newer data.
- **Sync** between the phone and the computer over Wi-Fi.
- Light and dark themes; typing suggestions from values you've used before, so
  "Onyx" and "onyx " don't end up as two roasters.

## Install on Linux

**From a release** (or from the `brewlog-linux-x86_64` file of a GitHub Actions run):

```sh
tar xzf brewlog-linux-x86_64.tar.gz
cd brewlog
./install.sh        # puts Brewlog in your applications menu
```

**From source** (needs [Rust](https://rustup.rs) 1.92 or newer):

```sh
# Debian/Ubuntu build libraries (other distros: the same packages by their names)
sudo apt install build-essential libfontconfig1-dev libxkbcommon-dev
cargo build --release
./install.sh
```

The binary is self-contained apart from the usual desktop libraries (X11 or
Wayland, OpenGL, fontconfig). If your machine has no working OpenGL, start it
with `SLINT_BACKEND=winit-software brewlog`.

## Get the Android app

### Option A: let GitHub build it (free)

1. Create a GitHub repository and push this folder to it.
2. Open the **Actions** tab. The **Build** workflow runs on every push. When it
   finishes, open the run and download **brewlog-android** (the APK) from
   *Artifacts*. The **brewlog-linux-x86_64** file is there too.
3. Copy the APK to your phone and open it. It's built for 64-bit ARM phones,
   which covers practically every Android phone from the last several years. Android asks you to allow installing
   apps from that source the first time.

To publish a proper release with both files attached, push a tag:
`git tag v0.1.0 && git push --tags`.

APKs are signed with the key stored in the repo secrets `ANDROID_KEYSTORE_B64`
and `ANDROID_KEYSTORE_PASSWORD` (made with `scripts/make-keystore.sh`). Forks
without those secrets get a throwaway key.

### Option B: build it on your computer

Needs the Android SDK and NDK (easiest via Android Studio's SDK Manager) and Java 17.

```sh
rustup target add aarch64-linux-android
cargo install cargo-apk2
export ANDROID_HOME=~/Android/Sdk
export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/<version>
export CARGO_APK_RELEASE_KEYSTORE=$PWD/brewlog-release.keystore
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=<your password>
cargo apk2 build --release --lib
# the APK is under target/release/apk/
```

With the phone connected by USB and debugging enabled, `cargo apk2 run --release --lib`
installs and starts it.

## Syncing the phone and the computer

1. On the computer: **Settings → Let other devices sync with this one**. It
   shows an address (like `192.168.1.20:8765`) and a 6-digit pairing code.
2. On the phone: **Settings → Sync with another device**. Enter the address and
   code, tap **Test**, then **Sync now**.

After that the phone syncs by itself each time it opens, and **Sync now** works
any time. Both devices need to be on the same Wi-Fi, and Brewlog must be open
on the computer. Each entry keeps its most recent edit, and deletions sync too.

Sync uses plain HTTP on your local network, protected by the pairing code.
It's meant for your home network, not public Wi-Fi. If your computer has a
firewall, allow TCP port 8765 (for example `sudo ufw allow 8765/tcp`).

## Maps

Each coffee's page shows a map of where it comes from. Brewlog finds the place
with OpenStreetMap's search ([Nominatim](https://nominatim.org)), trying the
washing station or farm first, then the region, then the country. It does
this once per coffee and saves the result, which syncs too. If the spot is
wrong, type exact coordinates in the coffee's **Map location** field (for
example `2.53, -75.45`).

Map images come from OpenStreetMap's tile servers and are cached on the
device for 30 days. Looking up a place sends its name (farm, region,
country) to OpenStreetMap. Turn this off with **Settings → Show maps**.
Map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright).

## Export and import

**Settings → Export now** writes three files:

| File | Contents |
|---|---|
| `brewlog-brews-<date>.csv` | one row per brew, with the coffee's details, ratio, days off roast and pour steps |
| `brewlog-coffees-<date>.csv` | one row per coffee, with brew count, average and best score |
| `brewlog-backup-<date>.json` | everything, for importing into Brewlog |

They go to `~/Documents/Brewlog/` on Linux, or `Download/Brewlog/` on Android
(or `Android/data/dev.brewlog.app/files/` if Downloads isn't writable).

**Import** lists backups found in those folders and in `~/Downloads`, or takes
a file path. On Android 13 and later, the phone may hide files made by other
apps, so the easy way to get data onto the phone is to sync it from the computer.

## Where your data lives

| | Journal | Settings |
|---|---|---|
| Linux | `~/.local/share/brewlog/brewlog.json` | `~/.local/share/brewlog/settings.json` |
| Android | the app's private storage | same |

The journal is plain, readable JSON. Every save keeps the previous version as
`brewlog.json.bak`. If the file is ever unreadable, Brewlog moves it to
`brewlog.json.corrupt-<time>` instead of overwriting it. Set `BREWLOG_DATA_DIR`
to use another folder. Crashes are written to `crash.log` in the same folder.

To try the app with sample data: `BREWLOG_DATA_DIR=/tmp/brewlog-demo BREWLOG_DEMO=1 brewlog`.

## If the Android app crashes

Brewlog writes what it's doing to Android's system log. To read it, connect the
phone to a computer with [adb](https://developer.android.com/tools/adb)
(`sudo apt install adb`), turn on *USB debugging* in the phone's Developer
options, then run:

```sh
adb logcat -c                      # clear old messages
# open Brewlog on the phone, wait for the crash, then:
adb logcat -d -s brewlog AndroidRuntime DEBUG linker libc > brewlog-crash.txt
```

Attach `brewlog-crash.txt` to an issue.

## Development

```sh
cargo test              # 90+ tests for everything outside the UI
cargo run               # run the desktop app
```

| Path | What's there |
|---|---|
| `src/model.rs` | coffees, brews, pour steps, parsing |
| `src/store.rs`, `src/paths.rs` | saving, settings, file locations |
| `src/merge.rs`, `src/sync.rs` | last-writer-wins merge and Wi-Fi sync |
| `src/stats.rs`, `src/tips.rs` | grouping, insights, next-brew tips |
| `src/export.rs` | CSV/JSON export and import |
| `src/view.rs`, `src/app.rs` | connecting the core to the UI |
| `ui/*.slint` | the screens |
| `docs/superpowers/` | design and implementation plan |

## License

MIT
