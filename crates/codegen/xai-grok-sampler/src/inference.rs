//! Optional per-attempt accounting. The legacy usage ledger remains authoritative
//! for its existing scope. Never add its parent totals to these observations.
mod budget;
mod history;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Instant,
};

#[derive(Clone)]
pub struct Call {
    dir: PathBuf,
    owner: String,
    parent: Option<String>,
    prompt: Option<String>,
    root: Option<String>,
    purpose: &'static str,
    logical: String,
    counter: Arc<AtomicU64>,
    detail: bool,
    shape: Option<history::Shape>,
}

tokio::task_local! {
    static CURRENT: Call;
    static ATTEMPT: RefCell<Attempt>;
}

fn alias(id: &str) -> String {
    blake3::hash(id.as_bytes()).to_hex()[..24].to_owned()
}

impl Call {
    pub fn new(
        dir: PathBuf,
        owner: &str,
        parent: Option<&str>,
        prompt: Option<&str>,
        root: Option<&str>,
        purpose: &'static str,
    ) -> Self {
        let logical = uuid::Uuid::new_v4();
        Self {
            dir,
            owner: alias(owner),
            parent: parent.map(alias),
            prompt: prompt.map(alias),
            root: root.map(alias),
            purpose,
            logical: logical.to_string(),
            counter: Arc::default(),
            shape: None,
            detail: match std::env::var("GROK_USAGE_TRACE").as_deref() {
                Ok("detail") => true,
                // Sample logical calls so retries stay together.
                Ok("sampled_detail") => logical.as_bytes()[0] < 16,
                _ => false,
            },
        }
    }
    pub async fn scope<F: Future>(self, f: F) -> F::Output {
        if matches!(
            std::env::var("GROK_USAGE_TRACE").as_deref(),
            Ok("off" | "0")
        ) {
            return f.await;
        }
        CURRENT.scope(self, f).await
    }
    pub(crate) fn current() -> Option<Self> {
        CURRENT.try_with(Clone::clone).ok()
    }
    // Pin at construction, before nesting the caller's potentially large
    // streaming future in the two task-local scopes (Windows session stack).
    pub fn collect<T, E>(
        self,
        f: impl Future<Output = Result<T, E>>,
    ) -> impl Future<Output = Result<T, E>> {
        let f = Box::pin(f);
        self.scope(async move {
            measure(Call::current(), f, |r| {
                if r.is_ok() { "success" } else { "failed" }
            })
            .await
        })
    }
}

#[derive(Default, Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Usage {
    input_total: Option<u64>,
    output_total: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
    #[serde(skip)]
    ordinary: Option<u64>,
    #[serde(skip)]
    invalid: bool,
}

fn number(v: &Value, invalid: &mut bool) -> Option<u64> {
    if v.is_null() {
        return None;
    }
    let n = v.as_u64().filter(|n| *n <= u64::from(u32::MAX));
    if n.is_none() {
        *invalid = true;
    }
    n
}

