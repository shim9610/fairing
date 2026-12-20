//! Queue key taps as egui text/key events and request a repaint.
//!
//! The registered egui plugin appends queued events to the next pass's
//! `RawInput::events` before `begin_pass`. This lets widgets drawn before the OSK
//! receive its input on the next pass. Focus traversal uses Tab or Shift+Tab events.
//! The queue retains capacity; growth and event payload construction can allocate.

use super::layouts::KeyAction;
use egui::{Event, Id, Key, Modifiers, RawInput, Rect};

#[derive(Default)]
struct Edits {
    target: Option<Id>,
    issued: u64,
    events: Vec<Event>,
    delete_panel: Option<Rect>,
}

/// Only the input hook can commit edits to egui. The generation belongs to
/// the context and is advanced before replacing a prompt or session.
#[derive(Default)]
pub(super) struct InjectPlugin {
    pub(super) route: super::route::Route,
    pub(super) generation: u64,
    edits: egui::ViewportIdMap<Edits>,
}

impl std::fmt::Debug for InjectPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InjectPlugin").finish_non_exhaustive()
    }
}

pub(super) fn admits(
    target: Option<Id>,
    focus: Option<Id>,
    issued: u64,
    current: u64,
    active: bool,
    redirect: bool,
) -> bool {
    crate::shell::input_route::admits_edit(
        target.map_or(0, |id| id.value()),
        focus.map_or(0, |id| id.value()),
        issued,
        current,
        active,
        redirect,
    )
}

impl egui::Plugin for InjectPlugin {
    fn debug_name(&self) -> &'static str {
        "fairing.osk.inject"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut RawInput) {
        let viewport = input.viewport_id;
        let focus = ctx.memory(egui::Memory::focused);
        // Only releases reaching egui can surrender focus. Waiting on an OSK
        // release would move an earlier delete behind the next text batch.
        self.route.filter(ctx, input);
        let Some(edits) = self.edits.get_mut(&viewport) else {
            return;
        };
        if edits.events.is_empty() {
            return;
        }
        let redirect = input.events.iter().any(|event| {
            matches!(
                event,
                Event::WindowFocused(false)
                    | Event::PointerButton { .. }
                    | Event::Key {
                        key: Key::Tab,
                        pressed: true,
                        ..
                    }
            )
        }) || edits.delete_panel.is_some_and(|panel| {
            self.route.events_for(viewport).iter().any(|e|
            matches!(e, Event::PointerButton { pressed: true, pos, .. } if !panel.contains(*pos)))
        });
        if admits(
            edits.target,
            focus,
            edits.issued,
            self.generation,
            input.focused,
            redirect,
        ) {
            // The queued edits were tapped in an earlier pass, so they come before this pass's
            // own input: an Enter pressed after them must not overtake them. The one delivery
            // below stays the only `append` into egui's input.
            edits.events.extend(std::mem::take(&mut input.events));
            input.events.append(&mut edits.events);
        } else {
            edits.events.clear();
        }
        edits.delete_panel = None;
    }
}

enum Edit {
    Keys([Option<Event>; 2]),
    Replace {
        erase: usize,
        text: String,
        tail: usize,
    },
}

fn enqueue(ctx: &egui::Context, target: Option<Id>, panel: Option<Rect>, edit: Edit) {
    let viewport = ctx.viewport_id();
    let handle = ctx.plugin_or_default::<InjectPlugin>();
    let mut plugin = handle.lock();
    let generation = plugin.generation;
    let edits = plugin.edits.entry(viewport).or_default();
    if edits.target != target || edits.issued != generation {
        edits.events.clear();
        edits.delete_panel = None;
    }
    edits.target = target;
    edits.issued = generation;
    edits.delete_panel = panel.or(edits.delete_panel);
    let queue = &mut edits.events;
    match edit {
        Edit::Keys(events) => queue.extend(events.into_iter().flatten()),
        Edit::Replace { erase, text, tail } => {
            fn backspace() -> impl Iterator<Item = Event> {
                key_pair(Key::Backspace, Modifiers::NONE)
                    .into_iter()
                    .flatten()
            }
            for _ in 0..erase {
                queue.extend(backspace());
            }
            if !text.is_empty() {
                queue.push(Event::Text(text));
            }
            for _ in 0..tail {
                queue.extend(backspace());
            }
        }
    }
}

pub(super) fn revoke(ctx: &egui::Context) {
    if let Some(handle) = ctx.plugin_opt::<InjectPlugin>() {
        let mut plugin = handle.lock();
        plugin.edits.clear();
        // All outstanding hits and events have been destroyed before reuse.
        plugin.generation = plugin.generation.wrapping_add(1);
        plugin.route = super::route::Route::default();
    }
}

