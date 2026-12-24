//! A file on the engine's computer opens in an editor only there.

use gpui_kit::App;

use crate::i18n::t;

pub fn open_file(_: &str, _: Option<u32>, _: &mut App) -> Result<(), String> {
    Err(t("drift.files.elsewhere").into())
}
