//! Transient, per-region timing data. No recognized or translated text is stored.
use std::time::{Duration, Instant};

use super::pipeline_execution_result::{BgResult, WorkerPhase};

#[derive(Clone, Debug, Default)]
pub struct TimingSnapshot {
    pub queue: Option<Duration>,
    /// Time since the first observed unstable frame, before this OCR attempt.
    pub stability_wait: Option<Duration>,
    pub capture: Option<Duration>,
    pub ocr: Option<Duration>,
    pub ocr_correction: Option<Duration>,
    /// Provider call plus subsequent result processing and history queuing.
    pub translation_and_finish: Option<Duration>,
    pub worker_total: Option<Duration>,
    pub ui_delivery: Option<Duration>,
    pub ui_to_overlay_ready: Option<Duration>,
    pub overlay_draw: Option<Duration>,
    pub cached_frame: bool,
    pub failed: bool,
    pub discarded: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RegionDiagnosticsSnapshot {
    pub last_capture: Option<Duration>,
    pub last_gate: Option<&'static str>,
    pub last_completed: Option<TimingSnapshot>,
    pub completed_age: Option<Duration>,
    pub current_phase: Option<&'static str>,
    pub current_phase_age: Option<Duration>,
    pub discarded_count: u64,
}

#[derive(Debug)]
struct Attempt {
    id: u64,
    queued: Instant,
    started: Option<Instant>,
    ocr_started: Option<Instant>,
    translation_started: Option<Instant>,
    timing: TimingSnapshot,
    phase: &'static str,
    phase_since: Instant,
}

impl Attempt {
    fn set_phase(&mut self, phase: &'static str, now: Instant) {
        self.phase = phase;
        self.phase_since = now;
    }
}

#[derive(Debug, Default)]
pub struct RegionDiagnostics {
    attempt: Option<Attempt>,
    pub last_capture: Option<Duration>,
    pub last_gate: Option<&'static str>,
    pub last_completed: Option<TimingSnapshot>,
    completed_task: Option<u64>,
    completed_at: Option<Instant>,
    completed_received_at: Option<Instant>,
    overlay_pending: Option<(u64, Instant)>,
    discarded_count: u64,
}

impl RegionDiagnostics {
    pub fn snapshot(&self) -> RegionDiagnosticsSnapshot {
        RegionDiagnosticsSnapshot {
            last_capture: self.last_capture,
            last_gate: self.last_gate,
            last_completed: self.last_completed.clone(),
            completed_age: self.completed_at.map(|time| time.elapsed()),
            current_phase: self.attempt.as_ref().map(|attempt| attempt.phase),
            current_phase_age: self
                .attempt
                .as_ref()
                .map(|attempt| attempt.phase_since.elapsed()),
            discarded_count: self.discarded_count,
        }
    }
    pub fn queued(&mut self, id: u64) {
        self.attempt = Some(Attempt {
            id,
            queued: Instant::now(),
            started: None,
            ocr_started: None,
            translation_started: None,
            timing: TimingSnapshot::default(),
            phase: "queued",
            phase_since: Instant::now(),
        });
    }

    pub fn started(&mut self, id: u64) {
        if let Some(a) = self.attempt.as_mut().filter(|a| a.id == id) {
            let now = Instant::now();
            a.timing.queue = Some(now.duration_since(a.queued));
            a.started = Some(now);
            a.set_phase("capture", now);
        }
    }

    pub fn captured(&mut self, id: u64, duration: Duration) {
        if let Some(a) = self.attempt.as_mut().filter(|a| a.id == id) {
            a.timing.capture = Some(duration);
            self.last_capture = Some(duration);
            a.set_phase("checking", Instant::now());
        }
    }

    pub fn corrected(&mut self, id: u64, duration: Duration) {
        if let Some(a) = self.attempt.as_mut().filter(|a| a.id == id) {
            a.timing.ocr_correction = Some(duration);
        }
    }

    pub fn stability_wait(&mut self, id: u64, duration: Duration) {
        if let Some(a) = self.attempt.as_mut().filter(|a| a.id == id) {
            a.timing.stability_wait = Some(duration);
        }
    }

