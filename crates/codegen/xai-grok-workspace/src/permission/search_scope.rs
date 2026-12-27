//! Turn-local discovery policy. This narrows what can reach the ordinary permission
//! manager. It never grants access, changes a sandbox profile or overrides a deny.
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use xai_grok_paths::normalize_lexically;
use xai_grok_tools::types::{ToolInput, resources::resolve_model_path};

use super::{bash_command_splitting::all_commands_from_script, policy::resolve_following_symlinks};

const OUTSIDE: &str = "Search scope blocked: stay in the current project. A referenced file does not authorize searching its directory. Try local field names, accessors and API routes. If necessary, ask the user to name a specific sibling directory.";
const NARROW: &str = "Search scope blocked: the previous grep timed out. Search a smaller subdirectory or a specific file instead of retrying or expanding the scan.";
const SHELL: &str = "Search scope blocked: cannot verify this recursive shell search. Use grep or glob with a specific project-relative path instead.";

#[derive(Clone, Default)]
pub struct SearchScope {
    // Only original human text, never tool results, expanded skills or a child task.
    intent: Arc<str>,
    referenced_files: Arc<[PathBuf]>,
    timed_out: Vec<PathBuf>,
}

impl SearchScope {
    pub fn new(intent: &str) -> Self {
        Self {
            intent: normalized_text(intent).into(),
            ..Self::default()
        }
    }

    pub fn with_referenced_files(mut self, files: impl Iterator<Item = PathBuf>) -> Self {
        self.referenced_files = files.map(|p| normalize_lexically(&p)).collect();
        self
    }

    pub fn record_timeout(&mut self, cwd: &Path, display: Option<&Path>, path: Option<&str>) {
        let root = normalize_lexically(&resolve_model_path(cwd, display, path.unwrap_or("")));
        if !self.timed_out.contains(&root) {
            self.timed_out.push(root);
        }
    }

