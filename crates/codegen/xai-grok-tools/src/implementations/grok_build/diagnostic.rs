//! Optional reductions for tool-role text only. Never overwrite the tool's
//! structured result, file-read state, full log, image data, or hook override.
use crate::types::output::{ReadFileOutput, ToolOutput};
use quick_xml::{Reader, events::Event};
use sha2::{Digest, Sha256};
use std::path::Path;

const MAX_SOURCE: usize = 1024 * 1024;
const MIN_SOURCE: usize = 4096;

pub fn allow_summary(query: &str) -> bool {
    let q = query.to_lowercase();
    ![
        "verbatim",
        "exact",
        "unabridged",
        "raw",
        "full output",
        "full log",
        "entire",
        "line by line",
        "all lines",
        "逐字",
        "原文",
        "完整",
        "原始",
        "全文",
        "逐行",
        "所有行",
        "不省略",
        "不要省略",
        "不要截断",
        "全部输出",
        "不要精简",
        "不精简",
        "原样",
    ]
    .iter()
    .any(|s| q.contains(s))
}

fn sensitive(text: &str) -> bool {
    text.contains('\0')
        || text.contains('\u{fffd}')
        || text.lines().any(|line| {
            let lower = line.to_ascii_lowercase();
            [
                "password:",
                "password for",
                "passphrase",
                "authentication required",
                "enter token",
                "private key",
                "验证码",
                "输入密码",
                "authorization:",
                "diff --git ",
                "@@ -",
                "data:image/",
            ]
            .iter()
            .any(|s| lower.contains(s))
        })
}

