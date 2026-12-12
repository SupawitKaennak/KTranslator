//! Bounded background queue for newly translated history entries.
use anyhow::{Context, Result, bail};
use parking_lot::Mutex;
use std::sync::{OnceLock, mpsc};
use std::thread::{self, JoinHandle};

use super::translation_history::{self, History};

type Notify = Box<dyn FnOnce() + Send>;

enum Command {
    Record {
        source_lang: String,
        target_lang: String,
        pairs: Vec<(String, String)>,
        notify: Notify,
    },
    Barrier(mpsc::SyncSender<Result<(), String>>),
}

struct Recorder {
    sender: Mutex<Option<mpsc::SyncSender<Command>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    history: &'static Mutex<History>,
}

impl Recorder {
    fn start(history: &'static Mutex<History>) -> Result<Self> {
        let (sender, receiver) = mpsc::sync_channel::<Command>(64);
        let worker = thread::Builder::new()
            .name("history-recorder".into())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    match command {
                        Command::Record {
                            source_lang,
                            target_lang,
                            pairs,
                            notify,
                        } => {
                            let refs: Vec<_> = pairs
                                .iter()
                                .map(|(source, target)| (source.as_str(), target.as_str()))
                                .collect();
                            if let Err(error) =
                                history.lock().record(&source_lang, &target_lang, &refs)
                            {
                                tracing::warn!("Failed to save translation history: {error:#}");
                            }
                            notify();
                        }
                        Command::Barrier(reply) => {
                            let result = history
                                .lock()
                                .error()
                                .map_or(Ok(()), |error| Err(error.to_owned()));
                            let _ = reply.send(result);
                        }
                    }
                }
            })
            .context("Cannot start history recorder")?;
        Ok(Self {
            sender: Mutex::new(Some(sender)),
            worker: Mutex::new(Some(worker)),
            history,
        })
    }

    fn send(&self, command: Command) -> Result<()> {
        let sender = self.sender.lock();
        let Some(sender) = sender.as_ref() else {
            bail!("History recorder has stopped");
        };
        // Bounded backpressure prevents unbounded memory growth. A full queue waits
        // instead of losing records, and keeps commands in their submitted order.
        sender
            .send(command)
            .map_err(|_| anyhow::anyhow!("History recorder has stopped"))
    }

    fn flush(&self) -> Result<()> {
        let (reply, received) = mpsc::sync_channel(0);
        self.send(Command::Barrier(reply))?;
        received
            .recv()
            .context("History recorder stopped while flushing")?
            .map_err(|error| anyhow::anyhow!(error))
    }

    fn shutdown(&self) -> Result<()> {
        self.sender.lock().take();
        if let Some(worker) = self.worker.lock().take() {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("History recorder worker failed"))?;
        }
        if let Some(error) = self.history.lock().error() {
            bail!("{error}");
        }
        Ok(())
    }
}

static RECORDER: OnceLock<Result<Recorder, String>> = OnceLock::new();

pub fn record(
    source_lang: &str,
    target_lang: &str,
    pairs: &[(&str, &str)],
    notify: Notify,
) -> Result<()> {
    let recorder = RECORDER
        .get_or_init(|| {
            let history = translation_history::shared().map_err(str::to_owned)?;
            Recorder::start(history).map_err(|e| format!("{e:#}"))
        })
        .as_ref()
        .map_err(|e| anyhow::anyhow!(e.clone()))?;
    recorder.send(Command::Record {
        source_lang: source_lang.to_owned(),
        target_lang: target_lang.to_owned(),
        pairs: pairs
            .iter()
            .map(|(source, target)| ((*source).to_owned(), (*target).to_owned()))
            .collect(),
        notify,
    })
}

/// Wait for earlier accepted records before an explicit history operation.
pub fn flush_pending() -> Result<()> {
    if let Some(recorder) = RECORDER.get() {
        recorder
            .as_ref()
            .map_err(|e| anyhow::anyhow!(e.clone()))?
            .flush()?;
    }
    Ok(())
}

/// Drain accepted records on normal application exit.
pub fn shutdown() -> Result<()> {
    if let Some(recorder) = RECORDER.get() {
        recorder
            .as_ref()
            .map_err(|e| anyhow::anyhow!(e.clone()))?
            .shutdown()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_records_are_drained_and_deletion_suppresses_repeated_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let history: &'static Mutex<History> =
            Box::leak(Box::new(Mutex::new(History::open(path.clone()).unwrap())));
        let recorder = Recorder::start(history).unwrap();
        let command = || Command::Record {
            source_lang: "en".into(),
            target_lang: "th".into(),
            pairs: vec![("hello".into(), "สวัสดี".into())],
            notify: Box::new(|| {}),
        };
        recorder.send(command()).unwrap();
        recorder.flush().unwrap();
        let entries = history.lock().snapshot();
        assert_eq!(entries.len(), 1);
        history.lock().remove_many(&entries).unwrap();
        recorder.send(command()).unwrap();
        recorder.shutdown().unwrap();
        assert_eq!(History::open(path).unwrap().len(), 0);
        assert!(recorder.send(command()).is_err());
    }

    #[test]
    fn flush_and_shutdown_report_failed_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let history: &'static Mutex<History> =
            Box::leak(Box::new(Mutex::new(History::open(path.clone()).unwrap())));
        std::fs::create_dir(&path).unwrap();
        let recorder = Recorder::start(history).unwrap();
        recorder
            .send(Command::Record {
                source_lang: "en".into(),
                target_lang: "th".into(),
                pairs: vec![("hello".into(), "สวัสดี".into())],
                notify: Box::new(|| {}),
            })
            .unwrap();
        assert!(recorder.flush().is_err());
        assert!(history.lock().error().is_some());
        assert!(recorder.shutdown().is_err());
    }
}