    pub fn sent(&mut self, id: u64, result: &BgResult) {
        let Some(a) = self.attempt.as_mut().filter(|a| a.id == id) else {
            return;
        };
        let now = Instant::now();
        match result {
            BgResult::StatusUpdate {
                phase: WorkerPhase::Scanning,
                ..
            } => {
                a.ocr_started = Some(now);
                a.set_phase("ocr", now);
            }
            BgResult::OcrPreview { .. } => {
                a.timing.ocr = a.ocr_started.take().map(|start| now.duration_since(start));
                a.set_phase("preparing", now);
            }
            BgResult::CachedBlocksPreview { .. } => {}
            BgResult::StatusUpdate {
                phase: WorkerPhase::Translating,
                ..
            } => {
                a.translation_started = Some(now);
                a.set_phase("translation", now);
            }
            BgResult::StatusUpdate {
                phase: WorkerPhase::CorrectingOcr,
                ..
            } => a.set_phase("correction", now),
            BgResult::Unchanged { .. } => {
                self.last_gate = Some("unchanged");
                a.set_phase("waiting_ui", now);
            }
            BgResult::HashChanged { .. } => {
                self.last_gate = Some("changing");
                a.set_phase("waiting_ui", now);
            }
            BgResult::WaitingDebounce { .. } => {
                self.last_gate = Some("debounce");
                a.set_phase("waiting_ui", now);
            }
            BgResult::WaitingTextStable { .. } => {
                self.last_gate = Some("text_stability");
                a.set_phase("waiting_ui", now);
            }
            BgResult::Done { .. } | BgResult::CacheHit { .. } | BgResult::Error { .. } => {
                if a.timing.ocr.is_none() {
                    a.timing.ocr = a.ocr_started.take().map(|start| now.duration_since(start));
                }
                a.timing.translation_and_finish =
                    a.translation_started.map(|start| now.duration_since(start));
                a.timing.worker_total = a.started.map(|start| now.duration_since(start));
                a.timing.cached_frame = matches!(result, BgResult::CacheHit { .. });
                a.timing.failed = matches!(result, BgResult::Error { .. });
                self.last_gate = Some(if a.timing.cached_frame {
                    "cached"
                } else if a.timing.failed {
                    "error"
                } else {
                    "completed"
                });
                self.last_completed = Some(a.timing.clone());
                self.completed_task = Some(id);
                self.completed_at = Some(now);
                self.completed_received_at = None;
                self.overlay_pending = None;
                a.set_phase("waiting_ui", now);
            }
        }
    }

    pub fn received(&mut self, id: u64, sent: Instant) {
        if let Some(a) = self.attempt.as_mut().filter(|a| a.id == id) {
            a.set_phase("delivered", Instant::now());
        }
        if self.completed_task == Some(id) {
            if let Some(timing) = &mut self.last_completed {
                timing.ui_delivery = Some(sent.elapsed());
            }
            self.completed_received_at = Some(Instant::now());
        }
    }

    pub fn discarded(&mut self, id: u64, sent: Instant) {
        if let Some(attempt) = self.attempt.as_mut().filter(|a| a.id == id) {
            attempt.set_phase("discarded", Instant::now());
        }
        self.discarded_count = self.discarded_count.saturating_add(1);
        self.last_gate = Some("discarded");
        if self.completed_task == Some(id) {
            if let Some(timing) = &mut self.last_completed {
                timing.discarded = true;
                timing.ui_delivery = Some(sent.elapsed());
            }
            self.completed_received_at = None;
            self.overlay_pending = None;
        }
    }

    /// Marks model state as ready for an overlay draw; not a GPU presentation.
    pub fn overlay_ready(&mut self, frame_hash: u64) {
        self.overlay_pending = Some((frame_hash, Instant::now()));
        if let Some(timing) = &mut self.last_completed {
            timing.ui_to_overlay_ready = self.completed_received_at.map(|time| time.elapsed());
            timing.overlay_draw = None;
        }
    }

