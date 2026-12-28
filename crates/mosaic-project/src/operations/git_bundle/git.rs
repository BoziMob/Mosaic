use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::Ipv6Addr,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use super::{MANIFEST, SOURCE_FILE};

/// Classify the source before passing it to Git or preserving it in provenance.
pub(super) fn local_transport(url: &str) -> Result<bool> {
    ensure!(
        !url.is_empty() && !url.starts_with('-') && !url.chars().any(char::is_control),
        "invalid Git repository URL"
    );
    if Path::new(url).is_absolute() {
        return Ok(true);
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        ensure!(
            !url.contains(['?', '#', '\\']) && !url.chars().any(char::is_whitespace),
            "invalid Git repository URL"
        );
        if scheme == "file" {
            ensure!(rest.starts_with('/'), "expected a local file URL");
            return Ok(true);
        }
        ensure!(
            matches!(scheme, "https" | "ssh"),
            "unsupported Git URL scheme"
        );
        let (authority, path) = rest
            .split_once('/')
            .context("missing Git repository path")?;
        ensure!(!path.is_empty(), "missing Git repository path");
        let host_port = match authority.split_once('@') {
            Some((user, host)) if scheme == "ssh" && valid_ssh_part(user) => host,
            Some(_) => bail!("use host credentials instead of Git URL credentials"),
            None => authority,
        };
        ensure!(valid_host_port(host_port), "invalid Git repository host");
        return Ok(false);
    }
    // A colon before the first slash is Git's SSH shorthand.
    if let Some(colon) = scp_colon(url) {
        let (authority, path) = (&url[..colon], &url[colon + 1..]);
        let host = match authority.split_once('@') {
            Some((user, host)) if valid_ssh_part(user) => host,
            Some(_) => bail!("invalid Git SSH user"),
            None => authority,
        };
        ensure!(
            valid_host(host) && !path.is_empty() && !path.starts_with([':', '-']),
            "invalid Git SSH repository URL"
        );
        return Ok(false);
    }
    Ok(true)
}

fn scp_colon(url: &str) -> Option<usize> {
    let prefix = url.split('/').next()?;
    match prefix.split_once(']') {
        Some((ipv6, suffix)) if ipv6.contains('[') => {
            suffix.starts_with(':').then_some(ipv6.len() + 1)
        }
        _ => prefix.find(':'),
    }
}

fn valid_ssh_part(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn valid_host(text: &str) -> bool {
    if let Some(ipv6) = text.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ipv6.parse::<Ipv6Addr>().is_ok();
    }
    valid_ssh_part(text)
}

fn valid_host_port(text: &str) -> bool {
    let (host, port) = if text.starts_with('[') {
        match text.split_once(']') {
            Some((_, "")) => (text, None),
            Some((host, port)) => (&text[..host.len() + 1], port.strip_prefix(':')),
            None => return false,
        }
    } else {
        match text.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (text, None),
        }
    };
    // Once a host is followed by a separator, require a numeric port.
    valid_host(host) && (text == host || port.is_some_and(|p| p.parse::<u16>().is_ok()))
}

pub(super) fn valid_revision(revision: &str) -> bool {
    !revision.is_empty()
        && revision != "@"
        && !revision.starts_with(['-', '+'])
        && !revision.ends_with('.')
        && !revision.contains("..")
        && !revision.contains("@{")
        && !revision
            .bytes()
            .any(|b| b <= b' ' || b == 127 || b"~^:?*[\\".contains(&b))
        && (!revision.starts_with("refs/")
            || revision.starts_with("refs/heads/")
            || revision.starts_with("refs/tags/"))
        && revision
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

pub(super) fn valid_hash(hash: &str, length: usize) -> bool {
    hash.len() == length
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && !part.eq_ignore_ascii_case(".git")
                && !part.eq_ignore_ascii_case(".mosaic")
                && !part.contains('\\')
                && !part.chars().any(char::is_control)
        })
}

pub(super) struct Repository<'a> {
    pub directory: &'a Path,
    pub check: &'a dyn Fn() -> Result<()>,
    pub allow_file: bool,
}