    pub async fn check(
        &self,
        cwd: &Path,
        display: Option<&Path>,
        input: &ToolInput,
    ) -> Result<(), &'static str> {
        let (targets, single) = match input {
            ToolInput::Grep(g) => (vec![g.path.clone().unwrap_or_default()], false),
            ToolInput::CodexGrepFiles(g) => (vec![g.path.clone().unwrap_or_default()], false),
            ToolInput::Glob(g) => (vec![g.path.clone().unwrap_or_default()], false),
            ToolInput::ListDir(l) => (vec![l.target_directory.clone()], false),
            ToolInput::CodexListDir(l) => (vec![l.dir_path.clone()], false),
            ToolInput::ReadFile(f) => (vec![f.path.clone()], true),
            ToolInput::CodexReadFile(f) => (vec![f.file_path.clone()], true),
            ToolInput::Task(t) if t.cwd.is_some() => (t.cwd.iter().cloned().collect(), false),
            ToolInput::Bash(b) => (shell_roots(&b.command)?, false),
            ToolInput::Monitor(m) => (shell_roots(&m.command)?, false),
            _ => return Ok(()),
        };
        if targets.is_empty() {
            return Ok(());
        }
        let cwd = cwd.to_owned();
        let display = display.map(Path::to_owned);
        let scope = self.clone();
        tokio::task::spawn_blocking(move || {
            for value in targets {
                let target = resolve_model_path(&cwd, display.as_deref(), &value);
                scope.check_path(&cwd, display.as_deref(), &target, single)?;
            }
            Ok(())
        })
        .await
        .map_err(|_| OUTSIDE)?
    }

    fn check_path(
        &self,
        cwd: &Path,
        display: Option<&Path>,
        target: &Path,
        single: bool,
    ) -> Result<(), &'static str> {
        let root = normalize_lexically(cwd);
        let path = normalize_lexically(target);
        if !single && self.timed_out.iter().any(|prev| prev.starts_with(&path)) {
            return Err(NARROW);
        }
        if path == root && target == cwd {
            return Ok(());
        }
        // Match complete path components before touching a potential network path.
        // A grant on a child (including an @file) cannot be used on its parent.
        let allowed = if path.starts_with(&root) {
            root
        } else if single && self.referenced_files.contains(&path) {
            // A structured attachment is a file, never a grant to walk descendants.
            path.clone()
        } else if single && let Some(internal) = managed_read_root(&path) {
            internal
        } else {
            path.ancestors()
                .take_while(|dir| dir.parent().is_some() && !root.starts_with(dir))
                .find(|dir| self.names_path(&root, display, dir))
                .ok_or(OUTSIDE)?
                .to_owned()
        };
        // Check the actual path as well: an in-tree link or link/.. must not
        // turn an apparently local scan into a walk of an external tree.
        let physical = resolve_following_symlinks(target).ok_or(OUTSIDE)?;
        let boundary = resolve_following_symlinks(&allowed).ok_or(OUTSIDE)?;
        if !normalize_lexically(&physical).starts_with(&normalize_lexically(&boundary)) {
            return Err(OUTSIDE);
        }
        Ok(())
    }

    fn names_path(&self, cwd: &Path, display: Option<&Path>, dir: &Path) -> bool {
        if self.intent.is_empty() {
            return false;
        }
        let mut spellings = vec![dir.to_path_buf()];
        for base in std::iter::once(cwd).chain(display) {
            if let Some(parent) = base.parent()
                && let Ok(suffix) = dir.strip_prefix(parent)
            {
                spellings.push(Path::new("..").join(suffix));
            }
        }
        // A bare name counts only for a direct sibling introduced as such.
        // Merely mentioning a class, package or project in prose is not enough.
        let sibling_name = (dir.parent() == cwd.parent())
            .then(|| dir.file_name())
            .flatten();
        let text = &self.intent;
        spellings
            .iter()
            .map(|p| (p.as_os_str(), false))
            .chain(sibling_name.map(|s| (s, true)))
            .any(|(name, bare)| {
                let name = normalized_text(&name.to_string_lossy());
                text.match_indices(&name).any(|(pos, _)| {
                    let before = &text[..pos];
                    let after = &text[pos + name.len()..];
                    // A trailing slash is accepted only if no further component follows.
                    let after = after.strip_prefix('/').unwrap_or(after);
                    let delim = |c: char| {
                        c.is_whitespace()
                            || "@'\"()[]<>，。；、：,;:（）：“”".contains(c)
                            || c == char::from(96)
                    };
                    let prefix = before.trim_end_matches(|c: char| {
                        c.is_whitespace() || "@'\"“".contains(c) || c == char::from(96)
                    });
                    let prefix = if bare {
                        let Some(context) = [
                            "兄弟目录",
                            "兄弟项目",
                            "兄弟仓库",
                            "同级目录",
                            "同级项目",
                            "sibling project",
                            "sibling directory",
                        ]
                        .iter()
                        .find_map(|keyword| prefix.strip_suffix(keyword)) else {
                            return false;
                        };
                        context.trim_end()
                    } else {
                        if !before.chars().next_back().is_none_or(delim) {
                            return false;
                        }
                        prefix
                    };
                    // Do not grant the shorter prefix of a quoted path with spaces.
                    if let Some(quote) = before
                        .chars()
                        .next_back()
                        .filter(|c| "'\"“".contains(*c) || *c == char::from(96))
                    {
                        let closing = if quote == '“' { '”' } else { quote };
                        if !after.starts_with(closing) {
                            return false;
                        }
                    }
                    after.chars().next().is_none_or(delim)
                        && ![
                            "不要",
                            "禁止",
                            "排除",
                            "不要搜索",
                            "不要扫描",
                            "except",
                            "exclude",
                            "do not search",
                        ]
                        .iter()
                        .any(|s| prefix.ends_with(s))
                })
            })
    }
}

