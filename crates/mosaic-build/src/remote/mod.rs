//! Remote builds use the existing local backend on a trusted Linux server.
mod client;
mod manifest;
pub mod server;

pub use client::{RemoteClient, RemoteServerError, new_id, project_id};
pub use manifest::input_manifest;

use crate::{BuildEvent, BuildKind};
use anyhow::{Result, ensure};
use mosaic_project::Selection;
use serde::{Deserialize, Serialize};

pub const MAX_RPC_BYTES: usize = 16 * 1024 * 1024;

pub fn validate_id(id: &str) -> Result<()> {
    ensure!(
        id.len() == 32
            && id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "invalid remote project or job ID"
    );
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobId {
    pub project: String,
    pub job: String,
}

impl JobId {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.project)?;
        validate_id(&self.job)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteAction {
    Image,
    Sdk,
    ImageAndSdk,
    Rebuild,
    CleanSelected,
    CleanProject,
    ValidateLayers,
}

impl RemoteAction {
    pub fn kind(self) -> BuildKind {
        match self {
            Self::Sdk => BuildKind::Sdk,
            Self::ImageAndSdk => BuildKind::ImageAndSdk,
            _ => BuildKind::Image,
        }
    }

    pub fn is_cleanup(self) -> bool {
        matches!(self, Self::CleanSelected | Self::CleanProject)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobRequest {
    pub id: JobId,
    pub action: RemoteAction,
    pub selection: Selection,
    pub jobs: Option<usize>,
    #[serde(default, skip_serializing_if = "crate::BuildMirrors::is_empty")]
    pub mirrors: crate::BuildMirrors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Success,
    Failed,
    Cancelled,
    Interrupted,
}

impl JobState {
    pub fn terminal(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSnapshot {
    pub state: JobState,
    pub events: Vec<BuildEvent>,
    pub next_cursor: u64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEntry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub mode: u32,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputManifest {
    pub entries: Vec<InputEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Preflight,
    Prepare {
        request: JobRequest,
        manifest: InputManifest,
    },
    PrepareValidation {
        request: JobRequest,
        manifest: InputManifest,
        sources: Vec<mosaic_project::managed_layers::ManagedSource>,
    },
    Submit {
        job: JobId,
    },
    Status {
        job: JobId,
        cursor: u64,
    },
    Cancel {
        job: JobId,
        force: bool,
    },
    Artifacts {
        job: JobId,
    },
    DeleteArtifacts {
        job: JobId,
    },
}

/// Every SSH request identifies the release that produced its protocol.
#[derive(Debug, Serialize, Deserialize)]
pub struct RpcRequest {
    pub release: String,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Ready {
        release: String,
    },
    Prepared {
        path: String,
    },
    Accepted,
    Status {
        snapshot: JobSnapshot,
    },
    Artifacts {
        path: String,
        manifest: InputManifest,
        request: Box<JobRequest>,
        targets: Vec<String>,
    },
    Ok,
    Error {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_cannot_escape_server_namespace() {
        assert!(validate_id("0123456789abcdef0123456789abcdef").is_ok());
        for id in [
            "../../root",
            "../",
            "",
            "ABCDEF0123456789ABCDEF0123456789",
            "0123456789abcdef0123456789abcde/",
        ] {
            assert!(validate_id(id).is_err());
        }
    }

    #[test]
    fn typed_events_round_trip() {
        let response = Response::Status {
            snapshot: JobSnapshot {
                state: JobState::Running,
                events: vec![BuildEvent::Progress {
                    phase: "building".into(),
                    percent: Some(10),
                }],
                next_cursor: 1,
                message: None,
            },
        };
        let bytes = serde_json::to_vec(&response).unwrap();
        let decoded: Response = serde_json::from_slice(&bytes).unwrap();
        assert!(
            matches!(decoded, Response::Status { snapshot } if snapshot.next_cursor == 1 && !snapshot.state.terminal())
        );
    }
}
