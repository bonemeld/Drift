//! Updates: the installed app asks what the latest release is, offers a newer one in the title bar, and once told to
//! downloads its installer, checks the signature, and hands over to it. A build run from anywhere else never asks.

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;

use crate::app::Shell;
use crate::design::{color, px, text_px};
use crate::i18n::{t, t_with};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What the latest release is, which every release puts here.
const LATEST: &str = "https://github.com/bonemeld/Drift/releases/latest/download/latest.json";
/// The key every release is signed with.
const KEY: &str = "RWT+GJUbhkpLeAkdX4nCCztbGSv1hBdg9FXufElHIzsAowhu8svtvo3x";
const PLATFORM: &str = "windows-x86_64";
const EVERY: Duration = Duration::from_secs(4 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    version: Version,
    url: String,
    /// The installer's signature file, in base64.
    signature: String,
}

/// A newer version than this one, and whether it is on its way in.
pub struct Offer {
    release: Release,
    installing: bool,
}

#[derive(Deserialize)]
struct Latest {
    version: Version,
    platforms: std::collections::HashMap<String, Build>,
}

#[derive(Deserialize)]
struct Build {
    url: String,
    signature: String,
}

/// The release `latest` describes, when it is newer than `now` and has an installer for this computer.
fn newer(latest: &[u8], now: &str) -> Result<Option<Release>, String> {
    let mut latest: Latest = serde_json::from_slice(latest).map_err(|error| error.to_string())?;
    let now = Version::parse(now).map_err(|error| error.to_string())?;
    if latest.version <= now {
        return Ok(None);
    }
    Ok(latest.platforms.remove(PLATFORM).map(|build| Release {
        version: latest.version,
        url: build.url,
        signature: build.signature,
    }))
}

/// That `installer` is what was signed with `key`, as the installer of `version`.
fn check(installer: &[u8], release: &Release, key: &str) -> Result<(), String> {
    let said = |error: minisign_verify::Error| format!("the installer's signature is not Drift's: {error}");
    let signature = STANDARD
        .decode(&release.signature)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or("the installer's signature could not be read")?;
    let signature = Signature::decode(&signature).map_err(said)?;
    let key = PublicKey::from_base64(key).map_err(said)?;
    key.verify(installer, &signature, true).map_err(said)?;
    // The comment is signed too: without this, an older installer could be passed off as a newer version.
    if !signature
        .trusted_comment()
        .contains(&format!("file:Drift_{}_", release.version))
    {
        return Err(format!("the installer is not version {}", release.version));
    }
    Ok(())
}

async fn get(url: &str) -> Result<Vec<u8>, String> {
    let said = |error: reqwest::Error| error.without_url().to_string();
    let answer = reqwest::get(url).await.and_then(reqwest::Response::error_for_status);
    let bytes = answer.map_err(said)?.bytes().await.map_err(said)?;
    Ok(bytes.into())
}

/// Downloads and checks the installer, into a folder of its own.
async fn fetch(release: Release) -> Result<PathBuf, String> {
    let installer = get(&release.url).await?;
    check(&installer, &release, KEY)?;
    let folder = std::env::temp_dir().join(format!(
        "Drift-{}-updater-{:06x}",
        release.version,
        std::process::id() & 0x00ff_ffff
    ));
    let path = folder.join(format!("Drift-{}-installer.exe", release.version));
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&path, installer))
        .map_err(|error| error.to_string())?;
    Ok(path)
}

/// Starts the installer, which waits for Drift to close, shows only its progress, and opens Drift again.
fn install(installer: &Path) -> std::io::Result<()> {
    std::process::Command::new(installer)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .map(drop)
}

/// Removes the folders earlier updates downloaded their installers into; a running Drift means those have finished.
fn clear_installers(temp: &Path) {
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if folder && installer_folder(&entry.file_name().to_string_lossy()) && only_installers(&entry.path()) {
            std::fs::remove_dir_all(entry.path()).ok();
        }
    }
}

/// `Drift-{version}-updater-{six letters or digits}`, as 2.6 names them too, and nothing looser.
fn installer_folder(name: &str) -> bool {
    name.strip_prefix("Drift-")
        .and_then(|rest| rest.rsplit_once("-updater-"))
        .is_some_and(|(version, random)| {
            Version::parse(version).is_ok() && random.len() == 6 && random.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

fn only_installers(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries.into_iter().all(|entry| {
            entry.is_ok_and(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_file())
                    && entry.path().extension().is_some_and(|extension| extension == "exe")
            })
        })
    })
}

