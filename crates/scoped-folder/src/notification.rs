//! The delegate of `UNUserNotificationCenter` that reports a click on a notification (#939), and
//! the read of the current authorization without a prompt (#1215).
//!
//! Declaring an Objective-C class needs `unsafe` (the superclass and protocol conformance are
//! promises to the runtime), and so does reading the settings object the center hands to its
//! completion handler, so both live in this crate. The app gets safe calls: hand over the center
//! and a handler, and every click on one of the app's notifications calls the handler with the
//! notification's request identifier; or ask for the authorization and get it in a callback.

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, define_class, msg_send};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_user_notifications::{
    UNAuthorizationStatus, UNNotificationResponse, UNNotificationSettings,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use std::ptr::NonNull;
use std::sync::OnceLock;

/// Called with the request identifier of a clicked notification, on the main thread.
pub type ClickHandler = Box<dyn Fn(String) + Send + Sync>;

static HANDLER: OnceLock<ClickHandler> = OnceLock::new();

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and the delegate does not implement
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "GitoodoNotificationDelegate"]
    struct Delegate;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the protocol has no safety requirements; the method below has the signature the
    // binding declares.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion: &DynBlock<dyn Fn()>,
        ) {
            let identifier = response.notification().request().identifier().to_string();
            if let Some(handler) = HANDLER.get() {
                handler(identifier);
            }
            completion.call(());
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: `NSObject`'s `init` takes no arguments and returns the initialised object.
        #[expect(unsafe_code, reason = "the superclass initialiser of a declared class")]
        unsafe {
            msg_send![super(this), init]
        }
    }
}

/// Makes `handler` hear every click on a notification of `center`. Returns `false` when a handler
/// was installed before (the first one stays). The delegate lives as long as the process: the
/// center only holds it weakly.
pub fn notification_clicks(center: &UNUserNotificationCenter, handler: ClickHandler) -> bool {
    if HANDLER.set(handler).is_err() {
        return false;
    }
    let delegate = Delegate::new();
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    std::mem::forget(delegate);
    true
}

/// What the user decided for the app's notifications in the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authorization {
    /// Not asked yet: only a request would show the system prompt.
    NotDetermined,
    Denied,
    /// Allowed, also provisionally (quiet delivery) or for an app clip session.
    Allowed,
}

/// Maps the system's authorization status; a value newer than this binding counts as undecided.
#[must_use]
pub fn authorization_of(status: UNAuthorizationStatus) -> Authorization {
    if status == UNAuthorizationStatus::Denied {
        Authorization::Denied
    } else if status == UNAuthorizationStatus::Authorized
        || status == UNAuthorizationStatus::Provisional
        || status == UNAuthorizationStatus::Ephemeral
    {
        Authorization::Allowed
    } else {
        Authorization::NotDetermined
    }
}

/// Reads the current authorization of `center` without asking the user (no prompt, unlike a
/// request) and calls `done` with it, on a queue of the system's choice.
pub fn authorization(center: &UNUserNotificationCenter, done: impl Fn(Authorization) + 'static) {
    let handler = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the center passes a valid settings object that lives for the duration of the
        // completion handler; it is only read here.
        #[expect(
            unsafe_code,
            reason = "the binding hands the settings over as a raw pointer"
        )]
        let settings = unsafe { settings.as_ref() };
        done(authorization_of(settings.authorizationStatus()));
    });
    center.getNotificationSettingsWithCompletionHandler(&handler);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_decision_leaves_the_undecided_state() {
        assert_eq!(
            authorization_of(UNAuthorizationStatus::NotDetermined),
            Authorization::NotDetermined
        );
        assert_eq!(
            authorization_of(UNAuthorizationStatus::Denied),
            Authorization::Denied
        );
        for allowed in [
            UNAuthorizationStatus::Authorized,
            UNAuthorizationStatus::Provisional,
            UNAuthorizationStatus::Ephemeral,
        ] {
            assert_eq!(authorization_of(allowed), Authorization::Allowed);
        }
        assert_eq!(
            authorization_of(UNAuthorizationStatus(99)),
            Authorization::NotDetermined
        );
    }
}
