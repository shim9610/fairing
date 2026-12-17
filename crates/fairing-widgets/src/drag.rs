//! **Whose drag it is** — [`claim`], [`claim_if_held`] and [`claimed`] for a control; [`keep`] and
//! [`kept`] for a region.
//!
//! A control that follows the finger — a slider, a switch, a wheel, a text field selecting its
//! text — renews a claim while the finger is down. A gesture the shell reads straight off
//! the pointer, which takes part in no hit test, asks first and leaves such a drag alone: the
//! rail's fold on a swipe across the page (`fairing::layout::Rail`). Anything else
//! under a finger — a button, a tile, a page scrolling under it — has no meaning of its own for
//! a sideways swipe to take, and the gesture goes ahead.
//!
//! Controls explicitly claim active drags rather than classifying them from
//! widget geometry. A shell gesture checks that claim before taking the drag.
//!
//! The claim is a pass number in egui's temporary data. It counts for this pass and the next:
//! a gesture read before the page draws sees the page's claim a frame late, and a claim older
//! than that belongs to a finger that has lifted. Whoever reads it keeps its own memory of the
//! drag from there to the release, because a claim is never made on the release frame.
//!
//! A thing that reads the pointer itself and has no response to hand over — a canvas, a chart
//! being scrubbed, a pad an integrator drew on their own screen — keeps every drag that begins in
//! its rect with [`keep`], said every frame it is drawn; [`kept`] answers for a press point the
//! way [`claimed`] answers for a control. These helpers record markers; they do not
//! consume egui input events. Cooperating shell gestures consult the markers.
//!
//! And [`press_point`] says where a press went down, for anything that reads the press itself: a
//! fast finger is already somewhere else by the frame that sees it.

/// Where the claim is kept.
const KEY: &str = "fairing.drag.claim";

/// **This drag is mine** — said every frame the finger is down on a control that follows it.
pub fn claim(ctx: &egui::Context, security: crate::kernel::SecurityContext<'_>) {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(KEY), pass));
    })
    .unwrap_or_default();
}

/// [`claim`], where `response` has the finger on it: pressed on it and still down, or dragging
/// from it. The usual call — one line, once the response is known.
pub fn claim_if_held(response: &egui::Response, security: crate::kernel::SecurityContext<'_>) {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        if response.is_pointer_button_down_on() || response.dragged() {
            claim(&response.ctx, security);
        }
    })
    .unwrap_or_default();
}

/// Whether a control claimed the drag this pass or the last.
#[must_use]
pub fn claimed(ctx: &egui::Context, security: crate::kernel::SecurityContext<'_>) -> bool {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        let pass = ctx.cumulative_pass_nr();
        let fresh_press = ctx.input(|input| input.pointer.primary_pressed());
        ctx.data(|d| d.get_temp::<u64>(egui::Id::unique(KEY)))
            .is_some_and(|at| crate::interaction::rules::live(at, pass, true, fresh_press))
    })
    .unwrap_or(false)
}

/// Where the kept regions are: the pass each was said in, and its rect.
const KEPT: &str = "fairing.drag.kept";

/// Record `rect` as a kept region for this pass. Call while the region is drawn;
/// cooperating gestures use [`kept`] to leave drags originating there to the region.
/// The helper records geometry and does not consume input events.
pub fn keep(ctx: &egui::Context, rect: egui::Rect, security: crate::kernel::SecurityContext<'_>) {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            let kept: &mut Vec<(u64, egui::Rect)> =
                d.get_temp_mut_or_default(egui::Id::unique(KEPT));
            kept.retain(|(at, _)| crate::interaction::rules::live(*at, pass, false, false));
            kept.push((pass, rect));
        });
    })
    .unwrap_or_default();
}

/// Whether a press at `origin` began in a region kept this pass or the last.
#[must_use]
pub fn kept(
    ctx: &egui::Context,
    origin: egui::Pos2,
    security: crate::kernel::SecurityContext<'_>,
) -> bool {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        let pass = ctx.cumulative_pass_nr();
        ctx.data(|d| d.get_temp::<Vec<(u64, egui::Rect)>>(egui::Id::unique(KEPT)))
            .is_some_and(|kept| {
                kept.iter().any(|(at, rect)| {
                    crate::interaction::rules::live(*at, pass, false, false)
                        && rect.contains(origin)
                })
            })
    })
    .unwrap_or(false)
}

