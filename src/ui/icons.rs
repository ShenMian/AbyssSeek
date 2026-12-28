use std::sync::OnceLock;

use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PropEnum)]
pub enum IconName {
    #[default]
    CheckOutline16,
    ChevronDownOutline14,
    ChevronDownOutline20,
    ChevronExpandVerticalOutline20,
    ChevronLeftOutline20,
    ChevronRightOutline14,
    ChevronRightOutline20,
    CloseFill14,
    CloseOutline16,
    CopyOutline16,
    DarkOutline16,
    DataOutline16,
    UploadOutline14,
    DownloadOutline16,
    FullscreenOutline16,
    EditOutline16,
    EllipsisOutline16,
    FollowsystemOutline16,
    FontSizeOutline16,
    FontSizeSmall16,
    FontSizeLarge16,
    LightOutline16,
    LinkOutline14,
    LoadingOutline16,
    MenuOutline20,
    NewChatOutline20,
    PanelLeftOutline16,
    PaperclipOutline16,
    PinOutline16,
    RefreshOutline16,
    SendOutline16,
    SettingsOutline16,
    SparklesOutline16,
    StopFill16,
    ThinkOutline14,
    TrashOutline16,
    UnpinOutline16,
    WarningOutline16,
    BrowseOutline16,
    BrowseWarningOutline16,
    CheckedOutline14,
    GlobeLanguageOutline14,
    GripVertical16,
    LinkOutline16,
    RightUpOutline14,
    SearchOutline16,
    SearchWarningOutline16,
    NewChatIcon,
    MicOutline16,
    MicFill16,
    PlayMediaOutline16,
    ToastError16,
    OtherFileIcon,
    PdfIcon,
    TableFileIcon,
    ImageIcon,
    PptFileIcon,
    UploadIcon,
    WhaleLogo,
    UserOutline16,
}

