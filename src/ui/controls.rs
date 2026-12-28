use std::rc::Rc;
use std::time::Duration;

use nsh_base::{MenuEvent, SelectItem, SelectValue, button, menu, menu_item, select, switch, tooltip};
use nsh_core::LayoutTransition;
use nsh_core::element::{Spring, StyleRefinement};
use nsh_core::prelude::*;

use super::icons::{IconName, icon};
use super::theme::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PropEnum)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Default,
    Outline,
    Ghost,
    Soft,
    Danger,
    DangerOutline,
    Floating,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PropEnum)]
pub enum ButtonSize {
    Xs,
    Sm,
    Md,
    #[default]
    Lg,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PropEnum)]
pub enum IconTone {
    Primary,
    #[default]
    Tertiary,
}

#[derive(Clone, PartialEq, Props)]
pub struct BtnProps {
    #[prop(default)]
    pub variant: Prop<ButtonVariant>,
    #[prop(default)]
    pub size: Prop<ButtonSize>,
    #[prop(default)]
    pub disabled: Prop<bool>,
    #[prop(default)]
    pub loading: Prop<bool>,
    #[prop(default)]
    pub selected: Prop<bool>,
    pub children: Prop<Children>,
}

#[derive(Event)]
pub enum BtnEvent {
    Press,
}

#[component]
pub fn Btn(props: BtnProps, cx: Scope<BtnEvent>) -> impl IntoElement {
    let variant = props.variant.get_untracked();
    let size = props.size.get_untracked();
    let root = base_button(variant, size, false);
    root.selected(move || props.selected.get())
        .selected_style(move |s| {
            if matches!(variant, ButtonVariant::Primary | ButtonVariant::Danger) {
                s
            } else {
                s.bg(accent)
                    .border_color(move || ring().opacity(0.5))
                    .text_color(fg)
            }
        })
        .disabled(move || props.disabled.get() || props.loading.get())
        .cursor(move || {
            if props.disabled.get() || props.loading.get() {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            }
        })
        .on_press(move || cx.emit(BtnEvent::Press))
        .child(when(move || props.loading.get(), spinner_small))
        .child(props.children)
}

fn base_button(
    variant: ButtonVariant,
    size: ButtonSize,
    icon_only: bool,
) -> nsh_base::ButtonElement {
    let mut b = button();
    b = match size {
        ButtonSize::Xs => {
            if icon_only {
                b.size(px(28.0)).text_xs()
            } else {
                b.h(px(28.0)).min_w(px(40.0)).px(px(10.0)).gap_1().text_sm()
            }
        }
        ButtonSize::Sm => {
            if icon_only {
                b.size(px(28.0)).text_xs()
            } else {
                b.h(px(32.0)).min_w(px(58.0)).px(px(14.0)).gap_1().text_sm()
            }
        }
        ButtonSize::Md => {
            if icon_only {
                b.size(px(34.0)).text_sm()
            } else {
                b.h(px(36.0)).min_w(px(72.0)).px(px(14.0)).gap_1().text_sm()
            }
        }
        ButtonSize::Lg => {
            if icon_only {
                b.size(px(44.0)).text_base()
            } else {
                b.h(px(40.0)).min_w(px(72.0)).px(px(14.0)).gap_1().text_sm()
            }
        }
    };
    b = b
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(4096.0))
        .border_1()
        .border_color(AdaptiveColor::TRANSPARENT)
        .text_size(px(14.0))
        .line_height(px(22.0))
        .focus_visible(focus_ring)
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0);
    if icon_only {
        b = b.disabled_style(move |s| {
            if matches!(variant, ButtonVariant::Ghost) {
                s.text_color(caption)
            } else {
                s.opacity(0.4)
            }
        });
    } else {
        b = b.disabled_style(|s| s.opacity(0.45));
    }
    match variant {
        ButtonVariant::Primary => b
            .bg(move || control_fill(primary()))
            .text_color(move || if is_terminal() { link() } else { primary_fg() })
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(primary_hover))
            .active(|s| s.bg(primary_hover)),
        ButtonVariant::Default => b
            .bg(secondary)
            .text_color(secondary_fg)
            .border_color(border)
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(secondary_hover))
            .active(|s| s.bg(secondary_hover)),
        ButtonVariant::Outline => b
            .bg(AdaptiveColor::TRANSPARENT)
            .text_color(fg)
            .border_color(border)
            .hover(|s| s.bg(ghost_hover))
            .active(|s| s.bg(ghost_hover)),
        ButtonVariant::Ghost => b
            .bg(AdaptiveColor::TRANSPARENT)
            .text_color(fg)
            .hover(|s| s.bg(ghost_hover))
            .active(|s| s.bg(ghost_hover)),
        ButtonVariant::Soft => b
            .bg(move || custom("selector"))
            .text_color(fg)
            .hover(|s| s.bg(ghost_hover))
            .active(|s| s.bg(ghost_active)),
        ButtonVariant::Danger => b
            .bg(destructive)
            .text_color(destructive_fg)
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(destructive_hover))
            .active(|s| s.bg(destructive_hover)),
        ButtonVariant::DangerOutline => b
            .bg(AdaptiveColor::TRANSPARENT)
            .text_color(destructive)
            .border_color(destructive)
            .hover(|s| s.bg(danger_hover))
            .active(|s| s.bg(danger_hover))
            .focus_visible(|s| {
                s.outline(px(2.0))
                    .outline_color(destructive)
                    .outline_offset(px(0.0))
            }),
        ButtonVariant::Floating => b
            .bg(button_floating)
            .text_color(fg)
            .border_color(border)
            .shadow(soft_shadows())
            .hover(|s| s.bg(button_floating_hover))
            .active(|s| s.bg(button_floating_hover)),
    }
}