/// Return the last primary press position in this pass, or egui's held press origin.
/// A pass may contain a press and subsequent moves, so its last interaction
/// position can differ from the press position. Events are checked first because
/// a same-pass release can clear egui's held press origin.
#[must_use]
pub fn press_point(
    input: &egui::InputState,
    security: crate::kernel::SecurityContext<'_>,
) -> Option<egui::Pos2> {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        input
            .events
            .iter()
            .rev()
            .find_map(|e| match e {
                egui::Event::PointerButton {
                    pos, pressed: true, ..
                } => Some(*pos),
                _ => None,
            })
            .or(input.pointer.press_origin())
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::{claim, claimed, keep, kept, press_point};

    /// A kept region answers for the press points inside it, for this pass and the next.
    #[test]
    fn a_kept_region_holds_its_press_points_this_pass_and_the_next() {
        let ctx = egui::Context::default();
        let input = egui::RawInput::default();
        let pass = |check: &dyn Fn(&egui::Context)| {
            let mut out = ctx.run_ui(input.clone(), |ui| check(ui.ctx()));
            out.textures_delta.clear();
        };
        let region = egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(50.0, 50.0));
        let inside = egui::pos2(20.0, 20.0);
        let outside = egui::pos2(80.0, 80.0);
        pass(&|ctx| {
            keep(ctx, region, crate::kernel::SecurityContext::public());
            assert!(
                kept(ctx, inside, crate::kernel::SecurityContext::public()),
                "a press in the region is kept in the pass it is said"
            );
            assert!(
                !kept(ctx, outside, crate::kernel::SecurityContext::public()),
                "and one outside it is not"
            );
        });
        pass(&|ctx| {
            assert!(
                kept(ctx, inside, crate::kernel::SecurityContext::public()),
                "and in the pass after"
            );
        });
        pass(&|ctx| {
            assert!(
                !kept(ctx, inside, crate::kernel::SecurityContext::public()),
                "but not the one after that"
            );
        });
    }

    /// A claim holds for the pass it was made in and the one after, and no longer.
    #[test]
    fn a_claim_lasts_this_pass_and_the_next() {
        let ctx = egui::Context::default();
        let input = egui::RawInput::default();
        // One pass, with the font texture it would hand a backend dropped on purpose.
        let pass = |check: &dyn Fn(&egui::Context)| {
            let mut out = ctx.run_ui(input.clone(), |ui| check(ui.ctx()));
            out.textures_delta.clear();
        };
        assert!(
            !claimed(&ctx, crate::kernel::SecurityContext::public()),
            "nothing has been claimed yet"
        );
        pass(&|ctx| {
            claim(ctx, crate::kernel::SecurityContext::public());
            assert!(
                claimed(ctx, crate::kernel::SecurityContext::public()),
                "a claim counts in the pass it is made"
            );
        });
        pass(&|ctx| {
            assert!(
                claimed(ctx, crate::kernel::SecurityContext::public()),
                "and in the pass after it"
            );
        });
        pass(&|ctx| {
            assert!(
                !claimed(ctx, crate::kernel::SecurityContext::public()),
                "but not the one after that"
            );
        });
    }

    /// The press point is where the finger came down — in the pass that carried it on as well,
    /// where egui's own `interact_pos` is already the moved point; while it is held after; and in
    /// a pass that pressed and released, where `press_origin` is already gone.
    #[test]
    fn the_press_point_is_where_the_finger_came_down() {
        let ctx = egui::Context::default();
        let (down, moved) = (egui::pos2(10.0, 4.0), egui::pos2(10.0, 60.0));
        let button = |pressed| egui::Event::PointerButton {
            pos: down,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let pass = |events: Vec<egui::Event>, check: &dyn Fn(&egui::InputState)| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| ui.input(|i| check(i)));
            out.textures_delta.clear();
        };
        pass(
            vec![
                egui::Event::PointerMoved(down),
                button(true),
                egui::Event::PointerMoved(moved),
            ],
            &|i| {
                assert_eq!(
                    i.pointer.interact_pos(),
                    Some(moved),
                    "egui's is where it got to"
                );
                assert_eq!(
                    press_point(i, crate::kernel::SecurityContext::public()),
                    Some(down),
                    "the press point is where it came down"
                );
            },
        );
        pass(
            vec![egui::Event::PointerMoved(egui::pos2(10.0, 90.0))],
            &|i| {
                assert_eq!(
                    press_point(i, crate::kernel::SecurityContext::public()),
                    Some(down),
                    "held, it is where the press began"
                );
            },
        );
        pass(
            vec![
                egui::Event::PointerButton {
                    pos: egui::pos2(10.0, 90.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                },
                egui::Event::PointerGone,
            ],
            &|i| {
                assert_eq!(
                    press_point(i, crate::kernel::SecurityContext::public()),
                    None,
                    "let go, there is no press"
                );
            },
        );
        pass(vec![button(true), button(false)], &|i| {
            assert_eq!(
                i.pointer.press_origin(),
                None,
                "pressed and released in one pass"
            );
            assert_eq!(
                press_point(i, crate::kernel::SecurityContext::public()),
                Some(down),
                "the press event still says where"
            );
        });
    }
}
