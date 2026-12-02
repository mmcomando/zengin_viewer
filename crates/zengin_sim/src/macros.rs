//! Logging macros with once-per-call-site semantics.

/// Logs an unimplemented path once per call site.
#[macro_export]
macro_rules! warn_unimplemented {
    ($($arg:tt)*) => {{
        static WARNED: ::std::sync::atomic::AtomicBool =
            ::std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, ::std::sync::atomic::Ordering::Relaxed) {
            ::tracing::warn!("unimplemented: {}", ::core::format_args!($($arg)*));
        }
    }};
}

/// Logs a warning once per call site.
#[macro_export]
macro_rules! warn_once {
    ($($arg:tt)*) => {{
        static WARNED: ::std::sync::atomic::AtomicBool =
            ::std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, ::std::sync::atomic::Ordering::Relaxed) {
            ::tracing::warn!($($arg)*);
        }
    }};
}
