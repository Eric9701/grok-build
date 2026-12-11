//! T-27 可复现用例：Windows 上匿名管道的阻塞 `ReadFile` 占满 Tokio `spawn_blocking` 池。
//!
//! 只在 Windows 上复现。会话运行时把 blocking 池上限设为 16；这里把上限降到 4，
//! 用同样的机制在几秒内看到卡死，再跑当前的 `LocalTerminalBackend` 确认不再卡。
//!
//! ```text
//! $env:PROTOC = (Resolve-Path "bin/protoc-win64/bin/protoc.exe").Path
//! cargo run -p xai-grok-tools --example repro_t27_windows_blocking_pool
//! ```
//!
//! 退出码 0：旧路径已复现卡死，且当前终端后端在同样的小池子上不再卡死。

use std::process::Stdio;
use std::time::Duration;

const POOL: usize = 4;
const PROBE_BUDGET: Duration = Duration::from_millis(800);

fn main() {
    #[cfg(not(windows))]
    {
        eprintln!("T-27 只在 Windows 上复现（匿名管道 ReadFile 无法随 Future 取消）。");
        std::process::exit(2);
    }
    #[cfg(windows)]
    {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(POOL)
            .build()
            .expect("runtime");
        let code = rt.block_on(async {
            if !reproduce_legacy_pipe_leak().await {
                return 1;
            }
            let local = tokio::task::LocalSet::new();
            local.run_until(fixed_backend_stays_responsive()).await
        });
        std::process::exit(code);
    }
}

#[cfg(windows)]
async fn reproduce_legacy_pipe_leak() -> bool {
    println!("--- T-27 修复前路径：取消 Future 后 ReadFile 线程不返回 ---");
    let shell = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned());
    let mut children = Vec::with_capacity(POOL);
    for _ in 0..POOL {
        let mut cmd = tokio::process::Command::new(&shell);
        cmd.args(["/D", "/C", "ping -n 40 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        match cmd.spawn() {
            Ok(child) => children.push(child),
            Err(error) => {
                eprintln!("无法启动 cmd 来占住管道: {error}");
                return false;
            }
        }
    }
    tokio::time::sleep(Duration::from_millis(150)).await;

    let mut leaked = 0usize;
    let mut stdouts = Vec::with_capacity(POOL);
    for child in &mut children {
        let Some(stdout) = child.stdout.take() else {
            eprintln!("子进程没有 stdout 管道");
            return false;
        };
        stdouts.push(stdout);
    }
    for stdout in &mut stdouts {
        let timed_out = tokio::time::timeout(Duration::from_millis(400), async {
            let mut buf = [0u8; 8];
            let _ = tokio::io::AsyncReadExt::read(stdout, &mut buf).await;
        })
        .await
        .is_err();
        if timed_out {
            leaked += 1;
        }
    }

    let probe_starved = tokio::time::timeout(PROBE_BUDGET, tokio::task::spawn_blocking(|| 1u8))
        .await
        .is_err();
    println!(
        "取消了 {leaked}/{POOL} 次管道读取；随后 spawn_blocking 在 {PROBE_BUDGET:?} 内{}",
        if probe_starved {
            "没有返回"
        } else {
            "仍然返回了"
        }
    );

    for child in &mut children {
        let _ = child.start_kill();
    }
    drop(stdouts);
    for mut child in children {
        let _ = child.wait().await;
    }

    let recovered = wait_until_pool_recovers().await;
    if !recovered {
        eprintln!("结束占管道的进程后，blocking 池仍未恢复，用例本身不可靠。");
        return false;
    }
    if leaked == POOL && probe_starved {
        println!("已复现：{POOL} 个 blocking 线程被无法取消的 ReadFile 占满，池子不再接受新任务。");
        true
    } else {
        eprintln!("未能复现。需要 leaked={POOL} 且 spawn_blocking 超时，实际 leaked={leaked} starved={probe_starved}。");
        false
    }
}

#[cfg(windows)]
async fn wait_until_pool_recovers() -> bool {
    for _ in 0..20 {
        if tokio::time::timeout(Duration::from_millis(200), tokio::task::spawn_blocking(|| ()))
            .await
            .is_ok()
        {
            return true;
        }
    }
    false
}

#[cfg(windows)]
async fn fixed_backend_stays_responsive() -> i32 {
    use xai_grok_tools::computer::local::{LocalTerminalBackend, SearchShadowConfig};
    use xai_grok_tools::computer::types::TerminalBackend;

    println!("--- T-27 当前 LocalTerminalBackend：同样 {POOL} 线程的池子上挂 8 个长命令 ---");
    let backend = LocalTerminalBackend::new_local_with_login_shell_capture(
        SearchShadowConfig {
            find_bfs: false,
            grep_ugrep: false,
        },
        false,
        None,
        None,
    );
    let mut task_ids = Vec::new();
    for index in 0..8 {
        let mut request = terminal_request(&format!("t27-fixed-{index}"));
        request.command = "ping -n 20 127.0.0.1 >nul".to_owned();
        match backend.run_background(request).await {
            Ok(handle) => task_ids.push(handle.task_id),
            Err(error) => {
                eprintln!("run_background 失败: {error}");
                backend.cancel();
                return 1;
            }
        }
    }
    tokio::time::sleep(Duration::from_millis(400)).await;

    let blocking_ok = tokio::time::timeout(PROBE_BUDGET, tokio::task::spawn_blocking(|| 7u8))
        .await
        .ok()
        .and_then(|joined| joined.ok())
        == Some(7);
    let probe_path = std::env::temp_dir().join(format!("t27-fs-probe-{}.txt", std::process::id()));
    let fs_ok = tokio::time::timeout(
        PROBE_BUDGET,
        tokio::fs::write(&probe_path, b"ok"),
    )
    .await
    .is_ok();
    let _ = tokio::fs::remove_file(&probe_path).await;

    for id in &task_ids {
        backend.kill_task(id).await;
    }
    backend.cancel();

    if blocking_ok && fs_ok {
        println!("未再卡死：8 个后台命令存活时，spawn_blocking 和 tokio::fs 都在 {PROBE_BUDGET:?} 内完成。");
        0
    } else {
        eprintln!("当前后端仍卡住了池子：spawn_blocking={blocking_ok} tokio::fs={fs_ok}");
        1
    }
}

#[cfg(windows)]
fn terminal_request(tool_call_id: &str) -> xai_grok_tools::computer::types::TerminalRunRequest {
    xai_grok_tools::computer::types::TerminalRunRequest {
        command: String::new(),
        working_directory: std::env::temp_dir(),
        env: std::collections::HashMap::new(),
        timeout: Duration::from_secs(30),
        output_byte_limit: 10_000,
        output_file: std::env::temp_dir().join(format!(
            "t27-{tool_call_id}-{}.out",
            std::process::id()
        )),
        notification_handle: xai_grok_tools::notification::ToolNotificationHandle::noop(),
        tool_call_id: tool_call_id.to_owned(),
        display_command: None,
        auto_background_on_timeout: false,
        foreground_block_budget: None,
        kind: xai_grok_tools::computer::types::TaskKind::Bash,
        owner_session_id: None,
        description: None,
    }
}
