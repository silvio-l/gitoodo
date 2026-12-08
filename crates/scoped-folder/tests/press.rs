//! A press of a control without the mouse reaches the handler (#1384). AppKit controls belong to
//! the main thread, so this file runs without the test harness (`harness = false`): `main` is the
//! main thread.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSButton;
    use std::cell::Cell;
    use std::rc::Rc;

    let Some(mtm) = MainThreadMarker::new() else {
        std::process::exit(1);
    };
    let button = NSButton::new(mtm);
    let presses = Rc::new(Cell::new(0));
    let counter = Rc::clone(&presses);
    gitoodo_scoped_folder::on_press(&button, Box::new(move || counter.set(counter.get() + 1)));

    // The keyboard path (Control-F8, Return) ends in `performClick:`.
    // SAFETY: a plain button without a window; `performClick:` accepts a nil sender.
    #[expect(unsafe_code, reason = "the binding marks performClick unsafe")]
    unsafe {
        button.performClick(None);
    }
    assert_eq!(presses.get(), 1, "performClick reached the handler");
    // A second press is heard as well: the target stays alive.
    // SAFETY: as above.
    #[expect(unsafe_code, reason = "the binding marks performClick unsafe")]
    unsafe {
        button.performClick(None);
    }
    assert_eq!(presses.get(), 2, "the second press reached the handler");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
