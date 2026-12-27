use super::Job;
use crate::{BuildEvent, remote::InputManifest};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    cell::Cell,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, ErrorKind, Write},
    path::{Path, PathBuf},
};

const SEGMENT_EVENTS: u64 = 128;
const RETAINED_SEGMENTS: u64 = 8;
const PAGE_EVENTS: usize = 128;
const MAX_EVENT_TEXT: usize = 8192;

pub(super) fn directory(path: &Path) -> Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => existing_directory(path)?,
        Err(error) => return Err(error).with_context(|| format!("creating {}", path.display())),
    }
    Ok(path.to_path_buf())
}

pub(super) fn existing_directory(path: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(path)?.is_dir(),
        "unsafe server directory {}",
        path.display()
    );
    Ok(())
}

pub(super) fn remove_dir(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_dir(),
                "unsafe server directory {}",
                path.display()
            );
            fs::remove_dir_all(path)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn lock_file(path: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?)
}

pub(super) fn lock(path: &Path) -> Result<File> {
    let file = lock_file(path)?;
    file.lock()?;
    Ok(file)
}

pub(super) fn try_lock(path: &Path) -> Result<Option<File>> {
    let file = lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let directory = path
        .parent()
        .context("server metadata path has no parent")?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut temporary, value)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    File::open(directory)?.sync_all()?;
    Ok(())
}

pub(super) fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("opening {}", path.display())),
    };
    let data = serde_json::from_reader(BufReader::new(file))
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(Some(data))
}

pub(super) fn seed(workspace: &Path, upload: &Path, manifest: &InputManifest) -> Result<()> {
    if !workspace.try_exists()? {
        return Ok(());
    }
    existing_directory(workspace)?;
    for entry in &manifest.entries {
        let source = workspace.join(&entry.path);
        let parent = source.parent().context("invalid manifest input path")?;
        if parent.canonicalize().ok().as_deref() != Some(parent) {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&source) else {
            continue;
        };
        let destination = upload.join(&entry.path);
        let destination_parent = destination.parent().context("invalid staging path")?;
        if metadata.is_file() && entry.link.is_none() && metadata.len() == entry.size {
            fs::create_dir_all(destination_parent)?;
            fs::copy(&source, &destination)?;
        } else if metadata.file_type().is_symlink()
            && let Some(link) = &entry.link
            && fs::read_link(&source)?.as_os_str() == link.as_str()
        {
            #[cfg(unix)]
            {
                fs::create_dir_all(destination_parent)?;
                std::os::unix::fs::symlink(link, &destination)?;
            }
        }
    }
    Ok(())
}

pub(super) fn copy_upload(source: &Path, destination: &Path) -> Result<()> {
    existing_directory(source)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        ensure!(
            entry.file_name() != ".mosaic",
            "server-side Mosaic metadata cannot be uploaded"
        );
        let source = entry.path();
        let destination = destination.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            directory(&destination)?;
            copy_upload(&source, &destination)?;
            if fs::read_dir(&destination)?.next().is_none() {
                fs::remove_dir(&destination)?;
            }
        } else if kind.is_file() {
            fs::copy(&source, &destination)?;
        } else {
            ensure!(
                kind.is_symlink(),
                "unsupported uploaded file {}",
                source.display()
            );
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&source)?, &destination)?;
        }
    }
    Ok(())
}

pub(super) struct Events {
    directory: PathBuf,
    writer_cursor: Cell<Option<u64>>,
}

impl Events {
    pub(super) fn new(job: &Job) -> Self {
        Self {
            directory: job.directory.join("events"),
            writer_cursor: Cell::new(None),
        }
    }

    pub(super) fn append(&self, mut event: BuildEvent) -> Result<()> {
        let events = directory(&self.directory)?;
        let _lock = lock(&events.join("lock"))?;
        let cursor = match self.writer_cursor.get() {
            Some(cursor) => cursor,
            None => {
                if let Some((start, path)) = self.segments()?.last() {
                    let (count, length) =
                        valid_lines(path)?.try_fold((0, 0), |(count, length), line| {
                            Ok::<_, std::io::Error>((count + 1, length + line?.len() as u64))
                        })?;
                    OpenOptions::new().write(true).open(path)?.set_len(length)?;
                    start + count
                } else {
                    0
                }
            }
        };
        let start = cursor / SEGMENT_EVENTS * SEGMENT_EVENTS;
        let path = self.directory.join(format!("{start:020}.jsonl"));
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        match &mut event {
            BuildEvent::Log { line, .. } => shorten(line),
            BuildEvent::Failed { message, .. } => shorten(message),
            _ => {}
        }
        let mut line = serde_json::to_vec(&event)?;
        line.push(b'\n');
        file.write_all(&line)?;
        file.sync_data()?;
        self.writer_cursor.set(Some(cursor + 1));
        if cursor == start {
            File::open(&events)?.sync_all()?;
            for (segment, path) in self.segments()? {
                if start - segment >= RETAINED_SEGMENTS * SEGMENT_EVENTS {
                    fs::remove_file(path)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn page(&self, cursor: u64) -> Result<(Vec<BuildEvent>, u64)> {
        if !self.directory.try_exists()? {
            ensure!(cursor == 0, "remote event cursor is ahead of the log");
            return Ok((Vec::new(), 0));
        }
        let _lock = lock(&self.directory.join("lock"))?;
        let segments = self.segments()?;
        let mut events = Vec::new();
        let mut next = cursor;
        if let Some(&(first, _)) = segments.first()
            && cursor < first
        {
            events.push(BuildEvent::Log {
                line: format!(
                    "Remote log retention removed {} earlier events.",
                    first - cursor
                ),
                stderr: true,
            });
            next = first;
        }
        let mut end = 0;
        for (start, path) in segments {
            end = start;
            if start.saturating_add(SEGMENT_EVENTS) <= next {
                end = start + SEGMENT_EVENTS;
                continue;
            }
            for line in valid_lines(&path)? {
                let line = line?;
                if end >= next {
                    events.push(serde_json::from_slice(&line)?);
                    next = end + 1;
                    if events.len() == PAGE_EVENTS {
                        return Ok((events, next));
                    }
                }
                end += 1;
            }
        }
        ensure!(next <= end, "remote event cursor is ahead of the log");
        Ok((events, next))
    }

    fn segments(&self) -> Result<Vec<(u64, PathBuf)>> {
        let mut segments = Vec::new();
        for entry in fs::read_dir(&self.directory)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            {
                let number = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .context("invalid remote event segment name")?
                    .parse()?;
                segments.push((number, path));
            }
        }
        segments.sort_unstable();
        Ok(segments)
    }
}

fn valid_lines(path: &Path) -> Result<impl Iterator<Item = std::io::Result<Vec<u8>>>> {
    let mut reader = BufReader::new(File::open(path)?);
    Ok(std::iter::from_fn(move || {
        let mut line = Vec::new();
        match reader.read_until(b'\n', &mut line) {
            Ok(_) if line.last() == Some(&b'\n') => Some(Ok(line)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    }))
}

fn shorten(message: &mut String) {
    if message.len() > MAX_EVENT_TEXT {
        message.truncate(message.floor_char_boundary(MAX_EVENT_TEXT));
        message.push_str(" [truncated]");
    }
}