#[derive(Clone, PartialEq, Props)]
pub struct IconBtnProps {
    pub icon: Prop<IconName>,
    pub label: Prop<SharedString>,
    #[prop(default = ButtonVariant::Ghost)]
    pub variant: Prop<ButtonVariant>,
    #[prop(default = ButtonSize::Md)]
    pub size: Prop<ButtonSize>,
    #[prop(default)]
    pub tooltip_placement: Prop<Placement>,
    #[prop(default)]
    pub disabled: Prop<bool>,
    #[prop(default = true)]
    pub tooltip: Prop<bool>,
    #[prop(default)]
    pub tooltip_label: Prop<Option<SharedString>>,
    #[prop(default = 16.0)]
    pub icon_size: Prop<f32>,
    #[prop(default)]
    pub rotation: Prop<f32>,
    #[prop(default)]
    pub tone: Prop<IconTone>,
}

#[derive(Event)]
pub enum IconBtnEvent {
    Press,
}

#[component]
pub fn IconBtn(props: IconBtnProps, cx: Scope<IconBtnEvent>) -> impl IntoElement {
    let variant = props.variant.get_untracked();
    let size = props.size.get_untracked();
    let icon_name = props.icon.get_untracked();
    let icon_size = props.icon_size.get_untracked();
    let tone = props.tone.get_untracked();
    let rotation = props.rotation;
    let mut root = base_button(variant, size, true).on_press(move || cx.emit(IconBtnEvent::Press));
    if matches!(variant, ButtonVariant::Ghost) {
        root = root
            .text_color(move || match tone {
                IconTone::Primary => fg(),
                IconTone::Tertiary => tertiary(),
            })
            .hover(move |s| {
                s.bg(ghost_hover).text_color(move || match tone {
                    IconTone::Primary => fg(),
                    IconTone::Tertiary => tertiary(),
                })
            });
    }
    let mut glyph = icon(icon_name).size(px(icon_size));
    if icon_name == IconName::LoadingOutline16 {
        glyph = spin(glyph);
    }
    root = root.child(glyph.rotate(move || deg(rotation.get())));
    if props.tooltip.get_untracked() && !crate::app::layout::is_mobile() {
        let label = props.label;
        let tooltip_label = props.tooltip_label;
        let placement = props.tooltip_placement.get_untracked();
        root = root.tooltip(tooltip_bubble(
            move || tooltip_label.get().unwrap_or_else(|| label.get()),
            placement,
        ));
    }
    root.accessibility_label(move || props.label.get())
        .cursor(move || {
            if props.disabled.get() {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            }
        })
        .disabled(move || props.disabled.get())
}

pub fn choice_label(label: SharedString, selected: impl Fn() -> bool) -> impl Fn() -> SharedString {
    move || {
        if is_terminal() {
            format!("[{}] {label}", if selected() { 'x' } else { ' ' }).into()
        } else {
            label.clone()
        }
    }
}

