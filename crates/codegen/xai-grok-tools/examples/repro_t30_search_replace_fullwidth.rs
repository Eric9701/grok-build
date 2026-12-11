//! T-30 可复现用例：中文全角标点让 `search_replace` 精确匹配失败。
//!
//! 样本按诊断里的失败形态写：文件里是 `：` `！！` `，` `（` `）`，模型却发出半角。
//!
//! ```text
//! $env:PROTOC = (Resolve-Path "bin/protoc-win64/bin/protoc.exe").Path
//! cargo run -p xai-grok-tools --example repro_t30_search_replace_fullwidth
//! ```
//!
//! 退出码 0：关闭回退时精确匹配失败且能指出最近行；默认回退能改掉纯标点差异；
//! 后半句不同的时候不会误改，但仍给出最近行。

use std::collections::HashMap;
use std::sync::Arc;

use xai_grok_tools::computer::local::LocalFs;
use xai_grok_tools::implementations::grok_build::SearchReplaceTool;
use xai_grok_tools::implementations::grok_build::search_replace::SearchReplaceParams;
use xai_grok_tools::notification::ToolNotificationHandle;
use xai_grok_tools::types::output::SearchReplaceOutput;
use xai_grok_tools::types::resources::{
    Cwd, FileSystem, NotificationHandle, Params, Resources,
};
use xai_grok_tools::types::template_renderer::TemplateRenderer;
use xai_grok_tools::types::tool::ToolKind;
use xai_grok_tools::types::tool_metadata::test_ctx;
use xai_tool_runtime::Tool;

const FILE_BODY: &str = "\
前置说明
4. **搜索/过滤模式**下（`modifyItemPosition < 0`）点击该键：Toast 提示\"搜索模式下不支持扫码定位！！\"，不保存、不开灯、不打开下一项。
搜索模式下不支持扫码定位，请先清空搜索词后再重试。
";

/// 模型把全角标点写成了半角，其余文字与第 2 行一致。
const PUNCT_ONLY_OLD: &str = "\
4. **搜索/过滤模式**下(`modifyItemPosition < 0`)点击该键:Toast 提示\"搜索模式下不支持扫码定位!!\",不保存、不开灯、不打开下一项。";

const PUNCT_ONLY_NEW: &str = "\
4. **搜索/过滤模式**下（`modifyItemPosition < 0`）点击该键：Toast 提示\"搜索模式下请先退出过滤\"，不保存、不开灯、不打开下一项。";

/// 前半段只有第 3 行有，后半段是文件里没有的话。不能整句替换，最近行应落在第 3 行。
const WORDING_OLD: &str = "请先清空搜索词后再重试,这次点击无效。";

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut failed = false;
    failed |= !exact_match_miss_still_names_the_line().await;
    failed |= !default_fallback_replaces_fullwidth_punctuation().await;
    failed |= !different_wording_is_not_replaced_but_hinted().await;
    if failed {
        std::process::exit(1);
    }
    println!("T-30 三个观察都符合预期。");
}

async fn exact_match_miss_still_names_the_line() -> bool {
    println!("--- 1. 关闭归一化回退：精确匹配失败（修复前模型看到的结果）---");
    let dir = temp_dir("exact");
    let path = dir.join("note.md");
    std::fs::write(&path, FILE_BODY).expect("write sample");
    let output = run_replace(
        &dir,
        "note.md",
        PUNCT_ONLY_OLD,
        PUNCT_ONLY_NEW,
        false,
    )
    .await;
    let SearchReplaceOutput::NoMatchesFound(error) = output else {
        eprintln!("预期 NoMatchesFound，实际 {output:?}");
        return false;
    };
    println!("{}", error.message);
    let ok = error.message.contains("Nearest match: line 2:");
    if ok {
        println!("已复现精确匹配失败，并且错误里指出了第 2 行。");
    } else {
        eprintln!("精确匹配失败了，但没有指出第 2 行。");
    }
    ok
}

async fn default_fallback_replaces_fullwidth_punctuation() -> bool {
    println!("--- 2. 默认开启归一化回退：只差全角/半角标点时直接改成功 ---");
    let dir = temp_dir("fallback");
    let path = dir.join("note.md");
    std::fs::write(&path, FILE_BODY).expect("write sample");
    let output = run_replace(&dir, "note.md", PUNCT_ONLY_OLD, PUNCT_ONLY_NEW, true).await;
    let SearchReplaceOutput::EditsApplied(applied) = output else {
        eprintln!("预期 EditsApplied，实际 {output:?}");
        return false;
    };
    let written = std::fs::read_to_string(&path).unwrap_or_default();
    let ok = applied.unicode_normalized && written.contains("请先退出过滤");
    if ok {
        println!("已用归一化匹配完成替换，unicode_normalized=true。");
        println!("{written}");
    } else {
        eprintln!(
            "替换结果不对：unicode_normalized={} 文件=\n{written}",
            applied.unicode_normalized
        );
    }
    ok
}

async fn different_wording_is_not_replaced_but_hinted() -> bool {
    println!("--- 3. 后半句不同：不能误替换，但仍要指出最近行 ---");
    let dir = temp_dir("wording");
    let path = dir.join("note.md");
    std::fs::write(&path, FILE_BODY).expect("write sample");
    let output = run_replace(&dir, "note.md", WORDING_OLD, "替换后的句子。", true).await;
    let SearchReplaceOutput::NoMatchesFound(error) = output else {
        eprintln!("后半句不同却被替换了: {output:?}");
        return false;
    };
    println!("{}", error.message);
    let written = std::fs::read_to_string(&path).unwrap_or_default();
    let ok = error.message.contains("Nearest match: line 3:") && written == FILE_BODY;
    if ok {
        println!("没有误改文件，错误指向第 3 行。");
    } else {
        eprintln!("提示或文件内容不符合预期。");
    }
    ok
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "t30-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

async fn run_replace(
    cwd: &std::path::Path,
    file_name: &str,
    old_string: &str,
    new_string: &str,
    unicode_normalized_fallback: bool,
) -> SearchReplaceOutput {
    let mut resources = Resources::new();
    resources.insert(Cwd(cwd.to_path_buf()));
    resources.insert(FileSystem(Arc::new(LocalFs)));
    resources.insert(NotificationHandle(ToolNotificationHandle::noop()));
    let edit_params = HashMap::from([
        ("old_string".to_owned(), "old_string".to_owned()),
        ("new_string".to_owned(), "new_string".to_owned()),
        ("replace_all".to_owned(), "replace_all".to_owned()),
    ]);
    resources.insert(TemplateRenderer::new(
        HashMap::from([
            (ToolKind::Read, "read_file".to_owned()),
            (ToolKind::Execute, "run_terminal_cmd".to_owned()),
        ]),
        HashMap::from([(ToolKind::Edit, edit_params)]),
    ));
    resources.insert(Params(SearchReplaceParams {
        skip_read_before_edit: true,
        empty_old_string_does_not_override: false,
        unicode_normalized_fallback,
        include_user_edit_hint: false,
    }));
    let input = xai_grok_tools::implementations::grok_build::search_replace::SearchReplaceInput {
        file_path: file_name.to_owned(),
        old_string: old_string.to_owned(),
        new_string: new_string.to_owned(),
        replace_all: false,
    };
    Tool::run(
        &SearchReplaceTool,
        test_ctx(resources.into_shared()),
        input,
    )
    .await
    .unwrap_or_else(|error| panic!("search_replace 调用失败: {error}"))
}
