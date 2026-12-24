//! Times as the user's own clock writes them.

use crate::i18n::{t, t_with};

/// Milliseconds since 1970, as the engine stamps its times.
pub fn now_ms() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// `ms` since 1970 as a time of day in the user's zone and format, such as `03:07 PM` or `15:07`.
#[cfg(windows)]
pub fn time_of_day(ms: i64) -> String {
    windows::local(ms).map_or_else(String::new, |local| windows::time(&local))
}

/// `ms` since 1970 as a short weekday, date and time in the user's zone and format, such as `Mon, Dec 22 15:07`.
#[cfg(windows)]
pub fn date_and_time(ms: i64) -> String {
    windows::local(ms).map_or_else(String::new, |local| {
        format!("{} {}", windows::date(&local, "ddd, MMM d"), windows::time(&local))
    })
}

/// How long before `now` `ms` was, such as `5m ago`, to go inside a sentence.
pub fn ago(ms: i64, now: i64) -> String {
    let minutes = (now - ms).max(0) / 60_000;
    let (label, count) = match minutes {
        0 => return t("common.time.justNow").to_lowercase(),
        1..60 => ("common.time.minutesAgo.short", minutes),
        60..1440 => ("common.time.hoursAgo.short", minutes / 60),
        _ => ("common.time.daysAgo.short", minutes / 1440),
    };
    t_with(label, &[("count", &count.to_string())])
}

/// The day an ISO time names, such as `22 Dec 2026`; none for anything else.
pub fn iso_day(text: &str) -> Option<String> {
    let days = crate::choice::days(text.get(..10)?)?;
    Some(day(days * 86_400_000 + 43_200_000))
}

#[cfg(windows)]
fn day(ms: i64) -> String {
    windows::local(ms).map_or_else(String::new, |local| windows::date(&local, "d MMM yyyy"))
}

/// `ms` in the browser's own language and zone, with the parts `options` names.
#[cfg(target_family = "wasm")]
fn local(ms: i64, options: &[(&str, &str)]) -> String {
    let named = js_sys::Object::new();
    for (name, value) in options {
        js_sys::Reflect::set(&named, &(*name).into(), &(*value).into()).ok();
    }
    let date = js_sys::Date::new(&(ms as f64).into());
    let locales = js_sys::Array::new();
    js_sys::Intl::DateTimeFormat::new(&locales, &named)
        .format()
        .call1(&wasm_bindgen::JsValue::NULL, &date)
        .ok()
        .and_then(|said| said.as_string())
        .unwrap_or_default()
}

#[cfg(target_family = "wasm")]
pub fn time_of_day(ms: i64) -> String {
    local(ms, &[("hour", "2-digit"), ("minute", "2-digit")])
}

#[cfg(target_family = "wasm")]
pub fn date_and_time(ms: i64) -> String {
    let date = local(ms, &[("weekday", "short"), ("month", "short"), ("day", "numeric")]);
    format!("{date} {}", time_of_day(ms))
}

#[cfg(target_family = "wasm")]
fn day(ms: i64) -> String {
    local(ms, &[("day", "numeric"), ("month", "short"), ("year", "numeric")])
}

#[cfg(not(any(windows, target_family = "wasm")))]
fn day(ms: i64) -> String {
    time_of_day(ms)
}

#[cfg(not(any(windows, target_family = "wasm")))]
pub fn time_of_day(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

#[cfg(not(any(windows, target_family = "wasm")))]
pub fn date_and_time(ms: i64) -> String {
    time_of_day(ms)
}

#[cfg(windows)]
mod windows {
    #[repr(C)]
    #[derive(Default)]
    pub struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(file: *const FileTime, system: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const core::ffi::c_void,
            utc: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
        fn GetTimeFormatEx(
            locale: *const u16,
            flags: u32,
            time: *const SystemTime,
            format: *const u16,
            out: *mut u16,
            len: i32,
        ) -> i32;
        fn GetDateFormatEx(
            locale: *const u16,
            flags: u32,
            date: *const SystemTime,
            format: *const u16,
            out: *mut u16,
            len: i32,
            calendar: *const u16,
        ) -> i32;
    }
    const TIME_NOSECONDS: u32 = 2;
    // 100 ns ticks from 1601, where Windows counts from, to 1970.
    const FROM_1601: i64 = 116_444_736_000_000_000;

    pub fn local(ms: i64) -> Option<SystemTime> {
        let ticks = (ms.max(0) * 10_000 + FROM_1601) as u64;
        let file = FileTime {
            low: ticks as u32,
            high: (ticks >> 32) as u32,
        };
        let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
        // SAFETY: each call reads and writes only the structs passed, all valid and sized as declared.
        let converted = unsafe {
            FileTimeToSystemTime(&file, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(core::ptr::null(), &utc, &mut local) != 0
        };
        converted.then_some(local)
    }

    pub fn time(local: &SystemTime) -> String {
        let mut out = [0u16; 64];
        // SAFETY: reads `local` and writes at most `out.len()` units into `out`.
        let written = unsafe {
            GetTimeFormatEx(
                core::ptr::null(),
                TIME_NOSECONDS,
                local,
                core::ptr::null(),
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        said(&out, written)
    }

    /// `local`'s date in the user's language, laid out by `picture` (`ddd, MMM d`).
    pub fn date(local: &SystemTime, picture: &str) -> String {
        let picture: Vec<u16> = picture.encode_utf16().chain([0]).collect();
        let mut out = [0u16; 64];
        // SAFETY: reads `local` and the nul-ended `picture`, and writes at most `out.len()` units into `out`.
        let written = unsafe {
            GetDateFormatEx(
                core::ptr::null(),
                0,
                local,
                picture.as_ptr(),
                out.as_mut_ptr(),
                out.len() as i32,
                core::ptr::null(),
            )
        };
        said(&out, written)
    }

    /// The count includes the closing nul.
    fn said(out: &[u16], written: i32) -> String {
        String::from_utf16_lossy(&out[..(written.max(1) - 1) as usize])
    }
}
