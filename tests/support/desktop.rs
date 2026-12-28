use std::time::Duration;

use nsh_engine::{EngineConfig, Points, Size};
use nsh_testing::Headless;

use super::MockServer;

pub const FIVE_SECONDS: Duration = Duration::from_secs(5);

pub fn desktop_config() -> EngineConfig {
    let mut config = EngineConfig::new(abyssseek::app_root());
    config.viewport = Size::new(Points(1200.0), Points(800.0));
    config
}

pub fn start_desktop() -> Headless {
    Headless::start(desktop_config()).unwrap()
}

pub fn configure(server: &MockServer, key: &str, app: &mut Headless) -> Result<(), String> {
    app.wait_for("How can I help you?")?;
    app.wait_for("id:api-origin-input")?;
    app.clear("id:api-origin-input")?;
    app.type_text("id:api-origin-input", &server.origin)?;
    app.press_key("enter")?;
    app.wait_for("id:api-key-input")?;
    app.type_text("id:api-key-input", key)?;
    app.press_key("enter")?;
    app.wait_for_gone("id:api-key-input", FIVE_SECONDS)?;
    Ok(())
}

pub fn close_settings(app: &mut Headless) -> Result<(), String> {
    app.press("label:Close")?;
    app.wait_for_gone("id:api-origin-input", FIVE_SECONDS)
}

pub fn wait_text(app: &mut Headless, needle: &str, timeout: Duration) -> Result<(), String> {
    let label = needle.to_owned();
    app.wait_until(
        &format!("text containing {needle}"),
        timeout,
        move |screen| screen.texts().iter().any(|text| text.contains(&label)),
    )
}
