//! Talking to Windows' own pieces.
//!
//! Some of Windows' interfaces are reached through COM, and COM wants the
//! calling thread to be in a place where it can talk to them. This puts the
//! thread there, and puts it back the way it was afterwards.

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

/// The error Windows gives when the thread was already set up a different way.
const ALREADY_IN_ANOTHER_APARTMENT: i32 = 0x8001_011Cu32 as i32;

/// The interface between the program and Windows' own libraries.
///
/// Windows wants the calling thread to be in a place where it can talk to
/// its own pieces. This puts the thread there and puts it back the way it
/// was afterwards.
pub struct Apartment {
    /// Whether this is the one that made the change, and so has to undo it.
    ours: bool,
}

impl Apartment {
    /// Put the thread where Windows wants it.
    pub fn start() -> Result<Apartment, String> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_ok() {
            // Either it was not there before, or it was already there in
            // the same way. Either way this call is the one that counts and
            // it has to be undone.
            return Ok(Apartment { ours: true });
        }
        // The thread was already set up a different way. That is fine; the
        // interfaces work in either, but this call did not make the change
        // and so must not undo it.
        if result.0 == ALREADY_IN_ANOTHER_APARTMENT {
            return Ok(Apartment { ours: false });
        }
        Err(format!(
            "Windows could not be talked to (error {})",
            result.0
        ))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.ours {
            unsafe { CoUninitialize() };
        }
    }
}
