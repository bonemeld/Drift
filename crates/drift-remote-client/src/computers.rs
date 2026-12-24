//! The PCs this device is linked with, kept in the app's private storage.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::pc::Endpoint;
use crate::tls::Trust;

/// One linked PC. Its certificate authority is its identity; its addresses are only where to look for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    /// The authority's SHA-256 as hex.
    pub id: String,
    pub name: String,
    /// On its networks, the last address that answered first.
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// Where it answers from anywhere, through OpenTunnel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<Tunnel>,
    /// This device's session on the PC.
    pub token: String,
}

/// The PC's name through the tunnel, and the SHA-256 of the key its certificate must carry, as hex.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tunnel {
    pub host: String,
    pub key: String,
}

/// Where a PC can be reached now, as it reports it to a device signed in to it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Reach {
    #[serde(default)]
    pub addresses: Vec<IpAddr>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub tunnel: Option<Tunnel>,
    #[serde(default)]
    pub mac: Option<String>,
}

impl Computer {
    pub fn fingerprint(&self) -> Option<crate::tls::Fingerprint> {
        drift_pairing::parse_fingerprint(&self.id)
    }

    /// Every way to reach it, its networks first, each with what the connection must trust.
    pub fn endpoints(&self) -> Vec<(Endpoint, Trust)> {
        let mut endpoints = Vec::new();
        if let Some(authority) = self.fingerprint() {
            for address in &self.addresses {
                let socket = std::net::SocketAddr::new(*address, self.port);
                endpoints.push((Endpoint::Lan(socket), Trust::Authority(authority)));
            }
        }
        let pinned = self.tunnel.as_ref().and_then(|tunnel| {
            let key = drift_pairing::parse_fingerprint(&tunnel.key)?;
            drift_pairing::valid_host(&tunnel.host).then(|| (Endpoint::Tunnel(tunnel.host.clone()), Trust::Key(key)))
        });
        endpoints.extend(pinned);

        endpoints
    }
}

/// Marks a token in the file that only the vault can read.
const SEALED: &str = "sealed:";

/// Where the device keeps secrets: what it seals only it can open again.
pub trait Vault: Send + Sync + 'static {
    fn seal(&self, secret: &str) -> Option<String>;

    /// None when it was sealed elsewhere, or the key is gone.
    fn open(&self, sealed: &str) -> Option<String>;
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Saved {
    computers: Vec<Computer>,
    active: Option<String>,
    /// Whether a desktop shows each computer as a tab at the top of its sidebar, for one-click switching.
    #[serde(default)]
    tabs: bool,
}

pub struct Computers {
    path: PathBuf,
    saved: Saved,
    vault: Option<Arc<dyn Vault>>,
    /// Each token as the file has it, by the token.
    sealed: HashMap<String, String>,
}

impl Computers {
    /// What was saved at `path`; nothing saved, or a file this build cannot read, is an empty list. With a `vault`
    /// the tokens are sealed in the file, those saved before there was one too. May block on it.
    pub fn load(path: PathBuf, vault: Option<Arc<dyn Vault>>) -> Self {
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut computers = Self {
            path,
            saved,
            vault,
            sealed: HashMap::new(),
        };
        if computers.unseal() {
            let _ = computers.save();
        }
        computers
    }

    /// Opens the tokens the file has sealed; whether it has any that should be and are not. One that cannot be opened
    /// is left empty, and its computer asks to be linked again.
    fn unseal(&mut self) -> bool {
        let Some(vault) = &self.vault else {
            return false;
        };
        let mut plain = false;
        for computer in &mut self.saved.computers {
            match computer.token.strip_prefix(SEALED) {
                Some(sealed) => {
                    let token = vault.open(sealed).unwrap_or_default();
                    let sealed = std::mem::replace(&mut computer.token, token.clone());
                    self.sealed.insert(token, sealed);
                }
                None => plain = true,
            }
        }
        plain
    }

    /// The list as the file is to have it.
    fn sealed(&mut self) -> std::io::Result<Saved> {
        let mut saved = self.saved.clone();
        let Some(vault) = &self.vault else {
            return Ok(saved);
        };
        for computer in &mut saved.computers {
            let sealed = match self.sealed.get(&computer.token) {
                Some(sealed) => sealed.clone(),
                None => {
                    let sealed = vault.seal(&computer.token);
                    let sealed = sealed.ok_or_else(|| std::io::Error::other("the session could not be sealed"))?;
                    let sealed = format!("{SEALED}{sealed}");
                    self.sealed.insert(computer.token.clone(), sealed.clone());
                    sealed
                }
            };
            computer.token = sealed;
        }
        Ok(saved)
    }

