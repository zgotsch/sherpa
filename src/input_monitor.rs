//! Input Monitoring TCC — needed for global shortcut listen taps.

#[cfg(target_os = "macos")]
mod macos {
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOHIDCheckAccess(request: u32) -> u32;
        fn IOHIDRequestAccess(request: u32) -> bool;
    }

    const LISTEN: u32 = 1;
    const GRANTED: u32 = 0;

    pub fn granted() -> bool {
        unsafe { IOHIDCheckAccess(LISTEN) == GRANTED }
    }

    pub fn request() {
        unsafe {
            let _ = IOHIDRequestAccess(LISTEN);
        }
    }
}

pub fn granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::granted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn request() {
    #[cfg(target_os = "macos")]
    {
        macos::request();
    }
}

pub fn open_settings() {
    #[cfg(target_os = "macos")]
    {
        let urls = [
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ListenEvent",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent",
        ];
        for url in urls {
            let ok = std::process::Command::new("open")
                .arg(url)
                .spawn()
                .map(|mut child| child.wait().map(|s| s.success()).unwrap_or(false))
                .unwrap_or(false);
            if ok {
                return;
            }
        }
    }
}

pub fn open_speech_settings() {
    #[cfg(target_os = "macos")]
    {
        let urls = [
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_SpeechRecognition",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition",
        ];
        for url in urls {
            let ok = std::process::Command::new("open")
                .arg(url)
                .spawn()
                .map(|mut child| child.wait().map(|s| s.success()).unwrap_or(false))
                .unwrap_or(false);
            if ok {
                return;
            }
        }
    }
}
