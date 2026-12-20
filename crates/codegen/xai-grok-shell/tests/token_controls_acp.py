"""Check --max-turns and optional display calls without customer data.

Run with Python 3.10+ and the path to a locally built xai-grok-pager binary.
Use --baseline with an older CLI to print its counts without requiring v1.
The temporary config and synthetic credential are used only for loopback.
"""
import json
import os
from pathlib import Path
import queue
import re
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

class Backend(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if not self.path.endswith("/chat/completions"):
            self.send_error(404)
            return
        names = [t.get("function", {}).get("name") for t in req.get("tools", [])]
        index = len(self.server.calls) + 1
        msgs = req["messages"]
        last = msgs[-1]
        main = "read_file" in names and (
            last["role"] == "tool" or str(last["content"]).startswith("<user_query>")
        )
        if self.server.scenario == "edits" and "read_file" in names and last["role"] == "user" and "last 12 steps returned repeated evidence" in str(last):
            main = True
        if self.server.scenario in ("poll", "cancel_poll") and "read_file" in names and self.server.calls:
            main = True
        if main and self.server.rate_limit:
            self.server.rate_limit = False
            error = b'{"error":{"message":"fixture retry","type":"rate_limit_error"}}'
            self.send_response(429)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(error)))
            self.send_header("Retry-After", "1")
            self.end_headers()
            self.wfile.write(error)
            return
        if main:
            self.server.calls.append(last)
        elif "session_title" in names and "read_file" not in names:
            self.server.titles += 1
        else:
            self.server.extra += 1
            if "read_file" in names:
                self.server.summaries += 1
            else:
                self.server.refreshes += 1
                self.server.refresh_input = msgs
        scenario = self.server.scenario
        if main and scenario == "failure":
            tool = "run_terminal_command" if index == 1 else None
            args = {"command": "exit 7", "description": "Test failure accounting"}
        elif main and scenario == "build" and index == 1:
            tool = "run_terminal_command"
            command = "Get-Content -LiteralPath sample.log" if os.name == "nt" else "cat sample.log"
            args = {"command": command, "description": "Read the synthetic build log"}
        elif main and scenario == "build":
            tool, args = None, {}
        elif main and scenario in ("poll", "cancel_poll"):
            self.server.sample_times.append(time.monotonic())
            if index == 4 and scenario == "cancel_poll":
                threading.Timer(0.7, self.server.cancel_poll).start()
            tool, args = None, {}
            if index == 1:
                tool = next((n for n in ("run_terminal_command", "run_terminal_cmd", "Bash", "bash", "execute") if n in names), None)
                command = "Start-Sleep -Seconds 7; Write-Output 'done'" if os.name == "nt" else "sleep 7 && echo done"
                args = {"command": command, "is_background": True, "description": "Test output notification"}
            elif index <= 4:
                if index == 2:
                    m = re.search(r"<task-id>([^<]+)</task-id>", str(last["content"]))
                    if m:
                        self.server.task = m.group(1)
                if self.server.task:
                    tool = next(n for n in ("get_command_or_subagent_output", "get_terminal_command_output",
                                "get_task_output", "get_task_or_subagent_output") if n in names)
                    args = {"task_ids": [self.server.task]}
        elif main and scenario == "edits" and index <= 26:
            assert "search_replace" in names, names
            if index == 1:
                tool, args = "read_file", {"target_file": "example1.txt"}
            else:
                tool, args = "search_replace", {"file_path": "example1.txt",
                    "old_string": f"missing {index % 2}", "new_string": "replacement"}
                self.server.nudged |= any("last 12 steps returned repeated evidence" in str(m) for m in msgs)
        elif main and scenario in ("report", "verbatim") and index <= 2:
            tool, args = "read_file", {"target_file": "TEST-fixture.xml"}
            if index == 2:
                args.update(offset=1, limit=2)
        elif main and index <= 2:
            tool, args = "read_file", {"target_file": f"example{index}.txt"}
        else:
            tool, args = None, {}
        if tool:
            call = {"index": 0, "id": f"call_{index}", "type": "function",
                    "function": {"name": tool, "arguments": json.dumps(args)}}
            delta = {"role": "assistant", "tool_calls": [call]}
            reason = "tool_calls"
        else:
            delta = {"role": "assistant", "content": "done"}
            reason = "stop"
        usage = {"prompt_tokens": 100, "completion_tokens": 3, "total_tokens": 103}
        if scenario in ("notify", "observe") and main and index == 1:
            usage.update(prompt_tokens=5_000_000, total_tokens=5_000_003)
        if main and index > 1:
            usage["prompt_tokens_details"] = {"cached_tokens": 0 if index == 2 else 60}
        frames = []
        for piece, stop in [(delta, None), ({}, reason)]:
            frames.append("data: " + json.dumps({
                "id": f"chatcmpl-{index}", "object": "chat.completion.chunk",
                "created": int(time.time()), "model": "fixture",
                "usage": usage,
                "choices": [{"index": 0, "delta": piece, "finish_reason": stop}]
            }) + "\n\n")
        data = ("".join(frames) + "data: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(exe, server, limit, skip_summary, skip_title, legacy=False, rate_limit=False, trace="detail", scenario=None):
    with tempfile.TemporaryDirectory(prefix="atlas-acp-") as tmp:
        root = Path(tmp)
        home = root / "home"
        home.mkdir()
        work = root / "work"
        work.mkdir()
        server.scenario = scenario
        server.nudged = False
        if scenario == "build":
            log = ("[INFO] Downloaded from repo\n" * 180 +
                   "[ERROR] plugin resolution\nCaused by: missing\nBUILD FAILURE\n")
            (work / "sample.log").write_text(log, encoding="utf-8")
        if scenario in ("report", "verbatim"):
            xml = ('<testsuite name="alpha">\n<properties>\n' +
                   ''.join(f'<property name="noise-{i}" value="environment"/>\n' for i in range(180)) +
                   '</properties>\n<testcase name="bad"><failure message="fail">root-cause</failure></testcase>\n</testsuite>')
            (work / "TEST-fixture.xml").write_text(xml, encoding="utf-8")
        for n in (1, 2):
            (work / f"example{n}.txt").write_text(f"example {n}", encoding="utf-8")
        (home / "config.toml").write_text(f"""
[auth]
require_session_at_startup = false
[models]
default = "fixture"
[model.fixture]
model = "fixture"
base_url = "http://127.0.0.1:{server.server_port}/v1"
api_key = "local-fixture"
api_backend = "chat_completions"
context_window = {12000000 if scenario in ("notify", "observe") else 128000}
[features]
turn_summary = true
title_refresh = true
""", encoding="utf-8")
        env = {k:v for k,v in os.environ.items() if k.upper() in
               {"SYSTEMROOT","WINDIR","TMP","TEMP","PATH","PATHEXT","COMSPEC","SYSTEMDRIVE"}}
        env.update(GROK_HOME=str(home), ATLAS_HOME=str(home), HOME=tmp, USERPROFILE=tmp,
                   NO_PROXY="127.0.0.1,localhost", GROK_TELEMETRY="0", GROK_USAGE_TRACE=trace,
                   HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1")
        if scenario:
            env.update(GROK_TOOL_OUTPUT_MODE="structured", GROK_PROGRESS_GUARD="enforce",
                       GROK_EDIT_FAILURE_GUARD="enforce")
        if scenario in ("notify", "observe"):
            env["GROK_ROOT_INPUT_BUDGET"] = scenario
        notices = []
        flags = ["--max-turns", str(limit)] if limit else []
        cmd = [exe, "--no-auto-update", *flags, "agent", "--no-leader", "--model", "fixture", "stdio"]
        server.calls = []
        server.sample_times = []
        server.task = None
        if scenario in ("poll", "cancel_poll"):
            env.update(GROK_TASK_POLL_BACKOFF="enforce", GROK_MAX_WAIT_BLOCK_MS="20000")
        server.rate_limit = rate_limit
        server.extra = server.titles = server.summaries = server.refreshes = 0
        proc = subprocess.Popen(cmd, cwd=work, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
        replies = queue.Queue()
        errors = []
        def consume():
            for line in proc.stdout:
                if line.startswith("{"):
                    replies.put(json.loads(line))
            replies.put(None)
        threading.Thread(target=consume, daemon=True).start()
        threading.Thread(target=lambda: errors.extend(proc.stderr), daemon=True).start()

        def send(obj):
            proc.stdin.write(json.dumps({"jsonrpc":"2.0", **obj}) + "\n")
            proc.stdin.flush()

        def rpc(idx, method, params):
            send({"id":idx, "method":method, "params":params})
            deadline = time.monotonic() + (150 if scenario == "edits" else 65)
            while True:
                msg = replies.get(timeout=max(0.1, deadline-time.monotonic()))
                if msg is None:
                    raise RuntimeError("CLI exited")
                if "method" in msg:
                    if "已知累计输入至少" in str(msg):
                        notices.append(msg["method"])
                    if "id" in msg and scenario in ("edits", "poll", "cancel_poll", "build", "failure") and msg["method"] == "session/request_permission":
                        once = next(o["optionId"] for o in msg["params"]["options"] if o["kind"] == "allow_once")
                        send({"id":msg["id"],"result":{"outcome":{"outcome":"selected","optionId":once}}})
                    elif "id" in msg:
                        send({"id":msg["id"],"error":{"code":-32601,"message":"Unsupported"}})
                    continue
                if msg.get("id") == idx:
                    if "error" in msg:
                        raise RuntimeError(str(msg["error"])[:400])
                    return msg["result"]
        try:
            init = rpc(1, "initialize", {"protocolVersion":1,"clientCapabilities":{},
                "clientInfo":{"name":"grok-app","version":"0.1.0"},"_meta":{"clientType":"grok_desktop"}})
            version = init.get("agentCapabilities", {}).get("_meta", {}).get("atlasTokenControls")
            if not legacy:
                assert version == 1, version
            params = {"cwd":str(work),"mcpServers":[],"_meta":{"atlasTokenControls":{
                "version":1, "suppressTurnSummary":skip_summary, "suppressTitleRefresh":skip_title}}}
            session = rpc(2, "session/new", params)
            controls = session.get("_meta",{}).get("atlasTokenControls")
            if not legacy:
                assert controls == {"version": 1, "maxTurns": limit, "turnSummary": not skip_summary,
                                    "titleRefresh": not skip_title}, controls
            if scenario == "cancel_poll":
                server.cancel_poll = lambda: send({"method": "session/cancel", "params": {"sessionId": session["sessionId"]}})
            result = rpc(3, "session/prompt", {"sessionId":session["sessionId"],
                "prompt":[{"type":"text","text":{"edits":"Edit example1.txt.", "report":"Identify test failures.",
                    "build":"Diagnose the build failure.",
                    "cancel_poll":"Run the synthetic wait until cancelled.",
                    "poll":"Run the synthetic background wait and check for output.",
                    "verbatim":"Show the raw XML verbatim."}.get(scenario,"Read both example files.")}]})
            time.sleep(1)
            category = result.get("_meta", {}).get("cancellationCategory")
            print("limit", limit, "effective", controls, "reason", category or result["stopReason"],
                  "main", len(server.calls), "initial title", server.titles, "extra", server.extra)
            if legacy:
                return
            if scenario == "failure":
                assert len(server.calls) == 2
                signals = json.loads(next(home.rglob("signals.json")).read_text(encoding="utf-8"))
                events = [json.loads(line) for line in next(home.rglob("events.jsonl")).read_text(encoding="utf-8").splitlines()]
                errors = [ev for ev in events if ev["type"] == "tool_completed" and ev["outcome"] == "error"]
                assert len(errors) == signals["toolFailureCount"] == 1, (errors, signals["toolFailureCount"])
                print("matched command failures", len(errors))
                return
            if scenario and scenario != "cancel_poll":
                usage = json.loads(next(home.rglob("inference_summary.json")).read_text(encoding="utf-8"))
                actions = usage["protections"]
                if scenario == "poll":
                    assert actions["poll_wait_started"] == 1, actions
                if scenario == "edits" and not limit:
                    assert actions["progress_nudged"] == actions["progress_stopped"] == 1, actions
                if scenario in ("report","build"):
                    assert actions["output_shortened"] == 1, actions
                assert usage["byPurpose"]["main"]["attempts"] == len(server.calls)
            if scenario in ("observe", "notify"):
                assert len(server.calls) == 3 and not server.extra
                summary = json.loads(next(home.rglob("inference_summary.json")).read_text(encoding="utf-8"))
                roots = summary["rootBudgets"]
                assert len(roots) == 1, roots
                root_budget = next(iter(roots.values()))
                assert root_budget["knownInput"] == 5_000_200 + 100 * server.titles, roots
                assert [c["level"] for c in root_budget["crossings"]] == [2], roots
                print("budget", scenario, "notices", notices)
                assert len(notices) == int(scenario == "notify")
                return
            if scenario == "build":
                assert len(server.calls) == 2 and not server.extra
                body = server.calls[1]["content"]
                files = list(home.rglob("terminal/*.log"))
                print("build result", len(body), "characters, saved log bytes", [p.stat().st_size for p in files])
                assert server.calls[1]["role"] == "tool"
                assert "Caused by: missing" in body and "BUILD FAILURE" in body
                assert "180 build progress lines" in body and "read_file" in body, body[:160]
                assert len(files) == 1 and files[0].parent.parent.name == session["sessionId"]
                assert files[0].read_text().count("Downloaded from repo") == 180
                return
            if scenario == "cancel_poll":
                assert result["stopReason"] == "cancelled", result
                assert len(server.sample_times) == 4 and not server.extra
                delay = time.monotonic() - server.sample_times[-1]
                assert delay < 5, delay
                print("cancelled during wait without resampling")
                return
            if scenario == "poll":
                assert server.task, str(server.calls[-1])[:320]
                assert len(server.sample_times) == 5, server.sample_times
                assert "completed (exit code: 0)" in str(server.calls[4]), server.calls[4]
                assert server.task in str(server.calls[4]) and not server.extra
                gap = server.sample_times[4] - server.sample_times[3]
                assert gap > 2.5, (gap, str(server.calls[3])[:400])
                print("silent task waited for output", round(gap, 2), "seconds")
                return
            if scenario == "edits":
                expected = limit or 25
                assert len(server.calls) == expected, (len(server.calls), server.calls[-1])
                assert result["stopReason"] == "cancelled", result
                assert not server.extra
                assert (category == "max_turns_reached") == bool(limit)
                assert server.nudged or limit
                assert (work / "example1.txt").read_text(encoding="utf-8") == "example 1"
                print("alternating failures", expected - 1, "nudge", server.nudged)
                return
            if scenario in ("report", "verbatim"):
                assert len(server.calls) == 3
                whole, page = (entry["content"] for entry in server.calls[1:])
                assert "root-cause" in whole and "<properties>" in page, (whole[:120], page[:120])
                assert ("JUnit excerpts" in whole) == (scenario == "report"), whole[:220]
                assert ("noise-10" in whole) == (scenario == "verbatim")
                assert "JUnit excerpts" not in page
                print(scenario, "model characters",len(whole))
                return
            assert len(server.calls) == (limit or 3)
            assert (category == "max_turns_reached") == bool(limit)
            for n, last in enumerate(server.calls[1:], 1):
                assert last["role"] == "tool" and f"example {n}" in last["content"]
            if not limit:
                assert result["stopReason"] == "end_turn"
                assert server.extra == (0 if skip_summary else 1), server.extra
                # Check the first title-refresh checkpoint, not just the initial title.
                for turn in (4, 5):
                    rpc(turn, "session/prompt", {
                        "sessionId": session["sessionId"],
                        "prompt": [{"type": "text", "text": f"Finish example {turn}."}],
                    })
                    time.sleep(1)
                print("three turns: main", len(server.calls), "initial title", server.titles,
                      "summaries", server.summaries, "refreshes", server.refreshes)
                assert len(server.calls) == 5 and server.titles == 1
                assert server.summaries == (0 if skip_summary else 3)
                assert server.refreshes == (0 if skip_title else 1)
                if server.refreshes:
                    refresh = server.refresh_input
                    assert len(json.dumps(refresh, ensure_ascii=False).encode()) < 5000
                    assert not any(m["role"] == "tool" or m.get("tool_calls") for m in refresh)
                    assert "Read both" in str(refresh), str(refresh)[:250]
                    assert "<user_info>" not in str(refresh) and "<rules>" not in str(refresh)
                    print("refresh message bytes", len(json.dumps(refresh, ensure_ascii=False).encode()))
            summaries = list(home.rglob("inference_summary.json"))
            if trace == "off":
                assert not summaries and not list(home.rglob("inference_trace*.jsonl"))
                return
            assert len(summaries) == 1, summaries
            summary = json.loads(summaries[0].read_text(encoding="utf-8"))
            shadow = summary["historyShadow"]
            assert shadow["observed"] == len(server.calls), shadow
            assert all(not r["applied"] for r in shadow["recent"])
            if rate_limit:
                assert any(f["category"] == "rate_limit" and f["httpStatus"] == 429
                           for f in summary["failures"]), summary["failures"]
            if trace == "summary":
                assert not list(home.rglob("inference_trace*.jsonl"))
                assert summary["byPurpose"]["main"]["attempts"] == len(server.calls)
                return
            detail = summaries[0].with_name("inference_trace.jsonl").read_text(encoding="utf-8")
            rows = [json.loads(line) for line in detail.splitlines()]
            assert "Read both" not in detail and "local-fixture" not in detail
            assert len(rows) == summary["totals"]["attempts"] == len(server.calls) + server.titles + server.extra + int(rate_limit), summary["totals"]
            assert len({row["attemptId"] for row in rows}) == len(rows)
            roots = summary["rootBudgets"]
            assert sum(r["knownInput"] for r in roots.values()) == 100 * (len(rows) - int(rate_limit)), roots
            assert sum(r["missingInput"] for r in roots.values()) == int(rate_limit), roots
            assert sum(r["logicalCalls"] for r in roots.values()) == len(rows) - int(rate_limit), roots
            main = summary["byPurpose"]["main"]
            assert main["attempts"] == len(server.calls) + int(rate_limit) == main["confirmedSent"], main
            assert main["logicalCalls"] == len(server.calls), main
            if rate_limit:
                retry = [row for row in rows if row["purpose"] == "main"]
                assert [r["httpStatus"] for r in retry] == [429, 200], retry
                assert retry[0]["logicalCallId"] == retry[1]["logicalCallId"]
                assert [r["attemptNo"] for r in retry] == [1, 2]
                assert retry[0]["inputTotal"] is None and main["missingInput"] == 1
                print("429 retry: two sends, one logical call, one missing usage")
            assert main["inputTotal"] == 100 * len(server.calls), main
            assert main["cacheUnknown"] == 1 + int(rate_limit) and main["cacheZero"] == int(len(server.calls) >= 2), main
            assert main["cacheRead"] == 60 * max(0, len(server.calls) - 2), main
            assert main["cacheKnownInput"] == 100 * (len(server.calls) - 1), main
            if not limit:
                assert len(summary["recentPrompts"]) == 3, summary
                for key, expected in (("turn_summary", server.summaries), ("initial_title", server.titles),
                                      ("title_refresh", server.refreshes)):
                    assert summary["byPurpose"].get(key, {}).get("attempts", 0) == expected, summary
            if limit == 1:
                loaded = rpc(4, "session/load", {**params, "sessionId": session["sessionId"]})
                assert loaded["_meta"]["atlasTokenControls"] == controls
                # Even when the session asks for more, it cannot relax a CLI cap.
                requested = {"atlasTokenControls": {"version": 1, "maxTurns": 5}}
                other = rpc(5, "session/new", {**params, "_meta": requested})
                other_flags = other["_meta"]["atlasTokenControls"]
                assert other_flags["maxTurns"] == 1 and other_flags["turnSummary"]
            elif limit == 2:
                requested = {"atlasTokenControls": {"version": 1, "maxTurns": 1}}
                other = rpc(4, "session/new", {**params, "_meta": requested})
                assert other["_meta"]["atlasTokenControls"]["maxTurns"] == 1
        except Exception:
            print("stderr", "".join(errors[-5:])[-650:])
            raise
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
            if scenario in ("poll", "cancel_poll") and os.name == "nt":
                time.sleep(2)  # Allow the background shell to release its working directory.

def check_observations():
    fixture = Path(__file__).with_name("fixtures") / "token_controls.json"
    data = json.loads(fixture.read_text(encoding="utf-8"))
    rows = {item["sample"]: item for item in data["samples"]}
    expected = data["expect"]
    assert len({r["app"] for r in rows.values()}) == expected["apps"]
    assert len({r["agent"] for r in rows.values() if r["agent"]}) == expected["knownAgents"]
    assert [k for k, r in rows.items() if r["usage"] is None] == expected["missingUsage"]
    assert rows["B"]["agent"] == rows["D"]["agent"] != rows["A"]["agent"]
    assert rows["C"]["app"] == rows["E"]["app"] and rows["C"]["agent"] is None
    f = rows["F"]
    assert f["usage"]["calls"] - sum(f["mainCalls"]) == expected["unattributedCalls"]["F"]
    t = rows["T-46"]
    assert t["promptTransitions"] + 1 == t["prompts"]
    assert t["toolTransitions"] + t["prompts"] == t["usage"]["calls"]


if __name__ == "__main__":
    check_observations()
    with ThreadingHTTPServer(("127.0.0.1",0), Backend) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exe = str(Path(sys.argv[1]).resolve())
            if "--failure" in sys.argv:
                check(exe, server, None, True, True, scenario="failure")
            elif "--cancel-poll" in sys.argv:
                check(exe, server, None, True, True, scenario="cancel_poll")
            elif "--build-log" in sys.argv:
                check(exe, server, None, True, True, scenario="build")
            elif "--budget" in sys.argv:
                for mode in ("observe", "notify"):
                    check(exe, server, None, True, True, scenario=mode)
            elif "--poll" in sys.argv:
                check(exe, server, None, True, True, scenario="poll")
            elif "--governance" in sys.argv:
                for mode in ("report", "verbatim"):
                    check(exe, server, None, True, True, scenario=mode)
                check(exe, server, 4, True, True, scenario="edits")
                check(exe, server, None, False, False, scenario="edits")
            elif "--baseline" in sys.argv:
                check(exe, server, 1, True, True, legacy=True)
            else:
                for limit, summary, title in [(1, True, True), (2, True, True),
                                              (None, True, True), (None, True, False), (None, False, False)]:
                    check(exe, server, limit, summary, title)
                check(exe, server, 1, True, True, rate_limit=True)
                for trace in ("summary", "off"):
                    check(exe, server, 1, True, True, trace=trace)
        finally:
            server.shutdown()
