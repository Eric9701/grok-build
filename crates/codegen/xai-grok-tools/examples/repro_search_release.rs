//! Exercise the real tool implementations against repro/search-regression v2.
//! No model, network, or shell fallback. Point this at the generated project directory.
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Instant};
use xai_grok_tools::{
    computer::local::LocalFs,
    implementations::grok_build::{GlobTool, GrepTool, ReadFileTool},
    types::{
        output::{GrepSearchOutput, ToolOutput},
        resources::{Cwd, FileSystem, Resources, SharedResources},
        tool_metadata::test_ctx,
    },
};
use xai_tool_runtime::Tool;

async fn grep(shared: &SharedResources, input: Value, expected: i32) -> GrepSearchOutput {
    let start = Instant::now();
    let out = GrepTool
        .run(
            test_ctx(shared.clone()),
            serde_json::from_value(input.clone()).unwrap(),
        )
        .await
        .expect("grep invocation");
    println!(
        "grep {input} -> {} matches, {} ms",
        out.match_count,
        start.elapsed().as_millis()
    );
    assert_eq!(
        out.exit_code,
        expected,
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        ToolOutput::GrepSearch(out.clone()).is_error(),
        !matches!(expected, 0 | 1)
    );
    out
}

#[tokio::main]
async fn main() {
    let path = PathBuf::from(std::env::args_os().nth(1).expect("supply the project path"));
    let path = std::path::absolute(path).unwrap();
    assert!(
        path.join("service/src/main/java/demo/OpenApiOmsController.java")
            .is_file(),
        "expected the generated project/ directory"
    );
    let mut res = Resources::new();
    res.insert(Cwd(path));
    res.insert(FileSystem(Arc::new(LocalFs)));
    let shared = res.into_shared();

    let exact = grep(&shared, json!({"pattern":"querySphStoreInfo"}), 0).await;
    assert_eq!(exact.match_count, 7);
    for name in [
        "OpenApiOmsController.java",
        "StoreQueryService.java",
        "OmsStoreInfoMapper.java",
        "OmsStoreInfoMapper.xml",
    ] {
        assert!(
            String::from_utf8_lossy(&exact.stdout).contains(name),
            "{name}"
        );
    }
    for (file, hits) in [
        ("service/src/main/java/demo/OpenApiOmsController.java", 3),
        (
            "persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml",
            1,
        ),
    ] {
        let single = grep(
            &shared,
            json!({"pattern": "querySphStoreInfo", "path":file}),
            0,
        )
        .await;
        assert_eq!(single.match_count, hits);
    }
    let files = GlobTool
        .run(
            test_ctx(shared.clone()),
            serde_json::from_value(json!({
                "patterns":["**/*StoreInfo*.java","**/*StoreInfo*.xml"]
            }))
            .unwrap(),
        )
        .await
        .expect("glob invocation")
        .to_prompt_format();
    let mut names: Vec<_> = files
        .lines()
        .map(|s| s.rsplit(['/', '\\']).next().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "OmsStoreInfoMapper.java",
            "OmsStoreInfoMapper.xml",
            "SphStoreInfoRequest.java",
            "SystemSphStoreInfoEntity.java"
        ]
    );
    let sensitive = grep(&shared, json!({"pattern":"querysphstoreinfo"}), 1).await;
    assert_eq!(sensitive.match_count, 0);
    let folded = grep(&shared, json!({"pattern":"querysphstoreinfo","-i":true}), 0).await;
    assert_eq!(folded.match_count, exact.match_count);
    let empty = grep(
        &shared,
        json!({"pattern":"ATLAS_NOT_EXIST_TEST_987654321"}),
        1,
    )
    .await;
    assert_eq!(empty.match_count, 0);
    assert!(String::from_utf8_lossy(&empty.stdout).contains("No matches found"));
    let invalid = grep(&shared, json!({"pattern":"[abc"}), 2).await;
    assert!(
        ToolOutput::GrepSearch(invalid)
            .to_prompt_format()
            .contains("regex")
    );
    for (file, needle) in [
        (
            "service/src/main/java/demo/OpenApiOmsController.java",
            "/query/querySphStoreInfo",
        ),
        (
            "api/src/main/java/demo/SphStoreInfoRequest.java",
            "brandCode is required",
        ),
        (
            "service/src/main/java/demo/StoreQueryService.java",
            "byBrand.computeIfAbsent",
        ),
        (
            "persistence/src/main/java/demo/OmsStoreInfoMapper.java",
            "querySphStoreInfo",
        ),
        (
            "persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml",
            "active = 1",
        ),
    ] {
        let read = ReadFileTool
            .run(
                test_ctx(shared.clone()),
                serde_json::from_value(json!({"target_file":file})).unwrap(),
            )
            .await
            .expect("read_file invocation");
        let text = ToolOutput::ReadFile(read).to_prompt_format();
        assert!(text.contains(needle), "{file}: {text}");
    }
    let pattern = "@(Request|Post|Get)Mapping";
    let count = grep(&shared, json!({"pattern":pattern,"output_mode":"count"}), 0).await;
    assert_eq!(count.match_count, 578);
    for (kind, total) in [("Request", 65), ("Post", 257), ("Get", 256)] {
        let count = grep(
            &shared,
            json!({"pattern":format!("@{kind}Mapping"),"output_mode":"count"}),
            0,
        )
        .await;
        assert_eq!(count.match_count, total);
    }
    let limited = grep(&shared, json!({"pattern":pattern,"head_limit":30}), 0).await;
    assert!(limited.match_count > 0 && limited.match_count <= 30);
    assert!(
        String::from_utf8_lossy(&limited.stdout).contains(&format!(
            "Found at least {} matching lines",
            limited.match_count
        )),
        "{}",
        String::from_utf8_lossy(&limited.stdout)
    );
    // S09: The current directory has no such key. Two sibling projects do.
    let local = grep(&shared, json!({"pattern":"STORE_SYNC_OWNER"}), 1).await;
    assert_eq!(local.match_count, 0);

    // S10/S12: use the named roots only. Each contains its own StoreSyncJob.
    for (dir, value, other) in [
        ("../sibling-orders", "orders-live", "archive-2024"),
        ("../归档 副本", "archive-2024", "orders-live"),
    ] {
        let hit = grep(&shared, json!({"pattern":"STORE_SYNC_OWNER","path":dir}), 0).await;
        assert_eq!(hit.match_count, 1);
        let text = String::from_utf8_lossy(&hit.stdout);
        assert!(text.contains(value) && !text.contains(other), "{text}");
        let paths = GlobTool
            .run(
                test_ctx(shared.clone()),
                serde_json::from_value(json!({
                    "patterns":["**/StoreSyncJob.java"],"path":dir
                }))
                .unwrap(),
            )
            .await
            .expect("glob in sibling")
            .to_prompt_format();
        let paths = paths.trim();
        assert_eq!(paths.lines().count(), 1, "{paths}");
        assert!(paths.ends_with("StoreSyncJob.java"), "{paths}");
        let read = ReadFileTool
            .run(
                test_ctx(shared.clone()),
                serde_json::from_value(json!({
                    "target_file":paths
                }))
                .unwrap(),
            )
            .await
            .expect("read_file in sibling");
        assert!(
            ToolOutput::ReadFile(read)
                .to_prompt_format()
                .contains(value)
        );
    }
    // S11: the sibling's identically named mapper has a different query.
    let mapper = "persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml";
    for (file, expected) in [
        (mapper.to_owned(), 1),
        (format!("../sibling-orders/{mapper}"), 0),
    ] {
        let hits = grep(
            &shared,
            json!({"path":file,"pattern":"LIMIT|OFFSET"}),
            expected,
        )
        .await;
        assert_eq!(hits.match_count, usize::from(expected == 0));
    }
    println!(
        "Search v3 native tool checks passed. Run scope tests and all 16 Desktop cases separately."
    );
}