impl IconName {
    fn svg(self) -> &'static str {
        match self {
            Self::CheckOutline16 => include_str!("../../assets/icons/icon_check_outline_16.svg"),
            Self::ChevronDownOutline14 => {
                include_str!("../../assets/icons/icon_chevron_down_outline_14.svg")
            }
            Self::ChevronDownOutline20 => {
                include_str!("../../assets/icons/icon_chevron_down_outline_20.svg")
            }
            Self::ChevronExpandVerticalOutline20 => {
                include_str!("../../assets/icons/icon_chevron_expand_vertical_outline_20.svg")
            }
            Self::ChevronLeftOutline20 => {
                include_str!("../../assets/icons/icon_chevron_left_outline_20.svg")
            }
            Self::ChevronRightOutline14 => {
                include_str!("../../assets/icons/icon_chevron_right_outline_14.svg")
            }
            Self::ChevronRightOutline20 => {
                include_str!("../../assets/icons/icon_chevron_right_outline_20.svg")
            }
            Self::CloseFill14 => include_str!("../../assets/icons/icon_close_fill_14.svg"),
            Self::CloseOutline16 => include_str!("../../assets/icons/icon_close_outline_16.svg"),
            Self::CopyOutline16 => include_str!("../../assets/icons/icon_copy_outline_16.svg"),
            Self::DarkOutline16 => include_str!("../../assets/icons/icon_dark_outline_16.svg"),
            Self::DataOutline16 => include_str!("../../assets/icons/icon_data_outline_16.svg"),
            Self::UploadOutline14 => include_str!("../../assets/icons/icon_upload_outline_14.svg"),
            Self::DownloadOutline16 => {
                include_str!("../../assets/icons/icon_download_outline_16.svg")
            }
            Self::FullscreenOutline16 => {
                include_str!("../../assets/icons/icon_fullscreen_outline_16.svg")
            }
            Self::EditOutline16 => include_str!("../../assets/icons/icon_edit_outline_16.svg"),
            Self::EllipsisOutline16 => {
                include_str!("../../assets/icons/icon_ellipsis_outline_16.svg")
            }
            Self::FollowsystemOutline16 => {
                include_str!("../../assets/icons/icon_followsystem_outline_16.svg")
            }
            Self::FontSizeOutline16 => {
                include_str!("../../assets/icons/icon_font_size_outline_16.svg")
            }
            Self::FontSizeSmall16 => {
                include_str!("../../assets/icons/icon_font_size_small_16.svg")
            }
            Self::FontSizeLarge16 => {
                include_str!("../../assets/icons/icon_font_size_large_16.svg")
            }
            Self::LightOutline16 => include_str!("../../assets/icons/icon_light_outline_16.svg"),
            Self::LinkOutline14 => include_str!("../../assets/icons/icon_link_outline_14.svg"),
            Self::LoadingOutline16 => {
                include_str!("../../assets/icons/icon_loading_outline_16.svg")
            }
            Self::MenuOutline20 => include_str!("../../assets/icons/icon_menu_outline_20.svg"),
            Self::NewChatOutline20 => {
                include_str!("../../assets/icons/icon_new_chat_outline_20.svg")
            }
            Self::PanelLeftOutline16 => {
                include_str!("../../assets/icons/icon_panel_left_outline_16.svg")
            }
            Self::PaperclipOutline16 => {
                include_str!("../../assets/icons/icon_paperclip_outline_16.svg")
            }
            Self::PinOutline16 => {
                include_str!("../../assets/icons/icon_pin_outline_16.svg")
            }
            Self::RefreshOutline16 => {
                include_str!("../../assets/icons/icon_refresh_outline_16.svg")
            }
            Self::SendOutline16 => include_str!("../../assets/icons/icon_send_outline_16.svg"),
            Self::SettingsOutline16 => {
                include_str!("../../assets/icons/icon_settings_outline_16.svg")
            }
            Self::SparklesOutline16 => {
                include_str!("../../assets/icons/icon_sparkles_outline_16.svg")
            }
            Self::StopFill16 => include_str!("../../assets/icons/icon_stop_fill_16.svg"),
            Self::ThinkOutline14 => include_str!("../../assets/icons/icon_think_outline_14.svg"),
            Self::TrashOutline16 => include_str!("../../assets/icons/icon_trash_outline_16.svg"),
            Self::UnpinOutline16 => {
                include_str!("../../assets/icons/icon_unpin_outline_16.svg")
            }
            Self::WarningOutline16 => {
                include_str!("../../assets/icons/icon_warning_outline_16.svg")
            }
            Self::BrowseOutline16 => include_str!("../../assets/icons/icon_browse_outline_16.svg"),
            Self::BrowseWarningOutline16 => {
                include_str!("../../assets/icons/icon_browse_warning_outline_16.svg")
            }
            Self::CheckedOutline14 => {
                include_str!("../../assets/icons/icon_checked_outline_14.svg")
            }
            Self::GlobeLanguageOutline14 => {
                include_str!("../../assets/icons/icon_globe_language_outline_14.svg")
            }
            Self::GripVertical16 => {
                include_str!("../../assets/icons/icon_grip_vertical_16.svg")
            }
            Self::LinkOutline16 => include_str!("../../assets/icons/icon_link_outline_16.svg"),
            Self::RightUpOutline14 => {
                include_str!("../../assets/icons/icon_right_up_outline_14.svg")
            }
            Self::SearchOutline16 => include_str!("../../assets/icons/icon_search_outline_16.svg"),
            Self::SearchWarningOutline16 => {
                include_str!("../../assets/icons/icon_search_warning_outline_16.svg")
            }
            Self::NewChatIcon => include_str!("../../assets/icons/new_chat_icon.svg"),
            Self::MicOutline16 => include_str!("../../assets/icons/icon_mic_outline_16.svg"),
            Self::MicFill16 => include_str!("../../assets/icons/icon_mic_fill_16.svg"),
            Self::PlayMediaOutline16 => {
                include_str!("../../assets/icons/icon_play_media_outline_16.svg")
            }
            Self::ToastError16 => include_str!("../../assets/icons/icon_toast_error_16.svg"),
            Self::OtherFileIcon => include_str!("../../assets/icons/other_file_icon.svg"),
            Self::PdfIcon => include_str!("../../assets/icons/pdf_icon.svg"),
            Self::TableFileIcon => include_str!("../../assets/icons/table_file_icon.svg"),
            Self::ImageIcon => include_str!("../../assets/icons/image_icon.svg"),
            Self::PptFileIcon => include_str!("../../assets/icons/ppt_file_icon.svg"),
            Self::UploadIcon => include_str!("../../assets/icons/upload_icon.svg"),
            Self::WhaleLogo => include_str!("../../assets/icons/whale.svg"),
            Self::UserOutline16 => include_str!("../../assets/icons/icon_user_outline_16.svg"),
        }
    }

    fn intrinsic_size(self) -> f32 {
        match self {
            Self::ChevronDownOutline14
            | Self::ChevronRightOutline14
            | Self::CloseFill14
            | Self::UploadOutline14
            | Self::LinkOutline14
            | Self::ThinkOutline14
            | Self::WarningOutline16
            | Self::CheckedOutline14
            | Self::GlobeLanguageOutline14
            | Self::RightUpOutline14 => 14.0,
            Self::ChevronDownOutline20
            | Self::ChevronExpandVerticalOutline20
            | Self::ChevronLeftOutline20
            | Self::ChevronRightOutline20
            | Self::MenuOutline20
            | Self::NewChatOutline20 => 20.0,
            Self::WhaleLogo => 32.0,
            Self::UploadIcon => 56.0,
            Self::OtherFileIcon
            | Self::PdfIcon
            | Self::TableFileIcon
            | Self::ImageIcon
            | Self::PptFileIcon => 28.0,
            _ => 16.0,
        }
    }
}

