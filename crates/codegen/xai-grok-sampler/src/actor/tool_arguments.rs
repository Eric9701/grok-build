//! Bounded per-call detection of sustained periodic output in streamed tool arguments.
use std::collections::HashMap;

const WINDOW: usize = 16 * 1024;
const MAX_PERIOD: usize = 1024;
const MAX_TRACKED: usize = 32;

#[derive(Default)]
pub(super) struct ToolArguments {
    tails: HashMap<u32, Vec<u8>>,
    pub(super) started: bool,
    pub(super) backend_tool: bool,
}

impl ToolArguments {
    pub(super) fn observe(&mut self, index: u32, delta: &str) -> bool {
        self.started = true;
        if self.tails.len() >= MAX_TRACKED && !self.tails.contains_key(&index) {
            return false;
        }
        let tail = self.tails.entry(index).or_default();
        let mut bytes = delta.as_bytes();
        while !bytes.is_empty() {
            let count = bytes.len().min(WINDOW - tail.len());
            tail.extend_from_slice(&bytes[..count]);
            bytes = &bytes[count..];
            if tail.len() == WINDOW {
                if periodic(tail) {
                    return true;
                }
                tail.drain(..WINDOW / 2);
            }
        }
        false
    }
}

// The longest proper prefix that is also a suffix gives the shortest period.
// Require at least 16 full repeats, independent of UTF-8 or stream chunk boundaries.
fn periodic(bytes: &[u8]) -> bool {
    let mut prefix = vec![0usize; bytes.len()];
    for i in 1..bytes.len() {
        let mut j = prefix[i - 1];
        while j > 0 && bytes[i] != bytes[j] {
            j = prefix[j - 1];
        }
        prefix[i] = j + usize::from(bytes[i] == bytes[j]);
    }
    bytes.len() - prefix[bytes.len() - 1] <= MAX_PERIOD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_repetition_across_interleaved_calls_and_deltas() {
        let mut args = ToolArguments::default();
        assert!(!args.observe(0, &"重复".repeat(2000)));
        assert!(!args.observe(1, &"重复".repeat(1000)));
        assert!(args.observe(0, &"重复".repeat(1000)));
    }

    #[test]
    fn accepts_large_nonperiodic_edits_and_short_runs() {
        let mut args = ToolArguments::default();
        assert!(!args.observe(0, &"x".repeat(WINDOW - 1)));
        let lines = (0..10000)
            .map(|i| format!("line {i}\n"))
            .collect::<String>();
        assert!(!args.observe(0, &lines));
        assert!(args.observe(0, &"abc".repeat(WINDOW)));
    }
}