/// Forward queued input events and request an egui repaint.
/// The host determines when another UI pass is delivered.
#[must_use]
pub fn inject(ctx: &egui::Context, action: &KeyAction) -> bool {
    let events: [Option<Event>; 2] = match action {
        KeyAction::Text(s) => [Some(Event::Text(s.to_string())), None],
        KeyAction::Space => [Some(Event::Text(" ".to_owned())), None],
        KeyAction::Backspace => key_pair(Key::Backspace, Modifiers::NONE),
        KeyAction::Enter => key_pair(Key::Enter, Modifiers::NONE),
        KeyAction::NextFocus => key_pair(Key::Tab, Modifiers::NONE),
        KeyAction::PrevFocus => key_pair(Key::Tab, Modifiers::SHIFT),
        KeyAction::Left => key_pair(Key::ArrowLeft, Modifiers::NONE),
        KeyAction::Right => key_pair(Key::ArrowRight, Modifiers::NONE),
        KeyAction::Face(_) | KeyAction::Lang | KeyAction::Hide => return false,
    };
    enqueue(
        ctx,
        ctx.memory(egui::Memory::focused),
        None,
        Edit::Keys(events),
    );
    ctx.request_repaint();
    true
}

/// Inject composition by replacing previously inserted composing characters.
///
/// Send `erase` backspaces followed by [`Event::Text`] for `text`, including the
/// current composing syllable. This avoids depending on the host IME's preedit
/// lifecycle and does not draw a preedit underline. Composition decisions remain
/// [`super::compose::Composer`]'s responsibility.
#[must_use]
pub fn inject_compose(ctx: &egui::Context, erase: usize, text: &str) -> bool {
    if erase == 0 && text.is_empty() {
        return false;
    }
    enqueue(
        ctx,
        ctx.memory(egui::Memory::focused),
        None,
        Edit::Replace {
            erase,
            text: text.to_owned(),
            tail: 0,
        },
    );
    ctx.request_repaint();
    true
}

/// Backspace belongs to the edit focused at the start of the hold. A release pass can
/// temporarily surrender that focus, so deliver on the following pass after OSK restores it.
pub(super) fn delete(
    ctx: &egui::Context,
    target: Id,
    panel: Rect,
    erase: usize,
    text: String,
    tail: usize,
) {
    enqueue(
        ctx,
        Some(target),
        Some(panel),
        Edit::Replace { erase, text, tail },
    );
    ctx.request_repaint();
}

pub(super) fn cancel_delete(ctx: &egui::Context) {
    let viewport = ctx.viewport_id();
    if let Some(handle) = ctx.plugin_opt::<InjectPlugin>() {
        if let Some(edits) = handle.lock().edits.get_mut(&viewport) {
            if edits.delete_panel.take().is_some() {
                edits.events.clear();
            }
        }
    }
}

/// A press and release pair (widgets respond to `pressed: true`).
fn key_pair(key: Key, modifiers: Modifiers) -> [Option<Event>; 2] {
    fn make(key: Key, modifiers: Modifiers, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }
    [
        Some(make(key, modifiers, true)),
        Some(make(key, modifiers, false)),
    ]
}

#[cfg(test)]
mod tests {
    use super::{inject, inject_compose, KeyAction};
    use egui::{Event, RawInput};
    use std::borrow::Cow;