    pub fn overlay_drawn(&mut self, frame_hash: u64) {
        if let Some((hash, ready)) = self.overlay_pending.filter(|(hash, _)| *hash == frame_hash) {
            let _ = hash;
            if let Some(timing) = &mut self.last_completed {
                timing.overlay_draw = Some(ready.elapsed());
            }
            self.overlay_pending = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done() -> BgResult {
        BgResult::Done {
            slot_idx: 0,
            language_version: 0,
            ocr_text: "source".into(),
            translated: "result".into(),
            frame_hash: 42,
            ocr_lines: vec![],
            trans_lines: vec![],
            yolo_bubbles: vec![],
            detected_source_lang: None,
        }
    }

    #[test]
    fn measures_completed_stages_and_matches_the_overlay_frame() {
        let mut d = RegionDiagnostics::default();
        d.queued(1);
        d.started(1);
        d.captured(1, Duration::from_millis(12));
        d.stability_wait(1, Duration::from_millis(150));
        d.corrected(1, Duration::from_millis(10));
        d.sent(
            1,
            &BgResult::StatusUpdate {
                slot_idx: 0,
                language_version: 0,
                phase: WorkerPhase::Scanning,
            },
        );
        d.sent(
            1,
            &BgResult::OcrPreview {
                slot_idx: 0,
                language_version: 0,
                ocr_text: "source".into(),
            },
        );
        d.sent(
            1,
            &BgResult::StatusUpdate {
                slot_idx: 0,
                language_version: 0,
                phase: WorkerPhase::Translating,
            },
        );
        d.sent(1, &done());
        assert_eq!(d.snapshot().current_phase, Some("waiting_ui"));
        d.received(1, Instant::now() - Duration::from_millis(20));
        assert_eq!(d.snapshot().current_phase, Some("delivered"));
        d.overlay_ready(42);
        d.overlay_drawn(43);
        assert!(d.snapshot().last_completed.unwrap().overlay_draw.is_none());
        d.overlay_drawn(42);
        let timing = d.snapshot().last_completed.unwrap();
        assert_eq!(timing.capture, Some(Duration::from_millis(12)));
        assert_eq!(timing.stability_wait, Some(Duration::from_millis(150)));
        assert_eq!(timing.ocr_correction, Some(Duration::from_millis(10)));
        assert!(timing.queue.is_some());
        assert!(timing.ocr.is_some());
        assert!(timing.translation_and_finish.is_some());
        assert!(timing.worker_total.is_some());
        assert!(timing.ui_delivery.unwrap() >= Duration::from_millis(20));
        assert!(timing.ui_to_overlay_ready.is_some());
        assert!(timing.overlay_draw.is_some());
    }

    #[test]
    fn later_frame_waits_do_not_erase_completed_timings_and_stale_tasks_are_ignored() {
        let mut d = RegionDiagnostics::default();
        d.queued(1);
        d.started(1);
        d.captured(1, Duration::from_millis(12));
        d.sent(1, &done());
        d.queued(2);
        d.started(2);
        d.captured(2, Duration::from_millis(3));
        d.sent(
            1,
            &BgResult::Unchanged {
                slot_idx: 0,
                language_version: 0,
            },
        );
        d.sent(
            2,
            &BgResult::HashChanged {
                slot_idx: 0,
                language_version: 0,
                new_hash: 9,
            },
        );
        let snapshot = d.snapshot();
        assert_eq!(snapshot.last_gate, Some("changing"));
        assert_eq!(snapshot.last_capture, Some(Duration::from_millis(3)));
        assert_eq!(
            snapshot.last_completed.unwrap().capture,
            Some(Duration::from_millis(12))
        );
    }

    #[test]
    fn discards_results_for_an_outdated_task() {
        let mut d = RegionDiagnostics::default();
        d.queued(1);
        d.started(1);
        d.sent(1, &done());
        d.discarded(1, Instant::now() - Duration::from_millis(20));
        let snapshot = d.snapshot();
        assert_eq!(snapshot.current_phase, Some("discarded"));
        let timing = snapshot.last_completed.unwrap();
        assert!(timing.discarded);
        assert!(timing.worker_total.is_some());
        assert!(timing.ui_delivery.unwrap() >= Duration::from_millis(20));
        assert_eq!(snapshot.discarded_count, 1);
        assert_eq!(snapshot.last_gate, Some("discarded"));
    }
}
