//! Read-only sizing, never an input rewrite. Only count old, paired, single
//! text reads with line anchors. The estimate reserves 128 tokens per pointer.
use super::{Call, Record, alias};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use xai_grok_sampling_types::{ConversationItem as Item, ConversationRequest};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Shape {
    prefix: String,
    tool_bytes: u64,
    old_read_bytes: u64,
    estimated_reclaim: u64,
}

fn inspect(items: &[Item]) -> Shape {
    let mut out = Shape::default();
    let mut steps = 0;
    for (idx, item) in items.iter().enumerate().rev() {
        match item {
            Item::Assistant(_) => steps += 1,
            Item::ToolResult(r) => {
                let bytes = r.content.len() as u64;
                out.tool_bytes += bytes;
                if steps < 4 || !r.images.is_empty() || bytes < 2048 {
                    continue;
                }
                let Some(Item::Assistant(a)) = idx.checked_sub(1).and_then(|i| items.get(i)) else {
                    continue;
                };
                let [call] = a.tool_calls.as_slice() else {
                    continue;
                };
                if call.name != "read_file"
                    || call.id.as_ref() != r.tool_call_id.as_str()
                    || !r
                        .content
                        .split_once('→')
                        .is_some_and(|(n, _)| n.trim().parse::<u64>().is_ok())
                {
                    continue;
                }
                out.old_read_bytes += bytes;
                out.estimated_reclaim += (bytes / 4).saturating_sub(128);
            }
            _ => {}
        }
    }
    out
}

impl Call {
    pub fn observe_history(mut self, request: &ConversationRequest) -> Self {
        if self.purpose != "main"
            || matches!(
                std::env::var("GROK_USAGE_TRACE").as_deref(),
                Ok("off" | "0")
            )
            || matches!(
                std::env::var("GROK_HISTORY_SHADOW").as_deref(),
                Ok("off" | "0")
            )
        {
            return self;
        }
        let mut shape = inspect(&request.items);
        let mut hash = blake3::Hasher::new();
        for item in &request.items {
            if let Item::System(system) = item {
                hash.update(system.content.as_bytes());
            }
        }
        if let Ok(bytes) = serde_json::to_vec(&request.tools) {
            hash.update(&bytes);
        }
        hash.update(format!("{:?}", request.hosted_tools).as_bytes());
        shape.prefix = hash.finalize().to_hex()[..16].into();
        self.shape = Some(shape);
        self
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct History {
    observed: u64,
    comparable: String,
    window: VecDeque<Option<(u64, u64)>>,
    streak: u64,
    last_candidate: Option<u64>,
    decisions: BTreeMap<String, u64>,
    recent: VecDeque<serde_json::Value>,
}

impl History {
    fn tier(&self) -> &'static str {
        let (mut n, mut input, mut read) = (0, 0u128, 0u128);
        for &(i, c) in self.window.iter().flatten() {
            n += 1;
            input += i as u128;
            read += c as u128;
        }
        if n < 8 || n * 5 < self.window.len() * 4 || input == 0 {
            "unknown"
        } else if read * 5 >= input * 4 {
            "high"
        } else if read * 5 <= input {
            "low"
        } else {
            "balanced"
        }
    }

    pub(super) fn add(&mut self, r: &Record, seq: u64, root_input: u64) {
        let Some(shape) = &r.shape else { return };
        if r.outcome != "success" || r.sent != Some(true) {
            return;
        }
        let key = alias(&format!(
            "{}:{}:{}:{}",
            r.owner_agent_id,
            r.route_alias.as_deref().unwrap_or_default(),
            r.backend,
            shape.prefix
        ));
        if self.comparable != key {
            self.comparable = key;
            self.window.clear();
            self.streak = 0;
            self.last_candidate = None;
        }
        let input = r.usage.input_total;
        let valid = matches!(r.cache_status, "reported_zero" | "reported_hit");
        if self.window.len() >= 10 {
            self.window.pop_front();
        }
        self.window
            .push_back(input.zip(r.usage.cache_read).filter(|_| valid));
        self.observed += 1;
        let tier = self.tier();
        let eligible = input.is_some_and(|i| {
            i >= 64000
                && shape.estimated_reclaim >= 32000
                && shape.estimated_reclaim >= i.div_ceil(4)
        });
        self.streak = if eligible { self.streak + 1 } else { 0 };
        let decision = if tier == "high" {
            "preserve_cache"
        } else if input.is_none() {
            "missing_usage"
        } else if !eligible {
            "below_threshold"
        } else if tier != "low" {
            "hold_for_evidence"
        } else if self.streak < 2 {
            "confirm_next"
        } else if self
            .last_candidate
            .is_some_and(|n| self.observed.saturating_sub(n) < 16)
        {
            "cooldown"
        } else {
            self.last_candidate = Some(self.observed);
            "shadow_candidate"
        };
        *self.decisions.entry(decision.into()).or_default() += 1;
        if self.recent.len() >= 128 {
            self.recent.pop_front();
        }
        self.recent.push_back(serde_json::json!({"sequence":seq,"root":r.root_prompt_id,
            "input":input,"rootKnownInput":root_input,"budgetPressure":root_input>=2000000,
            "toolBytes":shape.tool_bytes,"oldReadBytes":shape.old_read_bytes,
            "estimatedReclaim":shape.estimated_reclaim,"tier":tier,"decision":decision,"applied":false}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiers_require_coverage_and_repeated_candidates() {
        for (cache, tier) in [
            (Some(90000), "high"),
            (Some(1000), "low"),
            (None, "unknown"),
            (Some(50000), "balanced"),
        ] {
            let mut h = History::default();
            let mut r = super::super::Attempt::record(&Call::new(
                Default::default(),
                "a",
                None,
                None,
                None,
                "main",
            ));
            r.shape = Some(Shape {
                estimated_reclaim: 40000,
                ..Default::default()
            });
            r.usage.input_total = Some(100000);
            r.usage.cache_read = cache;
            r.sent = Some(true);
            r.outcome = "success";
            r.cache_status = r.usage.cache_status();
            for n in 1..=12 {
                h.add(&r, n, n * 100000);
            }
            assert_eq!(h.tier(), tier);
            assert_eq!(
                h.decisions.get("shadow_candidate").copied().unwrap_or(0),
                u64::from(tier == "low")
            );
            r.route_alias = Some("changed".into());
            h.add(&r, 13, 0);
            assert_eq!(h.tier(), "unknown");
        }
    }
    #[test]
    fn keeps_four_steps_and_rejects_unpaired_results() {
        let mut v = vec![
            Item::assistant(""),
            Item::tool_result("a", format!("1→{}", "x".repeat(4096))),
        ];
        let Item::Assistant(a) = &mut v[0] else {
            unreachable!()
        };
        a.tool_calls.push(xai_grok_sampling_types::ToolCall {
            id: "a".into(),
            name: "read_file".into(),
            arguments: "{}".into(),
        });
        v.extend((0..3).map(|_| Item::assistant("answer")));
        assert_eq!(inspect(&v).estimated_reclaim, 0);
        v.push(Item::assistant("answer"));
        assert!(inspect(&v).estimated_reclaim > 0);
        v.remove(0);
        assert_eq!(inspect(&v).estimated_reclaim, 0);
    }
}
