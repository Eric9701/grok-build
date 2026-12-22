//! Ripgrep 15 can silently return 1 both for zero matches and for zero
//! searched files. Read --stats on the same pass. Strip the footer *before*
//! counting head-limit lines or emitting streaming deltas.
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) struct SearchReader<R> {
    inner: R,
    pending: Vec<u8>,
    done: bool,
    pub(super) files: Option<u64>,
}

impl<R: AsyncRead + Unpin> SearchReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            pending: Vec::new(),
            done: false,
            files: None,
        }
    }

    pub(super) async fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // The stats block is ~160 bytes. Retain only the possible footer
        // starting at a blank separator line, even across split pipe reads.
        const TAIL: usize = 512;
        loop {
            let start = self.pending.len().saturating_sub(TAIL);
            let safe = if self.done {
                self.pending.len()
            } else if let Some(pos) = self.pending[start..].windows(2).position(|p| p == b"\n\n") {
                start + pos
            } else if self.pending.first() == Some(&b'\n') && start == 0 {
                0
            } else {
                self.pending.len() - usize::from(self.pending.last() == Some(&b'\n'))
            };
            if safe > 0 || self.done {
                let n = safe.min(buf.len());
                buf[..n].copy_from_slice(&self.pending[..n]);
                self.pending.drain(..n);
                return Ok(n);
            }
            let n = self.inner.read(buf).await?;
            if n == 0 {
                self.done = true;
                if let Some((offset, count)) = footer(&self.pending) {
                    self.files = Some(count);
                    self.pending.truncate(offset);
                }
            } else {
                self.pending.extend_from_slice(&buf[..n]);
            }
        }
    }
}

fn footer(bytes: &[u8]) -> Option<(usize, u64)> {
    // Only parse the final block. A matching source line is prefixed by
    // its line number, and may itself contain arbitrary non-UTF8 bytes.
    let offset = bytes
        .windows(2)
        .rposition(|p| p == b"\n\n")
        .map_or(0, |i| i + 1);
    let stats = std::str::from_utf8(bytes.get(offset..)?)
        .ok()?
        .strip_prefix('\n')?;
    if !stats.trim_end().ends_with(" seconds total") {
        return None;
    }
    let count = stats
        .lines()
        .find_map(|s| s.strip_suffix(" files searched"))?
        .parse()
        .ok()?;
    // --heading adds another blank line between the last result and
    // statistics. Preserve only the result's terminating newline.
    let end = if bytes[..offset].ends_with(b"\n\n") {
        offset - 1
    } else {
        offset
    };
    Some((end, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn split_footer_never_reaches_stream() {
        for body in [
            "",
            "a.rs\n1:0 files searched\n\nb.rs\n1:match\n",
            "one.java\ntwo.java\n",
        ] {
            let separator = if body.is_empty() || !body.contains("1:") {
                "\n"
            } else {
                "\n\n"
            };
            let raw =
                format!("{body}{separator}2 matches\n2 files searched\n0.001 seconds total\n");
            let mut reader = SearchReader::new(raw.as_bytes());
            let mut buf = [0u8; 3];
            let mut got = Vec::new();
            loop {
                let n = reader.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            assert_eq!(got, body.as_bytes());
            assert_eq!(reader.files, Some(2));
        }
    }
}