    #[test]
    fn a_foreign_viewport_cannot_drain_the_queue() {
        use egui::Plugin as _;
        let ctx = egui::Context::default();
        assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("q"))));
        let mut other = RawInput {
            viewport_id: egui::ViewportId::from_hash_of("other"),
            ..Default::default()
        };
        let handle = ctx.plugin::<super::InjectPlugin>();
        handle.lock().input_hook(&ctx, &mut other);
        assert_eq!(other.events, Vec::<Event>::new());
        let mut own = RawInput::default();
        handle.lock().input_hook(&ctx, &mut own);
        assert_eq!(own.events, vec![Event::Text("q".to_owned())]);
    }

    /// An event pushed mid-pass rides the **next pass's** `RawInput` to the widget. The text
    /// goes in even in the frame order where the screen draws before the OSK (9 → 10).
    #[test]
    fn text_reaches_a_widget_drawn_earlier_in_the_next_pass() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        // Pass 1: the field takes focus and the injection happens after it (= at the OSK's place).
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).id_salt("f"))
                .request_focus();
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("q"))));
        })
        .drop_without_applying_deltas();
        assert!(text.is_empty(), "not in yet on this pass");
        // Pass 2: even with the field drawn first, the event is already in `RawInput`.
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).id_salt("f"));
        })
        .drop_without_applying_deltas();
        assert_eq!(text, "q");
    }

    /// A composition result is **erased with ⌫ and retyped as characters.** Not using the IME
    /// events is the point — the composing syllable has to enter the buffer as real characters
    /// to be visible.
    /// Revocation destroys what was queued for the focused field: the next pass delivers
    /// nothing even though the same field still holds focus, and a key queued after the
    /// revocation is delivered alone.
    #[test]
    fn a_revocation_drops_the_queue_while_the_field_keeps_focus() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).id_salt("f"))
                .request_focus();
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("q"))));
        })
        .drop_without_applying_deltas();
        super::revoke(&ctx);
        ctx.run_ui(RawInput::default(), |ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut text).id_salt("f"));
            assert!(field.has_focus(), "precondition: the field keeps focus");
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("w"))));
        })
        .drop_without_applying_deltas();
        assert!(text.is_empty(), "a revoked key reached the field: {text:?}");
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).id_salt("f"));
        })
        .drop_without_applying_deltas();
        assert_eq!(
            text, "w",
            "only the key queued after the revocation goes in"
        );
    }

    /// Keys queued for one field in one pass all go in, in order. A key queued for
    /// another field replaces what was waiting for the first.
    #[test]
    fn the_queue_keeps_one_field_and_follows_the_focus() {
        let ctx = egui::Context::default();
        let (mut a, mut b) = (String::new(), String::new());
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut a).id_salt("a"))
                .request_focus();
            ui.add(egui::TextEdit::singleline(&mut b).id_salt("b"));
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("q"))));
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("w"))));
        })
        .drop_without_applying_deltas();
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut a).id_salt("a"));
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("e"))));
            ui.add(egui::TextEdit::singleline(&mut b).id_salt("b"))
                .request_focus();
            assert!(inject(&ctx, &KeyAction::Text(Cow::Borrowed("r"))));
        })
        .drop_without_applying_deltas();
        assert_eq!(a, "qw", "keys tapped together for one field");
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut a).id_salt("a"));
            ui.add(egui::TextEdit::singleline(&mut b).id_salt("b"));
        })
        .drop_without_applying_deltas();
        assert_eq!(
            (a.as_str(), b.as_str()),
            ("qw", "r"),
            "a key followed the focus"
        );
    }

    #[test]
    fn a_composition_is_erased_and_retyped_as_plain_text() {
        let ctx = egui::Context::default();
        ctx.run_ui(RawInput::default(), |_ui| {
            // "ㅎ" was put in just before as one character, and it now becomes "하".
            assert!(inject_compose(&ctx, 1, "하"));
        })
        .drop_without_applying_deltas();
        let mut seen = Vec::new();
        ctx.run_ui(RawInput::default(), |_ui| {
            seen = ctx.input(|i| i.events.clone());
        })
        .drop_without_applying_deltas();
        let backspaces = seen
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::Key {
                        key: egui::Key::Backspace,
                        pressed: true,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(
            backspaces, 1,
            "takes back the one character composed just before: {seen:?}"
        );
        assert!(
            seen.iter()
                .any(|e| matches!(e, Event::Text(t) if t == "하")),
            "the composing syllable goes in as a real character: {seen:?}"
        );
        assert!(
            !seen.iter().any(|e| matches!(e, Event::Ime(_))),
            "no IME events: they are at the mercy of the focus and an empty Preedit: {seen:?}"
        );
    }

    /// With nothing to erase and nothing to type, it emits nothing.
    #[test]
    fn an_empty_composition_injects_nothing() {
        let ctx = egui::Context::default();
        ctx.run_ui(RawInput::default(), |_ui| {
            assert!(!inject_compose(&ctx, 0, ""));
        })
        .drop_without_applying_deltas();
    }

    /// A special key pushes a press/release pair; face switches and hide inject nothing.
    #[test]
    fn special_keys_push_a_press_release_pair() {
        let ctx = egui::Context::default();
        ctx.run_ui(RawInput::default(), |_ui| {
            assert!(inject(&ctx, &KeyAction::Backspace));
            assert!(!inject(&ctx, &KeyAction::Face(1)));
            assert!(!inject(&ctx, &KeyAction::Hide));
        })
        .drop_without_applying_deltas();
        let mut keys = 0;
        ctx.run_ui(RawInput::default(), |_ui| {
            keys = ctx.input(|i| {
                i.events
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            Event::Key {
                                key: egui::Key::Backspace,
                                ..
                            }
                        )
                    })
                    .count()
            });
        })
        .drop_without_applying_deltas();
        assert_eq!(keys, 2, "press + release");
    }

    /// `Tab` has to ride `RawInput` for `Focus::begin_pass` to move the focus.
    #[test]
    fn next_focus_moves_the_focus() {
        let ctx = egui::Context::default();
        let (mut a, mut b) = (String::new(), String::new());
        let mut first = egui::Id::NULL;
        ctx.run_ui(RawInput::default(), |ui| {
            first = ui.add(egui::TextEdit::singleline(&mut a).id_salt("a")).id;
            ui.add(egui::TextEdit::singleline(&mut b).id_salt("b"));
            ctx.memory_mut(|m| m.request_focus(first));
            assert!(inject(&ctx, &KeyAction::NextFocus));
        })
        .drop_without_applying_deltas();
        ctx.run_ui(RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut a).id_salt("a"));
            ui.add(egui::TextEdit::singleline(&mut b).id_salt("b"));
        })
        .drop_without_applying_deltas();
        let focused = ctx.memory(egui::Memory::focused);
        assert!(
            focused.is_some() && focused != Some(first),
            "moves on to the next widget: {focused:?}"
        );
    }
}