impl Shell {
    /// Looks for a newer version now and every few hours, while the setting has it.
    pub fn follow_updates(&self, cx: &Context<Self>) {
        let remote = self.host.remote.clone();
        cx.background_executor()
            .spawn(async { clear_installers(&std::env::temp_dir()) })
            .detach();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(wanted) = this.update(cx, |shell, _| !shell.prefs.updates_off && shell.host.update.is_none())
                else {
                    return;
                };
                if wanted {
                    let latest = remote.spawn(async { get(LATEST).await }).await;
                    match latest.and_then(|latest| newer(&latest, VERSION)) {
                        Ok(None) => {}
                        Ok(Some(release)) => {
                            this.update(cx, |shell, cx| shell.offer(release, cx)).ok();
                        }
                        Err(error) => eprintln!("drift: no word of updates: {error}"),
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
    }

    fn offer(&mut self, release: Release, cx: &mut Context<Self>) {
        self.host.update = Some(Offer {
            release,
            installing: false,
        });
        cx.notify();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(offer) = self.host.update.as_mut().filter(|offer| !offer.installing) else {
            return;
        };
        offer.installing = true;
        let fetched = self.host.remote.spawn(fetch(offer.release.clone()));
        cx.spawn(async move |this, cx| {
            let started = fetched
                .await
                .and_then(|installer| install(&installer).map_err(|error| error.to_string()));
            this.update(cx, |shell, cx| match started {
                Ok(()) => cx.quit(),
                Err(error) => {
                    if let Some(offer) = &mut shell.host.update {
                        offer.installing = false;
                    }
                    shell.fail_with(error, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The title bar's button for a newer version.
    pub fn render_update(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let offer = self.host.update.as_ref()?;
        let label = match offer.installing {
            true => t("settings.updates.action.installing").to_string(),
            false => t_with(
                "error.page.action.updateTo",
                &[("version", &offer.release.version.to_string())],
            ),
        };
        let button = div()
            .id("update")
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(24.))
            .ml(px(8.))
            .px(px(10.))
            .rounded_full()
            .border_1()
            .border_color(color::accent().opacity(0.4))
            .bg(color::accent().opacity(0.1))
            .text_size(text_px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color::accent())
            .child(label)
            .map(|button| match offer.installing {
                true => button.opacity(0.6),
                false => button
                    .cursor_pointer()
                    .hover(|button| button.bg(color::accent().opacity(0.2)))
                    .on_click(cx.listener(|shell, _, _, cx| shell.install_update(cx))),
            });
        Some(button.into_any_element())
    }

    #[cfg(feature = "snapshot")]
    pub fn stage_update(&mut self, cx: &mut Context<Self>) {
        let release = Release {
            version: Version::new(3, 0, 1),
            url: String::new(),
            signature: String::new(),
        };
        self.offer(release, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latest(version: &str, platform: &str) -> Vec<u8> {
        serde_json::json!({
            "version": version,
            "pub_date": "2026-12-23T00:00:00Z",
            "platforms": { platform: { "url": "https://example.com/setup.exe", "signature": "c2ln" } },
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn only_a_newer_version_for_this_computer_is_offered() {
        let offered = |version, platform| newer(&latest(version, platform), "3.0.0").unwrap();
        assert_eq!(offered("3.0.1", PLATFORM).unwrap().version, Version::new(3, 0, 1));
        assert_eq!(offered("3.0.0", PLATFORM), None);
        assert_eq!(offered("2.9.9", PLATFORM), None);
        assert_eq!(offered("3.0.0-beta.1", PLATFORM), None);
        assert_eq!(offered("3.1.0", "linux-x86_64"), None);
        assert!(newer(b"<html>", "3.0.0").is_err());
    }

    /// Signed with a key made for this test, as the release's key signs an installer.
    const TEST_KEY: &str = "RWS8X/E7Bd3sUwCtLTeWn8o09m2/tVLjwvxxD3ymgEjQgBxwp479ULWF";
    const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTOFgvRTdCZDNzVTBoVDQ3OGZZeW9RZThKNDhFajZvUXJCanRHcXE5dzJrR1lYZzM3bFRsNHgvMzV0dU1zbUM4eW1rT0FNSzJpRm9HK0J4eUM3WjhITWpxNUNNVkhCU3dzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4MDY0ODc4CWZpbGU6RHJpZnRfMy4wLjFfeDY0LXNldHVwLmV4ZQo0WHF2eGxEUXNYUE5OY0JXZWE0TjJuOVM2RlJOOFZ6a0oxL29FWXNpMk9lYnQzeTBQaVdYeUNuN2N2TGs0cHBaUWVqVWoxN0t4ei9hMVpIOCtKUStDQT09Cg==";

    #[test]
    fn an_installer_is_taken_only_as_the_version_it_was_signed_as() {
        let release = |version| Release {
            version,
            url: String::new(),
            signature: TEST_SIGNATURE.into(),
        };
        let signed = release(Version::new(3, 0, 1));
        assert_eq!(check(b"installer", &signed, TEST_KEY), Ok(()));
        assert!(check(b"another", &signed, TEST_KEY).is_err());
        assert!(check(b"installer", &signed, KEY).is_err());
        assert!(check(b"installer", &release(Version::new(3, 0, 2)), TEST_KEY).is_err());
    }

    #[test]
    fn only_finished_installers_are_cleared() {
        let temp = std::env::temp_dir().join(format!("drift-updates-{}", std::process::id()));
        let kept = [
            "Drift",
            "Other-1.0.0-updater-abcdef",
            "Drift-x-updater-abcdef",
            "Drift-2.2.1-updater-mine",
        ];
        for name in ["Drift-2.2.1-updater-9DLfhx", "Drift-2.2.1-updater-Notes1"]
            .iter()
            .chain(&kept)
        {
            std::fs::create_dir_all(temp.join(name)).unwrap();
            std::fs::write(temp.join(name).join("Drift-2.2.1-installer.exe"), "installer").unwrap();
        }
        std::fs::write(temp.join("Drift-2.2.1-updater-Notes1/notes.txt"), "someone's").unwrap();

        clear_installers(&temp);

        assert!(!temp.join("Drift-2.2.1-updater-9DLfhx").exists());
        assert!(temp.join("Drift-2.2.1-updater-Notes1/notes.txt").exists());
        assert!(kept.iter().all(|name| temp.join(name).exists()));
        std::fs::remove_dir_all(&temp).ok();
    }
}