impl Usage {
    // Providers report cumulative snapshots. Message deltas may carry only
    // output; preserve the separate cache/read/write fields from message_start.
    fn update(&mut self, backend: &str, data: &str) {
        if !data.contains("\"usage\"") {
            return;
        }
        let Ok(frame) = serde_json::from_str::<Value>(data) else {
            return;
        };
        let u = frame
            .pointer("/message/usage")
            .or_else(|| frame.pointer("/response/usage"))
            .unwrap_or(&frame["usage"]);
        if !u.is_object() {
            return;
        }
        if backend == "messages" {
            for (name, dst) in [
                ("input_tokens", &mut self.ordinary),
                ("cache_read_input_tokens", &mut self.cache_read),
                ("cache_creation_input_tokens", &mut self.cache_write),
                ("output_tokens", &mut self.output_total),
            ] {
                if let Some(v) = u.get(name) {
                    *dst = number(v, &mut self.invalid);
                }
            }
            self.input_total = self
                .ordinary
                .map(|n| n + self.cache_read.unwrap_or(0) + self.cache_write.unwrap_or(0));
        } else {
            let (input, output, details) = if backend == "chat_completions" {
                (
                    "prompt_tokens",
                    "completion_tokens",
                    "prompt_tokens_details",
                )
            } else {
                ("input_tokens", "output_tokens", "input_tokens_details")
            };
            self.input_total = number(&u[input], &mut self.invalid).or(self.input_total);
            self.output_total = number(&u[output], &mut self.invalid).or(self.output_total);
            if let Some(d) = u.get(details) {
                self.cache_read = number(&d["cached_tokens"], &mut self.invalid);
            }
        }
    }
    fn cache_status(&self) -> &'static str {
        match (self.input_total, self.cache_read) {
            _ if self.invalid => "invalid",
            (Some(n), Some(c)) if c > n => "invalid",
            (Some(_), Some(0)) => "reported_zero",
            (Some(_), Some(_)) => "reported_hit",
            _ => "unknown",
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Record {
    schema_version: u32,
    owner_agent_id: String,
    parent_agent_id: Option<String>,
    prompt_id: Option<String>,
    root_prompt_id: Option<String>,
    purpose: &'static str,
    logical_call_id: String,
    attempt_id: String,
    attempt_no: u64,
    timestamp_ms: i64,
    elapsed_ms: u64,
    headers_ms: Option<u64>,
    first_event_ms: Option<u64>,
    first_text_ms: Option<u64>,
    first_tool_ms: Option<u64>,
    first_reasoning_ms: Option<u64>,
    backend: &'static str,
    route_alias: Option<String>,
    request_group: Option<String>,
    http_status: Option<u16>,
    #[serde(skip)]
    shape: Option<history::Shape>,
    sent: Option<bool>,
    outcome: &'static str,
    cache_status: &'static str,
    #[serde(flatten)]
    usage: Usage,
}

struct Attempt {
    call: Call,
    start: Instant,
    row: Record,
}

impl Attempt {
    fn new(call: Call) -> Self {
        let row = Self::record(&call);
        Self {
            call,
            start: Instant::now(),
            row,
        }
    }
    fn record(call: &Call) -> Record {
        Record {
            schema_version: 1,
            owner_agent_id: call.owner.clone(),
            parent_agent_id: call.parent.clone(),
            prompt_id: call.prompt.clone(),
            root_prompt_id: call.root.clone(),
            purpose: call.purpose,
            logical_call_id: call.logical.clone(),
            attempt_id: uuid::Uuid::new_v4().to_string(),
            attempt_no: call.counter.fetch_add(1, Ordering::Relaxed) + 1,
            timestamp_ms: chrono::Utc::now().timestamp_millis(),
            elapsed_ms: 0,
            headers_ms: None,
            first_event_ms: None,
            first_text_ms: None,
            first_tool_ms: None,
            first_reasoning_ms: None,
            backend: "unknown",
            route_alias: None,
            request_group: None,
            http_status: None,
            shape: call.shape.clone(),
            sent: Some(false),
            outcome: "cancelled",
            cache_status: "unknown",
            usage: Usage::default(),
        }
    }
    fn elapsed(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

fn update(f: impl FnOnce(&mut Attempt)) {
    let _ = ATTEMPT.try_with(|cell| f(&mut cell.borrow_mut()));
}

pub(crate) async fn measure<T>(
    call: Option<Call>,
    f: impl Future<Output = T>,
    outcome: impl FnOnce(&T) -> &'static str,
) -> T {
    let Some(call) = call else { return f.await };
    ATTEMPT
        .scope(RefCell::new(Attempt::new(call)), async {
            let result = f.await;
            update(|a| a.row.outcome = outcome(&result));
            result
        })
        .await
}

pub(crate) fn sending(req: &reqwest::Request, model: &str) {
    update(|a| {
        // A transport error after execute() starts does not prove delivery.
        a.row.sent = None;
        let mut route = blake3::Hasher::new();
        route.update(req.url().host_str().unwrap_or_default().as_bytes());
        route.update(req.url().path().as_bytes());
        route.update(model.as_bytes());
        a.row.route_alias = Some(route.finalize().to_hex()[..16].to_owned());
        if a.call.detail
            && let Some(bytes) = req.body().and_then(reqwest::Body::as_bytes)
        {
            static KEY: OnceLock<[u8; 32]> = OnceLock::new();
            let key = KEY.get_or_init(|| *blake3::hash(uuid::Uuid::new_v4().as_bytes()).as_bytes());
            let mut hash = blake3::Hasher::new_keyed(key);
            hash.update(a.call.owner.as_bytes());
            hash.update(bytes);
            a.row.request_group = Some(hash.finalize().to_hex()[..24].to_owned());
        }
    });
}

pub(crate) fn headers(status: u16) {
    update(|a| {
        a.row.headers_ms = Some(a.elapsed());
        a.row.sent = Some(true);
        a.row.http_status = Some(status);
    });
}

pub(crate) fn frame(backend: &'static str, data: &str) {
    update(|a| {
        let ms = a.elapsed();
        a.row.first_event_ms.get_or_insert(ms);
        a.row.backend = backend;
        a.row.usage.update(backend, data);
    });
}

pub(crate) fn reasoning() {
    update(|a| {
        let ms = a.elapsed();
        a.row.first_reasoning_ms.get_or_insert(ms);
    });
}

pub(crate) fn output(tool: bool) {
    update(|a| {
        let ms = a.elapsed();
        if tool {
            a.row.first_tool_ms.get_or_insert(ms);
        } else {
            a.row.first_text_ms.get_or_insert(ms);
        }
    });
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Totals {
    attempts: u64,
    logical_calls: u64,
    confirmed_sent: u64,
    unknown_delivery: u64,
    input_total: u64,
    output_total: u64,
    missing_input: u64,
    missing_output: u64,
    cache_known_input: u64,
    cache_read: u64,
    cache_write: u64,
    cache_unknown: u64,
    cache_invalid: u64,
    cache_zero: u64,
    cache_known_calls: u64,
    cache_read_ratio: Option<f64>,
    cache_coverage: Option<f64>,
    elapsed_ms: u64,
    headers_samples: u64,
    first_event_samples: u64,
    first_text_samples: u64,
    first_tool_samples: u64,
    first_reasoning_samples: u64,
    first_reasoning_ms: u64,
    headers_ms: u64,
    first_event_ms: u64,
    first_text_ms: u64,
    first_tool_ms: u64,
    success: u64,
    cancelled: u64,
    failed: u64,
}

impl Totals {
    fn add(&mut self, r: &Record) {
        self.attempts += 1;
        self.logical_calls += u64::from(r.attempt_no == 1);
        self.confirmed_sent += u64::from(r.sent == Some(true));
        self.unknown_delivery += u64::from(r.sent.is_none());
        match r.outcome {
            "success" => self.success += 1,
            "cancelled" => self.cancelled += 1,
            _ => self.failed += 1,
        }
        let u = &r.usage;
        self.input_total += u.input_total.unwrap_or_default();
        self.output_total += u.output_total.unwrap_or_default();
        self.missing_input += u64::from(u.input_total.is_none());
        self.missing_output += u64::from(u.output_total.is_none());
        match u.cache_status() {
            "unknown" => self.cache_unknown += 1,
            "invalid" => self.cache_invalid += 1,
            _ => {
                self.cache_known_input += u.input_total.unwrap_or_default();
                self.cache_read += u.cache_read.unwrap_or_default();
                self.cache_zero += u64::from(u.cache_read == Some(0));
                self.cache_known_calls += 1;
            }
        }
        if !u.invalid {
            self.cache_write += u.cache_write.unwrap_or_default();
        }
        self.cache_read_ratio = (self.cache_known_input > 0)
            .then(|| self.cache_read as f64 / self.cache_known_input as f64);
        self.cache_coverage =
            (self.input_total > 0).then(|| self.cache_known_input as f64 / self.input_total as f64);
        self.elapsed_ms += r.elapsed_ms;
        if let Some(ms) = r.first_reasoning_ms {
            self.first_reasoning_ms += ms;
            self.first_reasoning_samples += 1;
        }
        for (value, sum, count) in [
            (
                r.headers_ms,
                &mut self.headers_ms,
                &mut self.headers_samples,
            ),
            (
                r.first_event_ms,
                &mut self.first_event_ms,
                &mut self.first_event_samples,
            ),
            (
                r.first_text_ms,
                &mut self.first_text_ms,
                &mut self.first_text_samples,
            ),
            (
                r.first_tool_ms,
                &mut self.first_tool_ms,
                &mut self.first_tool_samples,
            ),
        ] {
            if let Some(ms) = value {
                *sum += ms;
                *count += 1;
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Summary {
    schema_version: u32,
    transport_visibility: String,
    first_ms: i64,
    last_ms: i64,
    incomplete: bool,
    dropped_events: u64,
    trace_rotations: u64,
    totals: Totals,
    by_purpose: BTreeMap<String, Totals>,
    by_route: BTreeMap<String, Totals>,
    by_owner: BTreeMap<String, Totals>,
    recent_prompts: BTreeMap<String, Totals>,
    root_budgets: BTreeMap<String, budget::Budget>,
    prompt_order: std::collections::VecDeque<String>,
    recent_attempt_ids: std::collections::VecDeque<String>,
    last_sequence: u64,
    history_shadow: history::History,
    failures: std::collections::VecDeque<serde_json::Value>,
    protections: BTreeMap<String, u64>,
}

impl Summary {
    fn add(&mut self, r: &Record) {
        if self.first_ms == 0 {
            self.first_ms = r.timestamp_ms;
        }
        self.first_ms = self.first_ms.min(r.timestamp_ms);
        self.last_ms = self.last_ms.max(r.timestamp_ms);
        self.schema_version = 1;
        self.transport_visibility = "partial".into();
        self.last_sequence = self.last_sequence.saturating_add(1);
        if self.recent_attempt_ids.len() >= 512 {
            self.recent_attempt_ids.pop_front();
        }
        self.recent_attempt_ids.push_back(r.attempt_id.clone());
        self.incomplete |= r.sent != Some(false)
            && (r.usage.input_total.is_none() || r.usage.output_total.is_none());
        self.totals.add(r);
        self.by_purpose.entry(r.purpose.into()).or_default().add(r);
        for (map, key) in [
            (
                &mut self.by_route,
                r.route_alias.as_deref().unwrap_or("unknown"),
            ),
            (&mut self.by_owner, &r.owner_agent_id),
        ] {
            let bucket = if map.len() >= 128 && !map.contains_key(key) {
                "other"
            } else {
                key
            };
            map.entry(bucket.to_owned()).or_default().add(r);
        }
        if let Some(pid) = &r.root_prompt_id {
            if !self.recent_prompts.contains_key(pid) {
                if self.prompt_order.len() >= 128
                    && let Some(old) = self.prompt_order.pop_front()
                {
                    self.recent_prompts.remove(&old);
                    self.root_budgets.remove(&old);
                }
                self.prompt_order.push_back(pid.clone());
            }
            self.recent_prompts.entry(pid.clone()).or_default().add(r);
            if !matches!(
                std::env::var("GROK_ROOT_INPUT_BUDGET").as_deref(),
                Ok("off" | "0")
            ) {
                self.root_budgets
                    .entry(pid.clone())
                    .or_default()
                    .add(r, self.last_sequence);
            }
        }
        let input = r
            .root_prompt_id
            .as_ref()
            .and_then(|id| self.recent_prompts.get(id))
            .map_or(0, |p| p.input_total);
        self.history_shadow.add(r, self.last_sequence, input);
        if !matches!(r.outcome, "success" | "cancelled") {
            if self.failures.len() >= 32 {
                self.failures.pop_front();
            }
            let category = match r.http_status {
                Some(429) => "rate_limit",
                Some(401 | 403) => "auth",
                Some(400..=499) => "client_http",
                Some(500..=599) => "server_http",
                Some(_) => "response",
                None if r.sent == Some(false) => "before_send",
                None => "transport_unknown",
            };
            self.failures.push_back(serde_json::json!({"sequence":self.last_sequence,"purpose":r.purpose,
                "outcome":r.outcome,"httpStatus":r.http_status,"category":category,"backend":r.backend,"routeModelAlias":r.route_alias,
                "firstEvent":r.first_event_ms.is_some(),"outputStarted":r.first_tool_ms.is_some()||r.first_text_ms.is_some()||r.first_reasoning_ms.is_some(),
                "usageReported":r.usage.input_total.is_some(),"elapsedMs":r.elapsed_ms}));
        }
    }
}

static DROPPED: std::sync::Mutex<BTreeMap<PathBuf, u64>> = std::sync::Mutex::new(BTreeMap::new());
fn dropped(dir: &Path, n: u64) {
    if let Ok(mut map) = DROPPED.lock() {
        if map.len() >= 512 && !map.contains_key(dir) {
            map.pop_first();
        }
        let count = map.entry(dir.to_owned()).or_default();
        *count = count.saturating_add(n);
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.row.elapsed_ms = self.elapsed();
        self.row.cache_status = self.row.usage.cache_status();
        enqueue(&self.call, WriteEvent::Attempt(self.row.clone()));
    }
}

enum WriteEvent {
    Attempt(Record),
    Protection(&'static str),
}

impl Call {
    pub fn protection(&self, kind: &'static str) {
        if !matches!(
            std::env::var("GROK_USAGE_TRACE").as_deref(),
            Ok("off" | "0")
        ) {
            enqueue(self, WriteEvent::Protection(kind));
        }
    }
}
fn enqueue(call: &Call, event: WriteEvent) {
    static TX: OnceLock<mpsc::SyncSender<(PathBuf, bool, WriteEvent)>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<(PathBuf, bool, WriteEvent)>(512);
        let _ = std::thread::Builder::new()
            .name("inference-writer".into())
            .spawn(move || {
                for (dir, detail, row) in rx {
                    let lost = DROPPED
                        .lock()
                        .ok()
                        .and_then(|mut m| m.remove(&dir))
                        .unwrap_or_default();
                    if persist_event(&dir, detail, &row, lost).is_err() {
                        dropped(&dir, lost.saturating_add(1));
                    }
                }
            });
        tx
    });
    if tx.try_send((call.dir.clone(), call.detail, event)).is_err() {
        dropped(&call.dir, 1);
    }
}
#[cfg(test)]
fn persist(dir: &Path, detail: bool, row: &Record, lost: u64) -> std::io::Result<()> {
    persist_event(dir, detail, &WriteEvent::Attempt(row.clone()), lost)
}
fn persist_event(dir: &Path, detail: bool, event: &WriteEvent, lost: u64) -> std::io::Result<()> {
    use std::fs;
    use std::io::{Read, Write};
    // Concurrent clients may resume the same session. Never wait on the
    // inference path or overwrite another process's read-modify-write.
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("inference.lock"))?;
    lock.try_lock().map_err(std::io::Error::from)?;
    let summary = dir.join("inference_summary.json");
    let mut state = match fs::File::open(&summary) {
        Ok(f) => {
            serde_json::from_reader::<_, Summary>(std::io::BufReader::new(f.take(1024 * 1024)))
                .unwrap_or_else(|_| Summary {
                    incomplete: true,
                    ..Default::default()
                })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Summary::default(),
        Err(e) => return Err(e),
    };
    if let WriteEvent::Attempt(row) = event
        && state.recent_attempt_ids.contains(&row.attempt_id)
    {
        return Ok(());
    }
    if state.schema_version > 1 {
        return Err(std::io::Error::other("unknown inference schema"));
    }
    match event {
        WriteEvent::Attempt(row) => state.add(row),
        WriteEvent::Protection(kind) => {
            *state.protections.entry((*kind).to_owned()).or_default() += 1
        }
    }
    state.dropped_events = state.dropped_events.saturating_add(lost);
    state.incomplete |= lost > 0;
    if detail && let WriteEvent::Attempt(row) = event {
        let result = (|| -> std::io::Result<()> {
            let file = dir.join("inference_trace.jsonl");
            if fs::symlink_metadata(&file).is_ok_and(|m| !m.is_file()) {
                return Err(std::io::Error::other("invalid trace file"));
            }
            if fs::metadata(&file).is_ok_and(|m| m.len() >= 8 * 1024 * 1024) {
                let prev = dir.join("inference_trace.1.jsonl");
                if prev.exists() {
                    fs::rename(&prev, dir.join("inference_trace.2.jsonl"))?;
                }
                fs::rename(&file, prev)?;
                state.trace_rotations += 1;
            }
            let mut bytes = serde_json::to_vec(row)?;
            bytes.push(b'\n');
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(file)?
                .write_all(&bytes)
        })();
        state.incomplete |= result.is_err();
    }
    let tmp = dir.join(format!(".inference-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::File::create_new(&tmp)?;
        file.write_all(&serde_json::to_vec(&state)?)?;
        drop(file);
        fs::rename(&tmp, &summary)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else if let WriteEvent::Attempt(row) = event
        && let Some(root) = row.root_prompt_id.as_deref()
        && let Some(budget) = state.root_budgets.get(root)
    {
        budget.publish(dir, root, state.last_sequence);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_states_and_stream_snapshots() {
        let mut u = Usage::default();
        for (details, status) in [
            ("null", "unknown"),
            ("{}", "unknown"),
            (r#"{"cached_tokens":null}"#, "unknown"),
            (r#"{"cached_tokens":0}"#, "reported_zero"),
            (r#"{"cached_tokens":8}"#, "reported_hit"),
            (r#"{"cached_tokens":12}"#, "invalid"),
        ] {
            u.update(
                "chat_completions",
                &format!(r#"{{"usage":{{"prompt_tokens":10,"prompt_tokens_details":{details}}}}}"#),
            );
            assert_eq!(u.cache_status(), status);
        }
        let mut u = Usage::default();
        u.update("responses",r#"{"response":{"usage":{"input_tokens":25,"input_tokens_details":{"cached_tokens":12}}}}"#);
        assert_eq!((u.input_total, u.cache_read), (Some(25), Some(12)));
        let mut u = Usage::default();
        u.update("messages",r#"{"message":{"usage":{"input_tokens":5,"cache_creation_input_tokens":9,"cache_read_input_tokens":17}}}"#);
        for _ in 0..2 {
            u.update("messages", r#"{"usage":{"output_tokens":11}}"#);
        }
        assert_eq!(
            (u.input_total, u.cache_read, u.output_total),
            (Some(31), Some(17), Some(11))
        );
    }
    #[test]
    fn damaged_summary_rotation_and_missing_directory_are_nonfatal() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let call = Call::new(dir.clone(), "owner", None, None, None, "main");
        let row = Attempt::record(&call);
        assert!(persist(&dir, true, &row, 0).is_err());
        assert!(!dir.exists());
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("inference_summary.json"), "{").unwrap();
        std::fs::File::create(dir.join("inference_trace.jsonl"))
            .unwrap()
            .set_len(8 * 1024 * 1024)
            .unwrap();
        persist(&dir, true, &row, 2).unwrap();
        let s: Summary =
            serde_json::from_slice(&std::fs::read(dir.join("inference_summary.json")).unwrap())
                .unwrap();
        assert!(s.incomplete);
        assert!(dir.join("inference_trace.1.jsonl").exists());
        assert_eq!(
            (s.trace_rotations, s.dropped_events, s.totals.attempts),
            (1, 2, 1)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn late_child_usage_only_counts_once_for_its_root() {
        let mut s = Summary::default();
        for (owner, root, purpose, n) in [
            ("main", "one", "main", 32),
            ("main", "two", "main", 47),
            ("child", "one", "subagent", 13),
        ] {
            for _ in 0..n {
                let call = Call::new(
                    PathBuf::new(),
                    owner,
                    (owner == "child").then_some("main"),
                    Some("local"),
                    Some(root),
                    purpose,
                );
                let r = Attempt::record(&call);
                s.add(&r);
            }
        }
        assert_eq!(s.by_purpose["main"].attempts, 79);
        assert_eq!(s.by_owner[&alias("child")].attempts, 13);
        assert_eq!(s.recent_prompts[&alias("one")].attempts, 45);
        assert_eq!(s.totals.attempts, 92);
    }
    #[test]
    fn accounting_retries_are_distinct_but_repeated_final_is_idempotent() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let call = Call::new(
            dir.clone(),
            "owner",
            None,
            Some("prompt"),
            Some("prompt"),
            "main",
        );
        let mut a = Attempt::record(&call);
        a.sent = Some(true);
        a.outcome = "init_failed";
        a.http_status = Some(429);
        persist(&dir, true, &a, 0).unwrap();
        persist(&dir, true, &a, 0).unwrap();
        let mut b = Attempt::record(&call);
        b.outcome = "success";
        b.usage.update(
            "chat_completions",
            r#"{"usage":{"prompt_tokens":42,"prompt_tokens_details":{"cached_tokens":0}}}"#,
        );
        persist(&dir, true, &b, 0).unwrap();
        persist(&dir, true, &a, 0).unwrap();
        let s: Summary =
            serde_json::from_slice(&std::fs::read(dir.join("inference_summary.json")).unwrap())
                .unwrap();
        assert_eq!(
            (
                s.totals.logical_calls,
                s.totals.attempts,
                s.totals.missing_input,
                s.totals.input_total,
                s.totals.cache_zero
            ),
            (1, 2, 1, 42, 1)
        );
        assert_eq!(s.failures.len() as u64, s.totals.failed);
        assert_eq!(s.failures[0]["category"], "rate_limit");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
