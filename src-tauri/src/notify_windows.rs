//! MSIX notifications use the current package identity, never the direct install's AUMID.
//!
//! A toast carries its target as launch arguments (#939); a click while the app runs reaches the
//! toast's `Activated` handler. The last toasts are kept alive for that, since a released toast
//! reports nothing.
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};
use windows::core::{HSTRING, IInspectable, Interface as _};

/// How many posted toasts stay clickable.
const KEPT: usize = 32;

static TOASTS: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());

pub fn show(
    title: &str,
    body: &str,
    launch: Option<&str>,
    on_click: impl Fn(String) + Send + Sync + 'static,
) -> windows::core::Result<()> {
    let xml = XmlDocument::new()?;
    xml.LoadXml(&HSTRING::from(
        "<toast><visual><binding template='ToastGeneric'><text/><text/></binding></visual></toast>",
    ))?;
    let texts = xml.GetElementsByTagName(&HSTRING::from("text"))?;
    for (index, value) in [title, body].into_iter().enumerate() {
        let node = xml.CreateTextNode(&HSTRING::from(value))?;
        texts.Item(index as u32)?.AppendChild(&node)?;
    }
    if let Some(launch) = launch {
        // Set through the DOM, so the JSON needs no escaping by hand.
        xml.DocumentElement()?
            .SetAttribute(&HSTRING::from("launch"), &HSTRING::from(launch))?;
    }
    let toast = ToastNotification::CreateToastNotification(&xml)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, args| {
            let arguments = args
                .as_ref()
                .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
                .and_then(|a| a.Arguments().ok())
                .map(|a| a.to_string())
                .unwrap_or_default();
            on_click(arguments);
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifier()?.Show(&toast)?;
    let mut kept = TOASTS.lock().unwrap_or_else(PoisonError::into_inner);
    kept.push_back(toast);
    while kept.len() > KEPT {
        kept.pop_front();
    }
    Ok(())
}
