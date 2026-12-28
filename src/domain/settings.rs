use std::fmt;

use nsh_core::platform::Locale;
use serde::{Deserialize, Serialize};
use url::Url;

pub const DEFAULT_API_ORIGIN: &str = "https://api.deepseek.com";

/// The font stack used for the interface when no custom UI font is set.
pub const DEFAULT_UI_FONT: &str = "system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, 'Microsoft YaHei UI', 'PingFang SC', 'Hiragino Sans GB', 'Noto Sans CJK SC', 'Noto Sans SC', sans-serif";

/// The font stack used for code when no custom code font is set.
pub const DEFAULT_CODE_FONT: &str = "Menlo, Monaco, Consolas, 'Cascadia Mono', 'JetBrains Mono', 'Fira Code', 'Ubuntu Mono', 'DejaVu Sans Mono', 'Liberation Mono', 'Roboto Mono', Courier, 'Microsoft YaHei UI', 'PingFang SC', 'Noto Sans CJK SC', monospace";

/// The seven text-size levels.
pub const FONT_SIZE_SCALES: [f32; 7] = [0.8, 0.9, 1.0, 1.1, 1.2, 1.4, 1.6];
pub const FONT_SIZE_PERCENTS: [u16; 7] = [80, 90, 100, 110, 120, 140, 160];
pub const FONT_SIZE_DEFAULT_INDEX: usize = 2;

pub fn clamp_font_size_index(index: usize) -> usize {
    index.min(FONT_SIZE_SCALES.len() - 1)
}

pub fn font_size_scale(index: usize) -> f32 {
    FONT_SIZE_SCALES[clamp_font_size_index(index)]
}

pub fn font_size_percent(index: usize) -> u16 {
    FONT_SIZE_PERCENTS[clamp_font_size_index(index)]
}

/// The level selected for a system font scale.
pub fn font_size_index_for_scale(scale: f32) -> usize {
    if !scale.is_finite() || scale <= 0.0 {
        return FONT_SIZE_DEFAULT_INDEX;
    }
    if scale <= 0.8 {
        0
    } else if scale <= 0.9 {
        1
    } else if scale <= 1.01 {
        2
    } else if scale <= 1.1 {
        3
    } else if scale <= 1.2 {
        4
    } else if scale <= 1.4 {
        5
    } else {
        6
    }
}

pub fn zh_cn() -> Locale {
    Locale::parse("zh-CN").expect("valid zh-CN tag")
}

/// The app's locale matching what the system shows: Chinese for any Chinese
/// system language, otherwise English.
pub fn from_system_locale(locale: Locale) -> Locale {
    if locale.language() == "zh" {
        zh_cn()
    } else {
        Locale::EN_US
    }
}

