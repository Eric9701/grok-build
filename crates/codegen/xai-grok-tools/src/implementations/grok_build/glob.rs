//! Batch filename lookup. Filter rg's normal file list rather than passing
//! positive --glob overrides that would re-include ignored files.
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use xai_tool_runtime::{ToolCallContext, ToolError, ToolErrorKind};

use crate::types::output::ToolOutput;
use crate::types::resources::{DenyReadGlobs, DisplayCwd, display_cwd_or_cwd, resolve_model_path};
use crate::types::tool::{ToolKind, ToolNamespace};
use crate::types::tool_metadata::{ToolMetadata, resolve_cwd, shared_resources};

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
pub struct GlobInput {
    /// One to 32 filename patterns relative to path. Use **/ for any depth.
    pub patterns: Vec<String>,
    /// Directory to search. Defaults to the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Maximum paths to return (1–200, default 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Debug, Default)]
pub struct GlobTool;

impl ToolMetadata for GlobTool {
    fn kind(&self) -> ToolKind {
        ToolKind::Glob
    }
    fn tool_namespace(&self) -> ToolNamespace {
        ToolNamespace::GrokBuild
    }
    fn description_template(&self) -> &str {
        r#"Find files by name in one directory traversal. Batch patterns like ["**/Foo.java", "**/Bar.java"] in one call instead of recursive shell searches. Stay in the project or a directory explicitly named by the user. An external file reference does not include its directory. Paths use / in patterns. Respects ignore rules and skips hidden files. For file contents use the content search tool."#
    }
}

fn error(message: impl ToString) -> ToolError {
    ToolError::new(ToolErrorKind::Execution, message.to_string())
}

fn compile(patterns: &[String]) -> Result<GlobSet, ToolError> {
    if !(1..=32).contains(&patterns.len()) {
        return Err(error("Supply 1 to 32 filename patterns"));
    }
    let mut set = GlobSetBuilder::new();
    for pattern in patterns {
        if pattern.trim().is_empty() || pattern.len() > 1024 {
            return Err(error("Each glob must be nonempty and at most 1024 bytes"));
        }
        set.add(
            GlobBuilder::new(&pattern.replace('\\', "/"))
                .literal_separator(true)
                .case_insensitive(cfg!(windows))
                .build()
                .map_err(error)?,
        );
    }
    set.build().map_err(error)
}

impl xai_tool_runtime::Tool for GlobTool {
    type Args = GlobInput;
    type Output = ToolOutput;

    fn id(&self) -> xai_tool_protocol::ToolId {
        xai_tool_protocol::ToolId::new("glob").expect("valid tool id")
    }

    fn description(
        &self,
        _: &xai_tool_runtime::ListToolsContext,
    ) -> xai_tool_types::ToolDescription {
        xai_tool_types::ToolDescription::new("glob", self.sanitized_description_template())
    }

    fn capabilities(&self) -> xai_tool_protocol::ToolCapabilities {
        xai_tool_protocol::ToolCapabilities {
            is_read_only: true,
            tool_scope: Some(xai_tool_protocol::ToolScope::Read),
            ..Default::default()
        }
    }

    #[tracing::instrument(name = "tool.glob", skip_all)]
    async fn run(&self, ctx: ToolCallContext, input: GlobInput) -> Result<ToolOutput, ToolError> {
        let limit = input.limit.unwrap_or(50);
        if !(1..=200).contains(&limit) {
            return Err(error("limit must be between 1 and 200"));
        }
        let patterns = compile(&input.patterns)?;
        let resources = shared_resources(&ctx)?;
        let cwd = resolve_cwd(&ctx, &resources).await?;
        let (display, denied) = {
            let res = resources.lock().await;
            (
                res.get::<DisplayCwd>().map(|d| d.0.clone()),
                res.get::<DenyReadGlobs>()
                    .map(|d| d.0.clone())
                    .unwrap_or_default(),
            )
        };
        let root = resolve_model_path(
            &cwd,
            display.as_deref(),
            input.path.as_deref().unwrap_or(""),
        );
        crate::types::memory_v2::validate_memory_v2_read(&resources, &root)
            .await
            .map_err(error)?;
        let display_root = root
            .strip_prefix(&cwd)
            .map(|suffix| display_cwd_or_cwd(&cwd, display.as_deref()).join(suffix))
            .unwrap_or_else(|_| root.clone());
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            list(&root, &display_root, &patterns, &denied, limit),
        )
        .await
        .map_err(|_| error("Filename search timed out. Narrow the search directory."))??;
        Ok(ToolOutput::Text(result.into()))
    }
}

