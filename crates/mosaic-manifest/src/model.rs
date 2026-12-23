use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub(crate) raw: Value,
    pub(crate) manifest_path: PathBuf,
    pub(crate) schema_version: u64,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) enabled: bool,
    pub(crate) include_in_prod: bool,
    pub(crate) license: String,
    pub(crate) license_file: PathBuf,
    pub(crate) app: Option<Application>,
    pub(crate) draft: bool,
    pub(crate) service_refs: Vec<ServiceRef>,
    pub(crate) services: Vec<Service>,
    pub(crate) profiles: BTreeMap<String, Profile>,
}

impl Manifest {
    /// Original manifest data, including bundle-relative paths and omitted defaults.
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    pub fn manifest_path(&self) -> &Path {
        &self.manifest_path
    }

    pub fn schema_version(&self) -> u64 {
        self.schema_version
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn include_in_prod(&self) -> bool {
        self.include_in_prod
    }

    pub fn license(&self) -> &str {
        &self.license
    }

    pub fn license_file(&self) -> &Path {
        &self.license_file
    }

    /// Application for bundles that contain one
    pub fn application(&self) -> Option<&Application> {
        self.app.as_ref()
    }

    /// Legacy access for callers that require an application
    pub fn app(&self) -> &Application {
        self.app.as_ref().expect("bundle has no application")
    }

    pub fn is_draft(&self) -> bool {
        self.draft
    }

    pub fn service_refs(&self) -> &[ServiceRef] {
        &self.service_refs
    }

    pub fn services(&self) -> &[Service] {
        &self.services
    }

    pub fn profiles(&self) -> &BTreeMap<String, Profile> {
        &self.profiles
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServiceRef {
    pub(crate) bundle: String,
    pub(crate) service: String,
}

impl ServiceRef {
    pub fn bundle(&self) -> &str {
        &self.bundle
    }
    pub fn service(&self) -> &str {
        &self.service
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Application {
    pub(crate) source_dir: PathBuf,
    pub(crate) ui_toolkit: UiToolkit,
    pub(crate) executable: String,
    pub(crate) arguments: Vec<String>,
    pub(crate) build_dependencies: Vec<String>,
    pub(crate) runtime_dependencies: Vec<String>,
}

impl Application {
    pub fn source_dir(&self) -> &Path {
        &self.source_dir
    }

    pub fn ui_toolkit(&self) -> UiToolkit {
        self.ui_toolkit
    }

    pub fn executable(&self) -> &str {
        &self.executable
    }

    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    pub fn build_dependencies(&self) -> &[String] {
        &self.build_dependencies
    }

    pub fn runtime_dependencies(&self) -> &[String] {
        &self.runtime_dependencies
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub(crate) id: String,
    pub(crate) source_dir: PathBuf,
    pub(crate) unit: Vec<PathBuf>,
    pub(crate) start: Start,
    pub(crate) qt: bool,
    pub(crate) notifications: bool,
    pub(crate) build_system: BuildSystem,
    pub(crate) crates: Vec<Crate>,
    pub(crate) build_dependencies: Vec<String>,
    pub(crate) runtime_dependencies: Vec<String>,
}

impl Service {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn source_dir(&self) -> &Path {
        &self.source_dir
    }

    pub fn unit(&self) -> &[PathBuf] {
        &self.unit
    }

    pub fn start(&self) -> Start {
        self.start
    }

    pub fn qt(&self) -> bool {
        self.qt
    }

    pub fn notifications(&self) -> bool {
        self.notifications
    }

    pub fn build_system(&self) -> BuildSystem {
        self.build_system
    }

    pub fn crates(&self) -> &[Crate] {
        &self.crates
    }

    pub fn build_dependencies(&self) -> &[String] {
        &self.build_dependencies
    }

    pub fn runtime_dependencies(&self) -> &[String] {
        &self.runtime_dependencies
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Crate {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) checksum: String,
}

impl Crate {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn checksum(&self) -> &str {
        &self.checksum
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub(crate) settings: Map<String, Value>,
}

impl Profile {
    pub fn settings(&self) -> &Map<String, Value> {
        &self.settings
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildSystem {
    Cmake,
    Cargo,
    Python,
}

impl BuildSystem {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cmake => "cmake",
            Self::Cargo => "cargo",
            Self::Python => "python",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiToolkit {
    Widgets,
    Quick,
}

impl UiToolkit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Widgets => "widgets",
            Self::Quick => "quick",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Boot,
}

impl Start {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Boot => "boot",
        }
    }
}
