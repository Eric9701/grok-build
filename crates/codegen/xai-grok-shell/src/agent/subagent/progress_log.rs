//! Sparse, local-only evidence beside meta.json. Never include arguments,
//! output, prompts or model text. Diagnostic I/O cannot block ACP delivery.
use super::ProgressSignature;
use std::io::Write;
use std::path::PathBuf;

pub(super) struct ProgressLog {
    path: PathBuf,
    last: Option<(u64, ProgressSignature)>,
    writer: Option<tokio::task::JoinHandle<()>>,
}

impl ProgressLog {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self {
            path: dir.join("progress.jsonl"),
            last: None,
            writer: None,
        }
    }

    pub(super) fn sample(
        &mut self,
        elapsed: u64,
        sig: ProgressSignature,
        failures: u32,
        tools: &[String],
    ) {
        if self.writer.as_ref().is_some_and(|w| !w.is_finished()) {
            return;
        }
        let changed = self.last.is_none_or(|(_, prev)| prev != sig);
        if let Some((at, _)) = self.last
            && elapsed.saturating_sub(at) < if changed { 20_000 } else { 60_000 }
        {
            return;
        }
        self.last = Some((elapsed, sig));
        let row = serde_json::json!({
            "timestampMs": chrono::Utc::now().timestamp_millis(),
            "durationMs": elapsed, "changed": changed,
            "turns": sig.0, "toolCalls": sig.1, "errors": sig.3, "tokensUsed": sig.4,
            "toolFailures": failures,
            "distinctTools": tools.iter().filter(|name| name.len() <= 80 &&
                name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
                .take(16).collect::<Vec<_>>()
        });
        let path = self.path.clone();
        self.writer = Some(tokio::task::spawn_blocking(move || {
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                && file.metadata().is_ok_and(|m| m.len() < 512 * 1024)
            {
                let _ = writeln!(file, "{row}");
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn progress_publisher_limits_idle_samples_and_records_failure_counts() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = ProgressLog::new(dir.path().into());
        for (time, errors) in [(0, 0), (8000, 0), (20000, 1), (40000, 1), (80000, 1)] {
            log.sample(
                time,
                (1, 4, 1, errors, 10),
                errors,
                &["bash".into(), "cmd --secret".into()],
            );
            if let Some(writer) = log.writer.take() {
                writer.await.unwrap();
            }
        }
        let text = std::fs::read_to_string(log.path).unwrap();
        assert!(!text.contains("secret"));
        let rows: Vec<serde_json::Value> = text
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1]["toolFailures"], 1);
        assert_eq!(rows[2]["changed"], false);
    }
}