/// A toggle chip built on the base `Toggle`.
pub fn toggle_chip(
    icon_name: IconName,
    label: impl Into<SharedString>,
    tooltip_label: impl Into<SharedString>,
    pressed: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let tooltip_label: SharedString = tooltip_label.into();
    let label_for_text = label.clone();
    let tooltip_for_chip = tooltip_label.clone();
    nsh_base::toggle()
        .pressed(pressed)
        .on_change(move |&next: &bool| on_change(next))
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(34.0))
        .px(px(if is_terminal() { 0.0 } else { 12.0 }))
        .rounded(px(18.0))
        .border_1()
        .border_color(move || {
            if pressed() {
                ghost_active_border()
            } else {
                border()
            }
        })
        .bg(move || {
            if pressed() && !is_terminal() {
                ghost_active_fill()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .text_color(move || if pressed() { link() } else { fg() })
        .hover(|s| {
            s.bg(move || {
                if pressed() {
                    ghost_active_hover()
                } else {
                    ghost_hover()
                }
            })
        })
        .focus_visible(focus_ring)
        .cursor(Cursor::Pointer)
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .accessibility_label(label.clone())
        .tooltip(tooltip_bubble(tooltip_for_chip, Placement::Top))
        .child(icon(icon_name).size(px(14.0)))
        .child(
            text(choice_label(label_for_text, pressed))
                .text_size(px(13.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::MEDIUM),
        )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThinkingEffortOption {
    pub value: SharedString,
    pub label: SharedString,
    pub description: SharedString,
}

const THINK_CHIP_SPRING_RESPONSE_MS: f32 = 200.0;

pub struct ThinkingChipConfig {
    pub icon_name: IconName,
    pub label: SharedString,
    pub tooltip_label: SharedString,
    pub menu_title: SharedString,
    pub efforts: Vec<ThinkingEffortOption>,
}

/// The Think toggle with an attached effort picker; the picker only shows while thinking is on.
pub fn thinking_chip(
    config: ThinkingChipConfig,
    pressed: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
    effort_label: impl Fn() -> SharedString + Copy + 'static,
    effort_accessibility_label: impl Fn() -> SharedString + 'static,
    selected: impl Fn() -> SharedString + 'static,
    on_effort_change: impl Fn(SharedString) + 'static,
) -> impl IntoElement {
    let ThinkingChipConfig {
        icon_name,
        label,
        tooltip_label,
        menu_title,
        efforts,
    } = config;
    let label_for_text = label.clone();
    let tooltip_for_chip = tooltip_label.clone();
    let menu_open = signal(false);
    let initial_open = untracked(pressed);
    let effort_mounted = signal(initial_open);
    let shown = stored(initial_open);
    let close_generation = stored(0u64);
    let capsule_ref = nsh_core::element::element_ref();
    let spring = Spring::new(THINK_CHIP_SPRING_RESPONSE_MS);
    effect(move || {
        let open = pressed();
        untracked(|| {
            if shown.replace(open) == open {
                return;
            }
            let generation = close_generation.get().wrapping_add(1);
            close_generation.replace(generation);
            if !open {
                menu_open.set(false);
            }
            let animated = motion_allowed() && !is_terminal();
            let motion = LayoutTransition::spring(spring);
            if animated {
                capsule_ref.animate_layout(motion);
            }
            if open || !animated {
                effort_mounted.set(open);
                return;
            }
            set_timeout(Duration::from_millis(motion.run_ms() as u64), move || {
                if close_generation.get() == generation {
                    effort_mounted.set(false);
                }
            });
        });
    });
    let selected: Rc<dyn Fn() -> SharedString> = Rc::new(selected);
    let on_effort_change: Rc<dyn Fn(SharedString)> = Rc::new(on_effort_change);
    let effort_accessibility_label: Rc<dyn Fn() -> SharedString> =
        Rc::new(effort_accessibility_label);

    let toggle = nsh_base::toggle()
        .pressed(pressed)
        .on_change(move |&next: &bool| on_change(next))
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap_1()
        .h(px(34.0))
        .pl(px(if is_terminal() { 0.0 } else { 12.0 }))
        .pr(move || {
            if is_terminal() {
                px(0.0)
            } else if pressed() {
                px(4.0)
            } else {
                px(12.0)
            }
        })
        .rounded_tl(px(18.0))
        .rounded_bl(px(18.0))
        .rounded_tr(move || {
            if pressed() && !is_terminal() {
                px(0.0)
            } else {
                px(18.0)
            }
        })
        .rounded_br(move || {
            if pressed() && !is_terminal() {
                px(0.0)
            } else {
                px(18.0)
            }
        })
        .bg(AdaptiveColor::TRANSPARENT)
        .text_color(move || if pressed() { link() } else { fg() })
        .hover(|s| s.bg(move || if pressed() { ghost_active_hover() } else { ghost_hover() }))
        .active(|s| s.bg(move || if pressed() { ghost_active_hover() } else { ghost_active() }))
        .focus_visible(focus_ring_inset)
        .cursor(Cursor::Pointer)
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .accessibility_label(label.clone())
        .tooltip(tooltip_bubble(tooltip_for_chip, Placement::Top))
        .child(icon(icon_name).size(px(14.0)))
        .child(
            text(choice_label(label_for_text, pressed))
                .text_size(px(13.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::MEDIUM),
        );

    let effort_region = view()
        .flex_row()
        .items_center()
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .style_with(move |s| {
            if pressed() {
                s
            } else {
                s.w(px(0.0)).pointer_events(PointerEvents::None)
            }
        })
        .child(when(move || effort_mounted.get() && !is_terminal(), || {
            view()
                .w(px(1.0))
                .h(px(16.0))
                .flex_shrink_0()
                .bg(ghost_active_border)
        }))
        .child(when(move || effort_mounted.get(), move || {
            thinking_effort_picker(
                menu_open,
                effort_label,
                effort_accessibility_label.clone(),
                menu_title.clone(),
                efforts.clone(),
                selected.clone(),
                on_effort_change.clone(),
            )
        }));

    view()
        .element_ref(&capsule_ref)
        .flex_row()
        .items_center()
        .h(px(34.0))
        .overflow_hidden()
        .cursor(Cursor::Pointer)
        .rounded(px(18.0))
        .border_1()
        .border_color(move || {
            if pressed() {
                ghost_active_border()
            } else {
                border()
            }
        })
        .bg(move || {
            if pressed() && !is_terminal() {
                ghost_active_fill()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .child(toggle)
        .child(effort_region)
}

fn thinking_effort_picker(
    menu_open: Signal<bool>,
    effort_label: impl Fn() -> SharedString + Copy + 'static,
    effort_accessibility_label: Rc<dyn Fn() -> SharedString>,
    menu_title: SharedString,
    efforts: Vec<ThinkingEffortOption>,
    selected: Rc<dyn Fn() -> SharedString>,
    on_effort_change: Rc<dyn Fn(SharedString)>,
) -> impl IntoElement {
    let label_for_trigger = effort_accessibility_label.clone();
    let label_for_tooltip = effort_accessibility_label;
    let picker = menu()
        .open(move || Some(menu_open.get()))
        .on_open_change(move |event: &MenuEvent| {
            if let MenuEvent::OpenChange(next, _) = event {
                menu_open.set(*next);
            }
        })
        .placement(Placement::Top)
        .align(Align::Start)
        .offset(px(4.0))
        .popup_style(|s| {
            s.min_w(px(236.0))
                .max_w(px(268.0))
                .p(px(4.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(border_inverted)
                .bg(menu_bg)
                .shadow(modal_shadows())
                .transition_all()
                .duration(MOTION_FAST_MS)
                .ease_bezier(0.22, 1.0, 0.36, 1.0)
        })
        .popup_starting_style(|s| s.opacity(0.0).translate_y(px(4.0)).scale(0.98))
        .popup_ending_style(|s| s.opacity(0.0))
        .trigger(
            button()
                .accessibility_label(move || label_for_trigger())
                .tooltip(tooltip_bubble(move || label_for_tooltip(), Placement::Top))
                .test_id("thinking-effort-trigger")
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(px(2.0))
                .h(px(34.0))
                .pl(px(if is_terminal() { 0.0 } else { 4.0 }))
                .pr(px(if is_terminal() { 0.0 } else { 10.0 }))
                .rounded_tr(px(18.0))
                .rounded_br(px(18.0))
                .bg(move || {
                    if !is_terminal() && menu_open.get() {
                        ghost_active_hover()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .text_color(link)
                .hover(|s| s.bg(ghost_active_hover))
                .active(|s| s.bg(ghost_active_hover))
                .focus_visible(focus_ring_inset)
                .cursor(Cursor::Pointer)
                .transition_colors()
                .duration(MOTION_INSTANT_MS)
                .ease_bezier(0.4, 0.0, 0.2, 1.0)
                .child(
                    text(effort_label)
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    icon(IconName::ChevronDownOutline14)
                        .size(px(14.0))
                        .rotate(move || deg(if menu_open.get() { 180.0 } else { 0.0 }))
                        .transition_transform()
                        .duration(MOTION_FAST_MS)
                        .ease_bezier(0.22, 1.0, 0.36, 1.0),
                ),
        )
        .child(
            view()
                .px(px(10.0))
                .pt(px(4.0))
                .pb(px(4.0))
                .child(
                    text(menu_title)
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tertiary),
                ),
        );

    efforts.into_iter().fold(picker, |picker, option| {
        let value_for_checked = option.value.clone();
        let value_for_select = option.value.clone();
        let selected = selected.clone();
        let on_effort_change = on_effort_change.clone();
        picker.child(
            menu_item()
                .role(AccessibilityRole::MenuItemRadio)
                .checked(move || Some(selected().as_str() == value_for_checked.as_str()))
                .on_select(move || on_effort_change(value_for_select.clone()))
                .flex_row()
                .items_center()
                .gap_2()
                .min_h(px(48.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .cursor(Cursor::Pointer)
                .hover(|s| s.bg(ghost_hover))
                .focus(|s| s.bg(ghost_hover))
                .indicator_style(|s| {
                    s.w(px(16.0))
                        .items_center()
                        .justify_center()
                        .opacity(0.0)
                        .checked(|s| s.opacity(1.0))
                })
                .indicator(
                    icon(IconName::CheckOutline16)
                        .size(px(16.0))
                        .text_color(link),
                )
                .child(
                    view()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            text(option.label)
                                .text_size(px(14.0))
                                .line_height(px(22.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg),
                        )
                        .child(
                            text(option.description)
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .text_color(tertiary),
                        ),
                ),
        )
    })
}

/// The app's single-line select field.
#[derive(Clone, PartialEq, Props)]
pub struct SelectFieldProps {
    pub value: Prop<Option<SharedString>>,
    pub items: Prop<Vec<SelectItem>>,
    pub placeholder: Prop<SharedString>,
    pub accessibility_label: Prop<SharedString>,
    #[prop(default)]
    pub disabled: Prop<bool>,
}

#[derive(Event)]
pub enum SelectFieldEvent {
    Change(Option<SharedString>),
}

#[component]
pub fn SelectField(props: SelectFieldProps, cx: Scope<SelectFieldEvent>) -> impl IntoElement {
    let value = props.value;
    let items = props.items;
    let placeholder = props.placeholder;
    let selected = computed(move || match value.get() {
        Some(current) => SelectValue::Controlled(Some(current)),
        None => SelectValue::Controlled(None),
    });
    let popup_width = computed(move || {
        let widest = items.with(|items| {
            items
                .iter()
                .map(|item| measure_text("14px system-ui", &item.title).0 + 32.0)
                .fold(0.0_f32, f32::max)
        });
        px(widest.min(280.0))
    });
    select()
        .items(props.items)
        .value(selected)
        .on_change(move |next: &Option<SharedString>| {
            cx.emit(SelectFieldEvent::Change(next.clone()))
        })
        .disabled(props.disabled)
        .accessibility_label(move || Some(props.accessibility_label.get()))
        .offset(px(4.0))
        .popup_style(move |s| {
            s.min_w(move || popup_width.get())
                .max_w(px(280.0))
                .p(px(4.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(border_inverted)
                .bg(menu_bg)
                .shadow(modal_shadows())
        })
        .item_style(|s| {
            s.min_h(px(40.0))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(10.0))
                .text_size(px(14.0))
                .line_height(px(22.0))
        })
        .item_class("flex items-center justify-between gap-2 hover:bg-accent")
        .trigger(
            view()
                .relative()
                .flex_row()
                .items_center()
                .min_w(px(90.0))
                .h(px(36.0))
                .pl(px(14.0))
                .pr(px(42.0))
                .rounded(px(18.0))
                .bg(move || control_fill(custom("selector")))
                .hover(|s| s.bg(hover_accent))
                .focus_visible(focus_ring_inset)
                .transition_colors()
                .duration(MOTION_INSTANT_MS)
                .ease_bezier(0.4, 0.0, 0.2, 1.0)
                .child(
                    text(move || {
                        let current = value.get();
                        let chosen = current.and_then(|current| {
                            items.with(|items| {
                                items
                                    .iter()
                                    .find(|item| item.value == current)
                                    .map(|item| item.title.clone())
                            })
                        });
                        chosen.unwrap_or_else(|| placeholder.get())
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .text_color(move || {
                        if props.disabled.get() {
                            caption()
                        } else if value.get().is_some() {
                            fg()
                        } else {
                            tertiary()
                        }
                    })
                    .number_of_lines(1),
                )
                .child(
                    view()
                        .absolute()
                        .right(px(14.0))
                        .items_center()
                        .justify_center()
                        .child(
                            icon(IconName::ChevronDownOutline14)
                                .size(px(14.0))
                                .text_color(muted_fg),
                        ),
                ),
        )
}

#[derive(Clone, PartialEq, Props)]
pub struct SwitchFieldProps {
    pub checked: Prop<bool>,
    pub label: Prop<SharedString>,
    #[prop(default)]
    pub accessibility_label: Prop<Option<SharedString>>,
    #[prop(default)]
    pub disabled: Prop<bool>,
}

#[derive(Event)]
pub enum SwitchFieldEvent {
    Change(bool),
}

#[component]
pub fn SwitchField(props: SwitchFieldProps, cx: Scope<SwitchFieldEvent>) -> impl IntoElement {
    let checked = props.checked;
    let label = props.label;
    let field = switch()
        .checked(checked)
        .disabled(props.disabled)
        .accessibility_label(props.accessibility_label)
        .on_change(move |&next: &bool| cx.emit(SwitchFieldEvent::Change(next)))
        .flex_row()
        .items_center()
        .gap_2()
        .focus_visible(focus_ring)
        .track_style(move |s| {
            s.w(px(36.0))
                .h(px(20.0))
                .p(px(2.0))
                .rounded_full()
                .bg(move || muted().opacity(0.9))
                .border_1()
                .border_color(border)
                .transition_colors()
                .duration(MOTION_INSTANT_MS)
                .checked(move |s| {
                    s.bg(primary)
                        .border_color(primary)
                })
        })
        .thumb_style(|s| {
            s.size(px(14.0))
                .rounded_full()
                .bg(bg)
                .shadow_sm()
                .transition_transform()
                .duration(MOTION_FAST_MS)
                .checked(|s| s.translate_x(px(16.0)))
        });
    if label.get_untracked().is_empty() {
        field
    } else {
        field.child(
            text(move || label.get())
                .text_sm()
                .text_color(fg),
        )
    }
}

pub fn popup_style(s: StyleRefinement) -> StyleRefinement {
    s.min_w(px(124.0))
        .max_w(px(280.0))
        .max_h(px(320.0))
        .p(px(4.0))
        .rounded(px(12.0))
        .bg(menu_bg)
        .shadow(modal_shadows())
}

pub fn menu_action(
    icon_name: IconName,
    label: impl Into<SharedString>,
    is_destructive: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    menu_action_dynamic(
        move || icon_name,
        {
            let label: SharedString = label.into();
            move || label.clone()
        },
        is_destructive,
        on_select,
    )
}

pub fn menu_action_dynamic(
    icon_name: impl Fn() -> IconName + 'static,
    label: impl Fn() -> SharedString + 'static,
    is_destructive: bool,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    let mut item = nsh_base::menu_item()
        .on_select(on_select)
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(40.0))
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .text_size(px(14.0))
        .line_height(px(24.0))
        .hover(|s| {
            s.bg(move || {
                if is_destructive {
                    danger_hover()
                } else {
                    ghost_hover()
                }
            })
        })
        .child(dynamic(move || {
            icon(icon_name()).size(px(16.0)).into_element()
        }))
        .child(text(label).text_size(px(14.0)).line_height(px(24.0)));
    if is_destructive {
        item = item.text_color(destructive);
    } else {
        item = item.text_color(fg);
    }
    item
}

pub fn citation_chip(
    index: usize,
    label: impl Into<SharedString>,
    on_press: impl Fn() + 'static,
    font_family: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    button()
        .on_press(on_press)
        .role(AccessibilityRole::Link)
        .accessibility_label(label)
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(14.0))
        .min_w(px(14.0))
        .mx(px(3.0))
        .px(px(4.0))
        .rounded_tl(px(6.0))
        .rounded_tr(px(6.0))
        .rounded_br(px(6.0))
        .rounded_bl(px(0.0))
        .inset_ring(px(0.5))
        .inset_ring_color(border_subtle)
        .bg(markdown_placeholder)
        .hover(|s| s.bg(markdown_citation))
        .text_color(tertiary)
        .font_family(font_family)
        .text_size(px(9.0))
        .line_height(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .tabular_nums()
        .whitespace_nowrap()
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .focus_visible(focus_ring)
        .child(text(format!("{index}")))
}

pub fn spin<E: Styled>(el: E) -> E {
    if motion_allowed() {
        el.animation(
            KeyframeAnimation::new(Keyframes::Spin)
                .duration(SPIN_MS)
                .easing([0.0, 0.0, 1.0, 1.0]),
        )
    } else {
        el
    }
}

pub fn tooltip_bubble(
    label: impl IntoReactive<SharedString>,
    placement: Placement,
) -> nsh_base::TooltipElement {
    let tip = tooltip()
        .placement(placement)
        .offset(px(4.0))
        .delay(100.0)
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(10.0))
        .bg(tooltip_bg);
    let tip = if is_terminal() {
        tip
    } else {
        tip.max_w(px(320.0))
    };
    let label = text(label)
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(tooltip_fg);
    tip.child(if is_terminal() {
        label.whitespace_nowrap()
    } else {
        label
    })
}

pub fn spinner_small() -> impl IntoElement {
    spin(
        icon(IconName::LoadingOutline16)
            .size(px(14.0))
            .text_color(muted_fg),
    )
}

/// Width a list gives up for its scrollbar, shown or hidden, so its
/// rows never resize: the bar itself is 8px with a few points of air
/// on either side.
pub const SCROLLBAR_GUTTER: f32 = 16.0;
pub const SCROLLBAR_TRACK: f32 = 8.0;
pub const SCROLLBAR_MIN_THUMB: f32 = 24.0;

/// The app's scrollbar thumb: 8px across, the app's color, widening to
/// 10px and darkening on hover or press.
const SCROLLBAR_THUMB_HOVER: &str =
    "hover:w-2.5 active:w-2.5 hover:bg-scrollbar-hover active:bg-scrollbar-hover";

fn scrollbar_thumb_style(s: StyleRefinement) -> StyleRefinement {
    s.w(px(SCROLLBAR_TRACK))
        .rounded_full()
        .ml(auto())
        .bg(scrollbar_bg)
        .transition_all()
        .duration(100.0)
}

/// The app's scrollbars, for every scroll view and list that shows one: the
/// lists' thumb, in a 10px track, fading over 100ms a second after the last
/// scroll.
pub fn app_scrollbar_theme() -> nsh_base::ScrollbarTheme {
    let mut theme = nsh_base::ScrollbarTheme::default();
    theme.mode = nsh_base::ScrollbarMode::Scrolling;
    theme.motion = {
        let mut motion = nsh_base::ScrollbarMotion::default();
        motion.idle = 1000.0;
        motion.enter = 100.0;
        motion.exit = 100.0;
        motion
    };
    theme.min_thumb_length = px(SCROLLBAR_MIN_THUMB);
    theme.vertical = {
        let mut look = nsh_base::ScrollbarLook::default();
        let style = StyleRefinement::default()
            .w(px(SCROLLBAR_TRACK + 2.0))
            .h_full()
            .pt(px(3.0))
            .pb(px(3.0))
            .ml(auto());
        look.style = style.into();
        look.thumb_class = Some(SCROLLBAR_THUMB_HOVER.into());
        look.thumb_style = scrollbar_thumb_style(StyleRefinement::default()).into();
        Some(look)
    };
    theme.horizontal = {
        let mut look = nsh_base::ScrollbarLook::default();
        let style = StyleRefinement::default()
            .w_full()
            .h(px(SCROLLBAR_TRACK + 2.0))
            .pl(px(3.0))
            .pr(px(3.0))
            .mt(auto());
        look.style = style.into();
        look.thumb_class = Some(
            "hover:h-2.5 active:h-2.5 hover:bg-scrollbar-hover active:bg-scrollbar-hover".into(),
        );
        let thumb = StyleRefinement::default()
            .h(px(SCROLLBAR_TRACK))
            .rounded_full()
            .mt(auto())
            .bg(scrollbar_bg)
            .transition_all()
            .duration(100.0);
        look.thumb_style = thumb.into();
        Some(look)
    };
    theme
}
