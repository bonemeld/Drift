//! The routes only Settings asks.

use drift_engine::api::browser::{CredentialInput, EnginePath, WorkspaceBrowser};
use drift_engine::api::images::{ImageGenerationState, ImageKey};
use drift_engine::api::settings::EngineSettings;
use drift_engine::api::websearch::{FullKey, SearchKey, WebSearchState};
use drift_engine::browser::Kind;
use drift_engine::browser::engines::EngineStatus;
use drift_engine::browser::project::Credential;
use drift_engine::imagegen::ImageGeneration;
use drift_engine::websearch::{KeyCheck, WebSearch};

use super::{Client, Error, Method, encoded};

fn key_path(provider: &str, index: usize) -> String {
    format!("/websearch/keys?provider={}&index={index}", encoded(provider))
}

fn engine_path(kind: Kind, what: &str) -> String {
    let kind = match kind {
        Kind::Chrome => "chrome",
        Kind::Edge => "edge",
        Kind::Firefox => "firefox",
        Kind::Camoufox => "camoufox",
        Kind::Ie => "ie",
    };
    format!("/browser/engines/{kind}/{what}")
}

fn credential_path(workspace: &str, name: &str) -> String {
    format!(
        "/workspaces/{}/browser/credentials/{}",
        encoded(workspace),
        encoded(name)
    )
}

impl Client {
    pub async fn settings(&self) -> Result<EngineSettings, Error> {
        self.get("/settings".into()).await
    }

    /// Changes the settings `change` names; one it leaves out stays as it is.
    pub async fn put_settings(&self, change: &EngineSettings) -> Result<EngineSettings, Error> {
        self.put("/settings".into(), change).await
    }

    pub async fn web_search(&self) -> Result<WebSearchState, Error> {
        self.get("/websearch".into()).await
    }

    pub async fn put_web_search(&self, chosen: &WebSearch) -> Result<WebSearchState, Error> {
        self.put("/websearch".into(), chosen).await
    }

    pub async fn add_search_key(&self, key: &SearchKey) -> Result<WebSearchState, Error> {
        self.post("/websearch/keys".into(), key).await
    }

    /// A saved key in full.
    pub async fn search_key(&self, provider: &str, index: usize) -> Result<FullKey, Error> {
        self.get(key_path(provider, index)).await
    }

    pub async fn remove_search_key(&self, provider: &str, index: usize) -> Result<WebSearchState, Error> {
        self.send(Method::DELETE, key_path(provider, index), None).await
    }

    /// Asks every saved key's provider what it has left.
    pub async fn check_search_keys(&self) -> Result<Vec<KeyCheck>, Error> {
        self.post("/websearch/check".into(), &()).await
    }

    pub async fn image_generation(&self) -> Result<ImageGenerationState, Error> {
        self.get("/image-generation".into()).await
    }

    pub async fn put_image_generation(&self, chosen: &ImageGeneration) -> Result<ImageGenerationState, Error> {
        self.put("/image-generation".into(), chosen).await
    }

    /// Saves the key images are paid with; an empty one removes it.
    pub async fn set_image_key(&self, key: &ImageKey) -> Result<ImageGenerationState, Error> {
        self.put("/image-generation/keys".into(), key).await
    }

    pub async fn browser_engines(&self) -> Result<Vec<EngineStatus>, Error> {
        self.get("/browser/engines".into()).await
    }

    /// Starts fetching a browser; its progress is in [`Client::browser_engines`].
    pub async fn download_browser(&self, kind: Kind) -> Result<(), Error> {
        self.post(engine_path(kind, "download"), &()).await
    }

    /// Where a browser's program is; none goes back to finding it.
    pub async fn set_browser_path(&self, kind: Kind, path: Option<String>) -> Result<Vec<EngineStatus>, Error> {
        self.put(engine_path(kind, "path"), &EnginePath { path }).await
    }

    /// A workspace's `browser` section of drift.json, and the sign-ins stored for it.
    pub async fn workspace_browser(&self, workspace: &str) -> Result<WorkspaceBrowser, Error> {
        self.get(format!("/workspaces/{}/browser", encoded(workspace))).await
    }

    pub async fn save_browser_credential(
        &self,
        (workspace, name): (&str, &str),
        input: &CredentialInput,
    ) -> Result<Vec<Credential>, Error> {
        self.put(credential_path(workspace, name), input).await
    }

    pub async fn remove_browser_credential(&self, workspace: &str, name: &str) -> Result<Vec<Credential>, Error> {
        self.send(Method::DELETE, credential_path(workspace, name), None).await
    }
}
