//! Sensitive-field undo retention.
//!
//! The caller supplies the text buffer. These tests inspect egui's retained `TextEdit`
//! state after input, checking that sensitive and password-field undo snapshots are
//! cleared. A plain field is the control, so absent typing or focus cannot make the
//! protected-field assertions pass by themselves. This checks undo retention, not
//! all credential storage or memory-erasure behavior.
//!
//! The tests use `fairing::Result<()>` without `panic!` or `unwrap`.

#![cfg(feature = "mock")]

use fairing::screen::{screen, Cx};
use fairing::testing::{single_level_access, Harness};
use fairing::widgets::TextField;
use fairing::{LaunchAction, Shell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What one field left behind after being typed into.
struct Typed {
    /// Whether any undo snapshot survived under the widget's id.
    undo_history: bool,
    /// What the caller's buffer holds — it is the caller's, so the widget must have filled it.
    text: String,
}

/// It taps one field, types into it, and waits past `Undoer::stable_time` (1 s) so egui has had
/// every chance to save an undo point. Masking and sensitivity are independent options.
fn type_into_a_field(mask_input: bool, sensitive: bool, input: &str) -> fairing::Result<Typed> {
    let text = Rc::new(RefCell::new(String::new()));
    let place = Rc::new(Cell::new(None::<(egui::Id, egui::Rect)>));
    let (buffer, sink) = (Rc::clone(&text), Rc::clone(&place));

    let mut h = Harness::from_builder(fairing::once(move |ctx: &fairing::egui::Context| {
        let mut shell = Shell::builder(single_level_access())
            .services(fairing::services::Services::null())
            .build(ctx)?;
        shell.add(screen(
            "field",
            move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
                let mut held = buffer.borrow_mut();
                let response = fairing::widgets::show(
                    TextField::new(&mut held)
                        .password(mask_input)
                        .sensitive(sensitive),
                    ui,
                    &mut cx.widgets(),
                );
                sink.set(Some((response.id, response.rect)));
            },
        ));
        Ok(shell)
    }))?;

    h.shell.launch(LaunchAction::open("field"));
    // The open transition shields the pane, so the tap has to wait for it.
    for _ in 0..120 {
        h.frame();
        if !h.shell.is_animating() {
            break;
        }
    }
    let Some((id, rect)) = place.get() else {
        return Err(fairing::Error::Config("the field was not drawn".to_owned()));
    };
    h.tap(rect.center());
    h.frames(2);
    h.type_text(input);
    h.frames(2);
    // An undo point is saved once the text has been still for `Undoer::stable_time`.
    h.run_for(1.5);

    // A state that cannot equal a stored snapshot, so `has_undo` answers "is there **any**".
    let sentinel = (
        egui::text::CCursorRange::default(),
        "\u{0}not a snapshot".to_owned(),
    );
    let undo_history = egui::text_edit::TextEditState::load(&h.ctx, id)
        .is_some_and(|state| state.undoer().has_undo(&sentinel));
    let text = text.borrow().clone();
    Ok(Typed { undo_history, text })
}

/// **Sensitive and password fields leave no undo history.**
///
/// The plain field is the control: without it, a version where the typing never arrived — no
/// focus, no events, the wrong id — would pass while proving nothing. The visible-sensitive case
/// keeps masking independent from undo cleanup, as required for authentication identity fields.
#[test]
fn sensitive_fields_keep_no_plaintext_in_egui_undo_history() -> fairing::Result<()> {
    // Share one generated UI probe between the control and protected cases.
    let input = format!("undo-probe-{}", std::process::id());
    let plain = type_into_a_field(false, false, &input)?;
    assert_eq!(
        plain.text, input,
        "the typing never reached the field, so this test proves nothing"
    );
    assert!(
        plain.undo_history,
        "the control field saved no undo point either - the wait did not reach `stable_time`, \
         so the protected cases below would pass for the wrong reason"
    );

    let identity = type_into_a_field(false, true, &input)?;
    assert_eq!(
        identity.text, input,
        "the visible sensitive field did not take input"
    );
    assert!(
        !identity.undo_history,
        "the visible sensitive text is still in egui's undo history under the widget's id"
    );

    let secret = type_into_a_field(true, false, &input)?;
    assert_eq!(secret.text, input, "the password field did not take input");
    assert!(
        !secret.undo_history,
        "the plaintext is still in egui's undo history under the widget's id - it outlives the \
         field and no wrapper round the caller's buffer can reach it"
    );
    Ok(())
}
