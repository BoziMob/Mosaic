use eframe::egui;
use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};
use studio_editor::Token;

type Current<'a> = (u64, &'a Path, &'a str);
type Spans = Vec<(Range<usize>, Token)>;

struct Snapshot {
    session: u64,
    path: PathBuf,
    text: Arc<str>,
    spans: Spans,
}

impl Snapshot {
    fn matches(&self, (session, path, text): Current<'_>) -> bool {
        self.session == session && self.path == path && &*self.text == text
    }
}

struct Pending {
    snapshot: Snapshot,
    result: Receiver<Result<Spans, String>>,
}

#[derive(Default)]
pub(super) struct Highlight {
    job: Option<Pending>,
    snapshot: Option<Snapshot>,
}

impl Highlight {
    pub(super) fn clear(&mut self) {
        self.snapshot = None;
    }

    pub(super) fn update(&mut self, current: Option<Current<'_>>) {
        if !self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| current.is_some_and(|current| snapshot.matches(current)))
        {
            self.snapshot = None;
        }
        let result = match self.job.as_ref().map(|job| job.result.try_recv()) {
            Some(Ok(result)) => result,
            Some(Err(TryRecvError::Empty)) | None => return,
            Some(Err(TryRecvError::Disconnected)) => Err("Highlight worker stopped".into()),
        };
        let mut snapshot = self.job.take().expect("completed highlight job").snapshot;
        if current.is_some_and(|current| snapshot.matches(current)) {
            // Cache a plain fallback on failure so a stopped worker cannot cause a retry loop.
            snapshot.spans =
                result.unwrap_or_else(|_| vec![(0..snapshot.text.len(), Token::Plain)]);
            self.snapshot = Some(snapshot);
        }
    }

    pub(super) fn spans(
        &self,
        session: u64,
        path: &Path,
        text: &str,
    ) -> Option<&[(Range<usize>, Token)]> {
        self.snapshot
            .as_ref()
            .filter(|snapshot| snapshot.matches((session, path, text)))
            .map(|snapshot| snapshot.spans.as_slice())
    }

    pub(super) fn schedule(
        &mut self,
        ctx: &egui::Context,
        session: u64,
        path: &Path,
        text: &str,
    ) -> bool {
        if self.job.is_some() || self.spans(session, path, text).is_some() {
            return false;
        }
        let snapshot = Snapshot {
            session,
            path: path.to_owned(),
            text: text.into(),
            spans: Vec::new(),
        };
        let path = snapshot.path.clone();
        let text = snapshot.text.clone();
        let ctx = ctx.clone();
        let (send, result) = mpsc::channel();
        // Keep CPU-heavy grammar loading and parsing off the file worker.
        // A failed spawn or panic leaves a plain fallback for this snapshot.
        let _ = std::thread::Builder::new()
            .name("source-highlight".into())
            .spawn(move || {
                let spans = std::panic::catch_unwind(|| studio_editor::highlight(&text, &path))
                    .map_err(|_| "Highlight worker failed".to_owned());
                let _ = send.send(spans);
                ctx.request_repaint();
            });
        self.job = Some(Pending { snapshot, result });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_require_the_same_session_path_and_text() {
        let mut highlight = Highlight {
            job: None,
            snapshot: Some(Snapshot {
                session: 1,
                path: "a.rs".into(),
                text: "let x".into(),
                spans: vec![(0..5, Token::Keyword)],
            }),
        };
        assert!(highlight.spans(1, Path::new("a.rs"), "let x").is_some());
        assert!(highlight.spans(1, Path::new("a.rs"), "let æ").is_none());
        assert!(highlight.spans(1, Path::new("b.rs"), "let x").is_none());
        assert!(highlight.spans(2, Path::new("a.rs"), "let x").is_none());

        let (send, result) = std::sync::mpsc::channel();
        send.send(Ok(vec![(0..5, Token::Keyword)])).unwrap();
        highlight.job = Some(Pending {
            snapshot: highlight.snapshot.take().unwrap(),
            result,
        });
        highlight.update(Some((1, Path::new("a.rs"), "let æ")));
        assert!(highlight.job.is_none());
        assert!(highlight.snapshot.is_none());

        let (send, result) = std::sync::mpsc::channel();
        drop(send);
        highlight.job = Some(Pending {
            snapshot: Snapshot {
                session: 1,
                path: "a.rs".into(),
                text: "let x".into(),
                spans: Vec::new(),
            },
            result,
        });
        highlight.update(Some((1, Path::new("a.rs"), "let x")));
        assert_eq!(
            highlight.spans(1, Path::new("a.rs"), "let x"),
            Some([(0..5, Token::Plain)].as_slice())
        );
    }
}