pub fn file_icon(name: &str) -> IconName {
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_uppercase())
        .unwrap_or_default();
    match ext.as_str() {
        "JPG" | "JPEG" | "PNG" | "GIF" | "WEBP" | "BMP" | "SVG" | "HEIC" | "TIF" | "TIFF" => {
            IconName::ImageIcon
        }
        "PDF" => IconName::PdfIcon,
        "XLS" | "XLSX" | "CSV" => IconName::TableFileIcon,
        "PPT" | "PPTX" => IconName::PptFileIcon,
        _ => IconName::OtherFileIcon,
    }
}

/// The AbyssSeek whale brand mark.
fn brand(mark: Svg, id: &'static str) -> AnyElement {
    if super::theme::is_terminal() {
        return text("AbyssSeek")
            .test_id(id)
            .font_weight(FontWeight::BOLD)
            .text_color(super::theme::link)
            .into_element();
    }
    mark.test_id(id)
        .flex_shrink_0()
        .text_color(super::theme::primary)
        .into_element()
}

pub fn logo(label: String) -> AnyElement {
    let mark = svg(ImageSrc::svg_markup(IconName::WhaleLogo.svg()))
        .label(label)
        .w(px(35.54))
        .h(px(26.0));
    brand(mark, "app-logo")
}

/// The welcome-screen whale mark.
pub fn welcome_logo() -> AnyElement {
    let mark = svg(ImageSrc::svg_markup(IconName::WhaleLogo.svg()))
        .w(px(56.0))
        .h(px(40.97));
    brand(mark, "welcome-logo")
}

pub fn icon(name: IconName) -> Svg {
    let markup: &str = if name == IconName::LoadingOutline16 {
        static LOADING_SVG: OnceLock<String> = OnceLock::new();
        LOADING_SVG.get_or_init(|| {
            name.svg().replace(
                r#"fill="url(#loading-gradient)""#,
                r#"fill="currentColor" fill-opacity="0.52""#,
            )
        })
    } else {
        name.svg()
    };
    svg(ImageSrc::svg_markup(markup))
        .size(px(name.intrinsic_size()))
        .flex_shrink_0()
}
