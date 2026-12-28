mod support;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use nsh_core::platform::{Idiom, Os};
use nsh_engine::{Points, Size};
use nsh_testing::{Headless, Screen};
use support::{
    MockReply, MockServer,
    desktop::{FIVE_SECONDS, close_settings, configure, desktop_config, wait_text},
    text_stream_events,
};

fn scrolled_to_top(screen: &Screen, needle: &str) -> bool {
    let nodes = screen.layout_nodes();
    let Some(list) = nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("message-list"))
    else {
        return false;
    };
    nodes.iter().any(|node| {
        node.text
            .as_ref()
            .is_some_and(|text| text.text.text.contains(needle))
            && node.bounds.origin.y.0 >= list.bounds.origin.y.0 - 1.0
            && node.bounds.origin.y.0 <= list.bounds.origin.y.0 + 180.0
    })
}

#[test]
fn tree_navigator_switches_real_branches_and_scrolls() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let posts = Arc::new(AtomicUsize::new(0));
    let posts_for_handler = posts.clone();
    let server = MockServer::start(move |request, _| {
        if request.method == "GET" && request.path == "/models" {
            return MockReply::json(serde_json::json!({ "data": [] }));
        }
        if request.method == "POST" && request.path == "/anthropic/v1/messages" {
            let tag = match posts_for_handler.fetch_add(1, Ordering::SeqCst) {
                0 => "ALPHAANSWER",
                1 => "BETAANSWER",
                2 => "GAMMAANSWER",
                _ => "BETAREVISEDANSWER",
            };
            let reply = format!("{tag}\n\n{}\n\n{tag}TAIL", "filler ".repeat(80));
            return MockReply::sse_chunks(
                text_stream_events(&[reply.as_str()], None)
                    .into_iter()
                    .map(|event| (0, event))
                    .collect(),
            );
        }
        MockReply::status_json(404, serde_json::json!({}))
    });
    let mut config = desktop_config();
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    config.viewport = Size::new(Points(1200.0), Points(800.0));
    let mut app = Headless::start(config).unwrap();
    configure(&server, "sk-tree", &mut app)?;
    close_settings(&mut app)?;

    for (question, reply) in [
        ("Alpha question", "ALPHAANSWER"),
        ("Beta question", "BETAANSWER"),
        ("Gamma question", "GAMMAANSWER"),
    ] {
        app.type_text("id:composer-input", question)?;
        app.press("label:Send")?;
        wait_text(&mut app, &format!("{reply}TAIL"), FIVE_SECONDS)?;
        app.wait_until("send ready", FIVE_SECONDS, |screen| {
            screen.matches("label:Send").unwrap_or(false)
        })?;
    }
    app.press("label:Edit message >> nth=1")?;
    app.wait_for("id:edit-input")?;
    app.clear("id:edit-input")?;
    app.type_text("id:edit-input", "Beta revised")?;
    app.press("id:edit-send")?;
    wait_text(&mut app, "BETAREVISEDANSWER", FIVE_SECONDS)?;
    app.wait_until("send ready", FIVE_SECONDS, |screen| {
        screen.matches("label:Send").unwrap_or(false)
    })?;
    app.wait_for("id:scroll-nav-list")?;
    assert!(!app.screen().matches("id:tree-nav-toggle").unwrap_or(false));

    app.press("role:button[Settings]")?;
    app.wait_for("text:Navigator style")?;
    app.press("label:Navigator style")?;
    app.wait_for("text:Tree graph")?;
    app.press("text:Tree graph")?;
    app.wait_for_gone("text:Scroll list", FIVE_SECONDS)?;
    close_settings(&mut app)?;

    app.wait_for("id:tree-nav-toggle")?;
    app.wait_for("id:tree-nav-mini")?;
    assert!(!app.screen().matches("id:scroll-nav-list").unwrap_or(false));
    assert!(!app.screen().matches("id:tree-nav-card").unwrap_or(false));

    app.hover("id:tree-nav-toggle")?;
    app.wait_for("id:tree-nav-card")?;
    app.wait_for("id:tree-nav-graph")?;
    for title in ["Alpha question", "Beta question", "Gamma question", "Beta revised"] {
        app.wait_for(&format!("label:{title}"))?;
    }
    let nodes = app.screen().layout_nodes().to_vec();
    let card = nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("tree-nav-card"))
        .ok_or("missing tree nav card")?;
    assert!(
        (card.bounds.size.width.0 - 520.0).abs() <= 4.0,
        "card bounds {:?}",
        card.bounds
    );
    assert!(
        card.bounds.size.height.0 >= 180.0 && card.bounds.size.height.0 <= 230.0,
        "card bounds {:?}",
        card.bounds
    );
    assert!(card.bounds.origin.x.0 >= 610.0);
    assert!(card.bounds.origin.x.0 + card.bounds.size.width.0 <= 1185.0);
    assert!(
        app.screen()
            .selected("label:Beta revised")
            .unwrap_or(false),
        "the active turn node is selected"
    );

    app.press("label:Beta question")?;
    app.wait_until("branch switch selects the side path", FIVE_SECONDS, |screen| {
        screen.selected("label:Beta question").unwrap_or(false)
            && !screen.selected("label:Beta revised").unwrap_or(true)
    })?;
    app.wait_until("old branch replies are visible", FIVE_SECONDS, |screen| {
        let texts = screen.texts();
        texts.iter().any(|text| text.contains("BETAANSWER"))
            && !texts.iter().any(|text| text.contains("BETAREVISEDANSWER"))
    })?;
    app.hover("id:composer-input")?;
    app.wait_for_gone("id:tree-nav-card", FIVE_SECONDS)?;
    app.wait_until("clicked question is scrolled to the top", FIVE_SECONDS, |screen| {
        scrolled_to_top(screen, "Beta question")
    })?;

    app.hover("id:tree-nav-toggle")?;
    app.wait_for("id:tree-nav-card")?;
    app.press("label:Gamma question")?;
    app.wait_until("another turn on the branch becomes active", FIVE_SECONDS, |screen| {
        screen.selected("label:Gamma question").unwrap_or(false)
            && !screen.selected("label:Beta question").unwrap_or(true)
    })?;
    app.hover("id:composer-input")?;
    app.wait_for_gone("id:tree-nav-card", FIVE_SECONDS)?;
    app.wait_until("second question is scrolled to the top", FIVE_SECONDS, |screen| {
        scrolled_to_top(screen, "Gamma question")
    })?;

    app.hover("id:tree-nav-toggle")?;
    app.wait_for("id:tree-nav-card")?;
    app.press("label:Beta revised")?;
    app.wait_until("selected branch returns to the edited turn", FIVE_SECONDS, |screen| {
        screen.selected("label:Beta revised").unwrap_or(false)
    })?;
    app.wait_until("edited branch replies are visible", FIVE_SECONDS, |screen| {
        let texts = screen.texts();
        texts.iter().any(|text| text.contains("BETAREVISEDANSWER"))
            && !texts.iter().any(|text| text.contains("BETAANSWER"))
            && !texts.iter().any(|text| text.contains("GAMMAANSWER"))
    })?;

    app.press("role:button[Settings]")?;
    app.wait_for("text:Navigator style")?;
    app.press("label:Navigator style")?;
    app.wait_for("text:Scroll list")?;
    app.press("text:Scroll list")?;
    app.wait_for_gone("text:Tree graph", FIVE_SECONDS)?;
    close_settings(&mut app)?;
    app.wait_for("id:scroll-nav-list")?;
    app.wait_for_gone("id:tree-nav-toggle", FIVE_SECONDS)?;
    Ok(())
}