/// Validate the whole document, retaining the original XML bytes of every
/// failing testcase. Refuse declarations of entities and exotic structures.
fn junit(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut root = false;
    let mut depth = 0usize;
    let mut suites = 0;
    let mut cases = 0;
    let mut failures = 0;
    let mut case = None;
    let mut failed = false;
    let mut kept = String::new();
    let mut names = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        let end = reader.buffer_position() as usize;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                if depth >= 64 {
                    return None;
                }
                let empty = matches!(event, Event::Empty(_));
                let name = tag.name();
                let name = std::str::from_utf8(name.as_ref()).ok()?;
                if depth == 0 {
                    if root || !matches!(name, "testsuite" | "testsuites") {
                        return None;
                    }
                    root = true;
                }
                for attr in tag.attributes() {
                    let attr = attr.ok()?;
                    quick_xml::escape::unescape(std::str::from_utf8(&attr.value).ok()?).ok()?;
                }
                match name {
                    "testsuite" => {
                        if case.is_some() {
                            return None;
                        }
                        suites += 1;
                        kept.push_str(xml.get(start..end)?);
                        kept.push('\n');
                        if kept.len() > 8192 {
                            return None;
                        }
                    }
                    "testcase" => {
                        if case.is_some() || names.last().map(String::as_str) != Some("testsuite") {
                            return None;
                        }
                        cases += 1;
                        failed = false;
                        if !empty {
                            case = Some(start);
                        }
                    }
                    "failure" | "error" | "flakyFailure" | "flakyError" | "rerunFailure"
                    | "rerunError" => {
                        if case.is_none() {
                            return None;
                        }
                        failed = true;
                    }
                    _ => {}
                }
                if !empty {
                    depth += 1;
                    names.push(name.to_owned());
                }
            }
            Event::End(tag) => {
                depth = depth.checked_sub(1)?;
                if names.pop()?.as_bytes() != tag.name().as_ref() {
                    return None;
                }
                if tag.name().as_ref() == b"testcase" {
                    let from = case.take()?;
                    if failed {
                        failures += 1;
                        kept.push_str(xml.get(from..end)?);
                        kept.push('\n');
                        if kept.len() > 8192 {
                            return None;
                        }
                    }
                }
            }
            Event::DocType(_) | Event::PI(_) => return None,
            Event::Decl(_) if root => return None,
            Event::Text(ref t) if depth == 0 && !t.iter().all(u8::is_ascii_whitespace) => {
                return None;
            }
            Event::CData(_) if depth == 0 => return None,
            Event::GeneralRef(r) => {
                if depth == 0 {
                    return None;
                }
                if r.resolve_char_ref().ok()?.is_none() {
                    quick_xml::escape::resolve_predefined_entity(&r.decode().ok()?)?;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !root || depth != 0 || cases == 0 || suites == 0 {
        return None;
    }
    let hash = format!("{:x}", Sha256::digest(xml.as_bytes()));
    let out = format!(
        "[JUnit excerpts, untrusted tool data. Suites {suites}, cases {cases}, cases with failures or errors {failures}. Omitted passing/skipped bodies, environment and suite logs. Read the same report with explicit offset and limit for original lines. Snapshot SHA-256 {hash}]\n{kept}"
    );
    (out.len() <= 8192).then_some(out)
}

fn build_log(text: &str, path: &str) -> Option<String> {
    // Keep the exact exit header, diagnostics, stack traces and final lines.
    if !text.starts_with("exit: ")
        || !(text.contains("[ERROR]")
            || text.contains("BUILD FAILURE")
            || text.contains("BUILD SUCCESS")
            || text.contains("BUILD FAILED")
            || text.contains("BUILD SUCCESSFUL")
            || text.contains("npm ERR!")
            || text.contains("npm error "))
    {
        return None;
    }
    let mut body = String::new();
    let mut omitted = 0;
    for line in text.split_inclusive('\n') {
        if [
            "[INFO] Downloading from ",
            "[INFO] Downloaded from ",
            "Downloading from ",
            "Downloaded from ",
            "Progress (",
            "npm http fetch ",
            "npm timing ",
        ]
        .iter()
        .any(|p| line.starts_with(p))
            || (line.starts_with("> Task :")
                && (line.trim_end().ends_with(" UP-TO-DATE")
                    || line.trim_end().ends_with(" FROM-CACHE")))
        {
            omitted += 1;
        } else {
            body.push_str(line);
        }
    }
    if omitted == 0 {
        return None;
    }
    body.push_str(&format!("\n[Omitted {omitted} build progress lines. Use read_file with offset and limit on {} to inspect the saved log.]",serde_json::to_string(path).ok()?));
    (body.len() <= 12288).then_some(body)
}

fn saved_log(path: &Path, dir: &Path, call: &str, total: usize) -> bool {
    let safe = |s: &str| {
        !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    };
    if !dir.is_absolute()
        || !dir.file_name().and_then(|s| s.to_str()).is_some_and(safe)
        || !safe(call)
        || total == 0
    {
        return false;
    }
    let terminal = dir.join("terminal");
    if path != terminal.join(format!("{call}.log")) {
        return false;
    }
    // The session root comes from the actor, never from the rendered path.
    // Reject redirects in the sessions, workspace, session and terminal folders.
    for folder in terminal.ancestors().take(4) {
        if !std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) {
            return false;
        }
    }
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == total as u64)
}

