//! Fetches the registries. GitHub's holds over a thousand servers with their readmes in, so only its most popular are
//! read before a search, and a search asks it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Directory, DirectoryServer, Searched, parse, rank};
use crate::Engine;
use crate::config::registry::{RegistryFailure, public_source};
use crate::config::sources::RegistryKind;

const GITHUB: &str = "https://api.mcp.github.com/v0.1/servers?limit=100";
const OFFICIAL: &str = "https://registry.modelcontextprotocol.io/v0.1/servers?limit=50&version=latest";
const KEPT: Duration = Duration::from_secs(6 * 60 * 60);
const PATIENCE: Duration = Duration::from_secs(40);
/// A shorter search matches nearly everything.
const SHORTEST: usize = 2;

/// GitHub's most popular servers, kept for six hours.
#[derive(Default)]
pub struct Popular(Mutex<Option<(Instant, Vec<DirectoryServer>)>>);

impl Popular {
    fn kept(&self) -> Option<Vec<DirectoryServer>> {
        let held = self.0.lock().unwrap();
        held.as_ref()
            .filter(|(at, _)| at.elapsed() < KEPT)
            .map(|(_, servers)| servers.clone())
    }
}

impl Engine {
    async fn mcp_page(&self, url: String) -> Result<Vec<DirectoryServer>, String> {
        let (fetcher, source) = (self.fetcher(), public_source("", url, RegistryKind::Mcp));
        let document = tokio::time::timeout(PATIENCE, fetcher.document(&source)).await;
        let document: Value = document
            .map_err(|_| "it took too long to answer")?
            .map_err(|error| error.to_string())?;
        parse::servers(&document).map_err(str::to_string)
    }

    async fn popular_mcp(&self, fresh: bool) -> Result<Vec<DirectoryServer>, String> {
        if let Some(kept) = self.popular_mcp.kept().filter(|_| !fresh) {
            return Ok(kept);
        }
        let mut servers = self.mcp_page(GITHUB.into()).await?;
        rank(&mut servers, "");
        *self.popular_mcp.0.lock().unwrap() = Some((Instant::now(), servers.clone()));
        Ok(servers)
    }

    /// Everything the user's MCP sources list, then GitHub's most popular; `fresh` reads them all again.
    pub async fn mcp_directory(&self, fresh: bool) -> Directory {
        let mut sources = self.registry_sources();
        sources.retain(|source| source.kind == RegistryKind::Mcp);
        let documents = sources.iter().map(|source| self.registry_document(source, fresh));
        let (documents, popular) =
            futures_util::join!(futures_util::future::join_all(documents), self.popular_mcp(fresh));

        let mut directory = Directory::default();
        let own = sources.iter().zip(documents).map(|(source, document)| {
            let servers = document.and_then(|document| parse::servers(&document).map_err(str::to_string));
            let servers = servers.map(|mut servers| {
                servers
                    .iter_mut()
                    .for_each(|server| server.source_name = Some(source.name.clone()));
                servers
            });
            (source.name.clone(), servers)
        });
        for (name, servers) in own.chain([("GitHub".to_string(), popular)]) {
            match servers {
                Ok(servers) => directory.servers.extend(servers),
                Err(error) => directory.failures.push(RegistryFailure { name, error }),
            }
        }
        directory
    }

    /// What a public registry finds for `query`, best first; nothing for one too short to mean anything.
    pub async fn search_mcp(&self, registry: Searched, query: &str) -> Result<Vec<DirectoryServer>, String> {
        let query = query.trim();
        if query.chars().count() < SHORTEST {
            return Ok(Vec::new());
        }
        let base = match registry {
            Searched::Github => GITHUB,
            Searched::Official => OFFICIAL,
        };
        let words = percent_encoding::utf8_percent_encode(query, percent_encoding::NON_ALPHANUMERIC);
        let mut servers = self.mcp_page(format!("{base}&search={words}")).await?;
        rank(&mut servers, query);
        Ok(servers)
    }
}
