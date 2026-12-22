//! Read-only diagnostics for one live MCP pool. Never retain arguments,
//! command lines, URLs, environment variables, tool results or raw errors.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct RuntimeStats {
    pub pid: Option<u32>,
    pub startup_ms: Option<u64>,
    pub spawn_ms: u64,
    pub init_issue: Option<&'static str>,
    pub tool_count: usize,
    pub calls: u64,
    pub last_call_ms: Option<u64>,
    pub last_call_failed: bool,
}

impl McpClient {
    pub(super) fn record_call(&self) -> u64 {
        let mut stats = self.runtime.lock();
        stats.calls += 1;
        stats.last_call_failed = false;
        stats.last_call_ms = Some(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        );
        stats.calls
    }

    pub(super) fn finish_call(&self, sequence: u64, failed: bool) {
        let mut stats = self.runtime.lock();
        // A slower earlier call must not overwrite the latest call's result.
        if stats.calls == sequence {
            stats.last_call_failed = failed;
        }
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRuntimeRow {
    pub name: String,
    pub state: &'static str,
    pub pid: Option<u32>,
    pub startup_ms: Option<u64>,
    pub tool_count: usize,
    pub calls: u64,
    pub last_call_ms: Option<u64>,
    pub last_call_failed: bool,
}

impl McpState {
    /// Copy client references under the pool lock, then inspect local state.
    /// No discovery, liveness probe, handshake, or wait for in-flight startup.
    pub async fn runtime_snapshot(pool: &Mutex<Self>) -> Vec<McpRuntimeRow> {
        let entries = {
            let state = pool.lock().await;
            let mut entries = BTreeMap::new();
            for name in state
                .configs
                .iter()
                .map(mcp_server_name)
                .chain(state.all_clients().map(|(name, _)| name.as_str()))
                .chain(state.init_failed.keys().map(String::as_str))
                .chain(state.auth_required.iter().map(String::as_str))
            {
                let issue = if state.auth_required.contains(name) {
                    Some("auth")
                } else if state.init_failed.contains_key(name) {
                    Some("failed")
                } else {
                    None
                };
                let client = state.get_client(name).cloned();
                let issue = issue.or_else(|| {
                    (client.is_none() && state.is_initialized() && !state.is_server_pending(name))
                        .then_some("failed")
                });
                entries.insert(name.to_owned(), (client, issue));
            }
            entries
        };
        let mut rows = Vec::with_capacity(entries.len());
        for (name, (client, issue)) in entries {
            let mut row = McpRuntimeRow {
                name,
                state: issue.unwrap_or("starting"),
                pid: None,
                startup_ms: None,
                tool_count: 0,
                calls: 0,
                last_call_ms: None,
                last_call_failed: false,
            };
            if let Some(client) = client {
                let state = client.state.lock().await;
                let stats = client.runtime.lock();
                row.state = issue
                    .filter(|reason| *reason == "auth")
                    .or(stats.init_issue)
                    .or(issue)
                    .unwrap_or_else(|| match &*state {
                        ClientState::Ready { service, .. } if !service.is_transport_closed() => {
                            "running"
                        }
                        ClientState::Ready { .. } => "closed",
                        ClientState::Empty => "failed",
                        ClientState::Initializing => "starting",
                        ClientState::Pending(PendingTransport::DeferredStdio(_)) => "deferred",
                        ClientState::Pending(_) => "starting",
                    });
                if row.state == "running" {
                    row.pid = stats.pid;
                }
                row.startup_ms = stats.startup_ms;
                row.tool_count = stats.tool_count;
                row.calls = stats.calls;
                row.last_call_ms = stats.last_call_ms;
                row.last_call_failed = stats.last_call_failed;
            }
            rows.push(row);
        }
        rows
    }
}
