//! The OSK owns primary button edges from a press on the last painted topmost
//! panel through release. Keep hover, touch metadata and all other buttons in
//! `RawInput`. An ordinary drag crossing into the panel is never captured.
use super::inject::InjectPlugin;
use egui::{Context, Event, LayerId, PointerButton, Pos2, RawInput, Rect, ViewportId};

#[derive(Debug, Clone, Copy)]
struct Panel {
    viewport: ViewportId,
    screen: Rect,
    layer: LayerId,
    rect: Rect,
}

#[derive(Debug, Default)]
pub(super) struct Route {
    next: Option<Panel>,
    owner: Option<Panel>,
    // Cancellation ends key and gesture recognition, never ownership of the
    // button edges. Otherwise egui treats the tap as a click outside the edit.
    cancelled: bool,
    pub(super) events: Vec<Event>,
    pub(super) down: Option<Pos2>,
}

impl Route {
    pub(super) fn filter(&mut self, ctx: &Context, input: &mut RawInput) {
        let Some(panel) = self.owner.or(self.next) else {
            return;
        };
        if panel.viewport != input.viewport_id {
            return;
        }
        // A panel must renew its registration on every visible pass.
        let next = self.next.take();
        self.events.clear();
        self.owner = self.owner.filter(|_| self.down.is_some());
        let valid = next.is_some_and(|p| {
            input.focused
                && input.screen_rect.is_none_or(|r| r == p.screen)
                && !input
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
        });
        self.cancelled |= !valid
            || self
                .owner
                .zip(next)
                .is_some_and(|(old, new)| old.layer != new.layer);
        let viewport = input.viewport_id;
        input.events.retain(|event| match *event {
            Event::PointerButton {
                button: PointerButton::Primary,
                pressed: true,
                pos,
                ..
            } => {
                let hit =
                    next.filter(|p| p.rect.contains(pos) && ctx.layer_id_at(pos) == Some(p.layer));
                self.down = hit.map(|_| pos);
                self.owner = hit;
                if self.cancelled {
                    self.events.clear();
                }
                self.cancelled = !valid;
                if hit.is_some() {
                    // A key interrupts a click sequence. Otherwise tapping a field,
                    // typing and returning to the same caret selects the whole word.
                    // egui 0.37 has no separate click-history reset. Only expire an
                    // idle pointer with a recent click, never an active drag.
                    let delay = ctx.options(|o| o.input_options.max_double_click_delay);
                    ctx.input_mut_for(viewport, |i| {
                        if !i.pointer.any_down()
                            && f64::from(i.pointer.time_since_last_click()) < delay
                        {
                            i.pointer = egui::PointerState::default();
                        }
                    });
                    self.events.push(event.clone());
                }
                hit.is_none()
            }
            Event::PointerButton {
                button: PointerButton::Primary,
                pressed: false,
                ..
            } if self.down.take().is_some() => {
                self.events.push(event.clone());
                false
            }
            Event::PointerMoved(pos) if self.down.is_some() => {
                self.down = Some(pos);
                self.events.push(event.clone());
                true
            }
            Event::WindowFocused(false)
            | Event::PointerGone
            | Event::Touch {
                phase: egui::TouchPhase::Cancel,
                ..
            } => {
                if self.down.take().is_some() {
                    self.events.push(Event::PointerGone);
                }
                true
            }
            _ => true,
        });
    }

    pub(super) fn disarm(&mut self, viewport: ViewportId) {
        if self.next.is_some_and(|p| p.viewport == viewport) {
            self.next = None;
        }
    }

    pub(super) fn arm(&mut self, ctx: &Context, layer: LayerId, rect: Rect) {
        self.next = Some(Panel {
            viewport: ctx.viewport_id(),
            // Compare like with like in filter(). Context::viewport_rect rounds
            // for painting, while RawInput::screen_rect retains the host's scale.
            screen: ctx.input(egui::InputState::viewport_rect),
            layer,
            rect,
        });
    }

    pub(super) fn events_for(&self, viewport: ViewportId) -> &[Event] {
        if self.owner.is_some_and(|p| p.viewport == viewport) {
            &self.events
        } else {
            &[]
        }
    }

    pub(super) fn matches(&self, ctx: &Context, layer: LayerId) -> bool {
        !self.cancelled
            && self
                .owner
                .is_some_and(|p| p.viewport == ctx.viewport_id() && p.layer == layer)
    }
}

// Geometry admission and idle tracking observe even a cancelled physical press.
pub(crate) fn owned_events<R>(
    ctx: &Context,
    read: fairing_widgets::kernel::Callback<impl FnOnce(&[Event]) -> R>,
) -> Option<R> {
    let plugin = ctx.plugin_opt::<InjectPlugin>()?;
    let plugin = plugin.lock();
    let route = &plugin.route;
    route.owner.filter(|p| p.viewport == ctx.viewport_id())?;
    fairing_widgets::kernel::scoped(read, route.events.as_slice())
}

pub(crate) fn captured<R>(
    ctx: &Context,
    read: fairing_widgets::kernel::Callback<impl FnOnce((&[Event], Option<Pos2>, Rect)) -> R>,
) -> Option<R> {
    let plugin = ctx.plugin_opt::<InjectPlugin>()?;
    let plugin = plugin.lock();
    let route = &plugin.route;
    if route.cancelled {
        return None;
    }
    let owner = route.owner.filter(|p| p.viewport == ctx.viewport_id())?;
    fairing_widgets::kernel::scoped(read, (route.events.as_slice(), route.down, owner.rect))
}
