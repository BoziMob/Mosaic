use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Validate Mosaic bundles and build Yocto images")]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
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
    let root = mosaic_root()?;
    match action {
        Action::Validate { apps_dir } => {
            mosaic_manifest::load_manifests(&apps_dir.unwrap_or_else(|| root.join("apps")))?;
        }
        Action::Layer {
            command:
                LayerAction::Generate {
                    apps_dir,
                    output,
                    rust_clients_dir,
                },
        } => generate(
            &apps_dir.unwrap_or_else(|| root.join("apps")),
            &output,
            &rust_clients_dir.unwrap_or_else(|| root.join("shell/rust")),
        )?,
        Action::Build { .. } => {
            // Clap consumes a leading `--`, which belongs to BitBake here.
            let bitbake_args: Vec<_> = env::args_os().skip(2).collect();
            let build_dir = root.join("build");
            generate(
                &root.join("apps"),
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
    if let Some(root) = env::var_os("MOSAIC_ROOT") {
        return Ok(root.into());
    }
    let cwd = env::current_dir().context("locating the Mosaic checkout")?;
    let executable = env::current_exe().ok();
    Ok(cwd
        .ancestors()
        .chain(executable.as_deref().into_iter().flat_map(Path::ancestors))
        .find(|path| path.join("setup-build-env").is_file() && path.join("apps").is_dir())
        .unwrap_or(&cwd)
        .to_path_buf())
}

fn generate(apps_dir: &Path, output: &Path, rust_clients_dir: &Path) -> Result<()> {
    let manifests = mosaic_manifest::load_manifests(apps_dir)?;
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
