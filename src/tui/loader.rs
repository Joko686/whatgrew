//! Loads and compares snapshots on a thread of its own.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use super::browse::Folders;
use crate::diff::{Comparison, DeltaTree, DiffOptions};
use crate::model::Snapshot;
use crate::snapshot::{Entry, Store};
use crate::{Error, Result};

/// The snapshots to compare. Without an older one, everything in the newer one
/// counts, as in the first run of `whatgrew`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub from: Option<Entry>,
    pub to: Entry,
}

/// Everything the view shows about two snapshots.
pub struct Pair {
    pub comparison: Comparison,
    pub folders: Folders,
}

impl Pair {
    pub fn new(from: Option<&Snapshot>, to: &Snapshot, options: &DiffOptions) -> Pair {
        let nothing;
        let from = match from {
            Some(from) => from,
            None => {
                nothing = Snapshot { meta: to.meta.clone(), tree: to.tree.emptied() };
                &nothing
            }
        };
        let delta = DeltaTree::merge(&from.tree, &to.tree);
        let comparison = Comparison::with_delta(from, to, &delta, options);
        let folders = Folders::new(delta, &comparison.report.changes);
        Pair { comparison, folders }
    }
}

pub struct Loaded {
    pub request: Request,
    /// On failure the id of the snapshot that could not be read.
    pub result: std::result::Result<Pair, (String, Error)>,
}

pub struct Loader {
    requests: Sender<Request>,
    answers: Receiver<Loaded>,
}

impl Loader {
    pub fn start(store: Store, options: DiffOptions) -> Loader {
        let (requests, waiting) = mpsc::channel::<Request>();
        let (done, answers) = mpsc::channel();
        std::thread::spawn(move || {
            let mut recent = Vec::new();
            while let Ok(mut request) = waiting.recv() {
                // Whoever skips through the timeline only wants the last one.
                while let Ok(newer) = waiting.try_recv() {
                    request = newer;
                }
                let result = load(&store, &request, &options, &mut recent);
                if done.send(Loaded { request, result }).is_err() {
                    break;
                }
            }
        });
        Loader { requests, answers }
    }

    pub fn request(&self, request: Request) {
        // If the thread is gone, `answer` says so.
        let _ = self.requests.send(request);
    }

    pub fn answer(&self, wait: Duration) -> Result<Option<Loaded>> {
        match self.answers.recv_timeout(wait) {
            Ok(loaded) => Ok(Some(loaded)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                let source = io::Error::other("the comparison stopped unexpectedly");
                Err(Error::io("compare", "the snapshots", source))
            }
        }
    }
}

/// `recent` keeps the decoded snapshots of the last pair. Moving one end of the
/// pair then only reads one file.
fn load(
    store: &Store,
    request: &Request,
    options: &DiffOptions,
    recent: &mut Vec<(String, Snapshot)>,
) -> std::result::Result<Pair, (String, Error)> {
    let wanted: Vec<&Entry> = request.from.iter().chain([&request.to]).collect();
    recent.retain(|(id, _)| wanted.iter().any(|e| e.id == *id));
    for entry in &wanted {
        if recent.iter().all(|(id, _)| *id != entry.id) {
            let snapshot = store.load(entry).map_err(|e| (entry.id.clone(), e))?;
            recent.push((entry.id.clone(), snapshot));
        }
    }
    let find = |entry: &Entry| recent.iter().find(|(id, _)| *id == entry.id).map(|(_, s)| s);
    let to = find(&request.to).ok_or_else(|| {
        let missing = Error::io("load", &request.to.path, io::ErrorKind::NotFound.into());
        (request.to.id.clone(), missing)
    })?;
    Ok(Pair::new(request.from.as_ref().and_then(find), to, options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::testing::{DAY, snapshot};

    fn wait(loader: &Loader) -> Loaded {
        loader.answer(Duration::from_secs(60)).unwrap().expect("an answer")
    }

    #[test]
    fn compares_and_names_the_damaged_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(Some(dir.path().to_owned())).unwrap();
        let old = store.save(&snapshot(DAY, &[("a", 5 << 20)])).unwrap();
        let new = store.save(&snapshot(2 * DAY, &[("a", 9 << 20)])).unwrap();
        let loader = Loader::start(store, DiffOptions::default());

        loader.request(Request { from: Some(old.clone()), to: new.clone() });
        let loaded = wait(&loader);
        assert_eq!(loaded.request.to, new);
        assert_eq!(loaded.result.ok().unwrap().comparison.report.net(), 4 << 20);

        loader.request(Request { from: None, to: new.clone() });
        assert_eq!(wait(&loader).result.ok().unwrap().comparison.report.net(), 9 << 20);

        let bytes = std::fs::read(&old.path).unwrap();
        std::fs::write(&old.path, &bytes[..bytes.len() - 1]).unwrap();
        loader.request(Request { from: Some(old.clone()), to: new });
        let (id, error) = wait(&loader).result.err().unwrap();
        assert_eq!(id, old.id);
        assert!(matches!(error, Error::Damaged { .. }), "{error}");
    }
}
