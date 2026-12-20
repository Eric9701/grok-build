//! Advisory only. A budget mark never schedules inference or cancels a turn.
use super::{Call, Record};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

const MARKS: [(u64, u64); 3] = [(32, 2_000_000), (64, 5_000_000), (128, 10_000_000)];

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Budget {
    known_input: u64,
    missing_input: u64,
    logical_calls: u64,
    attempts: u64,
    level: usize,
    crossings: Vec<Crossing>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Crossing {
    level: usize,
    logical_calls: u64,
    known_input: u64,
    missing_input: u64,
    sequence: u64,
}

impl Budget {
    pub(super) fn add(&mut self, row: &Record, sequence: u64) {
        if row.sent == Some(false) {
            return;
        }
        self.attempts = self.attempts.saturating_add(1);
        if row.attempt_no == 1 {
            self.logical_calls = self.logical_calls.saturating_add(1);
        }
        match row.usage.input_total {
            Some(n) => self.known_input = self.known_input.saturating_add(n),
            None => self.missing_input = self.missing_input.saturating_add(1),
        }
        let level = MARKS
            .iter()
            .filter(|&&(calls, input)| self.logical_calls >= calls || self.known_input >= input)
            .count();
        if level > self.level {
            self.level = level;
            self.crossings.push(Crossing {
                level,
                logical_calls: self.logical_calls,
                known_input: self.known_input,
                missing_input: self.missing_input,
                sequence,
            });
        }
    }

    pub(super) fn publish(&self, dir: &Path, root: &str, seq: u64) {
        if self
            .crossings
            .last()
            .is_none_or(|crossing| crossing.sequence != seq)
        {
            return;
        }
        tracing::info!(
            event = "root_budget_mark",
            level = self.level,
            known_input = self.known_input,
            missing_input = self.missing_input,
            logical_calls = self.logical_calls
        );
        if std::env::var("GROK_ROOT_INPUT_BUDGET").as_deref() != Ok("notify") {
            return;
        }
        let Ok(mut pending) = PENDING.lock() else {
            return;
        };
        if pending.len() >= 128 {
            pending.pop_first();
        }
        pending.insert((dir.to_owned(),root.to_owned()),format!(
            "本次任务已发起 {} 次逻辑调用，已知累计输入至少 {} Token，另有 {} 次尝试未返回输入用量。任务将继续执行。",
            self.logical_calls,self.known_input,self.missing_input));
    }
}

// Only the active parent can drain its own notice at the next sampling boundary.
// Late results update disk without waking or notifying a different prompt.
static PENDING: Mutex<BTreeMap<(PathBuf, String), String>> = Mutex::new(BTreeMap::new());
impl Call {
    pub fn take_budget_notice(&self) -> Option<String> {
        if self.purpose != "main"
            || self.parent.is_some()
            || std::env::var("GROK_ROOT_INPUT_BUDGET").as_deref() != Ok("notify")
        {
            return None;
        }
        PENDING
            .lock()
            .ok()?
            .remove(&(self.dir.clone(), self.root.clone()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference::Attempt;
    #[test]
    fn budget_counts_retries_children_without_double_counting_or_waking() {
        let mut b = Budget::default();
        let call = || Call::new(PathBuf::new(), "owner", None, Some("p"), Some("p"), "main");
        for n in [80000, 82000, 84000] {
            let mut row = Attempt::record(&call());
            row.sent = Some(true);
            row.usage.input_total = Some(n);
            b.add(&row, 1);
        }
        assert_eq!((b.known_input, b.logical_calls), (246000, 3));
        let child = Call::new(
            PathBuf::new(),
            "child",
            Some("owner"),
            Some("c"),
            Some("p"),
            "subagent",
        );
        let mut row = Attempt::record(&child);
        b.add(&row, 2);
        assert_eq!(b.attempts, 3);
        row.sent = Some(true);
        b.add(&row, 3);
        let mut retry = Attempt::record(&child);
        retry.sent = Some(true);
        retry.usage.input_total = Some(5_000_000);
        b.add(&retry, 4);
        assert_eq!(
            (b.known_input, b.missing_input, b.logical_calls, b.level),
            (5246000, 1, 4, 2)
        );
        let mut restored: Budget =
            serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        retry.usage.input_total = Some(1);
        restored.add(&retry, 5);
        assert_eq!(restored.crossings.len(), 1);
        assert_eq!(restored.crossings[0].sequence, 4);
        retry.usage.input_total = Some(5_000_000);
        restored.add(&retry, 6);
        assert_eq!((restored.level, restored.crossings.len()), (3, 2));
    }
    #[test]
    fn logical_marks_are_once_per_tier_even_when_input_is_missing() {
        let mut b = Budget::default();
        for i in 1..=700 {
            let mut row =
                Attempt::record(&Call::new(PathBuf::new(), "m", None, None, None, "main"));
            row.sent = Some(true);
            b.add(&row, i);
        }
        assert_eq!(
            b.crossings.iter().map(|c| c.sequence).collect::<Vec<_>>(),
            vec![32, 64, 128]
        );
        assert_eq!((b.logical_calls, b.missing_input), (700, 700));
    }
}
