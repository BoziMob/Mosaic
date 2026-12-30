use super::{ManagedSource, selected, valid_branch, valid_commit, valid_url, validate};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

mod prune;
pub use prune::prune_unused_checkouts;

fn repository(root: &Path, url: &str) -> PathBuf {
    root.join(".mosaic/layers")
        .join(format!("{:x}", Sha256::digest(url.as_bytes())))
}

/// Deterministic project-local checkout directory for a pinned source.
/// An absolute root produces an absolute checkout path.
pub fn checkout_path(root: &Path, url: &str, commit: &str) -> PathBuf {
    // Hash the revision too: this infallible path helper must never permit traversal.
    repository(root, url).join(format!("{:x}", Sha256::digest(commit.as_bytes())))
}

pub(super) fn safe_cache_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "invalid managed cache path"
    );
    let mut path = root.to_owned();
    for component in relative.components() {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(
                !meta.file_type().is_symlink(),
                "managed cache contains symlink: {}",
                path.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

fn run(directory: &Path, args: &[&str], cancel: &dyn Fn() -> bool) -> Result<String> {
    run_with_timeout(directory, args, cancel, Duration::from_secs(120))
}

fn run_with_timeout(
    directory: &Path,
    args: &[&str],
    cancel: &dyn Fn() -> bool,
    timeout: Duration,
) -> Result<String> {
    ensure!(!cancel(), "managed layer operation cancelled");
    let output = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "submodule.recurse=false",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?);
    for variable in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(variable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().context("starting host Git")?;
    let started = Instant::now();
    let status = loop {
        let cancelled = cancel();
        if cancelled || started.elapsed() >= timeout {
            #[cfg(unix)]
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{}", child.id())])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = child.kill();
            let _ = child.wait();
            ensure!(!cancelled, "managed layer operation cancelled");
            bail!(
                "Git {} timed out after {} seconds. Check the connection and retry.",
                args[0],
                timeout.as_secs()
            );
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(Duration::from_millis(20));
    };
    use std::io::{Read, Seek, SeekFrom};
    let mut output = output;
    let mut errors = errors;
    output.seek(SeekFrom::Start(0))?;
    errors.seek(SeekFrom::Start(0))?;
    let mut stdout = String::new();
    let mut stderr = String::new();
    output.read_to_string(&mut stdout)?;
    errors.read_to_string(&mut stderr)?;
    ensure!(
        status.success(),
        "Git {} failed: {}",
        args.first().unwrap_or(&"operation"),
        stderr.trim()
    );
    Ok(stdout.trim().to_owned())
}

/// List actual remote branch names without creating a repository or checkout.
pub fn branches(root: &Path, url: &str, cancel: &dyn Fn() -> bool) -> Result<Vec<String>> {
    ensure!(valid_url(url), "invalid managed Git URL");
    let root = root.canonicalize()?;
    let output = run(&root, &["ls-remote", "--heads", "--", url], cancel)?;
    let mut branches: Vec<String> = output
        .lines()
        .filter_map(|line| line.split_once('\t')?.1.strip_prefix("refs/heads/"))
        .filter(|branch| valid_branch(branch))
        .map(str::to_owned)
        .collect();
    branches.sort();
    branches.dedup();
    Ok(branches)
}

fn prepare(root: &Path, url: &str, cancel: &dyn Fn() -> bool) -> Result<PathBuf> {
    ensure!(!cancel(), "managed layer operation cancelled");
    ensure!(valid_url(url), "invalid managed Git URL");
    let cache = repository(root, url);
    safe_cache_path(root, cache.strip_prefix(root)?)?;
    fs::create_dir_all(&cache)?;
    let git = cache.join("repository.git");
    if !git.try_exists()? {
        let staging = tempfile::tempdir_in(&cache)?;
        run(
            staging.path(),
            &["init", "--bare", "repository.git"],
            cancel,
        )?;
        run(
            &staging.path().join("repository.git"),
            &["remote", "add", "origin", url],
            cancel,
        )?;
        fs::rename(staging.path().join("repository.git"), &git)?;
    }
    safe_cache_path(root, git.strip_prefix(root)?)?;
    ensure!(
        run(&git, &["remote", "get-url", "origin"], cancel)? == url,
        "managed repository origin changed"
    );
    Ok(git)
}

fn fetch_branch(
    git: &Path,
    branch: &str,
    shallow: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<String> {
    ensure!(valid_branch(branch), "invalid Git branch");
    let refspec = format!("+refs/heads/{branch}:refs/remotes/origin/{branch}");
    let mut args = vec!["fetch", "--no-tags", "--no-recurse-submodules"];
    if shallow {
        args.push("--depth=1");
    }
    args.extend(["origin", &refspec]);
    run(git, &args, cancel)?;
    let revision = format!("refs/remotes/origin/{branch}^{{commit}}");
    let commit = run(git, &["rev-parse", "--verify", &revision], cancel)?;
    ensure!(valid_commit(&commit), "unsupported Git revision");
    Ok(commit)
}

fn checkout(
    root: &Path,
    url: &str,
    git: &Path,
    commit: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    ensure!(valid_commit(commit), "invalid Git commit");
    let path = checkout_path(root, url, commit);
    safe_cache_path(root, path.strip_prefix(root)?)?;
    if !path.try_exists()? {
        // Normal Git directories stay valid when Docker remaps the project root.
        let staging = tempfile::tempdir_in(path.parent().context("missing cache parent")?)?;
        let destination = staging.path().join("checkout");
        let destination_text = destination.to_str().context("non-UTF-8 checkout path")?;
        let repository_text = git.to_str().context("non-UTF-8 repository path")?;
        run(staging.path(), &["init", destination_text], cancel)?;
        // A shallow bare cache may have no local branch for clone to follow.
        run(
            &destination,
            &[
                "fetch",
                "--no-tags",
                "--update-shallow",
                repository_text,
                commit,
            ],
            cancel,
        )?;
        run(&destination, &["checkout", "--detach", commit], cancel)?;
        ensure!(!cancel(), "managed layer operation cancelled");
        fs::rename(destination, &path)?;
    }
    verified_checkout(root, url, commit)?;
    ensure!(!cancel(), "managed layer operation cancelled");
    Ok(())
}

/// Fetch a branch and stage its exact revision without changing the project manifest.
pub fn checkout_branch(
    root: &Path,
    url: &str,
    branch: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<String> {
    stage_branch(root, url, branch, false, cancel)
}

pub(super) fn stage_branch(
    root: &Path,
    url: &str,
    branch: &str,
    shallow: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<String> {
    ensure!(valid_branch(branch), "invalid Git branch");
    let root = root.canonicalize()?;
    let git = prepare(&root, url, cancel)?;
    let commit = fetch_branch(&git, branch, shallow, cancel)
        .with_context(|| format!("Fetching {url} ({branch})"))?;
    checkout(&root, url, &git, &commit, cancel)?;
    Ok(commit)
}

/// Restore only sources active in the selected variant, verifying exact clean revisions.
pub fn restore(
    root: &Path,
    sources: &[ManagedSource],
    variant: Option<&str>,
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    validate(sources)?;
    let root = root.canonicalize()?;
    for source in sources
        .iter()
        .filter(|s| !s.is_bundled() && s.layers.iter().any(|l| selected(l, variant)))
    {
        ensure!(!cancel(), "managed layer operation cancelled");
        if checkout_path(&root, &source.url, &source.commit).try_exists()? {
            verified_checkout(&root, &source.url, &source.commit)?;
            continue;
        }
        let git = prepare(&root, &source.url, cancel)?;
        let revision = format!("{}^{{commit}}", source.commit);
        if run(&git, &["cat-file", "-e", &revision], cancel).is_err() {
            let _ = fetch_branch(&git, &source.branch, false, cancel);
            if run(&git, &["cat-file", "-e", &revision], cancel).is_err() {
                run(
                    &git,
                    &[
                        "fetch",
                        "--no-tags",
                        "--no-recurse-submodules",
                        "origin",
                        &source.commit,
                    ],
                    cancel,
                )?;
            }
        }
        checkout(&root, &source.url, &git, &source.commit, cancel)?;
    }
    ensure!(!cancel(), "managed layer operation cancelled");
    super::resolve_layers(&root, sources, variant)?;
    Ok(())
}

pub(super) fn verified_checkout(root: &Path, url: &str, commit: &str) -> Result<PathBuf> {
    ensure!(
        valid_url(url) && valid_commit(commit),
        "invalid managed source"
    );
    let path = checkout_path(root, url, commit);
    safe_cache_path(root, path.strip_prefix(root)?)?;
    safe_cache_path(root, &path.strip_prefix(root)?.join(".git"))?;
    ensure!(
        path.join(".git").is_dir(),
        "managed checkout must have a local Git directory"
    );
    let never = || false;
    ensure!(path.is_dir(), "managed sources need restoring");
    ensure!(
        run(&path, &["rev-parse", "--show-toplevel"], &never)?
            == path.to_str().context("non-UTF-8 checkout path")?,
        "invalid managed checkout"
    );
    ensure!(
        run(&path, &["rev-parse", "HEAD"], &never)? == commit,
        "managed checkout revision changed"
    );
    ensure!(
        run(
            &path,
            &[
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored"
            ],
            &never
        )?
        .is_empty(),
        "managed checkout contains local changes"
    );
    Ok(path)
}

/// Determine whether a staged update preserves the previous revision's history.
pub fn is_ancestor(
    root: &Path,
    url: &str,
    ancestor: &str,
    descendant: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<bool> {
    ensure!(
        valid_commit(ancestor) && valid_commit(descendant),
        "invalid Git revision"
    );
    let root = root.canonicalize()?;
    let git = prepare(&root, url, cancel)?;
    // rev-list gives a normal successful result for unrelated histories too.
    let revisions = format!("{ancestor}..{descendant}");
    let common = run(&git, &["merge-base", ancestor, descendant], cancel);
    ensure!(!cancel(), "managed layer operation cancelled");
    match common {
        Ok(commit) => Ok(commit == ancestor),
        Err(error) => {
            // Distinguish unrelated history from missing objects or a broken repository.
            run(&git, &["rev-list", "--count", &revisions], cancel)
                .with_context(|| error.to_string())?;
            Ok(false)
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn timeout_stops_unresponsive_git() {
        let root = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let result = super::run_with_timeout(
            root.path(),
            &["-c", "alias.pause=!sleep 30", "pause"],
            &|| false,
            std::time::Duration::from_millis(100),
        );
        assert!(result.unwrap_err().to_string().contains("timed out"));
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }

    #[test]
    fn cancellation_stops_git_during_a_running_operation() {
        let root = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let result = super::run(
            root.path(),
            &["-c", "alias.pause=!sleep 30", "pause"],
            &|| started.elapsed() >= std::time::Duration::from_millis(100),
        );
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }
}
