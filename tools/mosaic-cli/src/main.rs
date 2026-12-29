use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};

mod builder;
mod bundle;
mod project_build;
mod remote;

#[derive(Parser)]
#[command(
    version,
    about = "Manage Mosaic projects and bundles, and build Yocto images"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Build projects on an SSH-connected Mosaic server
    Remote {
        #[command(subcommand)]
        command: remote::RemoteCommand,
    },
    /// Create, validate or upgrade an independent project
    Project {
        #[command(subcommand)]
        command: ProjectAction,
    },
    /// Import or update an application bundle from Git
    Bundle {
        #[command(subcommand)]
        command: bundle::BundleCommand,
    },
    /// Generate or regenerate a bundle manifest from source evidence
    Manifest {
        #[command(subcommand)]
        command: ManifestAction,
    },
    /// Print a JSON schema
    Schema {
        #[arg(value_enum)]
        schema: Schema,
    },
    /// Validate all application manifests
    Validate {
        #[arg(long)]
        apps_dir: Option<PathBuf>,
    },
    /// Manage generated Yocto layers
    Layer {
        #[command(subcommand)]
        command: LayerAction,
    },
    /// Generate the application layer and run BitBake in a sourced build environment
    #[command(disable_help_flag = true)]
    Build {
        #[arg(
            value_name = "BITBAKE_ARGS",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        _bitbake_args: Vec<OsString>,
    },
}