impl Repository<'_> {
    fn run(&self, args: &[&str], input: Option<File>) -> Result<File> {
        (self.check)()?;
        let mut output = tempfile::tempfile()?;
        let mut errors = tempfile::tempfile()?;
        let mut command = Command::new("git");
        command
            .current_dir(self.directory)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "credential.interactive=false",
                "-c",
                "protocol.allow=never",
                "-c",
                "protocol.https.allow=always",
                "-c",
                "protocol.ssh.allow=always",
                "-c",
                if self.allow_file {
                    "protocol.file.allow=always"
                } else {
                    "protocol.file.allow=never"
                },
                "-c",
                "protocol.ext.allow=never",
                "-c",
                "submodule.recurse=false",
            ])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "/usr/bin/false")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .stdin(input.map_or_else(Stdio::null, Stdio::from))
            .stdout(output.try_clone()?)
            .stderr(errors.try_clone()?);
        if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() {
            command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
        }
        for variable in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_CONFIG",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
            "GIT_NAMESPACE",
            "GIT_SHALLOW_FILE",
            "GIT_TEMPLATE_DIR",
        ] {
            command.env_remove(variable);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().context("starting host Git")?;
        let status = loop {
            if let Err(error) = (self.check)() {
                #[cfg(unix)]
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", "--", &format!("-{}", child.id())])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            thread::sleep(Duration::from_millis(20));
        };
        if !status.success() {
            let mut message = Vec::new();
            errors.seek(SeekFrom::Start(0))?;
            errors.take(16 * 1024).read_to_end(&mut message)?;
            bail!(
                "Git {} failed: {}",
                args[0],
                String::from_utf8_lossy(&message).trim()
            );
        }
        output.seek(SeekFrom::Start(0))?;
        Ok(output)
    }

    pub(super) fn fetch(&self, url: &str, revision: &str) -> Result<String> {
        let object_format = if valid_hash(revision, 64) {
            "--object-format=sha256"
        } else {
            "--object-format=sha1"
        };
        self.run(&["init", "--bare", "--template=", object_format], None)?;
        self.run(
            &[
                "fetch",
                "--quiet",
                "--depth=1",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-auto-maintenance",
                "--",
                url,
                revision,
            ],
            None,
        )?;
        let mut commit = String::new();
        self.run(&["rev-parse", "--verify", "FETCH_HEAD^{commit}"], None)?
            .read_to_string(&mut commit)?;
        let commit = commit.trim();
        ensure!(
            valid_hash(commit, 40) || valid_hash(commit, 64),
            "expected a Git commit ID"
        );
        Ok(commit.to_owned())
    }

    pub(super) fn tree(&self, commit: &str) -> Result<Vec<u8>> {
        let mut tree = Vec::new();
        self.run(&["ls-tree", "-r", "-z", commit], None)?
            .read_to_end(&mut tree)?;
        Ok(tree)
    }

    pub(super) fn materialize(
        &self,
        directory: &Path,
        tree: &[u8],
        requested_path: Option<&str>,
        commit: &str,
    ) -> Result<String> {
        let entries = tree
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .map(TreeEntry::parse)
            .collect::<Result<Vec<_>>>()?;
        let path = match requested_path {
            Some(path) => path.to_owned(),
            None => discover_manifest(&entries)?,
        };
        ensure!(
            path == "." || valid_path(&path),
            "unsafe repository bundle path {path:?}"
        );
        let prefix = if path == "." {
            String::new()
        } else {
            format!("{path}/")
        };
        let entries = entries
            .into_iter()
            .filter_map(|entry| {
                let relative = entry.path.strip_prefix(prefix.as_bytes())?;
                Some((relative, entry))
            })
            .collect::<Vec<_>>();
        ensure!(
            entries
                .iter()
                .any(|(relative, _)| *relative == MANIFEST.as_bytes()),
            "no {MANIFEST} at repository path {path:?}"
        );

        // Read raw blobs, without a checkout, working-tree filters or archive attributes.
        let mut batch = tempfile::tempfile()?;
        for (relative, entry) in &entries {
            (self.check)()?;
            let relative = std::str::from_utf8(relative).context("bundle paths must be UTF-8")?;
            ensure!(valid_path(relative), "unsafe bundle path {relative:?}");
            ensure!(
                !relative
                    .split('/')
                    .next()
                    .unwrap()
                    .eq_ignore_ascii_case(SOURCE_FILE),
                "{SOURCE_FILE} is reserved for Mosaic Git import provenance"
            );
            ensure!(
                matches!(entry.mode, "100644" | "100755") && entry.kind == "blob",
                "symlinks and submodules are unsupported at bundle path {relative:?}"
            );
            ensure!(
                valid_hash(entry.oid, commit.len()),
                "invalid Git tree object ID"
            );
            writeln!(batch, "{}", entry.oid)?;
        }
        batch.seek(SeekFrom::Start(0))?;
        let mut objects = BufReader::new(self.run(&["cat-file", "--batch"], Some(batch))?);
        let mut directories = HashSet::new();
        let mut buffer = vec![0; 64 * 1024];
        for (relative, entry) in entries {
            (self.check)()?;
            let relative = std::str::from_utf8(relative)?;
            let path = directory.join(relative);
            ensure_distinct_parents(directory, &path, &mut directories)?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .with_context(|| format!("creating bundled file {relative:?}"))?;
            write_blob(
                &mut objects,
                entry,
                relative,
                &mut file,
                &mut buffer,
                self.check,
            )?;
            set_executable(&file, entry.mode == "100755")?;
        }
        Ok(path)
    }
}

