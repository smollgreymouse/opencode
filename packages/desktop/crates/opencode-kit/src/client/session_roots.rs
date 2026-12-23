use super::{Server, encode_component};
use crate::wire_error::{WireError, WireKind};

impl Server {
    /// The session's effective main and reference roots plus session worktree history.
    pub async fn session_roots(&self, session: &str) -> Result<crate::references::SessionRootList, WireError> {
        let path = format!("/api/experimental/session-root/{}", encode_component(session));
        let bytes = self.get_bytes(&path).await?;
        crate::references::parse_session_roots_bytes(&bytes)
            .map_err(|error| WireError::new("GET", &path, WireKind::Shape(error)))
    }

    /// Selects a worktree directory for an extra root. Main roots use `move_session` instead.
    pub async fn session_root_switch(
        &self,
        session: &str,
        root_id: &str,
        directory: &str,
    ) -> Result<crate::references::SessionRootList, WireError> {
        let path = format!("/api/experimental/session-root/{}/switch", encode_component(session));
        let value = self
            .write("POST", &path, Some(serde_json::json!({ "rootID": root_id, "directory": directory })))
            .await?;
        crate::references::parse_session_roots_value(&value)
            .map_err(|error| WireError::new("POST", &path, WireKind::Shape(error)))
    }
}
