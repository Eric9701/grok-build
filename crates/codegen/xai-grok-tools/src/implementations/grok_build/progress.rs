//! Per actor, per prompt. Only fully paired, single-tool steps may trigger
//! an intervention. Unknown, mixed or changed work breaks a suspect run.
use crate::types::output::{ReadFileOutput, SearchReplaceOutput, ToolOutput};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;

const WINDOW: usize = 12;
type Key = [u8; 32];

#[derive(Default, Debug, Clone)]
pub struct Probe(Arc<Mutex<State>>);

#[derive(Default, Debug)]
struct State {
    single: bool,
    observations: Vec<&'static str>,
    allow_summary: bool,
    outcome: Option<Evidence>,
    poll: Option<Poll>,
    last_poll: Option<(String, usize, usize)>,
    history: VecDeque<(Key, bool)>,
    warned: bool,
}

#[derive(Debug)]
struct Poll {
    id: String,
    cursor: usize,
    changes: Option<watch::Receiver<()>>,
}

#[derive(Debug)]
enum Evidence {
    Miss(Key),
    Repeat(Key),
    Task,
}

pub enum Action {
    Continue,
    Nudge,
    Stop,
    Backoff { task_id: String, wait: Backoff },
}

pub struct Backoff {
    changes: watch::Receiver<()>,
    ceiling: Duration,
}

impl Backoff {
    /// True for a watch event, false for a local deadline.
    pub async fn wait(mut self) -> bool {
        // The existing terminal wakes us on any output, exit or teardown.
        // Timer ticks stay local: never resample merely to poll the same cursor.
        let start = tokio::time::Instant::now();
        let mut round = 2;
        loop {
            let remaining = self.ceiling.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return false;
            }
            let base = backoff(round).unwrap_or(30);
            let jitter = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_millis() as u64
                % 251;
            let delay = Duration::from_millis(base * 1000 - jitter).min(remaining);
            if tokio::time::timeout(delay, self.changes.changed())
                .await
                .is_ok()
            {
                return true;
            }
            round += 1;
        }
    }
}

impl Probe {
    pub fn reset(&self) {
        if let Ok(mut s) = self.0.lock() {
            *s = State::default();
        }
    }
    pub fn set_summary_allowed(&self, allowed: bool) {
        if let Ok(mut s) = self.0.lock() {
            s.allow_summary = allowed;
        }
    }
    pub fn summary_allowed(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.allow_summary)
    }
    pub fn observe(&self, event: &'static str) {
        if let Ok(mut s) = self.0.lock() {
            s.observations.push(event);
        }
    }
    pub fn take_observations(&self) -> Vec<&'static str> {
        self.0
            .lock()
            .map(|mut s| std::mem::take(&mut s.observations))
            .unwrap_or_default()
    }
    pub fn begin(&self, count: usize) {
        if let Ok(mut s) = self.0.lock() {
            s.observations.clear();
            s.single = count == 1;
            s.outcome = None;
            s.poll = None;
        }
    }

    pub(crate) fn poll(&self, id: &str, cursor: usize, changes: Option<watch::Receiver<()>>) {
        if let Ok(mut s) = self.0.lock()
            && s.single
        {
            s.poll = Some(Poll {
                id: id.to_owned(),
                cursor,
                changes,
            });
        }
    }

    pub fn result(&self, output: &ToolOutput, miss: Option<Key>) {
        let Ok(mut s) = self.0.lock() else { return };
        if !s.single {
            return;
        }
        // Keep no command text, file paths or tool body in the window.
        s.outcome = match output {
            ToolOutput::SearchReplace(SearchReplaceOutput::NoMatchesFound(_)) => {
                miss.map(Evidence::Miss)
            }
            ToolOutput::TaskOutput(_) => Some(Evidence::Task),
            ToolOutput::Bash(b)
                if b.exit_code != 0
                    && !b.timed_out
                    && b.signal.is_none()
                    && !b.truncated
                    && !b.output.is_empty()
                    && b.output.len() <= 262144 =>
            {
                let mut h = Sha256::new();
                h.update(b.exit_code.to_le_bytes());
                h.update(&b.output);
                Some(Evidence::Repeat(h.finalize().into()))
            }
            ToolOutput::ReadFile(ReadFileOutput::FileContent(fc))
                if fc.raw_output.len() <= 262144 =>
            {
                Some(Evidence::Repeat(
                    Sha256::digest(fc.raw_output.as_bytes()).into(),
                ))
            }
            _ => None,
        };
    }

    pub fn finish(&self, signature: &str) -> Action {
        let Ok(mut s) = self.0.lock() else {
            return Action::Continue;
        };
        if !s.single {
            s.clear_run();
            s.last_poll = None;
            return Action::Continue;
        }
        let evidence = s.outcome.take();
        if matches!(evidence, Some(Evidence::Task))
            && let Some(poll) = s.poll.take()
        {
            s.clear_run();
            let mode = std::env::var("GROK_TASK_POLL_BACKOFF").unwrap_or_default();
            if mode == "off" {
                return Action::Continue;
            }
            let repeats = s.record_poll(poll.id.clone(), poll.cursor);
            if let Some(base) = backoff(repeats) {
                s.observations.push("poll_unchanged");
                tracing::info!(event = "task_poll_unchanged", repeats, seconds = base);
                if mode == "enforce"
                    && let Some(changes) = poll.changes
                {
                    return Action::Backoff {
                        task_id: poll.id,
                        wait: Backoff {
                            changes,
                            ceiling: super::task_output::max_wait_block(),
                        },
                    };
                }
            }
            return Action::Continue;
        }
        s.last_poll = None;
        let mode = std::env::var("GROK_PROGRESS_GUARD").unwrap_or_default();
        if mode == "off" {
            return Action::Continue;
        }
        let (key, verified) = match evidence {
            Some(Evidence::Miss(key)) => (key, true),
            Some(Evidence::Repeat(key)) => {
                let mut h = Sha256::new();
                h.update(key);
                h.update(signature.as_bytes());
                (h.finalize().into(), false)
            }
            _ => {
                s.clear_run();
                return Action::Continue;
            }
        };
        let action = s.push(key, verified);
        if !matches!(action, Action::Continue) {
            s.observations.push(if matches!(action, Action::Stop) {
                "stop_candidate"
            } else {
                "nudge_candidate"
            });
            tracing::info!(
                event = "repeated_tool_steps",
                steps = s.history.len(),
                would_stop = matches!(action, Action::Stop)
            );
        }
        match (mode.as_str(), action) {
            ("enforce", a) => a,
            ("warn", Action::Nudge) => Action::Nudge,
            _ => Action::Continue,
        }
    }
}

