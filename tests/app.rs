mod support;

use support::desktop::start_desktop as start;

#[test]
fn starts_on_welcome_and_opens_settings_from_the_sidebar() {
    let mut app = start();
    app.wait_for("How can I help you?").unwrap();
    app.wait_for("id:welcome-logo").unwrap();
    app.wait_for("id:app-logo").unwrap();
    app.wait_for("New chat").unwrap();
    app.wait_for("API origin").unwrap();
    app.wait_for("text:API key").unwrap();
    app.press("label:Close").unwrap();
    app.wait_for_gone(
        "text:API key",
        std::time::Duration::from_secs(5),
    )
    .unwrap();

    app.press("role:button[Settings]").unwrap();
    app.wait_for("Voice").unwrap();
    app.press("text:Data").unwrap();
    app.wait_for("API origin").unwrap();
    app.wait_for("text:API key").unwrap();
    app.press("text:General").unwrap();
    app.wait_for("Voice").unwrap();
    app.press("label:Close").unwrap();
    app.wait_for_gone("Voice", std::time::Duration::from_secs(5))
        .unwrap();
    app.wait_for("How can I help you?").unwrap();
}

#[test]
fn sidebar_collapses_and_expands() {
    let mut app = start();
    app.wait_for("How can I help you?").unwrap();
    app.wait_for("id:app-logo").unwrap();
    app.press("label:Close").unwrap();
    app.wait_for_gone(
        "text:API key",
        std::time::Duration::from_secs(5),
    )
    .unwrap();

    app.press("label:Close sidebar").unwrap();
    app.wait_for_gone("id:app-logo", std::time::Duration::from_secs(5))
        .unwrap();
    app.press("label:Open sidebar").unwrap();
    app.wait_for("id:app-logo").unwrap();
}

#[test]
fn app_root_carries_theme_tokens() {
    let root = abyssseek::app_root();
    let tokens = root.tokens_ref().expect("app root carries theme tokens");
    let primary = tokens.color("primary").expect("primary token");
    assert!((primary.light.l - 0.627).abs() < 0.02, "light primary #426efe");
    assert!((primary.dark.l - 0.631).abs() < 0.02, "dark primary #507bf2");
    assert!(tokens.color("settings-bg").is_some());
    assert!(tokens.color("bubble").is_some());
}