mod locale_serde {
    use nsh_core::platform::Locale;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(locale: &Locale, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(locale.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Locale, D::Error> {
        let value = String::deserialize(deserializer)?;
        Locale::parse(&value).ok_or_else(|| serde::de::Error::custom("invalid locale"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemePreference {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingEffort {
    Low,
    #[default]
    High,
    Max,
}

impl ThinkingEffort {
    pub const ALL: [Self; 3] = [Self::Low, Self::High, Self::Max];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "high" => Some(Self::High),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::High => "high",
            Self::Max => "max",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Low => "thinking.effort.low",
            Self::High => "thinking.effort.high",
            Self::Max => "thinking.effort.max",
        }
    }

    pub fn description_key(self) -> &'static str {
        match self {
            Self::Low => "thinking.effort.low.description",
            Self::High => "thinking.effort.high.description",
            Self::Max => "thinking.effort.max.description",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavStyle {
    #[default]
    ScrollRail,
    Tree,
}

impl NavStyle {
    pub const ALL: [Self; 2] = [Self::ScrollRail, Self::Tree];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "scroll_rail" => Some(Self::ScrollRail),
            "tree" => Some(Self::Tree),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ScrollRail => "scroll_rail",
            Self::Tree => "tree",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::ScrollRail => "settings.nav.style.scroll.rail",
            Self::Tree => "settings.nav.style.tree",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsVoice {
    #[default]
    Stella,
    Tide,
}

impl TtsVoice {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stella" => Some(Self::Stella),
            "tide" => Some(Self::Tide),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stella => "stella",
            Self::Tide => "tide",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserLocation {
    pub region: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub province: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
}

impl UserLocation {
    pub fn normalize(mut self) -> Option<Self> {
        self.region = self.region.trim().to_ascii_uppercase();
        if self.region.len() != 2 || !self.region.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        if self.region == "CN" {
            self.province = self.province.filter(|p| !p.is_empty());
            if self.province.is_none() {
                self.city = None;
            }
        } else {
            self.province = None;
            self.city = None;
        }
        Some(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub api_origin: String,
    pub api_key: Option<String>,
    #[serde(with = "locale_serde")]
    pub locale: Locale,
    pub theme_preference: ThemePreference,
    #[serde(default)]
    pub nav_style: NavStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u8>,
    pub location: Option<UserLocation>,
    pub tts_voice: TtsVoice,
    pub thinking: bool,
    #[serde(default)]
    pub thinking_effort: ThinkingEffort,
    pub search: bool,
    pub sider_collapsed: bool,
}

impl Settings {
    pub fn defaults(locale: Locale) -> Self {
        Self {
            api_origin: DEFAULT_API_ORIGIN.to_owned(),
            api_key: None,
            locale,
            theme_preference: ThemePreference::System,
            nav_style: NavStyle::ScrollRail,
            ui_font: None,
            code_font: None,
            font_size: None,
            location: None,
            tts_voice: TtsVoice::Stella,
            thinking: false,
            thinking_effort: ThinkingEffort::High,
            search: false,
            sider_collapsed: false,
        }
    }

    pub fn api_key(&self) -> &str {
        self.api_key.as_deref().unwrap_or("").trim()
    }

    pub fn has_api_key(&self) -> bool {
        !self.api_key().is_empty()
    }

    pub fn font_size_index(&self) -> Option<usize> {
        self.font_size
            .map(|index| clamp_font_size_index(usize::from(index)))
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::defaults(zh_cn())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginError {
    InvalidUrl,
    UnsupportedScheme,
    MissingHost,
    HasCredentials,
    HasPathOrQuery,
}

impl fmt::Display for OriginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidUrl => "invalid URL",
            Self::UnsupportedScheme => "only http and https origins are supported",
            Self::MissingHost => "the URL has no host",
            Self::HasCredentials => "the origin must not include a username or password",
            Self::HasPathOrQuery => "the origin must not include a path, query or fragment",
        })
    }
}

impl std::error::Error for OriginError {}

/// Accepts a bare HTTP(S) origin and returns its normalized serialization.
pub fn normalize_api_origin(input: &str) -> Result<String, OriginError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(OriginError::InvalidUrl);
    }
    let url = Url::parse(trimmed).map_err(|_| OriginError::InvalidUrl)?;
    match url.scheme() {
        "http" | "https" => {}
        _ => return Err(OriginError::UnsupportedScheme),
    }
    if url.host_str().is_none() {
        return Err(OriginError::MissingHost);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(OriginError::HasCredentials);
    }
    if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
        return Err(OriginError::HasPathOrQuery);
    }
    Ok(url.origin().ascii_serialization())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontError {
    Invalid,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid font family")
    }
}

impl std::error::Error for FontError {}

fn font_list_has_family(value: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut segment_has = false;
    let mut families = 0usize;
    for c in value.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if !c.is_whitespace() {
                    segment_has = true;
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    segment_has = true;
                }
                ',' => {
                    if segment_has {
                        families += 1;
                    }
                    segment_has = false;
                }
                _ if !c.is_whitespace() => segment_has = true,
                _ => {}
            },
        }
    }
    if quote.is_some() {
        return false;
    }
    families + usize::from(segment_has) > 0
}

/// Accepts a font family or comma-separated fallback list; an empty input
/// means "use the default font" and normalizes to `None`.
pub fn normalize_font_family(input: &str) -> Result<Option<String>, FontError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 512
        || trimmed.chars().any(|c| c.is_control() || matches!(c, ';' | '{' | '}' | '<' | '>'))
        || !font_list_has_family(trimmed)
    {
        return Err(FontError::Invalid);
    }
    Ok(Some(trimmed.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_font_size_levels_for_system_scale() {
        assert_eq!(font_size_percent(0), 80);
        assert_eq!(font_size_percent(2), 100);
        assert_eq!(font_size_percent(6), 160);
        assert_eq!(font_size_scale(2), 1.0);
        assert_eq!(font_size_scale(6), 1.6);
        assert_eq!(font_size_index_for_scale(0.75), 0);
        assert_eq!(font_size_index_for_scale(0.85), 1);
        assert_eq!(font_size_index_for_scale(1.0), 2);
        assert_eq!(font_size_index_for_scale(1.05), 3);
        assert_eq!(font_size_index_for_scale(1.2), 4);
        assert_eq!(font_size_index_for_scale(1.3), 5);
        assert_eq!(font_size_index_for_scale(1.8), 6);
        assert_eq!(clamp_font_size_index(99), 6);
    }

    #[test]
    fn normalizes_fonts() {
        assert_eq!(normalize_font_family("  ").unwrap(), None);
        assert_eq!(
            normalize_font_family(" Segoe UI ").unwrap(),
            Some("Segoe UI".to_owned())
        );
        assert_eq!(
            normalize_font_family("'Noto Sans SC', sans-serif").unwrap(),
            Some("'Noto Sans SC', sans-serif".to_owned())
        );
        assert_eq!(
            normalize_font_family("\"ACME, Inc\", serif").unwrap(),
            Some("\"ACME, Inc\", serif".to_owned())
        );
        assert!(normalize_font_family(", ,").is_err());
        assert!(normalize_font_family("'Unclosed").is_err());
        assert!(normalize_font_family("font;\n").is_err());
        assert!(normalize_font_family(&"x".repeat(513)).is_err());
    }

    #[test]
    fn normalizes_origins() {
        assert_eq!(
            normalize_api_origin(" HTTPS://API.DeepSeek.com:443/ ").unwrap(),
            "https://api.deepseek.com"
        );
        assert_eq!(
            normalize_api_origin("http://localhost:8080/").unwrap(),
            "http://localhost:8080"
        );
        assert_eq!(
            normalize_api_origin("http://127.0.0.1:11434/base").unwrap_err(),
            OriginError::HasPathOrQuery
        );
        assert!(normalize_api_origin("ftp://example.com").is_err());
        assert!(normalize_api_origin("https://user:pass@example.com").is_err());
        assert!(normalize_api_origin("not a url").is_err());
    }

    #[test]
    fn reports_specific_origin_errors() {
        assert_eq!(normalize_api_origin("").unwrap_err(), OriginError::InvalidUrl);
        assert_eq!(
            normalize_api_origin("ftp://example.com").unwrap_err(),
            OriginError::UnsupportedScheme
        );
        assert_eq!(
            normalize_api_origin("https://user@example.com").unwrap_err(),
            OriginError::HasCredentials
        );
        assert_eq!(
            normalize_api_origin("https://user:pass@example.com").unwrap_err(),
            OriginError::HasCredentials
        );
        assert_eq!(
            normalize_api_origin("https://example.com?x=1").unwrap_err(),
            OriginError::HasPathOrQuery
        );
        assert_eq!(
            normalize_api_origin("https://example.com#fragment").unwrap_err(),
            OriginError::HasPathOrQuery
        );
        assert_eq!(
            normalize_api_origin("https://example.com:8443/a").unwrap_err(),
            OriginError::HasPathOrQuery
        );
        assert_eq!(
            normalize_api_origin(" HTTP://LOCALHOST:8080/ ").unwrap(),
            "http://localhost:8080"
        );
        assert_eq!(
            normalize_api_origin("https://example.com:8443").unwrap(),
            "https://example.com:8443"
        );
    }

    #[test]
    fn parses_theme_and_voice_preferences() {
        for (raw, value) in [
            ("light", ThemePreference::Light),
            ("dark", ThemePreference::Dark),
            ("system", ThemePreference::System),
        ] {
            assert_eq!(ThemePreference::parse(raw), Some(value));
            assert_eq!(value.as_str(), raw);
        }
        assert_eq!(ThemePreference::parse("auto"), None);
        assert_eq!(ThemePreference::default(), ThemePreference::System);

        for (raw, value) in [("stella", TtsVoice::Stella), ("tide", TtsVoice::Tide)] {
            assert_eq!(TtsVoice::parse(raw), Some(value));
            assert_eq!(value.as_str(), raw);
        }
        assert_eq!(TtsVoice::parse("other"), None);
        assert_eq!(TtsVoice::default(), TtsVoice::Stella);

        for (raw, effort) in [
            ("low", ThinkingEffort::Low),
            ("high", ThinkingEffort::High),
            ("max", ThinkingEffort::Max),
        ] {
            assert_eq!(ThinkingEffort::parse(raw), Some(effort));
            assert_eq!(effort.as_str(), raw);
        }
        assert_eq!(ThinkingEffort::parse("medium"), None);
        assert_eq!(ThinkingEffort::default(), ThinkingEffort::High);

        for (raw, style) in [
            ("scroll_rail", NavStyle::ScrollRail),
            ("tree", NavStyle::Tree),
        ] {
            assert_eq!(NavStyle::parse(raw), Some(style));
            assert_eq!(style.as_str(), raw);
        }
        assert_eq!(NavStyle::parse("other"), None);
        assert_eq!(NavStyle::default(), NavStyle::ScrollRail);
    }

    #[test]
    fn normalizes_and_validates_user_locations() {
        assert_eq!(
            UserLocation {
                region: " us ".into(),
                province: Some("CA".into()),
                city: Some("SF".into()),
            }
            .normalize(),
            Some(UserLocation {
                region: "US".into(),
                province: None,
                city: None,
            })
        );
        assert_eq!(
            UserLocation {
                region: "cn".into(),
                province: Some("110000".into()),
                city: Some("110100".into()),
            }
            .normalize(),
            Some(UserLocation {
                region: "CN".into(),
                province: Some("110000".into()),
                city: Some("110100".into()),
            })
        );
        assert_eq!(
            UserLocation {
                region: "CN".into(),
                province: Some(String::new()),
                city: Some("110100".into()),
            }
            .normalize(),
            Some(UserLocation {
                region: "CN".into(),
                province: None,
                city: None,
            })
        );
        assert_eq!(
            UserLocation {
                region: "USA".into(),
                province: None,
                city: None,
            }
            .normalize(),
            None
        );
        assert_eq!(
            UserLocation {
                region: "U1".into(),
                province: None,
                city: None,
            }
            .normalize(),
            None
        );
    }

    #[test]
    fn exposes_settings_defaults_and_accessors() {
        let settings = Settings::defaults(Locale::EN_US);
        assert_eq!(settings.api_origin, DEFAULT_API_ORIGIN);
        assert_eq!(settings.locale, Locale::EN_US);
        assert_eq!(settings.theme_preference, ThemePreference::System);
        assert_eq!(settings.nav_style, NavStyle::ScrollRail);
        assert_eq!(settings.tts_voice, TtsVoice::Stella);
        assert!(!settings.thinking);
        assert_eq!(settings.thinking_effort, ThinkingEffort::High);
        assert!(!settings.search);
        assert!(!settings.sider_collapsed);
        assert_eq!(settings.api_key(), "");
        assert!(!settings.has_api_key());
        assert_eq!(settings.font_size_index(), None);

        let mut settings = Settings::default();
        assert_eq!(settings.locale, zh_cn());
        settings.api_key = Some("  sk-secret  ".into());
        assert_eq!(settings.api_key(), "sk-secret");
        assert!(settings.has_api_key());
        settings.api_key = Some("   ".into());
        assert!(!settings.has_api_key());
        settings.font_size = Some(2);
        assert_eq!(settings.font_size_index(), Some(2));
        settings.font_size = Some(200);
        assert_eq!(settings.font_size_index(), Some(6));

        assert_eq!(from_system_locale(Locale::parse("zh-TW").unwrap()), zh_cn());
        assert_eq!(from_system_locale(Locale::EN_US), Locale::EN_US);
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
    }

    #[test]
    fn rejects_invalid_font_characters() {
        assert_eq!(
            normalize_font_family("Segoe UI").unwrap(),
            Some("Segoe UI".into())
        );
        assert_eq!(
            normalize_font_family("  'Noto Sans SC' , serif ").unwrap(),
            Some("'Noto Sans SC' , serif".into())
        );
        assert!(normalize_font_family("Segoe{}").is_err());
        assert!(normalize_font_family("Segoe;color").is_err());
        assert!(normalize_font_family("Segoe\x07").is_err());
        assert!(normalize_font_family("Segoe<").is_err());
        assert!(normalize_font_family(" , , ").is_err());
    }
}
