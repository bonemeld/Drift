//! Times as the user's own clock writes them.

/// `ms` since 1970 as a time of day in the user's zone and format, such as `03:07 PM` or `15:07`.
#[cfg(windows)]
pub fn time_of_day(ms: i64) -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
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
    }
    const TIME_NOSECONDS: u32 = 2;
    // 100 ns ticks from 1601, where Windows counts from, to 1970.
    const FROM_1601: i64 = 116_444_736_000_000_000;

    let ticks = (ms.max(0) * 10_000 + FROM_1601) as u64;
    let file = FileTime {
        low: ticks as u32,
        high: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
    let mut out = [0u16; 64];
    // SAFETY: each call reads and writes only the structs and buffer passed, all valid and sized as declared.
    let written = unsafe {
        if FileTimeToSystemTime(&file, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(core::ptr::null(), &utc, &mut local) == 0
        {
            return String::new();
        }
        GetTimeFormatEx(
            core::ptr::null(),
            TIME_NOSECONDS,
            &local,
            core::ptr::null(),
            out.as_mut_ptr(),
            out.len() as i32,
        )
    };
    // The count includes the closing nul.
    String::from_utf16_lossy(&out[..(written.max(1) - 1) as usize])
}

#[cfg(not(windows))]
pub fn time_of_day(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}
