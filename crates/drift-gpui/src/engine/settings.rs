//! The routes only Settings asks.

use drift_engine::api::browser::{CredentialInput, EnginePath, WorkspaceBrowser};
use drift_engine::api::bundles::{BundleEnabled, PartSwitch};
use drift_engine::api::images::{BlobImage, ImageGenerationState, ImageKey};
use drift_engine::api::lsp::{LspEnabled, LspServer};
use drift_engine::api::mcp::{EnabledBody, RenameBody, SavedValue, SignInPage};
use drift_engine::api::prompts::{BasePrompts, PromptBody};
use drift_engine::api::settings::{EngineSettings, PluginConfig, PluginEnabled, SkillEnabled, ToolName};
use drift_engine::api::websearch::{FullKey, SearchKey, WebSearchState};
use drift_engine::browser::Kind;
use drift_engine::browser::engines::EngineStatus;
use drift_engine::browser::project::Credential;
use drift_engine::config::agent_files::NewAgent;
use drift_engine::config::bundles::{Bundle, InstallBundle};
use drift_engine::config::overrides::SavedOverrides;
use drift_engine::config::plugins::Install;
use drift_engine::config::registry::PluginRegistry;
use drift_engine::config::skills::{InstallPack, Pack, UserSkill};
use drift_engine::config::sources::SourceInput;
use drift_engine::hook::PluginInfo;
use drift_engine::imagegen::ImageGeneration;
use drift_engine::lsp::LspStatus;
use drift_engine::mcp::directory::{Directory, DirectoryServer, Searched};
use drift_engine::mcp::{ServerConfigInput, ServerStatus};
use drift_engine::permission::{Grant, Rule};
use drift_engine::storage::Storage;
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

fn mcp_path(name: &str, what: &str, workspace: Option<&str>) -> String {
    let here = workspace.map_or_else(String::new, |id| format!("?workspace={}", encoded(id)));
    format!("/mcp/{}/{what}{here}", encoded(name))
}

fn agent_path(name: &str, what: &str) -> String {
    format!("/agents/{}{what}", encoded(name))
}

