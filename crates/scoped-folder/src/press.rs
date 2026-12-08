//! The action of the menu bar item's button, so a press without the mouse reaches the app (#1384).
//!
//! The tray library covers the status bar button with a view that only handles mouse events and
//! leaves the button without target and action. A keyboard press (Control-F8 or Full Keyboard
//! Access, then Return or Space) and an accessibility press (VoiceOver, Voice Control, switch
//! control) end in the button's `performClick:`, which sends the action: without one nothing
//! happens. Mouse clicks never reach the button itself, so the action only hears the other presses.
//!
//! Declaring the target class and setting a control's target are `unsafe` in the bindings, so
//! both live in this crate; the app gets a safe call.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSControl;
use objc2_foundation::{NSObject, NSObjectProtocol};

/// Called on the main thread for every press of the control that does not come from the mouse.
pub type PressHandler = Box<dyn Fn()>;

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and the target does not implement
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GitoodoPressTarget"]
    #[ivars = PressHandler]
    struct Target;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        // SAFETY: the signature of an action method: one object argument, no result.
        #[unsafe(method(gitoodoPress:))]
        fn press(&self, _sender: Option<&AnyObject>) {
            (self.ivars())();
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, handler: PressHandler) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(handler);
        // SAFETY: `NSObject`'s `init` takes no arguments and returns the initialised object.
        #[expect(unsafe_code, reason = "the superclass initialiser of a declared class")]
        unsafe {
            msg_send![super(this), init]
        }
    }
}

/// Makes `handler` hear every press of `control` that sends its action (keyboard and
/// accessibility presses of a status bar button). Replaces an earlier target and action of the
/// control. The target lives as long as the process: a control only holds it weakly, and the
/// menu bar item it is meant for lives as long as the app.
pub fn on_press(control: &NSControl, handler: PressHandler) {
    let target = Target::new(control.mtm(), handler);
    // SAFETY: the target is kept alive below for the rest of the process, so the control's weak
    // reference never dangles, and it implements the action set right after.
    #[expect(
        unsafe_code,
        reason = "the binding marks setting a control's target unsafe"
    )]
    unsafe {
        control.setTarget(Some(&target));
        control.setAction(Some(sel!(gitoodoPress:)));
    }
    std::mem::forget(target);
}
