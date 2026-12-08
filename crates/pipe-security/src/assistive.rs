//! The system's screen-reader flag behind a safe interface (#1385).

use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

/// True while Windows reports a running screen reader (`SPI_GETSCREENREADER`); false when the
/// flag is off or the query fails.
pub fn screen_reader_active() -> bool {
    let mut on = BOOL(0);
    #[expect(unsafe_code, reason = "system call writes one BOOL into a live local")]
    // SAFETY: SPI_GETSCREENREADER writes one BOOL into `on`, which lives on this stack frame for
    // the whole call; the system keeps no pointer after returning.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETSCREENREADER,
            0,
            Some(std::ptr::from_mut(&mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && on.as_bool()
}