async fn list(
    root: &Path,
    display_root: &Path,
    patterns: &GlobSet,
    denied: &[String],
    limit: usize,
) -> Result<String, ToolError> {
    if !tokio::fs::metadata(root).await.map_err(error)?.is_dir() {
        return Err(error("Search path must be a directory"));
    }
    let mut cmd = Command::new(super::grep::ripgrep::rg_path()?);
    cmd.args(["--no-config", "--files", "--null"]);
    for deny in denied {
        cmd.arg("--glob").arg(format!("!{deny}"));
    }
    cmd.arg("--")
        .arg(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::util::detach_search_command(&mut cmd);
    let mut child = cmd.spawn().map_err(error)?;
    let mut files = BufReader::new(child.stdout.take().expect("piped stdout")).split(0);
    let stderr = child.stderr.take().expect("piped stderr");
    let mut output = String::new();
    let mut count = 0;
    let mut errors = Vec::new();
    let scan = async {
        while let Some(bytes) = files.next_segment().await? {
            let path = String::from_utf8_lossy(&bytes);
            let Ok(relative) = Path::new(path.as_ref()).strip_prefix(root) else {
                continue;
            };
            if !patterns.is_match(relative) {
                continue;
            }
            let name = display_root.join(relative).display().to_string();
            if count == limit || output.len() + name.len() + 1 > crate::DEFAULT_TOOL_OUTPUT_BYTES {
                let _ = child.start_kill();
                return Ok::<_, std::io::Error>(true);
            }
            output.push_str(&name);
            output.push('\n');
            count += 1;
        }
        Ok(false)
    };
    let drain = async {
        let mut stderr = stderr;
        (&mut stderr).take(4096).read_to_end(&mut errors).await?;
        tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await
    };
    let (truncated, _) = tokio::try_join!(scan, drain).map_err(error)?;
    if truncated {
        crate::util::reap_killed_search_child(&mut child).await;
        output.push_str("Results truncated. Narrow the path or patterns.");
    } else {
        let status = child.wait().await.map_err(error)?;
        if !matches!(status.code(), Some(0 | 1)) {
            return Err(error(format!(
                "File search failed ({status}): {}",
                String::from_utf8_lossy(&errors)
            )));
        }
    }
    if output.is_empty() {
        output.push_str("No matching files found.");
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::resources::{Cwd, Resources};
    use crate::types::tool_metadata::test_ctx;
    use std::fs;
    use xai_tool_runtime::Tool;

    #[tokio::test]
    async fn batch_names_respect_ignore_deny_limits_and_display_root() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("项目 src");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("nested")).unwrap();
        fs::create_dir(dir.join(".git")).unwrap();
        fs::write(dir.join(".gitignore"), "Ignored.java\n").unwrap();
        for name in [
            "Foo.java",
            "nested/Bar.java",
            "Ignored.java",
            "Secret.java",
            ".Hidden.java",
            "Other.txt",
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        let display = temp.path().join("display");
        let mut res = Resources::new();
        res.insert(Cwd(temp.path().to_path_buf()));
        res.insert(DisplayCwd(display.clone()));
        res.insert(DenyReadGlobs(vec!["**/Secret.java".into()]));
        let shared = res.into_shared();
        let mut input = GlobInput {
            path: Some(display.join("项目 src").display().to_string()),
            patterns: vec![
                "**/Foo.java".into(),
                "**/Bar.java".into(),
                "**/*.java".into(),
            ],
            limit: None,
        };
        let output = GlobTool
            .run(test_ctx(shared.clone()), input.clone())
            .await
            .unwrap()
            .to_prompt_format();
        assert_eq!(output.lines().count(), 2, "{output}");
        assert!(
            output.contains("Foo.java")
                && output.contains("Bar.java")
                && output.contains("display")
        );
        input.limit = Some(1);
        let output = GlobTool
            .run(test_ctx(shared.clone()), input.clone())
            .await
            .unwrap()
            .to_prompt_format();
        assert!(output.contains("Results truncated"));
        input.patterns = vec!["**/*.xyz".into()];
        assert!(
            GlobTool
                .run(test_ctx(shared.clone()), input.clone())
                .await
                .unwrap()
                .to_prompt_format()
                .contains("No matching")
        );
        input.path = Some("missing".into());
        assert!(GlobTool.run(test_ctx(shared), input).await.is_err());
    }

    #[test]
    fn rejects_empty_or_invalid_patterns() {
        assert!(compile(&[]).is_err());
        assert!(compile(&["".into()]).is_err());
        assert!(compile(&["[".into()]).is_err());
        assert!(compile(&vec!["*.java".into(); 33]).is_err());
    }
}
