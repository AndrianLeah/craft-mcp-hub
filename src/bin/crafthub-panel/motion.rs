//! Whether the person asked the system for less movement: the panel then keeps still.

/// Windows: Settings › Accessibility › Visual effects › Animation effects.
#[cfg(windows)]
pub fn less_movement() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut std::ffi::c_void, change: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut animated: i32 = 1;
    // SAFETY: with this action the call writes one BOOL where it is told, and nothing else.
    let known = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animated).cast(), 0) };
    known != 0 && animated == 0
}

/// macOS: System Settings › Accessibility › Display › Reduce motion.
#[cfg(target_os = "macos")]
pub fn less_movement() -> bool {
    says("/usr/bin/defaults", &["read", "com.apple.universalaccess", "reduceMotion"], "1")
}

/// Linux: GNOME's setting, which other desktops follow too. Without it, the panel moves.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn less_movement() -> bool {
    says("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"], "false")
}

/// Whether this program answers with this word.
#[cfg(unix)]
fn says(program: &str, args: &[&str], word: &str) -> bool {
    let run = crafthub::proc::run_for(std::path::Path::new(program), args, std::time::Duration::from_secs(3));
    run.ok && run.stdout.trim() == word
}

#[cfg(test)]
mod tests {
    /// Asking the system gives an answer and does no harm, whatever this computer is set to.
    #[test]
    fn the_system_can_be_asked() {
        assert_eq!(super::less_movement(), super::less_movement());
    }
}
