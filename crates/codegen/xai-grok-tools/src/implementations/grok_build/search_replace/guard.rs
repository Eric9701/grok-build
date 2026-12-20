//! Per-prompt negative match cache. Used only after the normal authorized read.
use super::SearchReplaceInput;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default, Debug)]
pub struct EditGuard(Arc<Mutex<State>>);

#[derive(Default, Debug)]
struct State {
    turn: Option<u64>,
    step: u64,
    miss: Option<[u8; 32]>,
    entries: std::collections::VecDeque<([u8; 32], u64, u32)>,
}

#[derive(Clone)]
pub struct EditAttempt {
    guard: EditGuard,
    turn: u64,
    tool: String,
    pub(super) mode: String,
}

impl EditGuard {
    pub fn begin_prompt(&self, turn: u64) {
        if let Ok(mut state) = self.0.lock() {
            *state = State {
                turn: Some(turn),
                ..State::default()
            };
        }
    }

    pub fn step(&self, turn: u64) {
        if let Ok(mut s) = self.0.lock() {
            if s.turn != Some(turn) {
                s.turn = Some(turn);
                s.entries.clear();
            }
            s.step = s.step.saturating_add(1);
            s.miss = None;
        }
    }

    pub fn take_miss(&self) -> Option<[u8; 32]> {
        self.0.lock().ok()?.miss.take()
    }

    pub fn attempt(&self, turn: u64, tool: &str) -> EditAttempt {
        EditAttempt {
            guard: self.clone(),
            turn,
            tool: tool.to_owned(),
            mode: std::env::var("GROK_EDIT_FAILURE_GUARD").unwrap_or_default(),
        }
    }
}

impl EditAttempt {
    pub(super) fn key(
        &self,
        path: &std::path::Path,
        bytes: &[u8],
        input: &SearchReplaceInput,
        normalized: bool,
    ) -> Option<[u8; 32]> {
        if bytes.len() > 8 * 1024 * 1024 {
            return None;
        }
        let mut h = Sha256::new();
        for value in [
            self.tool.as_bytes(),
            path.as_os_str().as_encoded_bytes(),
            bytes,
            input.old_string.as_bytes(),
            input.new_string.as_bytes(),
        ] {
            h.update(value.len().to_le_bytes());
            h.update(value);
        }
        h.update([u8::from(input.replace_all), u8::from(normalized)]);
        Some(h.finalize().into())
    }

    // A key is inserted only for a definitive no-match. A cancellation, refusal,
    // multiple matches or a changed file cannot poison a subsequent edit.
    pub(super) fn misses(&self, key: [u8; 32], record: bool) -> u32 {
        let Ok(mut s) = self.guard.0.lock() else {
            return 0;
        };
        if s.turn != Some(self.turn) {
            return 0;
        }
        let now = s.step;
        s.entries
            .retain(|(_, step, _)| now.saturating_sub(*step) < 32);
        let count = s
            .entries
            .iter()
            .position(|(k, _, _)| k == &key)
            .and_then(|i| s.entries.remove(i))
            .map_or(0, |(_, _, count)| count);
        if record || (count >= 2 && self.mode == "enforce") {
            s.miss = Some(key);
        }
        let next = count.saturating_add(u32::from(record));
        if next > 0 {
            if s.entries.len() >= 128 {
                s.entries.pop_front();
            }
            s.entries.push_back((key, now, next));
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deterministic_miss_window_is_versioned_and_prompt_local() {
        let g = EditGuard::default();
        g.step(1);
        let a = g.attempt(1, "search_replace");
        let mut input = SearchReplaceInput {
            file_path: "a".into(),
            old_string: "absent".into(),
            new_string: "change".into(),
            replace_all: false,
        };
        let key =
            |bytes: &[u8], i: &SearchReplaceInput| a.key("a".as_ref(), bytes, i, true).unwrap();
        let k = key(b"abc", &input);
        for i in 0..6 {
            g.step(1);
            if a.misses(k, false) < 2 {
                assert!(i < 2);
                a.misses(k, true);
            } else {
                assert!(i >= 2);
            }
        }
        assert_eq!(a.misses(key(b"abd", &input), false), 0);
        input.old_string.push(' ');
        assert_eq!(a.misses(key(b"abc", &input), false), 0);
        for _ in 0..32 {
            g.step(1);
        }
        assert_eq!(a.misses(k, false), 0);
        a.misses(k, true);
        g.begin_prompt(1);
        assert_eq!(a.misses(k, false), 0);
        g.step(2);
        assert_eq!(a.misses(k, true), 0);
        assert_eq!(g.attempt(2, "search_replace").misses(k, false), 0);
    }
}
