//! The window's icon on the taskbar: the logo in the accent, in the shade that stands out on the taskbar, which can be
//! light while the app is dark.

#[cfg(windows)]
pub use native::{paint, start};

#[cfg(not(windows))]
pub fn start(_: &gpui_kit::Window, _: &mut gpui_kit::App) {}

#[cfg(not(windows))]
pub fn paint(_: &gpui_kit::App) {}

#[cfg(windows)]
mod native {
    use std::cell::Cell;

    use gpui_kit::{App, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW,
        RegNotifyChangeKeyValue, RegOpenKeyExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIcon, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON,
    };
    use windows::core::{PCWSTR, w};

    use crate::design::color;

    const LOGO: &str = include_str!("../../../../src/assets/logo.svg");
    /// The logo's own colour in that file, and how large it is drawn there.
    const DRAWN: (&str, f32) = ("#f3a25f", 1080.);
    const SIZE: f32 = 128.;
    const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

    #[derive(Clone, Copy)]
    struct Shown {
        window: HWND,
        color: Option<u32>,
        icon: Option<HICON>,
    }

    thread_local! {
        static SHOWN: Cell<Option<Shown>> = const { Cell::new(None) };
    }

    /// Paints `window`'s icon, and again whenever the taskbar turns light or dark.
    pub fn start(window: &Window, cx: &mut App) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let shown = Shown {
            window: HWND(handle.hwnd.get() as _),
            color: None,
            icon: None,
        };
        SHOWN.with(|cell| cell.set(Some(shown)));
        paint(cx);

        let (said, mut turned) = unbounded_channel();
        std::thread::spawn(move || watch(&said));
        cx.spawn(async move |cx| {
            while turned.recv().await.is_some() {
                cx.update(|cx| paint(cx));
            }
        })
        .detach();
    }

    /// Paints the icon in the accent in use, if it is not already.
    pub fn paint(cx: &App) {
        let Some(shown) = SHOWN.with(Cell::get) else { return };
        let color = color::accent_on(light());
        if shown.color == Some(color) {
            return;
        }
        let Some(icon) = icon(color, cx) else { return };
        for size in [ICON_BIG, ICON_SMALL] {
            let icon = LPARAM(icon.0 as isize);
            // SAFETY: the window is Drift's own, of this thread, and the icon lives until the next one is set.
            unsafe { SendMessageW(shown.window, WM_SETICON, Some(WPARAM(size as usize)), Some(icon)) };
        }
        if let Some(old) = shown.icon {
            // SAFETY: made here, and no longer the window's.
            unsafe { DestroyIcon(old) }.ok();
        }
        let shown = Shown {
            color: Some(color),
            icon: Some(icon),
            ..shown
        };
        SHOWN.with(|cell| cell.set(Some(shown)));
    }

    fn icon(color: u32, cx: &App) -> Option<HICON> {
        let logo = LOGO.replace(DRAWN.0, &format!("#{color:06x}"));
        let drawn = cx
            .svg_renderer()
            .render_single_frame(logo.as_bytes(), SIZE / DRAWN.1)
            .ok()?;
        let size = drawn.size(0);
        let pixels = drawn.as_bytes(0)?;
        // Windows takes how clear each pixel is from the colours' own fourth byte; the mask only has to be there.
        let mask = vec![0u8; pixels.len() / 32];
        // SAFETY: both buffers hold a whole picture of the size given, four bytes and one bit to a pixel.
        unsafe { CreateIcon(None, size.width.0, size.height.0, 1, 32, mask.as_ptr(), pixels.as_ptr()) }.ok()
    }

    /// `SystemUsesLightTheme` colours the taskbar; the apps' own setting can differ.
    fn light() -> bool {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: the buffer is the number `size` describes.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PERSONALIZE,
                w!("SystemUsesLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&raw mut size),
            )
        };
        read.is_ok() && value != 0
    }

    /// Says each time the taskbar turns light or dark, for as long as anyone listens.
    fn watch(said: &UnboundedSender<()>) {
        let mut key = HKEY::default();
        // SAFETY: `key` receives the opened handle.
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PERSONALIZE, None, KEY_NOTIFY, &raw mut key) }.is_err() {
            return;
        }
        let mut shown = light();
        // SAFETY: `key` is open; the wait blocks only this thread.
        while unsafe { RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_LAST_SET, None, false) }.is_ok() {
            let now = light();
            if now != shown {
                shown = now;
                if said.send(()).is_err() {
                    break;
                }
            }
        }
        // SAFETY: opened above and not used after.
        unsafe { RegCloseKey(key) }.ok().ok();
    }
}
