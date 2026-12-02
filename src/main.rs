fn main() -> Result<(), slint::PlatformError> {
    brewlog::app::run(brewlog::paths::Paths::desktop())
}
