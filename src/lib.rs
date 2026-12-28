mod api;
mod app;
mod domain;
mod features;
mod markdown;
mod platform;
mod storage;
mod ui;

use std::sync::OnceLock;

use app::shell::shell;
use app::store::AppStore;
use markdown::markdown_parts;
use nsh_base::theme;
use nsh_core::desktop::{WindowAttributes, WindowPosition};
use nsh_core::element::desktop::window as app_window;
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

/// The app's translations as the build wrote them from `locales/`.
pub const TRANSLATIONS_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/translations.json"));

/// The app's translations, for paths that run off the engine thread.
pub fn translations() -> nsh_core::i18n::Translations {
    static CACHED: OnceLock<nsh_core::i18n::Translations> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            nsh_core::i18n::Translations::from_json(TRANSLATIONS_JSON)
                .expect("embedded translations are valid")
        })
        .clone()
}

pub(crate) fn translate(locale: Locale, key: &str) -> String {
    translations().translate(locale.as_str(), key, &[])
}

pub(crate) fn translate_args(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    let args: Vec<(&str, String)> = args
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    translations().translate(locale.as_str(), key, &args)
}

pub(crate) fn has_translation(locale: Locale, key: &str) -> bool {
    translations().lookup(locale.as_str(), key).is_some()
}

/// The app root with its translations and design tokens, for runners and
/// tests (the same root `nsh` generates from `nsh.json`).
pub fn app_root() -> nsh_core::element::Root {
    let theme = nsh_base::Theme::from_json(include_str!("../theme.json"))
        .expect("theme.json parses");
    nsh_core::element::Root::of::<App>()
        .tokens(theme.into_tokens())
        .translations_json(TRANSLATIONS_JSON)
}

#[native_module("abyssseek/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
    fn theme_tokens(
        _: Option<&str>,
    ) -> Result<(nsh_core::element::Tokens, Vec<String>), String> {
        nsh_base::tokens_of(Some(include_str!("../theme.json"))).map(|tokens| (tokens, Vec::new()))
    }
    registry.tokens_from(theme_tokens);
}

/// The application's root component: the AbyssSeek window.
#[component]
pub fn App() -> impl IntoElement {
    nsh_base::set_scrollbar_theme(Some(ui::app_scrollbar_theme()));
    let store = AppStore::new();
    provide_context(store);
    provide_context(markdown_parts(store));
    store.initialize();
    let content = move || {
        view()
            .flex_1()
            .min_h(px(0.0))
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(shell(store))
    };
    if crate::app::layout::is_mobile() {
        return view()
            .flex_col()
            .w_full()
            .h_full()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(shell(store))
            .into_element();
    }
    let mut attributes = WindowAttributes::default();
    attributes.min_size = Some(Some(size(px(720.0), px(520.0))));
    let available = nsh_core::element::desktop::displays()
        .into_iter()
        .find(|display| display.primary);
    let default_size = match available {
        Some(display) => {
            let width = (display.visible_bounds.size.width.0 - 48.0).clamp(720.0, 1200.0);
            let height = (display.visible_bounds.size.height.0 - 48.0).clamp(520.0, 800.0);
            size(px(width), px(height))
        }
        None => size(px(1200.0), px(800.0)),
    };
    app_window()
        .id("main")
        .title("AbyssSeek")
        .default_size(default_size)
        .default_position(WindowPosition::Center)
        .attributes(attributes)
        .content(content)
        .into_element()
}
