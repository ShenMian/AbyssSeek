mod support;

use nsh_core::prelude::{point, px};
use nsh_testing::{DragOptions, LayoutNode};
use support::desktop::{FIVE_SECONDS, wait_text};
use support::mobile::start_mobile;
use support::{MockReply, MockServer, text_stream_events};

fn find_node<'a>(nodes: &'a [LayoutNode], id: &str) -> Option<&'a LayoutNode> {
    nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some(id))
}

fn verify_or_stream(request: &support::MockRequest, events: Vec<String>) -> MockReply {
    if request.method == "GET" && request.path == "/models" {
        return MockReply::json(serde_json::json!({ "data": [] }));
    }
    if request.method == "POST" && request.path == "/anthropic/v1/messages" {
        return MockReply::sse_chunks(events.into_iter().map(|event| (0, event)).collect());
    }
    MockReply::status_json(404, serde_json::json!({}))
}

#[test]
fn mobile_uses_shared_shell_settings_drawer_and_chat() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let long_reply = (0..24)
        .map(|index| format!("Mobile paragraph {index} with enough text to wrap across lines."))
        .collect::<Vec<_>>()
        .join("\n\n");
    let events = text_stream_events(&[&long_reply], Some("Mobile chat"));
    let server = MockServer::start(move |request, _| verify_or_stream(request, events.clone()));

    let mut app = start_mobile();
    // Mobile starts on the welcome screen with settings closed even without a key.
    app.wait_for("How can I help you?")?;
    app.wait_for("id:welcome-logo")?;
    app.wait_for("id:composer-input")?;
    app.wait_for("id:mobile-top-bar")?;
    assert!(!app.screen().matches("id:settings-page").unwrap_or(true));

    // Settings opens from the drawer with the same General/Fonts/Data content as desktop.
    app.press("label:Open navigation")?;
    app.wait_for("id:mobile-drawer")?;
    app.press("role:button[Settings]")?;
    app.wait_for("id:settings-page")?;
    app.press("text:Data")?;
    app.wait_for("id:api-origin-input")?;
    app.clear("id:api-origin-input")?;
    app.type_text("id:api-origin-input", &server.origin)?;
    app.press_key("enter")?;
    app.wait_for("id:api-key-input")?;
    app.type_text("id:api-key-input", "sk-mobile")?;
    app.press_key("enter")?;
    app.wait_for_gone("id:api-key-input", FIVE_SECONDS)?;
    assert_eq!(server.count(), 1);

    // Same General/Fonts/Data tabs and field blocks as the desktop settings dialog.
    app.press("text:General")?;
    app.wait_for("Voice")?;
    assert!(!app.screen().matches("id:ui-font-input").unwrap_or(true));
    app.press("text:Fonts")?;
    app.wait_for("id:ui-font-input")?;
    app.wait_for("id:code-font-input")?;
    app.wait_for("id:font-size-slider")?;
    app.wait_for("Preview font size")?;
    app.clear("id:ui-font-input")?;
    app.type_text("id:ui-font-input", "Bad;Font")?;
    app.press_key("enter")?;
    app.wait_for("Invalid font name")?;
    app.clear("id:ui-font-input")?;
    app.type_text("id:ui-font-input", "Inter")?;
    app.press_key("enter")?;
    app.wait_for_gone("Invalid font name", FIVE_SECONDS)?;
    app.press("text:Data")?;
    app.wait_for("API origin")?;
    app.press("text:General")?;
    app.wait_for("Voice")?;
    app.press("label:Close")?;
    app.wait_for_gone("id:settings-page", FIVE_SECONDS)?;

    app.wait_for("How can I help you?")?;
    app.wait_for("id:composer-input")?;
    app.wait_for("id:mobile-top-bar")?;
    app.wait_for("label:New chat")?;
    assert!(!app.screen().matches("id:app-logo").unwrap_or(true));

    let nodes = app.screen().layout_nodes().to_vec();
    let top_bar = find_node(&nodes, "mobile-top-bar").ok_or("missing top bar")?;
    assert!(
        (top_bar.bounds.size.height.0 - 56.0).abs() <= 0.5,
        "top bar uses the 56dp height"
    );
    assert!(
        top_bar.bounds.origin.y.0 >= 24.0,
        "top bar clears the status area"
    );
    assert!(top_bar.bounds.origin.x.0 + top_bar.bounds.size.width.0 <= 411.5);
    let new_chat = find_node(&nodes, "mobile-new-chat").ok_or("missing new chat action")?;
    assert!(
        new_chat.bounds.origin.x.0 > 411.0 / 2.0,
        "new chat action sits on the right of the top bar"
    );
    assert!(
        new_chat.bounds.origin.x.0 + new_chat.bounds.size.width.0 <= 411.0 - 11.5,
        "new chat action stays inside the screen"
    );
    assert!(
        new_chat.bounds.origin.y.0 >= top_bar.bounds.origin.y.0
            && new_chat.bounds.origin.y.0 + new_chat.bounds.size.height.0
                <= top_bar.bounds.origin.y.0 + top_bar.bounds.size.height.0 + 0.5,
        "new chat action sits inside the top bar"
    );
    let composer = find_node(&nodes, "composer-input").ok_or("missing composer input")?;
    assert!(
        composer.bounds.origin.x.0 >= 12.0,
        "composer stays inside the screen"
    );
    assert!(
        composer.bounds.origin.x.0 + composer.bounds.size.width.0 <= 411.0 - 12.0,
        "composer stays inside the screen"
    );
    assert!(
        composer.bounds.origin.y.0 + composer.bounds.size.height.0 <= 915.0 - 16.0 - 7.5,
        "composer clears the navigation safe area"
    );
    assert!(
        composer.bounds.origin.y.0 > 915.0 * 0.65,
        "welcome composer sits at the bottom of the screen"
    );

    // The drawer appears while the finger is still dragging, then settles.
    app.drag_and_hold(
        "id:mobile-frame",
        point(px(120.0), px(0.0)),
        DragOptions::default(),
    )?;
    app.wait_for("id:mobile-drawer")?;
    app.drop_held()?;
    app.wait_for("id:mobile-drawer")?;
    app.press_at("id:drawer-scrim", point(px(350.0), px(400.0)))?;
    app.wait_for_gone("id:mobile-drawer", FIVE_SECONDS)?;

    app.drag_and_hold(
        "id:mobile-frame",
        point(px(120.0), px(0.0)),
        DragOptions::default(),
    )?;
    app.wait_for("id:mobile-drawer")?;
    app.drop_held()?;
    app.drag_and_hold(
        "id:mobile-drawer",
        point(px(-120.0), px(0.0)),
        DragOptions::default(),
    )?;
    app.wait_for("id:mobile-drawer")?;
    app.drop_held()?;
    app.wait_for_gone("id:mobile-drawer", FIVE_SECONDS)?;

    // Drawer reuses the desktop sidebar itself.
    app.press("label:Open navigation")?;
    app.wait_for("id:mobile-drawer")?;
    app.wait_for("id:app-logo")?;
    app.wait_for("New chat")?;
    let nodes = app.screen().layout_nodes().to_vec();
    let drawer = find_node(&nodes, "mobile-drawer").ok_or("missing mobile drawer")?;
    assert!(drawer.bounds.origin.x.0.abs() <= 0.5);
    // Drawer width: min(326, 80% of the 411px screen).
    assert!((drawer.bounds.size.width.0 - 326.0).abs() <= 1.0);
    assert!(drawer.bounds.size.height.0 >= 914.5);
    app.back()?;
    app.wait_for_gone("id:mobile-drawer", FIVE_SECONDS)?;

    // Sidebar settings entry opens the same General settings content full-screen.
    app.press("label:Open navigation")?;
    app.wait_for("id:mobile-drawer")?;
    app.press("role:button[Settings]")?;
    app.wait_for("id:settings-page")?;
    app.wait_for("Voice")?;
    app.back()?;
    app.wait_for_gone("id:settings-page", FIVE_SECONDS)?;
    app.wait_for("How can I help you?")?;

    // Chat uses the same composer, message list and actions as desktop.
    app.type_text("id:composer-input", "Hello mobile")?;
    app.press("label:Send")?;
    wait_text(&mut app, "Mobile paragraph 23", FIVE_SECONDS)?;
    app.wait_for("Mobile chat")?;
    app.wait_for("label:Copy")?;
    app.wait_for("label:Read aloud")?;
    assert!(!app.screen().matches("id:scroll-nav-list").unwrap_or(true));
    app.wait_for("label:Back to bottom")?;
    app.press("label:Back to bottom")?;
    app.wait_for_gone("label:Back to bottom", FIVE_SECONDS)?;

    // The top-bar new chat action returns straight to the welcome composer.
    app.press("label:New chat")?;
    app.wait_for("How can I help you?")?;
    app.wait_for("id:composer-input")?;

    app.press("label:Open navigation")?;
    app.wait_for("id:mobile-drawer")?;
    app.press("label:Mobile chat")?;
    app.wait_for_gone("id:mobile-drawer", FIVE_SECONDS)?;
    app.wait_for("Mobile chat")?;
    wait_text(&mut app, "Mobile paragraph 23", FIVE_SECONDS)?;
    app.press("label:Open navigation")?;
    app.wait_for("id:mobile-drawer")?;
    app.press("text:New chat")?;
    app.wait_for("How can I help you?")?;
    drop(app);

    let mut reopened = start_mobile();
    reopened.wait_for("How can I help you?")?;
    reopened.wait_for("id:composer-input")?;
    reopened.press("label:Open navigation")?;
    reopened.wait_for("id:mobile-drawer")?;
    reopened.wait_for("Mobile chat")?;
    reopened.press("label:Mobile chat")?;
    reopened.wait_for_gone("id:mobile-drawer", FIVE_SECONDS)?;
    wait_text(&mut reopened, "Mobile paragraph 23", FIVE_SECONDS)?;
    Ok(())
}