    pub fn list(&self) -> &[Computer] {
        &self.saved.computers
    }

    pub fn get(&self, id: &str) -> Option<&Computer> {
        self.saved.computers.iter().find(|computer| computer.id == id)
    }

    pub fn active(&self) -> Option<&Computer> {
        self.get(self.saved.active.as_deref()?)
    }

    pub fn set_active(&mut self, id: Option<&str>) -> std::io::Result<()> {
        self.saved.active = id.map(str::to_string);
        self.save()
    }

    pub fn tabs(&self) -> bool {
        self.saved.tabs
    }

    pub fn set_tabs(&mut self, on: bool) -> std::io::Result<()> {
        self.saved.tabs = on;
        self.save()
    }

    /// Adds a PC, or replaces it when linked again: its new token, plus any address it offers now.
    pub fn upsert(&mut self, mut computer: Computer) -> std::io::Result<()> {
        if let Some(index) = self.saved.computers.iter().position(|known| known.id == computer.id) {
            let old = self.saved.computers.remove(index);
            for address in old.addresses {
                if !computer.addresses.contains(&address) {
                    computer.addresses.push(address);
                }
            }
            computer.mac = computer.mac.or(old.mac);
            computer.tunnel = computer.tunnel.or(old.tunnel);
        }

        self.saved.computers.push(computer);
        self.save()
    }

