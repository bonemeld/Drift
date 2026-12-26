//! The fonts installed on this computer, for Settings' font pickers.

use crate::settings::fonts::Font;

/// Every installed font family with letters, by its English name, sorted, each once; none where they cannot be listed.
pub fn installed() -> Vec<Font> {
    let mut fonts = families();
    fonts.sort();
    fonts.dedup_by(|a, b| a.family.eq_ignore_ascii_case(&b.family));
    fonts
}

#[cfg(not(windows))]
fn families() -> Vec<Font> {
    Vec::new()
}

#[cfg(windows)]
fn families() -> Vec<Font> {
    use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};

    // SAFETY: DirectWrite calls on interfaces it returned, each checked before use.
    unsafe {
        let mut collection = None;
        let asked = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
            .and_then(|factory| factory.GetSystemFontCollection(&mut collection, false));
        let Some(collection) = asked.ok().and(collection) else {
            return Vec::new();
        };
        (0..collection.GetFontFamilyCount())
            .filter_map(|index| font(&collection.GetFontFamily(index).ok()?))
            .collect()
    }
}

/// SAFETY: `family` is a live DirectWrite family.
#[cfg(windows)]
unsafe fn font(family: &windows::Win32::Graphics::DirectWrite::IDWriteFontFamily) -> Option<Font> {
    use windows::Win32::Graphics::DirectWrite::IDWriteFont1;
    use windows::core::{BOOL, Interface as _, w};

    // SAFETY: the caller's family is live, and the buffer holds the length DirectWrite reported and its terminator.
    unsafe {
        let names = family.GetFamilyNames().ok()?;
        let (mut index, mut exists) = (0, BOOL(0));
        names.FindLocaleName(w!("en-us"), &mut index, &mut exists).ok()?;
        let index = if exists.as_bool() { index } else { 0 };
        let length = names.GetStringLength(index).ok()? as usize;
        let mut name = vec![0u16; length + 1];
        names.GetString(index, &mut name).ok()?;
        let name = String::from_utf16_lossy(&name[..length]);
        // A family whose first face cannot say is taken for a proportional one.
        let face = family.GetFont(0).and_then(|face| face.cast::<IDWriteFont1>());
        let symbols = face.as_ref().is_ok_and(|face| face.IsSymbolFont().as_bool());
        (!symbols && !name.trim().is_empty() && !name.starts_with('@')).then(|| Font {
            family: name,
            monospaced: face.is_ok_and(|face| face.IsMonospacedFont().as_bool()),
        })
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn the_installed_fonts_include_the_ones_windows_comes_with() {
        let fonts = super::installed();
        let find = |family: &str| fonts.iter().find(|font| font.family == family);
        assert!(find("Segoe UI").is_some_and(|font| !font.monospaced), "{fonts:?}");
        assert!(find("Consolas").is_some_and(|font| font.monospaced));
        assert!(find("Wingdings").is_none(), "a symbol font has no letters to read");
    }
}
