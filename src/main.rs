fn main() -> Result<(), slint::PlatformError> {
    let paths = brewlog::paths::Paths::desktop();
    brewlog::install_crash_log(paths.data_dir.clone());
    brewlog::app::run(paths)
}