fn backoff(repeats: usize) -> Option<u64> {
    match repeats {
        0 | 1 => None,
        2 => Some(2),
        3 => Some(5),
        4 => Some(10),
        5 => Some(20),
        _ => Some(30),
    }
}

impl State {
    fn record_poll(&mut self, id: String, cursor: usize) -> usize {
        let n = self
            .last_poll
            .as_ref()
            .filter(|(task, bytes, _)| *task == id && *bytes == cursor)
            .map_or(0, |(_, _, n)| n.saturating_add(1));
        self.last_poll = Some((id, cursor, n));
        n
    }
    fn clear_run(&mut self) {
        self.history.clear();
        self.warned = false;
    }
    fn push(&mut self, key: Key, verified: bool) -> Action {
        if self.history.len() == WINDOW * 2 {
            self.history.pop_front();
        }
        self.history.push_back((key, verified));
        if self.history.len() < WINDOW {
            return Action::Continue;
        }
        // Every result in the window must recur. A single new page, file
        // version, diagnostic or argument prevents intervention.
        let repeats = |start: usize| {
            self.history.iter().skip(start).all(|k| {
                self.history
                    .iter()
                    .skip(start)
                    .filter(|other| *other == k)
                    .count()
                    >= 4
            })
        };
        if !repeats(self.history.len() - WINDOW) {
            self.warned = false;
            return Action::Continue;
        }
        if !self.warned {
            self.warned = true;
            return Action::Nudge;
        }
        if self.history.len() == 2 * WINDOW
            && self.history.iter().all(|(_, verified)| *verified)
            && self
                .history
                .iter()
                .all(|k| self.history.iter().take(WINDOW).filter(|o| *o == k).count() >= 4)
        {
            return Action::Stop;
        }
        Action::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alternating_misses_warn_then_stop_but_reads_never_stop() {
        for verified in [false, true] {
            let mut state = State::default();
            for n in 1..=24 {
                let action = state.push([n % 2; 32], verified);
                assert_eq!(matches!(action, Action::Nudge), n == 12);
                assert_eq!(matches!(action, Action::Stop), n == 24 && verified);
            }
            state.clear_run();
            assert!(matches!(state.push([1; 32], true), Action::Continue));
        }
    }
    #[test]
    fn new_evidence_and_parallel_steps_reset_suspicion() {
        let mut s = State::default();
        for n in 0u64..700 {
            assert!(matches!(
                s.push(Sha256::digest(n.to_le_bytes()).into(), false),
                Action::Continue
            ));
        }
        let p = Probe::default();
        p.0.lock().unwrap().history.push_back(([1; 32], true));
        p.begin(2);
        assert!(matches!(p.finish("mixed"), Action::Continue));
        assert!(p.0.lock().unwrap().history.is_empty());
    }
    #[tokio::test(start_paused = true)]
    async fn silent_task_stays_in_one_wait_until_deadline_or_change() {
        let (tx, changes) = watch::channel(());
        let wait = Backoff {
            changes: changes.clone(),
            ceiling: Duration::from_secs(600),
        };
        let start = tokio::time::Instant::now();
        assert!(!wait.wait().await);
        assert!(start.elapsed() >= Duration::from_secs(600));
        let wait = Backoff {
            changes,
            ceiling: Duration::from_secs(600),
        };
        let task = tokio::spawn(wait.wait());
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(!task.is_finished());
        drop(tx);
        tokio::time::timeout(Duration::from_millis(10), task)
            .await
            .unwrap()
            .unwrap();
    }
    #[tokio::test]
    async fn unchanged_cursor_backs_off_and_watch_closure_releases_every_listener() {
        let mut s = State::default();
        for delay in [
            None,
            None,
            Some(2),
            Some(5),
            Some(10),
            Some(20),
            Some(30),
            Some(30),
        ] {
            assert_eq!(backoff(s.record_poll("id".into(), 10)), delay);
        }
        assert_eq!(s.record_poll("id".into(), 11), 0);
        assert_eq!(s.record_poll("other".into(), 11), 0);
        let (tx, changes) = watch::channel(());
        let second = changes.clone();
        drop(tx);
        for changes in [changes, second] {
            let wait = Backoff {
                changes,
                ceiling: Duration::from_secs(30),
            };
            tokio::time::timeout(Duration::from_secs(1), wait.wait())
                .await
                .unwrap();
        }
    }
}
