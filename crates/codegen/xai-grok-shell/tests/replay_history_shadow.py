"""Offline sizing only. No model requests. Never follow paths from an archive."""
import argparse
import json
from collections import deque
from pathlib import Path
import zipfile


def estimate(history):
    """Mirror history.rs for a historical chat without per-request telemetry."""
    reads = deque()
    samples = []
    previous = None
    total = 0
    for item in history:
        if item["type"] == "assistant":
            # Capture the snapshot just before this model response.
            samples.append(total)
        elif item["type"] == "tool_result" and previous and previous["type"] == "assistant":
            calls = previous.get("tool_calls", [])
            text = item.get("content", "")
            if (len(calls) == 1 and calls[0]["name"] == "read_file"
                    and calls[0]["id"] == item["tool_call_id"] and not item.get("images")
                    and "→" in text and text.partition("→")[0].strip().isdigit()):
                size = len(text.encode("utf-8"))
                if size >= 2048:
                    reads.append((len(samples) + 4, size // 4 - 128))
        previous = item
        while reads and reads[0][0] <= len(samples):
            total += reads.popleft()[1]
    return samples


def replay(bundle, history):
    with zipfile.ZipFile(bundle) as z:
        manifest = json.loads(z.read("agent/manifest.json"))
        meta = manifest["files"]["chat_history.jsonl"]
        if history:
            data = history.read_bytes()
            if history.parent.name != json.loads(z.read("meta.json"))["agentSessionId"]:
                raise ValueError("history directory does not match the captured agent")
            if len(data) != meta["sourceBytes"]:
                raise ValueError("history length differs from the captured session")
        elif meta["complete"]:
            data = z.read("agent/chat_history.jsonl")
        else:
            raise ValueError("incomplete export: specify the matching full --history file")
        turns = json.loads(z.read("agent/usage.json"))["turns"]
    samples = estimate(json.loads(line) for line in data.splitlines() if line.strip())
    if sum(t["modelCalls"] for t in turns) != len(samples):
        raise ValueError("replayed steps differ from usage, cannot align turns")
    result = []
    for t in turns:
        n = t["modelCalls"]
        part, samples = samples[:n], samples[n:]
        result.append(dict(turn=t["turnNumber"], steps=n,
                           peakEstimatedReclaim=max(part, default=0),
                           stepsAtLeast32k=sum(x >= 32000 for x in part),
                           mainInput=t["inputTokens"], cacheRead=t.get("cachedReadTokens")))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("--history", type=Path)
    args = parser.parse_args()
    print(json.dumps(replay(args.bundle, args.history), indent=2))
