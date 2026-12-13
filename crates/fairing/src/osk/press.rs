//! Pointer ownership and timed Backspace for the visible keyboard.

use super::{KeyAction, KeyFace, KeyIndex};
use egui::{Context, Event, Id, LayerId, PointerButton, Pos2, Rect};

const REPEAT_DELAY: f64 = 0.4;
const REPEAT_INTERVAL: f64 = 0.08;
// Bound the event queue if the host stalls for a long time while a key is held.
const MAX_REPEATS_PER_PASS: usize = 32;

pub(super) struct KeyPress {
    key: KeyIndex,
    pub(super) layer: LayerId,
    focus: Option<Id>,
    repeat_at: Option<f64>,
}

#[derive(Default)]
pub(super) struct DrawOut {
    pub(super) hit: Option<(KeyIndex, usize)>,
    pub(super) down: Option<KeyIndex>,
    pub(super) restore_focus: bool,
}

pub(super) fn hit_rect(rect: Rect, gap: f32, visible: Rect) -> Rect {
    rect.expand(gap / 2.0).intersect(visible)
}

pub(super) struct KeyPanel<'a> {
    pub(super) rects: &'a [(usize, usize, Rect)],
    pub(super) face: &'a KeyFace,
    pub(super) visible: Rect,
    pub(super) gap: f32,
    pub(super) layer: LayerId,
}

pub(super) fn primary_press(input: &egui::InputState) -> Option<Pos2> {
    input.events.iter().rev().find_map(|event| match event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            ..
        } => Some(*pos),
        _ => None,
    })
}

impl KeyPanel<'_> {
    fn key_at(&self, pos: Pos2) -> Option<KeyIndex> {
        self.rects.iter().find_map(|&(r, k, rect)| {
            hit_rect(rect, self.gap, self.visible)
                .contains(pos)
                .then_some((r, k))
        })
    }

    pub(super) fn read(
        &self,
        ctx: &Context,
        held: &mut Option<KeyPress>,
        last_focus: Option<Id>,
    ) -> DrawOut {
        let focus = ctx.memory(egui::Memory::focused);
        let press = ctx.input(primary_press);
        let press = press
            .filter(|&pos| self.visible.contains(pos) && ctx.layer_id_at(pos) == Some(self.layer));
        let (out, wake) = ctx.input(|input| {
            let mut out = DrawOut::default();
            // A normal egui click outside the edit may surrender its focus on the release pass.
            // The OSK restores that focus. A transfer to any other widget cancels the old press.
            if held.as_ref().is_some_and(|press| {
                press.layer != self.layer
                    || press.focus != focus
                        && !(focus.is_none() && input.pointer.primary_released())
            }) {
                *held = None;
            }
            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } => {
                        *held = None;
                        let Some(key) = press
                            .filter(|&at| at == pos)
                            .and_then(|point| self.key_at(point))
                        else {
                            continue;
                        };
                        let backspace = self
                            .face
                            .rows
                            .get(key.0)
                            .and_then(|row| row.keys.get(key.1))
                            .is_some_and(|def| matches!(def.action, KeyAction::Backspace));
                        let target = focus.or(last_focus);
                        if backspace && target.is_none() {
                            continue;
                        }
                        *held = Some(KeyPress {
                            key,
                            layer: self.layer,
                            focus: target,
                            repeat_at: backspace.then_some(input.time + REPEAT_DELAY),
                        });
                        if backspace {
                            out.hit = Some((key, 1));
                        }
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        if let Some(press) = held
                            .take()
                            .filter(|press| self.key_at(pos) == Some(press.key))
                        {
                            out.restore_focus = true;
                            if press.repeat_at.is_none() {
                                out.hit = Some((press.key, 1));
                            }
                        }
                    }
                    Event::PointerMoved(pos) => {
                        if held.as_ref().is_some_and(|press| {
                            press.repeat_at.is_some() && self.key_at(pos) != Some(press.key)
                        }) {
                            *held = None;
                        }
                    }
                    Event::PointerGone
                    | Event::Touch {
                        phase: egui::TouchPhase::Cancel,
                        ..
                    } => {
                        *held = None;
                    }
                    _ => {}
                }
            }
            let wake = finish_pass(held, &mut out, input, |pos| self.key_at(pos));
            (out, wake)
        });
        if let Some(delay) =
            wake.and_then(|seconds| std::time::Duration::try_from_secs_f64(seconds).ok())
        {
            ctx.request_repaint_after(delay);
        }
        out
    }
}

fn finish_pass(
    held: &mut Option<KeyPress>,
    out: &mut DrawOut,
    input: &egui::InputState,
    key_at: impl Fn(Pos2) -> Option<KeyIndex>,
) -> Option<f64> {
    if !input.pointer.primary_down() {
        *held = None;
    }
    let press = held.as_mut()?;
    let on_key = input.pointer.interact_pos().and_then(key_at) == Some(press.key);
    out.down = on_key.then_some(press.key);
    let next = press.repeat_at.as_mut()?;
    if !on_key {
        *held = None;
        return None;
    }
    let late = input.time - *next;
    if late >= 0.0 {
        let elapsed_ticks = (late / REPEAT_INTERVAL).floor() + 1.0;
        *next += elapsed_ticks * REPEAT_INTERVAL;
        // The batch is nonnegative and bounded after a host stall.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = (elapsed_ticks as usize).min(MAX_REPEATS_PER_PASS);
        out.hit = Some((press.key, count));
    }
    Some((*next - input.time).max(0.0))
}