fn grants_path(workspace: &str) -> String {
    format!("/workspaces/{}/permission-grants", encoded(workspace))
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

    /// Replaces the user's registries, with any new tokens.
    pub async fn put_registry_sources(&self, sources: &[SourceInput]) -> Result<EngineSettings, Error> {
        let change = serde_json::json!({ "registrySources": sources });
        self.put("/settings".into(), &change).await
    }

    /// What the user's sources and Drift's own registry offer; `fresh` reads them all again.
    pub async fn plugin_registry(&self, fresh: bool) -> Result<PluginRegistry, Error> {
        self.get(format!("/registries/plugins?fresh={fresh}")).await
    }

    /// The MCP servers the user's sources list, then GitHub's most popular; `fresh` reads them all again.
    pub async fn mcp_directory(&self, fresh: bool) -> Result<Directory, Error> {
        self.get(format!("/registries/mcp?fresh={fresh}")).await
    }

    /// What a public registry finds for `query`.
    pub async fn search_mcp_directory(&self, registry: Searched, query: &str) -> Result<Vec<DirectoryServer>, Error> {
        let registry = match registry {
            Searched::Github => "github",
            Searched::Official => "official",
        };
        let query = encoded(query);
        self.get(format!("/registries/mcp/search?registry={registry}&query={query}"))
            .await
    }

    /// A logo a registry names.
    pub async fn picture(&self, url: &str) -> Result<BlobImage, Error> {
        self.get(format!("/pictures?url={}", encoded(url))).await
    }

    /// Every skill there is, with `workspace`'s own.
    pub async fn skills(&self, workspace: Option<&str>) -> Result<Vec<UserSkill>, Error> {
        let query = workspace.map_or_else(String::new, |id| format!("?workspace={}", encoded(id)));
        self.get(format!("/skills{query}")).await
    }

    pub async fn enable_skill(&self, skill: &SkillEnabled) -> Result<Vec<UserSkill>, Error> {
        self.put("/skills/enabled".into(), skill).await
    }

    pub async fn skill_packs(&self) -> Result<Vec<Pack>, Error> {
        self.get("/skills/packs".into()).await
    }

    pub async fn install_skill_pack(&self, pack: &InstallPack) -> Result<Vec<Pack>, Error> {
        self.post("/skills/packs".into(), pack).await
    }

    pub async fn remove_skill_pack(&self, id: &str) -> Result<Vec<Pack>, Error> {
        self.send(Method::DELETE, format!("/skills/packs?id={}", encoded(id)), None)
            .await
    }

    pub async fn bundles(&self) -> Result<Vec<Bundle>, Error> {
        self.get("/bundles".into()).await
    }

    /// Installs a bundle, or one already here again.
    pub async fn install_bundle(&self, bundle: &InstallBundle) -> Result<Vec<Bundle>, Error> {
        self.post("/bundles".into(), bundle).await
    }

    pub async fn remove_bundle(&self, id: &str) -> Result<Vec<Bundle>, Error> {
        self.send(Method::DELETE, format!("/bundles?id={}", encoded(id)), None)
            .await
    }

    pub async fn enable_bundle(&self, bundle: &BundleEnabled) -> Result<Vec<Bundle>, Error> {
        self.put("/bundles/enabled".into(), bundle).await
    }

    pub async fn enable_bundle_part(&self, part: &PartSwitch) -> Result<Vec<Bundle>, Error> {
        self.put("/bundles/parts".into(), part).await
    }

    pub async fn plugins(&self) -> Result<Vec<PluginInfo>, Error> {
        self.get("/plugins".into()).await
    }

    /// Reads drift.json again and loads every plugin afresh.
    pub async fn reload_plugins(&self) -> Result<Vec<PluginInfo>, Error> {
        self.post("/plugins/reload".into(), &()).await
    }

    pub async fn install_plugin(&self, plugin: &Install) -> Result<Vec<PluginInfo>, Error> {
        self.post("/plugins/install".into(), plugin).await
    }

    pub async fn remove_plugin(&self, path: &str) -> Result<Vec<PluginInfo>, Error> {
        self.send(Method::DELETE, format!("/plugins?path={}", encoded(path)), None)
            .await
    }

    pub async fn configure_plugin(&self, plugin: &PluginConfig) -> Result<Vec<PluginInfo>, Error> {
        self.put("/plugins/config".into(), plugin).await
    }

    pub async fn enable_plugin(&self, plugin: &PluginEnabled) -> Result<Vec<PluginInfo>, Error> {
        self.put("/plugins/enabled".into(), plugin).await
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

    pub async fn base_prompts(&self) -> Result<BasePrompts, Error> {
        self.get("/prompts".into()).await
    }

    pub async fn save_base_prompt(&self, id: &str, text: String) -> Result<BasePrompts, Error> {
        self.put(format!("/prompts/{}", encoded(id)), &PromptBody { text })
            .await
    }

    /// Goes back to Drift's own text.
    pub async fn reset_base_prompt(&self, id: &str) -> Result<BasePrompts, Error> {
        self.send(Method::DELETE, format!("/prompts/{}", encoded(id)), None)
            .await
    }

    /// What Settings changed on each agent, by name.
    pub async fn agent_overrides(&self) -> Result<SavedOverrides, Error> {
        self.get("/agents/overrides".into()).await
    }

    /// Replaces everything changed on an agent.
    pub async fn save_agent_override(&self, name: &str, changes: &serde_json::Value) -> Result<SavedOverrides, Error> {
        self.put(agent_path(name, "/override"), changes).await
    }

    pub async fn reset_agent_override(&self, name: &str) -> Result<SavedOverrides, Error> {
        self.send(Method::DELETE, agent_path(name, "/override"), None).await
    }

    /// Writes a new agent's file.
    pub async fn create_agent(&self, agent: &NewAgent) -> Result<(), Error> {
        self.post("/agents".into(), agent).await
    }

    /// Turns an agent off in every workspace, with a file that says so.
    pub async fn disable_agent(&self, name: &str) -> Result<(), Error> {
        self.post(agent_path(name, "/disable"), &()).await
    }

    /// Deletes the user's file for an agent, whether it defines it or turns it off.
    pub async fn delete_agent_file(&self, name: &str) -> Result<(), Error> {
        self.send(Method::DELETE, agent_path(name, ""), None).await
    }

    /// Every tool an agent could be given, with the workspace's servers' own.
    pub async fn tool_names(&self, workspace: Option<&str>) -> Result<Vec<ToolName>, Error> {
        let query = workspace.map_or_else(String::new, |id| format!("?workspace={}", encoded(id)));
        self.get(format!("/tools{query}")).await
    }

    /// The rules every workspace follows, in the order they are checked.
    pub async fn permission_rules(&self) -> Result<Vec<Rule>, Error> {
        self.get("/permission-rules".into()).await
    }

    /// Replaces the whole list; one that could never match is refused.
    pub async fn save_permission_rules(&self, rules: &[Rule]) -> Result<Vec<Rule>, Error> {
        self.put("/permission-rules".into(), &rules).await
    }

    /// What a workspace always allows.
    pub async fn permission_grants(&self, workspace: &str) -> Result<Vec<Grant>, Error> {
        self.get(grants_path(workspace)).await
    }

    /// Takes one grant back, or every one when none is named, and reads what is left.
    pub async fn revoke_grant(&self, workspace: &str, grant: Option<&Grant>) -> Result<Vec<Grant>, Error> {
        let path = grants_path(workspace);
        match grant {
            Some(grant) => self.post::<()>(format!("{path}/revoke"), grant).await?,
            None => self.send::<()>(Method::DELETE, path, None).await?,
        }
        self.permission_grants(workspace).await
    }

    /// What Drift keeps on disk.
    pub async fn storage(&self) -> Result<Storage, Error> {
        self.get("/storage".into()).await
    }

    /// Removes what nothing needs any more, and says what is left.
    pub async fn clean_storage(&self) -> Result<Storage, Error> {
        self.post("/storage/clean".into(), &()).await
    }

    /// Gives the database's free space back to the disk, and says what is left.
    pub async fn compact_storage(&self) -> Result<Storage, Error> {
        self.post("/storage/compact".into(), &()).await
    }

    /// Every language server Drift could use, with the workspace's own.
    pub async fn language_servers(&self, workspace: Option<&str>) -> Result<Vec<LspStatus>, Error> {
        let query = workspace.map_or_else(String::new, |id| format!("?workspace={}", encoded(id)));
        self.get(format!("/lsp{query}")).await
    }

    /// Starts a server, waits for it to answer and stops it.
    pub async fn check_language_server(&self, server: &LspServer) -> Result<Vec<LspStatus>, Error> {
        self.post("/lsp/check".into(), server).await
    }

    pub async fn install_language_server(&self, server: &LspServer) -> Result<Vec<LspStatus>, Error> {
        self.post("/lsp/install".into(), server).await
    }

    pub async fn enable_language_server(&self, server: &LspEnabled) -> Result<Vec<LspStatus>, Error> {
        self.put("/lsp/enabled".into(), server).await
    }

    pub async fn mcp_servers(&self) -> Result<Vec<ServerStatus>, Error> {
        self.get("/mcp".into()).await
    }

    /// Saves a server and connects it: whether it is new, whether read-only agents may use it, and the open workspace.
    pub async fn save_mcp(
        &self,
        name: &str,
        config: &ServerConfigInput,
        (create, trusted, workspace): (bool, bool, Option<&str>),
    ) -> Result<ServerStatus, Error> {
        let here = workspace.map_or_else(String::new, |id| format!("&workspace={}", encoded(id)));
        let query = format!("?create={create}&readOnlyTrusted={trusted}{here}");
        self.put(format!("/mcp/{}{query}", encoded(name)), config).await
    }

    pub async fn rename_mcp(&self, name: &str, to: &str, workspace: Option<&str>) -> Result<ServerStatus, Error> {
        let body = RenameBody { to: to.to_string() };
        self.post(mcp_path(name, "rename", workspace), &body).await
    }

    pub async fn remove_mcp(&self, name: &str) -> Result<(), Error> {
        self.send(Method::DELETE, format!("/mcp/{}", encoded(name)), None).await
    }

    /// Turns a server on or off in `workspace`, or with none, connects or disconnects it.
    pub async fn connect_mcp(&self, name: &str, on: bool, workspace: Option<&str>) -> Result<ServerStatus, Error> {
        let what = if on { "connect" } else { "disconnect" };
        self.post(mcp_path(name, what, workspace), &()).await
    }

    pub async fn enable_mcp(&self, name: &str, enabled: bool, workspace: Option<&str>) -> Result<ServerStatus, Error> {
        self.put(mcp_path(name, "enabled", workspace), &EnabledBody { enabled })
            .await
    }

    /// The page to sign in on; the server connects once the browser is done with it.
    pub async fn sign_in_mcp(&self, name: &str) -> Result<SignInPage, Error> {
        self.post(mcp_path(name, "signin", None), &()).await
    }

    pub async fn sign_out_mcp(&self, name: &str) -> Result<ServerStatus, Error> {
        self.send(Method::DELETE, mcp_path(name, "signin", None), None).await
    }

    /// The saved value of one of a server's environment variables or headers.
    pub async fn mcp_saved_value(&self, name: &str, key: &str) -> Result<SavedValue, Error> {
        self.get(format!("/mcp/{}/values/{}", encoded(name), encoded(key)))
            .await
    }
}