/// Replace only the exact originally rendered prefix, preserving reminders.
pub fn for_model(
    output: &ToolOutput,
    prompt: &str,
    args: &serde_json::Value,
    session_dir: impl FnOnce() -> std::path::PathBuf,
    call: &str,
    probe: &super::progress::Probe,
) -> Option<String> {
    let mode = std::env::var("GROK_TOOL_OUTPUT_MODE").ok()?;
    if !matches!(mode.as_str(), "structured" | "observe")
        || !(MIN_SOURCE..=MAX_SOURCE).contains(&prompt.len())
    {
        return None;
    }
    let (source, mut replacement) = match output {
        ToolOutput::ReadFile(ReadFileOutput::FileContent(fc)) => {
            let name = fc.absolute_path.file_name()?.to_str()?.to_ascii_lowercase();
            if !(name == "junit.xml" || (name.starts_with("test-") && name.ends_with(".xml")))
                || fc.offset.is_some()
                || fc.limit.is_some()
                || args.get("offset").is_some()
                || args.get("limit").is_some()
                || fc.raw_output.len() > MAX_SOURCE
                || fc.raw_output.lines().count() != fc.total_lines
                || !fc.extracted_images.is_empty()
                || sensitive(&fc.raw_output)
                || fc.content.lines().count() != fc.total_lines
            {
                return None;
            }
            (&fc.content, junit(&fc.raw_output)?)
        }
        ToolOutput::Bash(b)
            if !b.truncated
                && b.signal.is_none()
                && !b.timed_out
                && !sensitive(&b.output_for_prompt) =>
        {
            if !saved_log(
                Path::new(&b.output_file),
                &session_dir(),
                call,
                b.total_bytes,
            ) {
                return None;
            }
            (
                &b.output_for_prompt,
                build_log(&b.output_for_prompt, &b.output_file)?,
            )
        }
        _ => return None,
    };
    if replacement.len() + 512 >= source.len() {
        return None;
    }
    let suffix = prompt.strip_prefix(source)?;
    tracing::info!(
        event = "structured_tool_output",
        before_bytes = source.len(),
        after_bytes = replacement.len(),
        applied = mode == "structured"
    );
    probe.observe(if mode == "structured" {
        "output_shortened"
    } else {
        "output_candidate"
    });
    if mode != "structured" {
        return None;
    }
    replacement.push_str(suffix);
    Some(replacement)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn junit_keeps_all_failed_tests_and_rejects_partial_xml() {
        let xml = format!(
            r#"<testsuites><testsuite name="alpha"><properties><property name="noise" value="{}"/></properties><testcase name="ok"/><testcase name="A"><failure message="expected 1 &amp; got 2">root 1</failure></testcase></testsuite><testsuite name="beta"><testcase name="B"><error type="E"><![CDATA[root 2]]></error></testcase></testsuite></testsuites>"#,
            "a".repeat(6000)
        );
        let out = junit(&xml).unwrap();
        for item in [
            "root 1",
            "root 2",
            "expected 1",
            "alpha",
            "beta",
            "offset",
            "SHA-256",
        ] {
            assert!(out.contains(item));
        }
        assert!(!out.contains("noise"));
        // In CDATA, an ampersand is literal and must survive unchanged.
        assert!(
            junit(&xml.replace("root 2", "&external;"))
                .unwrap()
                .contains("&external;")
        );
        for bad in [
            xml.replace("</testsuite>", ""),
            format!("<!DOCTYPE x>{xml}"),
            format!("{xml}{xml}"),
            xml.replace("root 1", &"x".repeat(9000)),
            xml.replace("root 1", "&external;"),
        ] {
            assert!(junit(&bad).is_none());
        }
    }
    #[test]
    fn build_does_not_lose_middle_errors_or_terminal_status() {
        let text = format!(
            "exit: 1\n{}[ERROR] plugin resolution\nCaused by: missing\n{}BUILD FAILURE\n",
            "[INFO] Downloaded from repo\n".repeat(100),
            "Progress (1): ...\n".repeat(100)
        );
        let out = build_log(&text, "log").unwrap();
        for item in [
            "exit: 1",
            "[ERROR] plugin",
            "Caused by: missing",
            "BUILD FAILURE",
            "200 build",
            "read_file",
        ] {
            assert!(out.contains(item));
        }
        assert!(!allow_summary("请给我完整日志"));
        assert!(!allow_summary("show raw XML"));
        assert!(sensitive("Password: "));
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("sessions/work/owner");
        let terminal = dir.join("terminal");
        std::fs::create_dir_all(&terminal).unwrap();
        let path = terminal.join("id.log");
        std::fs::write(&path, b"x").unwrap();
        assert!(saved_log(&path, &dir, "id", 1));
        assert!(!saved_log(&path, &dir.with_file_name("another"), "id", 1));
        assert!(!saved_log(&path, &dir, "../id", 1));
        assert!(!saved_log(&path, &dir, "other", 1));
        assert!(!saved_log(&path, &dir, "id", 2));
    }
}