    /// Takes what the PC reports over a connection that trusted it: its addresses now, with the one that answered
    /// first, and its tunnel, which it may have turned on or off since this device last looked.
    pub fn refresh(&mut self, id: &str, answered: &Endpoint, reach: Reach) -> std::io::Result<()> {
        let Some(computer) = self.saved.computers.iter_mut().find(|computer| computer.id == id) else {
            return Ok(());
        };

        let mut addresses = reach.addresses;
        if let Endpoint::Lan(socket) = answered {
            addresses.retain(|address| *address != socket.ip());
            addresses.insert(0, socket.ip());
        }
        let refreshed = Computer {
            addresses: if addresses.is_empty() {
                computer.addresses.clone()
            } else {
                addresses
            },
            port: reach.port.unwrap_or(computer.port),
            mac: reach.mac.or(computer.mac.clone()),
            tunnel: reach.tunnel,
            ..computer.clone()
        };
        if *computer == refreshed {
            return Ok(());
        }

        *computer = refreshed;
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> std::io::Result<()> {
        self.saved.computers.retain(|computer| computer.id != id);
        if self.saved.active.as_deref() == Some(id) {
            self.saved.active = None;
        }

        self.save()
    }

    fn save(&mut self) -> std::io::Result<()> {
        if let Some(directory) = self.path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let bytes = serde_json::to_vec_pretty(&self.sealed()?).map_err(std::io::Error::other)?;
        let staged = self.path.with_extension("json.new");
        std::fs::write(&staged, bytes)?;

        std::fs::rename(staged, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer(id: &str, addresses: &[&str]) -> Computer {
        Computer {
            id: id.into(),
            name: format!("PC {id}"),
            addresses: addresses.iter().map(|address| address.parse().unwrap()).collect(),
            port: 41718,
            mac: None,
            tunnel: None,
            token: format!("token {id}"),
        }
    }

    fn tunnel() -> Tunnel {
        Tunnel {
            host: "k2v7qxmd4hzt6wnc.x3fp8rk2mq7a.opentunnel.xyz".into(),
            key: "5a".repeat(32),
        }
    }

    #[test]
    fn linking_again_keeps_known_addresses_and_the_list_survives_a_restart() {
        let path = crate::test_dir().join(format!("drift-computers-{}.json", std::process::id()));
        let mut computers = Computers::load(path.clone(), None);
        computers.upsert(computer("aa", &["192.168.1.20"])).unwrap();
        computers.upsert(computer("bb", &["10.0.0.5"])).unwrap();
        computers.set_active(Some("aa")).unwrap();
        assert!(!computers.tabs(), "the sidebar shows no tabs until they are turned on");
        computers.set_tabs(true).unwrap();

        let mut relinked = computer("aa", &["100.101.2.3"]);
        relinked.token = "fresh".into();
        relinked.tunnel = Some(tunnel());
        computers.upsert(relinked).unwrap();

        let reloaded = Computers::load(path.clone(), None);
        assert!(reloaded.tabs());
        let active = reloaded.active().unwrap();
        assert_eq!(active.token, "fresh");
        assert_eq!(active.tunnel, Some(tunnel()));
        assert_eq!(
            active.addresses,
            [
                "100.101.2.3".parse::<IpAddr>().unwrap(),
                "192.168.1.20".parse().unwrap()
            ]
        );
        assert_eq!(reloaded.list().len(), 2);

        let mut computers = reloaded;
        computers.remove("aa").unwrap();
        assert!(computers.active().is_none());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn what_the_pc_reports_replaces_its_addresses_and_tunnel_with_the_answering_address_first() {
        let path = crate::test_dir().join(format!("drift-refresh-{}.json", std::process::id()));
        let mut computers = Computers::load(path.clone(), None);
        let mut known = computer("aa", &["192.168.1.20", "10.9.9.9"]);
        known.tunnel = Some(tunnel());
        computers.upsert(known).unwrap();

        let answered = Endpoint::Lan("100.101.2.3:41718".parse().unwrap());
        let reach = Reach {
            addresses: vec!["192.168.1.31".parse().unwrap(), "100.101.2.3".parse().unwrap()],
            port: Some(41718),
            tunnel: None,
            mac: None,
        };
        computers.refresh("aa", &answered, reach).unwrap();

        let refreshed = Computers::load(path.clone(), None).get("aa").unwrap().clone();
        assert_eq!(
            refreshed.addresses,
            [
                "100.101.2.3".parse::<IpAddr>().unwrap(),
                "192.168.1.31".parse().unwrap()
            ]
        );
        assert_eq!(refreshed.tunnel, None, "the PC turned its tunnel off");

        computers
            .refresh(
                "aa",
                &Endpoint::Tunnel(tunnel().host),
                Reach {
                    tunnel: Some(tunnel()),
                    ..Reach::default()
                },
            )
            .unwrap();
        let away = computers.get("aa").unwrap();
        assert_eq!(
            away.addresses.len(),
            2,
            "a report without addresses keeps the known ones"
        );
        assert_eq!(away.tunnel, Some(tunnel()));
        std::fs::remove_file(path).ok();
    }

    /// Seals by turning a secret around, and opens only what it sealed.
    struct Turned;

    impl Vault for Turned {
        fn seal(&self, secret: &str) -> Option<String> {
            Some(format!("t{}", secret.chars().rev().collect::<String>()))
        }

        fn open(&self, sealed: &str) -> Option<String> {
            Some(sealed.strip_prefix('t')?.chars().rev().collect())
        }
    }

    #[test]
    fn a_vault_keeps_the_tokens_out_of_the_file() {
        let path = crate::test_dir().join(format!("drift-sealed-{}.json", std::process::id()));
        let file = || std::fs::read_to_string(&path).unwrap();
        let token = |computers: &Computers| computers.get("aa").unwrap().token.clone();
        let mut open = Computers::load(path.clone(), None);
        open.upsert(computer("aa", &["10.0.0.5"])).unwrap();
        assert!(file().contains("token aa"));

        let sealed = Computers::load(path.clone(), Some(Arc::new(Turned)));
        assert_eq!(token(&sealed), "token aa");
        assert!(!file().contains("token aa"));

        let again = Computers::load(path.clone(), Some(Arc::new(Turned)));
        assert_eq!(token(&again), "token aa");

        std::fs::write(&path, file().replace("sealed:t", "sealed:x")).unwrap();
        let mut elsewhere = Computers::load(path.clone(), Some(Arc::new(Turned)));
        assert_eq!(token(&elsewhere), "", "a token this device cannot open is not used");
        elsewhere.set_active(Some("aa")).unwrap();
        assert!(file().contains("sealed:x"));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn endpoints_try_the_networks_first_and_pin_the_tunnel_to_its_key() {
        let mut linked = computer(&"ab".repeat(32), &["192.168.1.20"]);
        linked.tunnel = Some(tunnel());
        let endpoints = linked.endpoints();

        assert_eq!(endpoints.len(), 2);
        assert_eq!(endpoints[0].0, Endpoint::Lan("192.168.1.20:41718".parse().unwrap()));
        assert_eq!(endpoints[0].1, Trust::Authority([0xab; 32]));
        assert_eq!(endpoints[1].0, Endpoint::Tunnel(tunnel().host));
        assert_eq!(endpoints[1].1, Trust::Key([0x5a; 32]));

        linked.tunnel = Some(Tunnel {
            host: "evil.example/steal".into(),
            key: "5a".repeat(32),
        });
        assert_eq!(linked.endpoints().len(), 1, "a damaged tunnel is never tried");
    }
}
