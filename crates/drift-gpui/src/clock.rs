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

/// `ms` since 1970 as a short weekday, date and time in the user's zone, such as `Tue 22 Dec 15:07`.
pub fn date_and_time(ms: i64) -> String {
    let (weekday, month, day) = calendar(ms);
    format!("{weekday} {} {}", date(day, month, None), time_of_day(ms))
}

const MONTHS: [&str; 12] = [
    "common.month.short.jan",
    "common.month.short.feb",
    "common.month.short.mar",
    "common.month.short.apr",
    "common.month.short.may",
    "common.month.short.jun",
    "common.month.short.jul",
    "common.month.short.aug",
    "common.month.short.sep",
    "common.month.short.oct",
    "common.month.short.nov",
    "common.month.short.dec",
];

/// A day as the user's language writes it, such as `22 Dec` or `22 Dec 2026`; January is month 1.
pub fn date(day: u8, month: u8, year: Option<i32>) -> String {
    let day = day.to_string();
    let month = t(MONTHS[usize::from(month.clamp(1, 12)) - 1]);
    match year {
        None => t_with("common.date.short", &[("day", &day), ("month", month)]),
        Some(year) => t_with(
            "common.date.long",
            &[("day", &day), ("month", month), ("year", &year.to_string())],
        ),
    }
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
    let mut parts = text.get(..10)?.splitn(3, '-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok().filter(|month| (1..=12).contains(month))?;
    Some(date(parts.next()?.parse().ok()?, month, Some(year)))
}

/// The short weekday, month and day `ms` is in the user's zone.
#[cfg(windows)]
fn calendar(ms: i64) -> (String, u8, u8) {
    windows::local(ms).map_or_else(Default::default, |local| {
        let (month, day) = windows::month_and_day(&local);
        (windows::weekday(&local), month, day)
    })
}

#[cfg(target_family = "wasm")]
fn calendar(ms: i64) -> (String, u8, u8) {
    let date = js_sys::Date::new(&(ms as f64).into());
    let weekday = local(ms, &[("weekday", "short")]);
    (weekday, date.get_month() as u8 + 1, date.get_date() as u8)
}

#[cfg(not(any(windows, target_family = "wasm")))]
fn calendar(_: i64) -> (String, u8, u8) {
    Default::default()
}

/// `ms` in the user's language and the browser's zone, with the parts `options` names.
#[cfg(target_family = "wasm")]
fn local(ms: i64, options: &[(&str, &str)]) -> String {
    let named = js_sys::Object::new();
    for (name, value) in options {
        js_sys::Reflect::set(&named, &(*name).into(), &(*value).into()).ok();
    }
    let date = js_sys::Date::new(&(ms as f64).into());
    let locales: js_sys::Array = crate::i18n::tag()
        .into_iter()
        .map(wasm_bindgen::JsValue::from)
        .collect();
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

#[cfg(not(any(windows, target_family = "wasm")))]
pub fn time_of_day(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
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
        let (locale, mut out) = (locale(), [0u16; 64]);
        // SAFETY: reads `local` and the nul-ended `locale`, and writes at most `out.len()` units into `out`.
        let written = unsafe {
            GetTimeFormatEx(
                named(locale.as_ref()),
                TIME_NOSECONDS,
                local,
                core::ptr::null(),
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        said(&out, written)
    }

    /// The user's language by the system's name, nul-ended; none is the system's own.
    fn locale() -> Option<Vec<u16>> {
        crate::i18n::tag().map(|tag| tag.encode_utf16().chain([0]).collect())
    }

    fn named(locale: Option<&Vec<u16>>) -> *const u16 {
        locale.map_or(core::ptr::null(), |tag| tag.as_ptr())
    }

    pub fn month_and_day(local: &SystemTime) -> (u8, u8) {
        (local.month as u8, local.day as u8)
    }

    /// `local`'s weekday, short.
    pub fn weekday(local: &SystemTime) -> String {
        let picture: Vec<u16> = "ddd".encode_utf16().chain([0]).collect();
        let (locale, mut out) = (locale(), [0u16; 64]);
        // SAFETY: reads `local`, the nul-ended `locale` and `picture`, and writes at most `out.len()` units into `out`.
        let written = unsafe {
            GetDateFormatEx(
                named(locale.as_ref()),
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