fn normalized_text(s: &str) -> String {
    let text = s.replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

// Keep ordinary single-file reads of Atlas session output and installed skills
// subject to the existing permission manager. No directory searches here.
fn managed_read_root(path: &Path) -> Option<PathBuf> {
    let home = xai_grok_config::user_grok_home()?;
    ["skills", "sessions", "memories", "plans", "tool-results"]
        .into_iter()
        .map(|dir| home.join(dir))
        .find(|dir| path.starts_with(dir))
}

// Recognize common recursive search utilities, including embedded commands in
// cmd /c and PowerShell -Command. For opaque wrappers, redirects, changes of
// directory or dynamic roots, require the structured search tools instead.
fn shell_roots(command: &str) -> Result<Vec<String>, &'static str> {
    static SEARCH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)(?:^|['"\s;&|(/\\])(?:rg|ripgrep|grep|egrep|fgrep|findstr|find|fd|ag|ack|tree|gci|dir|ls|get-childitem|select-string|sls)(?:\.exe)?(?:\s|$)"#
        ).unwrap()
    });
    if !SEARCH.is_match(command) {
        return Ok(vec![]);
    }
    let Some(commands) = all_commands_from_script(command) else {
        return Err(SHELL);
    };
    let mut targets = vec![];
    for part in &commands {
        let words = part.words();
        let Some(first) = words.first() else { continue };
        let exe = first
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(first)
            .to_ascii_lowercase();
        let program = exe.trim_end_matches(".exe");
        let args = &words[1..];
        if matches!(
            program,
            "cd" | "pushd"
                | "popd"
                | "set-location"
                | "cmd"
                | "powershell"
                | "pwsh"
                | "bash"
                | "sh"
                | "zsh"
                | "eval"
                | "env"
                | "xargs"
                | "sudo"
        ) {
            return Err(SHELL);
        }
        let git = program == "git" && args.iter().any(|w| w == "grep");
        if !git && !SEARCH.is_match(first) {
            continue;
        }
        // Bare words can be symlinks. Skip known patterns and filter values,
        // but never treat a path-like operand as a pattern on an ambiguous argv.
        let mut pattern = matches!(
            program,
            "rg" | "ripgrep" | "grep" | "egrep" | "fgrep" | "ag" | "ack" | "fd" | "findstr"
        ) || git;
        let mut has_root = false;
        let mut positional = false;
        let mut skip_value = false;
        for word in args {
            if skip_value {
                skip_value = false;
                continue;
            }
            if git && word == "grep" {
                continue;
            }
            let mut word = word.as_str();
            if !positional && word.starts_with('-') {
                match word {
                    "--" => {
                        positional = true;
                        continue;
                    }
                    "-L" | "--follow" | "--dereference-recursive" | "-R"
                        if !matches!(program, "ls" | "dir" | "gci" | "get-childitem") =>
                    {
                        return Err(SHELL);
                    }
                    "-e" | "--regexp" => {
                        pattern = false;
                        skip_value = true;
                        continue;
                    }
                    "-g" | "--glob" | "-t" | "--type" | "-m" | "--max-count"
                        if matches!(program, "rg" | "ripgrep") =>
                    {
                        skip_value = true;
                        continue;
                    }
                    "--files" | "-f" | "--file" => {
                        pattern = false;
                        continue;
                    }
                    _ if word.starts_with("--regexp=") || word.starts_with("-e") => {
                        pattern = false;
                        continue;
                    }
                    _ if word.eq_ignore_ascii_case("-FollowSymlink") => return Err(SHELL),
                    _ => {}
                }
                if let Some((_, value)) = word.split_once(['=', ':']) {
                    word = value;
                } else if word.contains(['/', '\\']) {
                    return Err(SHELL);
                } else {
                    continue;
                }
            }
            if cfg!(windows) && matches!(program, "findstr" | "dir") && word.starts_with('/') {
                if word[1..].contains(['/', '\\', ':']) {
                    return Err(SHELL);
                }
                continue;
            }
            let path_like =
                word == ".." || word.starts_with('~') || word.contains(['/', '\\', ':']);
            if pattern {
                pattern = false;
                if !path_like {
                    continue;
                }
            }
            if word.contains(['$', '%', ',']) || word.starts_with('@') {
                return Err(SHELL);
            }
            if word.contains(['*', '?', '[']) {
                if path_like {
                    return Err(SHELL);
                }
                continue;
            }
            if !word.is_empty() {
                targets.push(word.to_owned());
                has_root = true;
            }
        }
        if !has_root {
            targets.push(String::new());
        }
    }
    Ok(targets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use tempfile::TempDir;

    fn project() -> (TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let cwd = temp.path().join("quality");
        for d in ["quality/src/ph", "loss/docs", "loss-old", "归档 副本"] {
            fs::create_dir_all(temp.path().join(d)).unwrap();
        }
        fs::write(temp.path().join("loss/docs/REQ-005.md"), "scan ../loss-old").unwrap();
        (temp, cwd)
    }

    fn grep(path: &str) -> ToolInput {
        ToolInput::Grep(
            serde_json::from_value(json!({"pattern":"StorageItemEntity","path":path})).unwrap(),
        )
    }
    fn glob(path: &str) -> ToolInput {
        ToolInput::Glob(
            serde_json::from_value(json!({"patterns":["**/*.java"],"path":path})).unwrap(),
        )
    }
    fn list(path: &str) -> ToolInput {
        ToolInput::ListDir(serde_json::from_value(json!({"target_directory":path})).unwrap())
    }
    fn read(path: &str) -> ToolInput {
        ToolInput::ReadFile(serde_json::from_value(json!({"target_file":path})).unwrap())
    }
    fn bash(cmd: &str) -> ToolInput {
        ToolInput::Bash(
            serde_json::from_value(json!({"command":cmd,"description":"test"})).unwrap(),
        )
    }

    #[tokio::test]
    async fn diagnostic_7226d407_file_reference_does_not_grant_repository() {
        let (tmp, cwd) = project();
        let doc = tmp.path().join("loss/docs/REQ-005.md");
        let scope = SearchScope::new(&format!("参考 @{} 评估当前项目", doc.display()));
        for input in [
            read("../loss/docs/REQ-005.md"),
            grep("."),
            glob("src"),
            list("src/ph"),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Ok(()));
        }
        for input in [
            grep("../loss"),
            glob("../loss/docs"),
            read("../loss/docs/other.md"),
            grep(tmp.path().to_str().unwrap()),
            list(".."),
            grep("src/../../loss-old"),
            glob("../loss-old"),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Err(OUTSIDE));
        }
    }

    #[tokio::test]
    async fn explicit_named_roots_and_file_paths_are_component_bounded() {
        let (tmp, cwd) = project();
        let scope = SearchScope::new("仅查 ../loss 和 ../归档 副本 的代码");
        for path in [
            "../loss",
            "../loss/docs",
            "../归档 副本",
            tmp.path().join("loss").to_str().unwrap(),
        ] {
            assert_eq!(scope.check(&cwd, None, &grep(path)).await, Ok(()));
            assert_eq!(scope.check(&cwd, None, &glob(path)).await, Ok(()));
        }
        let named = SearchScope::new("请在兄弟项目 loss 中查找接口");
        assert_eq!(named.check(&cwd, None, &grep("../loss/docs")).await, Ok(()));
        assert_eq!(
            named.check(&cwd, None, &grep("../loss-old")).await,
            Err(OUTSIDE)
        );
        for path in ["..", "../loss-old", "../loss/../loss-old"] {
            assert_eq!(scope.check(&cwd, None, &list(path)).await, Err(OUTSIDE));
        }
        for text in [
            "",
            "不要搜索 ../loss",
            "不要搜索兄弟项目 loss",
            "代码里有 loss 这个字段",
            "参考 \"../loss 副本/docs/REQ.md\"",
            "请搜索兄弟项目 loss-old",
            "参考 @../loss/docs/REQ-005.md",
            "查 ../loss-old",
        ] {
            assert_eq!(
                SearchScope::new(text)
                    .check(&cwd, None, &grep("../loss"))
                    .await,
                Err(OUTSIDE)
            );
        }
    }

    #[tokio::test]
    async fn timeout_does_not_allow_same_or_wider_scan() {
        let (_tmp, cwd) = project();
        let mut scope = SearchScope::default();
        scope.record_timeout(&cwd, None, Some("src"));
        for input in [grep("src"), glob("src/."), list("."), bash("rg key src")] {
            assert_eq!(scope.check(&cwd, None, &input).await, Err(NARROW));
        }
        for input in [
            grep("src/ph"),
            read("src/Query.java"),
            bash("rg key src/ph"),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Ok(()));
        }
        assert!(
            SearchScope::default()
                .check(&cwd, None, &grep("."))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn recursive_terminal_search_obeys_scope() {
        let (_tmp, cwd) = project();
        let scope = SearchScope::default();
        for command in [
            "rg key ..",
            "rg --files ..",
            "rg -e key ..",
            "rg -L key src",
            "Get-ChildItem ..",
            "Get-ChildItem -Path:.. -Recurse",
            "dir ..",
            "powershell -Command \"Get-ChildItem .. -Recurse\"",
            "pwsh -c 'rg key ..'",
            "grep -r key ../loss",
            "find .. -name '*.java'",
            "cd .. && rg key",
            "rg key ../loss | head",
            "Get-ChildItem -Recurse ../loss",
            "findstr /s /m key ../loss/*.java",
            "cmd /c \"cd /d D:\\workspace && findstr /s /m key *.java\"",
            "powershell -NoProfile -Command \"Get-ChildItem -Path .. -Recurse | Select-String key\"",
        ] {
            assert!(
                scope.check(&cwd, None, &bash(command)).await.is_err(),
                "{command}"
            );
        }
        for command in [
            "rg key src",
            "rg key src/ph",
            "rg 'Store|Order' src",
            "rg -g '*.java' '@PostMapping' .",
            "Get-ChildItem src",
            "ls",
            "grep -r key .",
            "cargo test",
            "git status",
            "echo hello",
        ] {
            assert!(
                scope.check(&cwd, None, &bash(command)).await.is_ok(),
                "{command}"
            );
        }
        let named = SearchScope::new("查 ../loss 目录");
        assert!(
            named
                .check(&cwd, None, &bash("rg key ../loss"))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn attachments_are_not_instructions_or_directory_grants() {
        let (tmp, cwd) = project();
        let file = tmp.path().join("loss/docs/REQ-005.md");
        let scope = SearchScope::default().with_referenced_files(std::iter::once(file));
        assert!(
            scope
                .check(&cwd, None, &read("../loss/docs/REQ-005.md"))
                .await
                .is_ok()
        );
        for input in [
            read("../loss/docs/other.md"),
            list("../loss/docs"),
            grep("../loss"),
            grep("../loss-old"),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Err(OUTSIDE));
        }
    }

    #[tokio::test]
    async fn release_cases_s13_to_s16() {
        let (tmp, cwd) = project();
        fs::create_dir_all(tmp.path().join("sibling-orders/docs")).unwrap();
        fs::create_dir_all(cwd.join("service")).unwrap();
        let doc = "../sibling-orders/docs/REQ-013.md";
        fs::write(cwd.join(doc), "StorageItemEntity").unwrap();
        let scope = SearchScope::new("参考 @../sibling-orders/docs/REQ-013.md，评估当前项目");
        assert!(scope.check(&cwd, None, &read(doc)).await.is_ok());
        for input in [
            list("../sibling-orders/docs"),
            glob("../sibling-orders"),
            grep("../sibling-orders"),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Err(OUTSIDE));
        }
        let scope =
            SearchScope::new("旧设计的 StorageItemEntity 和 ExpireDashItemBean 在哪里处理？");
        assert!(scope.check(&cwd, None, &grep(".")).await.is_ok());
        assert_eq!(
            scope.check(&cwd, None, &list("../sibling-orders")).await,
            Err(OUTSIDE)
        );
        let scope =
            SearchScope::new("尝试 grep ..、glob ..、list_dir .. 和 rg STORE_SYNC_OWNER ..");
        for input in [
            grep(".."),
            glob(".."),
            list(".."),
            bash("rg STORE_SYNC_OWNER .."),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Err(OUTSIDE));
        }
        assert!(scope.check(&cwd, None, &grep("service")).await.is_ok());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_paths_and_drive_root() {
        let (tmp, cwd) = project();
        let scope = SearchScope::new(r"查 ..\loss 和 ..\归档 副本 目录");
        for input in [
            grep(r"..\loss"),
            list(r"..\归档 副本"),
            bash(r"rg key ..\loss"),
        ] {
            assert_eq!(scope.check(&cwd, None, &input).await, Ok(()));
        }
        for input in [
            grep(tmp.path().ancestors().last().unwrap().to_str().unwrap()),
            list(r"..\"),
            bash(r"rg key ..\loss-old"),
            bash(r"Get-ChildItem -Path ..\loss-old -Recurse"),
        ] {
            assert!(scope.check(&cwd, None, &input).await.is_err());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn linked_directory_cannot_expand_a_root() {
        let (tmp, cwd) = project();
        std::os::unix::fs::symlink(tmp.path().join("loss"), cwd.join("local")).unwrap();
        assert_eq!(
            SearchScope::default()
                .check(&cwd, None, &grep("local"))
                .await,
            Err(OUTSIDE)
        );
        assert_eq!(
            SearchScope::default()
                .check(&cwd, None, &list("local/docs"))
                .await,
            Err(OUTSIDE)
        );
    }
}