#[derive(Subcommand)]
enum ManifestAction {
    /// Infer a manifest in a bundle directory
    Generate {
        #[arg(long)]
        bundle: PathBuf,
        /// Allow replacing an existing manifest
        #[arg(long)]
        regenerate: bool,
        /// JSON object containing explicit metadata to retain
        #[arg(long)]
        metadata: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ProjectAction {
    /// Build a project with the local Docker builder
    Build(project_build::Build),
    /// Clean and rebuild selected targets
    Rebuild(project_build::Build),
    /// Clean project build storage
    Clean(project_build::Clean),
    /// Run inside the independent Linux builder
    #[command(hide = true)]
    BuildInternal(builder::BuildInternal),
    /// Create a project in a new or empty directory
    New {
        dir: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        hello_world: bool,
    },
    /// Validate a project and print its resolved configuration as JSON
    Validate {
        dir: PathBuf,
        #[arg(long)]
        variant: Option<String>,
        #[arg(long, default_value = "dev")]
        profile: mosaic_project::Profile,
        #[arg(long = "target")]
        targets: Vec<String>,
    },
    /// Upgrade a project to this Mosaic release
    Upgrade { dir: PathBuf },
}

#[derive(Clone, ValueEnum)]
enum Schema {
    Project,
    Variant,
    Manifest,
    ManifestV2,
}

#[derive(Subcommand)]
enum LayerAction {
    /// Generate the application and service recipes
    Generate {
        #[arg(long)]
        apps_dir: Option<PathBuf>,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        rust_clients_dir: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(action: Action) -> Result<()> {
    match action {
        Action::Remote { command } => command.run()?,
        Action::Bundle { command } => command.run()?,
        Action::Project { command } => match command {
            ProjectAction::Build(args) => args.run(false)?,
            ProjectAction::Rebuild(args) => args.run(true)?,
            ProjectAction::Clean(args) => args.run()?,
            ProjectAction::BuildInternal(args) => args.run()?,
            ProjectAction::New {
                dir,
                name,
                hello_world,
            } => {
                let template = if hello_world {
                    mosaic_project::Template::HelloWorld
                } else {
                    mosaic_project::Template::Empty
                };
                mosaic_project::create(&dir, name.as_deref(), template)?;
            }
            ProjectAction::Validate {
                dir,
                variant,
                profile,
                targets,
            } => {
                let selection = mosaic_project::Selection {
                    variant,
                    profile,
                    targets,
                };
                let resolved = mosaic_project::open(&dir, &selection)?;
                println!("{}", serde_json::to_string_pretty(&resolved)?);
            }
            ProjectAction::Upgrade { dir } => mosaic_project::upgrade(&dir)?,
        },
        Action::Manifest {
            command:
                ManifestAction::Generate {
                    bundle,
                    regenerate,
                    metadata,
                },
        } => {
            let path = bundle.join("mosaic-app.json");
            let existing = if path.try_exists()? {
                anyhow::ensure!(
                    regenerate,
                    "{} exists; pass --regenerate to replace it",
                    path.display()
                );
                Some(mosaic_manifest::parse_json(&std::fs::read_to_string(
                    &path,
                )?)?)
            } else {
                None
            };
            let mut data = mosaic_manifest::infer_manifest(&bundle, existing.as_ref())?;
            if let Some(metadata) = metadata {
                let overrides = mosaic_manifest::parse_json(&std::fs::read_to_string(metadata)?)?;
                let fields = overrides
                    .as_object()
                    .context("metadata must be an object")?;
                data.as_object_mut()
                    .context("manifest must be an object")?
                    .extend(fields.clone());
            }
            mosaic_manifest::validate_manifest_data(&path, &data)?;
            use std::io::Write;
            let mut temporary = tempfile::NamedTempFile::new_in(&bundle)?;
            writeln!(temporary, "{}", serde_json::to_string_pretty(&data)?)?;
            temporary.as_file().sync_all()?;
            if regenerate {
                temporary.persist(&path)?;
            } else {
                temporary.persist_noclobber(&path)?;
            }
        }
        Action::Schema { schema } => {
            let value = match schema {
                Schema::Project => mosaic_project::project_schema(),
                Schema::Variant => mosaic_project::variant_schema(),
                Schema::Manifest => mosaic_manifest::manifest_schema(),
                Schema::ManifestV2 => mosaic_manifest::manifest_v2_schema(),
            };
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        Action::Validate { apps_dir } => {
            let root = mosaic_root()?;
            load_apps(&root, apps_dir.as_deref())?;
        }
        Action::Layer {
            command:
                LayerAction::Generate {
                    apps_dir,
                    output,
                    rust_clients_dir,
                },
        } => {
            let root = mosaic_root()?;
            generate(
                &root,
                apps_dir.as_deref(),
                &output,
                &rust_clients_dir.unwrap_or_else(|| root.join("shell/rust")),
            )?;
        }
        Action::Build { .. } => {
            // Clap consumes a leading `--`, which belongs to BitBake here.
            let bitbake_args: Vec<_> = env::args_os().skip(2).collect();
            let root = mosaic_root()?;
            let build_dir = root.join("build");
            generate(
                &root,
                None,
                &build_dir.join("generated/meta-mosaic-apps"),
                &root.join("shell/rust"),
            )?;
            let mut passthrough = env::var_os("BB_ENV_PASSTHROUGH_ADDITIONS").unwrap_or_default();
            passthrough.push(" MOSAIC_RPI_CONFIGS");
            let error = Command::new("bitbake")
                .current_dir(build_dir)
                .env("MOSAIC_RPI_CONFIGS", rpi_configs(&bitbake_args))
                .env("BB_ENV_PASSTHROUGH_ADDITIONS", passthrough)
                .args(&bitbake_args)
                .exec();
            return Err(error).context("starting BitBake; source setup-build-env first");
        }
    }
    Ok(())
}

fn mosaic_root() -> Result<PathBuf> {
    match mosaic_build::framework_root()? {
        Some(root) => Ok(root),
        None => env::current_dir().context("locating the Mosaic checkout"),
    }
}

fn load_apps(root: &Path, apps_dir: Option<&Path>) -> Result<Vec<mosaic_manifest::Manifest>> {
    let default_dir = root.join("apps");
    let directory = apps_dir.unwrap_or(&default_dir);
    if apps_dir.is_none() {
        match std::fs::symlink_metadata(directory) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            _ => (),
        }
    }
    Ok(mosaic_manifest::load_manifests(directory)?)
}

fn generate(
    root: &Path,
    apps_dir: Option<&Path>,
    output: &Path,
    rust_clients_dir: &Path,
) -> Result<()> {
    let manifests = load_apps(root, apps_dir)?;
    let rust_clients_dir = std::path::absolute(rust_clients_dir)
        .with_context(|| format!("resolving {}", rust_clients_dir.display()))?;
    mosaic_yocto::generate_layers(&manifests, output, &rust_clients_dir)
}

fn rpi_configs(args: &[OsString]) -> String {
    let mut configs = Vec::new();
    for arg in args.iter().filter_map(|arg| OsStr::to_str(arg)) {
        let Some((config, _)) = arg.strip_prefix("mc:").and_then(|arg| arg.split_once(':')) else {
            continue;
        };
        let Some((machine, profile)) = config.rsplit_once('-') else {
            continue;
        };
        if matches!(profile, "dev" | "prod")
            && machine.strip_prefix("raspberrypi").is_some_and(|suffix| {
                suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            })
            && !configs.contains(&config)
        {
            configs.push(config);
        }
    }
    configs.join(" ")
}
