use nsh_core::prelude::*;

use crate::app::store::{AppStore, FlightRect};
use crate::ui::theme::*;

const SEND_FLIGHT_START_SCALE: f32 = 0.92;

fn flight_rect(store: AppStore, token: u64) -> Option<FlightRect> {
    store.send_flight_target.with(|target| {
        target
            .filter(|(target_token, _)| *target_token == token)
            .map(|(_, rect)| rect)
    })
}

pub fn send_flight_overlay(store: AppStore) -> impl IntoElement {
    let tx = animated_value(0.0);
    let ty = animated_value(0.0);
    let scale = animated_value(SEND_FLIGHT_START_SCALE);
    let opacity = animated_value(0.0);
    let base_x = animated_value(0.0);
    let base_y = animated_value(0.0);
    let x_node = base_x.node().add(&tx);
    let y_node = base_y.node().add(&ty);
    let visible_token = signal(0u64);
    let size = signal((0.0_f32, 0.0_f32));
    let active_token = stored(0u64);

    effect(move || {
        let flight = store.send_flight.get();
        let Some(flight) = flight else {
            active_token.replace(0);
            if visible_token.with_untracked(|token| *token != 0) {
                visible_token.set(0);
            }
            return;
        };
        let target = store.send_flight_target.get();
        let Some((token, rect)) = target.filter(|(token, _)| *token == flight.token) else {
            return;
        };
        if active_token.with(|current| *current) == token {
            return;
        }
        active_token.replace(token);
        base_x.set(rect.x);
        base_y.set(rect.y);
        tx.set(flight.from.x - rect.x);
        ty.set(flight.from.y - rect.y);
        scale.set(SEND_FLIGHT_START_SCALE);
        opacity.set(0.0);
        if size.with_untracked(|size| *size != (rect.width, rect.height)) {
            size.set((rect.width, rect.height));
        }
        visible_token.set(token);
        let easing = Easing::Bezier(0.22, 1.0, 0.36, 1.0);
        let end_x = tx.timing(0.0, MOTION_SEND_FLIGHT_MS, easing);
        let end_y = ty.timing(0.0, MOTION_SEND_FLIGHT_MS, easing);
        let end_scale = scale.timing(1.0, MOTION_SEND_FLIGHT_MS, easing);
        let end_opacity = opacity.timing(1.0, MOTION_SEND_FLIGHT_FADE_MS, Easing::EaseOut);
        spawn(async move {
            let _ = end_x.await;
            let _ = end_y.await;
            let _ = end_scale.await;
            let _ = end_opacity.await;
            let mut last: Option<FlightRect> = None;
            let mut stable = 0u32;
            for _ in 0..120 {
                if store.send_flight.with_untracked(|current| {
                    current
                        .as_ref()
                        .is_none_or(|current| current.token != token)
                }) {
                    return;
                }
                let current = flight_rect(store, token);
                if let (Some(previous), Some(current)) = (last, current) {
                    let settled = (previous.x - current.x).abs() < 0.5
                        && (previous.y - current.y).abs() < 0.5
                        && (previous.width - current.width).abs() < 0.5
                        && (previous.height - current.height).abs() < 0.5;
                    if settled {
                        stable += 1;
                    } else {
                        stable = 0;
                    }
                    if stable >= 2 {
                        break;
                    }
                }
                last = current;
                next_frame().await;
            }
            if store.send_flight.with_untracked(|current| {
                current
                    .as_ref()
                    .is_some_and(|current| current.token == token)
            }) {
                store.finish_send_flight(token);
            }
        });
    });

    effect(move || {
        let flight = store.send_flight.get();
        let target = store.send_flight_target.get();
        let Some(flight) = flight else {
            return;
        };
        let Some((token, rect)) = target.filter(|(token, _)| *token == flight.token) else {
            return;
        };
        if visible_token.get_untracked() == token {
            base_x.set(rect.x);
            base_y.set(rect.y);
        }
    });

    dynamic(move || {
        let visible = visible_token.get();
        if visible == 0 {
            return view().into_element();
        }
        let Some(flight) = store.send_flight.get() else {
            return view().into_element();
        };
        if flight.token != visible {
            return view().into_element();
        }
        let (width, height) = size.get();
        view()
            .test_id("send-flight-bubble")
            .absolute()
            .left(px(0.0))
            .top(px(0.0))
            .w(px(width))
            .h(px(height))
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(20.0))
            .bg(bubble)
            .origin_top_left()
            .bind_translate_x(&x_node)
            .bind_translate_y(&y_node)
            .bind_scale(&scale)
            .bind_opacity(&opacity)
            .pointer_events(PointerEvents::None)
            .accessibility_elements_hidden(true)
            .z_index(90)
            .child(
                text(move || {
                    store.send_flight.with(|flight| {
                        flight
                            .as_ref()
                            .map(|flight| flight.text.clone())
                            .unwrap_or_default()
                    })
                })
                .text_base()
                .line_height(px(24.0))
                .text_color(fg),
            )
            .into_element()
    })
}
