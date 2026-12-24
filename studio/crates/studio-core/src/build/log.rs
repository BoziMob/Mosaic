//! Keep the beginning and recent end of large logs within a bounded size.

use std::{
    fs::{self, File},
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::PathBuf,
};

pub(super) const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;
const PREFIX_BYTES: usize = 1024 * 1024;
const TAIL_BYTES: usize = 6 * 1024 * 1024;
const OMITTED: &str = "\n[Middle log lines omitted at the retention limit]\n";

fn boundary(text: &str, mut offset: usize) -> usize {
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Compact only after crossing the limit so repeated appends remain inexpensive.
pub(super) fn compact(text: &mut String) {
    if text.len() <= MAX_LOG_BYTES {
        return;
    }
    let prefix = boundary(text, PREFIX_BYTES);
    let prefix = text[..prefix].rfind('\n').map_or(prefix, |index| index + 1);
    let tail = boundary(text, text.len() - TAIL_BYTES);
    let tail = text[tail..]
        .find('\n')
        .map_or(tail, |index| tail + index + 1);
    let mut retained = String::with_capacity(prefix + OMITTED.len() + text.len() - tail);
    retained.push_str(&text[..prefix]);
    retained.push_str(OMITTED);
    retained.push_str(&text[tail..]);
    *text = retained;
}

pub(super) struct RetainedLog {
    path: PathBuf,
    writer: BufWriter<File>,
    bytes: usize,
}

impl RetainedLog {
    pub(super) fn create(path: PathBuf) -> io::Result<Self> {
        let writer = BufWriter::new(File::create(&path)?);
        Ok(Self {
            path,
            writer,
            bytes: 0,
        })
    }

    pub(super) fn line(&mut self, line: &str) -> io::Result<()> {
        // A single unusually long line must also respect the storage bound.
        let line = if line.len() > PREFIX_BYTES {
            let start = boundary(line, line.len() - PREFIX_BYTES);
            self.writer.write_all(b"[Long line shortened] ")?;
            self.bytes += b"[Long line shortened] ".len();
            &line[start..]
        } else {
            line
        };
        writeln!(self.writer, "{line}")?;
        self.bytes += line.len() + 1;
        if self.bytes > MAX_LOG_BYTES {
            self.writer.flush()?;
            let mut text = fs::read_to_string(&self.path)?;
            compact(&mut text);
            self.writer.seek(SeekFrom::Start(0))?;
            self.writer.get_mut().set_len(0)?;
            self.writer.write_all(text.as_bytes())?;
            self.bytes = text.len();
        }
        Ok(())
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}
