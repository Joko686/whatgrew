//! Keeps whatgrew alive when the user stops the command it watches.
//!
//! Ctrl+C reaches every program in the terminal. The watched command should
//! end, but the report about it is still wanted.

/// While this exists, Ctrl+C only ends other programs. Dropping it restores
/// the usual behaviour, so that a second Ctrl+C can stop the scan after it.
pub struct Shield(sys::Shield);

impl Shield {
    pub fn raise() -> Self {
        Shield(sys::Shield::raise())
    }
}

impl Drop for Shield {
    fn drop(&mut self) {
        self.0.lower();
    }
}

#[cfg(unix)]
mod sys {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use signal_hook::consts::{SIGINT, SIGQUIT};
    use signal_hook::flag::register_conditional_default;

    /// Set once Ctrl+C should work as usual. The commands we start do not
    /// inherit any of this, because a new program resets signal handlers.
    pub struct Shield(Arc<AtomicBool>);

    impl Shield {
        pub fn raise() -> Self {
            let lowered = Arc::new(AtomicBool::new(false));
            for signal in [SIGINT, SIGQUIT] {
                // If it fails, Ctrl+C ends whatgrew, too. No reason to stop.
                let _ = register_conditional_default(signal, lowered.clone());
            }
            Shield(lowered)
        }

        pub fn lower(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };
    use windows_sys::core::BOOL;

    pub struct Shield;

    /// Says that the event is dealt with. Unlike switching Ctrl+C off, this is
    /// not inherited by the commands we start.
    unsafe extern "system" fn ignore(event: u32) -> BOOL {
        BOOL::from(matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT))
    }

    impl Shield {
        pub fn raise() -> Self {
            // SAFETY: the handler lives as long as the program and only looks
            // at its argument.
            unsafe { SetConsoleCtrlHandler(Some(ignore), 1) };
            Shield
        }

        pub fn lower(&mut self) {
            // SAFETY: as above. Removing a handler that is not there only fails.
            unsafe { SetConsoleCtrlHandler(Some(ignore), 0) };
        }
    }
}
