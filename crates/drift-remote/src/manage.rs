//! What this computer's own user can change. None of it is reachable through the gateway.

use std::sync::Arc;

use crate::{Prompt, RemoteAccess, RemoteError, RemoteStatus, auth};

impl RemoteAccess {
    /// Starts listening when Remote Access was left on; a failure stays in the status until it is tried again.
    pub async fn resume(self: &Arc<Self>) {
        let _transition = self.transition.lock().await;
        if self.enabled()
            && let Err(error) = self.start().await
        {
            self.config.lock().unwrap().error = Some(error.to_string());
        }
        self.changed();
    }

    /// Turns Remote Access on, and back off when it could not start listening.
    pub async fn enable(self: &Arc<Self>) -> Result<RemoteStatus, RemoteError> {
        let _transition = self.transition.lock().await;
        self.save_enabled(true)?;
        if let Err(error) = self.start().await {
            self.save_enabled(false)?;
            return Err(error);
        }

        Ok(self.status().await)
    }

    pub async fn disable(&self) -> Result<RemoteStatus, RemoteError> {
        let _transition = self.transition.lock().await;
        self.save_enabled(false)?;
        self.invalidate_streams();
        self.stop().await;

        Ok(self.status().await)
    }

    fn save_enabled(&self, enabled: bool) -> Result<(), RemoteError> {
        self.store.save_enabled(enabled)?;
        let mut config = self.config.lock().unwrap();
        config.enabled = enabled;
        config.error = None;

        Ok(())
    }

    /// The devices asking to connect that wait for an answer, oldest first.
    pub fn requests(&self) -> Vec<Prompt> {
        self.auth().prompts()
    }

    /// Accepts or declines a device asking to connect; false when it no longer waits.
    pub fn answer(&self, id: &str, accept: bool) -> bool {
        let answered = self.auth().answer(id, accept);
        self.requests_changed(false);

        answered
    }

    /// Turns the browser version on or off: its sign-in page, password sign-in, and every browser's session.
    pub async fn set_browser(&self, enabled: bool) -> Result<RemoteStatus, RemoteError> {
        self.switch_browser(enabled)?;

        Ok(self.status().await)
    }

    /// Turns reaching this computer through OpenTunnel on or off; setting the tunnel up goes on in the background.
    pub async fn set_tunnel(self: &Arc<Self>, enabled: bool) -> Result<RemoteStatus, RemoteError> {
        let _transition = self.transition.lock().await;
        self.switch_tunnel(enabled).await?;

        Ok(self.status().await)
    }

    /// Signs out one linked device, or all of them.
    pub async fn revoke(&self, id: Option<&str>) -> Result<RemoteStatus, RemoteError> {
        self.auth().revoke(id, &self.store)?;
        self.invalidate_streams();

        Ok(self.status().await)
    }

    /// Turns signing in with this username and password on, or signing in with a password off.
    pub async fn set_password(&self, credentials: Option<(String, String)>) -> Result<RemoteStatus, RemoteError> {
        let credentials = match credentials {
            Some((username, password)) => {
                auth::validate_credentials(&username, &password)?;
                let hash = tokio::task::spawn_blocking(move || auth::new_password_hash(&password)).await?;
                Some((username.trim().to_string(), hash))
            }
            None => None,
        };
        self.auth().set_password(credentials, &self.store)?;
        self.invalidate_streams();

        Ok(self.status().await)
    }
}