#[derive(Clone, Copy)]
struct TreeEntry<'a> {
    mode: &'a str,
    kind: &'a str,
    oid: &'a str,
    path: &'a [u8],
}

impl<'a> TreeEntry<'a> {
    fn parse(record: &'a [u8]) -> Result<Self> {
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("invalid Git tree entry")?;
        let fields = std::str::from_utf8(&record[..tab])?
            .split(' ')
            .collect::<Vec<_>>();
        let [mode, kind, oid] = fields.as_slice() else {
            bail!("invalid Git tree entry");
        };
        Ok(Self {
            mode,
            kind,
            oid,
            path: &record[tab + 1..],
        })
    }
}

fn discover_manifest(entries: &[TreeEntry<'_>]) -> Result<String> {
    let mut paths = Vec::new();
    for entry in entries {
        if entry.path == MANIFEST.as_bytes() {
            paths.push(".");
        } else if let Some(directory) = entry.path.strip_suffix(b"/mosaic-app.json") {
            paths.push(std::str::from_utf8(directory).context("bundle paths must be UTF-8")?);
        }
    }
    match paths.as_slice() {
        [] => bail!("no {MANIFEST} found in the Git revision"),
        [path] => Ok((*path).to_owned()),
        _ => bail!(
            "multiple {MANIFEST} files found, choose a repository path from {}",
            paths.join(", ")
        ),
    }
}

fn ensure_distinct_parents(
    root: &Path,
    path: &Path,
    directories: &mut HashSet<std::path::PathBuf>,
) -> Result<()> {
    let parent = path.parent().context("missing bundle directory")?;
    let mut current = root.to_owned();
    for component in parent.strip_prefix(root)?.components() {
        current.push(component);
        if directories.insert(current.clone()) {
            // Reject aliases such as App/ and app/ on a case-insensitive filesystem.
            fs::create_dir(&current)
                .with_context(|| format!("creating bundle directory {}", current.display()))?;
        }
    }
    Ok(())
}

fn write_blob(
    objects: &mut impl BufRead,
    entry: TreeEntry<'_>,
    relative: &str,
    file: &mut File,
    buffer: &mut [u8],
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let mut header = String::new();
    objects.read_line(&mut header)?;
    let mut fields = header.split_ascii_whitespace();
    ensure!(
        fields.next() == Some(entry.oid) && fields.next() == Some("blob"),
        "missing Git blob for {relative:?}"
    );
    let mut remaining: usize = fields.next().context("missing Git blob size")?.parse()?;
    let mut first = true;
    while remaining > 0 {
        check()?;
        let count = remaining.min(buffer.len());
        objects.read_exact(&mut buffer[..count])?;
        if first {
            ensure!(
                ![
                    b"version https://git-lfs.github.com/spec/v1\n".as_slice(),
                    b"version https://git-lfs.github.com/spec/v1\r\n".as_slice()
                ]
                .iter()
                .any(|prefix| buffer[..count].starts_with(prefix)),
                "commit the actual source file before importing Git LFS content at {relative:?}"
            );
            first = false;
        }
        file.write_all(&buffer[..count])?;
        remaining -= count;
    }
    let mut newline = [0];
    objects.read_exact(&mut newline)?;
    ensure!(newline.as_slice() == b"\n", "invalid Git blob record");
    Ok(())
}

fn set_executable(file: &File, executable: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = file.metadata()?.permissions();
        let mode = permissions.mode();
        permissions.set_mode(if executable {
            mode | 0o111
        } else {
            mode & !0o111
        });
        file.set_permissions(permissions)?;
    }
    #[cfg(not(unix))]
    let _ = (file, executable);
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::operations::GitBundleCancelled;
    use std::time::Instant;

    #[test]
    fn cancellation_stops_a_running_git_process() {
        let directory = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let git = Repository {
            directory: directory.path(),
            allow_file: false,
            check: &|| {
                if started.elapsed() >= Duration::from_millis(200) {
                    Err(GitBundleCancelled.into())
                } else {
                    Ok(())
                }
            },
        };
        let error = git
            .run(&["-c", "alias.pause=!sleep 30", "pause"], None)
            .unwrap_err();
        assert!(error.downcast_ref::<GitBundleCancelled>().is_some());
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
