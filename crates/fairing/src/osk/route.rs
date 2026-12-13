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
        let valid = input.focused && input.screen_rect.is_none_or(|r| r == panel.screen);
        if !valid || next.is_none() {
            self.down = None;
            self.owner = None;
            return;
        }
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

    pub(super) fn press(&self) -> Option<Pos2> {
        self.events.iter().rev().find_map(|event| match event {
            Event::PointerButton {
                pos, pressed: true, ..
            } => Some(*pos),
            _ => None,
        })
    }

    pub(super) fn matches(&self, ctx: &Context, layer: LayerId) -> bool {
        self.owner
            .is_some_and(|p| p.viewport == ctx.viewport_id() && p.layer == layer)
    }
}

pub(crate) fn captured<R>(
    ctx: &Context,
    read: impl FnOnce(&[Event], Option<Pos2>, Rect) -> R,
) -> Option<R> {
    let plugin = ctx.plugin_opt::<InjectPlugin>()?;
    let plugin = plugin.lock();
    let route = &plugin.route;
    let owner = route.owner.filter(|p| p.viewport == ctx.viewport_id())?;
    Some(read(&route.events, route.down, owner.rect))
}
