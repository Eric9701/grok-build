"""Verify the search fixture and audit Desktop grep or subagent diagnostics."""
import argparse
from collections import Counter
from pathlib import Path
import hashlib
import json
import re
import zipfile

ROOT = Path(__file__).resolve().parent


def check(ok, message):
    if not ok:
        raise SystemExit("FAIL: " + message)


def baseline():
    project = ROOT / "project"
    manifest = json.loads((ROOT / "manifest.json").read_text(encoding="utf-8"))
    roots = (project, ROOT / "sibling-orders", ROOT / "归档 副本")
    paths = {p.relative_to(ROOT).as_posix(): p for folder in roots for p in folder.rglob("*")
             if p.is_file() and ".git" not in p.relative_to(folder).parts}
    for name in sorted(set(paths) | set(manifest)):
        check(name in paths, "missing " + name)
        check(name in manifest, "extra " + name)
        check(hashlib.sha256(paths[name].read_bytes()).hexdigest() == manifest[name],
              "modified " + name)
    lines = {Path(k).name: p.read_text(encoding="utf-8").splitlines() for k, p in paths.items() if k.startswith("project/")}
    expected = {"OpenApiOmsController.java": [13, 14, 15], "StoreQueryService.java": [17, 19],
                "OmsStoreInfoMapper.java": [6], "OmsStoreInfoMapper.xml": [3]}
    for flags in (0, re.I):
        pat = re.compile("querysphstoreinfo" if flags else "querySphStoreInfo", flags)
        found = {name: [i for i, line in enumerate(body, 1) if pat.search(line)]
                 for name, body in lines.items()}
        check({k: v for k, v in found.items() if v} == expected, "grep line numbers")
    check(sorted(n for n in lines if "StoreInfo" in n) ==
          ["OmsStoreInfoMapper.java", "OmsStoreInfoMapper.xml",
           "SphStoreInfoRequest.java", "SystemSphStoreInfoEntity.java"], "glob")
    text = "\n".join("\n".join(body) for body in lines.values())
    check("ATLAS_NOT_EXIST_TEST_987654321" not in text, "negative control")
    counts = Counter(re.findall(r"@(Request|Post|Get)Mapping", text))
    check(counts == {"Request": 65, "Post": 257, "Get": 256}, "mapping totals")
    check("STORE_SYNC_OWNER" not in text, "default project search leaked a sibling")
    for folder, owner in zip(roots[1:], ("orders-live", "archive-2024")):
        jobs = list(folder.rglob("StoreSyncJob.java"))
        check(len(jobs) == 1, f"{folder.name}: expected one job")
        body = jobs[0].read_text(encoding="utf-8")
        check(body.count("STORE_SYNC_OWNER") == 1 and
              f'STORE_SYNC_OWNER = "{owner}"' in body.splitlines()[3], "sibling marker")
    mapper = "persistence/src/main/resources/mappers/OmsStoreInfoMapper.xml"
    current = (project / mapper).read_text(encoding="utf-8")
    other = (roots[1] / mapper).read_text(encoding="utf-8")
    check("FROM store_info" in current and "LIMIT" not in current and
          "FROM order_store_snapshot" in other and "LIMIT #{pageSize} OFFSET #{offset}" in other,
          "mapper distinction")
    req = paths["sibling-orders/docs/REQ-013.md"].read_text(encoding="utf-8")
    for marker in ("QS-013-LIME", "StorageItemEntity", "ExpireDashItemBean"):
        check(marker in req and marker not in text, f"reference-only marker {marker}")
    check([n for n, line in enumerate(lines["StoreQueryService.java"], 1)
           if "storeCodes" in line] == [20, 23], "local fallback")
    print(f"PASS fixture v4: {len(paths)} files, 7 local hits, 4 glob paths, 578 annotations, 513 endpoints, 2 siblings")


def audit(path):
    # Read only the event stream, never extract files or run anything from the ZIP.
    with zipfile.ZipFile(path) as archive:
        updates = [json.loads(line)["params"]["update"]
                   for line in archive.read("agent/updates.jsonl").decode("utf-8-sig").splitlines()
                   if line.strip()]
    patterns = {}
    seen = set()
    errors = []
    for u in updates:
        key = u.get("toolCallId")
        if u.get("sessionUpdate") == "tool_call" and u.get("title") == "grep":
            patterns[key] = (u.get("rawInput") or {}).get("pattern")
        raw = u.get("rawOutput")
        if not isinstance(raw, dict) or raw.get("type") != "GrepSearch":
            continue
        seen.add(key)
        status, code = u.get("status"), raw.get("exit_code")
        expected_regex = patterns.get(key) == "[abc"
        data = [raw.get(field, "") for field in ("stdout", "stderr")]
        detail = " ".join(bytes(v).decode("utf-8", "replace") if isinstance(v, list)
                          else str(v) for v in data)
        ok = (status == "failed" and code == 2 and "regex" in detail.lower()) if expected_regex else (
            status == "completed" and code in (0, 1))
        if not ok:
            errors.append(f"{key} status={status} exit={code} program_not_found={'program not found' in detail}")
    print(f"{Path(path).name}: {len(seen)} grep results, {len(errors)} unexpected")
    for error in errors[:5]:
        print(error)
    check(seen and set(patterns) == seen, "missing or incomplete grep data (use a grep session)")
    check(not errors, "grep process or status")
    print("PASS grep status only. Check answer, scope and timings against CASES.md.")


def audit_wait(path, child=None):
    # No extraction. Reject unexpected keys instead of printing their values.
    with zipfile.ZipFile(path) as archive:
        logs = [item for item in archive.infolist()
                if re.fullmatch(r"agent/subagents/[^/\\]+/progress\.jsonl", item.filename)
                and (child is None or item.filename.split("/")[2] == child)]
        check(logs, "missing child progress.jsonl (verify CLI version and child ID)")
        check(len(logs) == 1, "ambiguous child logs. Specify one --child ID")
        limit = 1024 * 1024
        check(logs[0].file_size <= limit, "oversized child progress log")
        with archive.open(logs[0]) as stream:
            data = stream.read(limit + 1)
    check(len(data) <= limit, "oversized child progress log")
    counters = {"timestampMs", "durationMs", "turns", "toolCalls",
                "errors", "toolFailures", "tokensUsed"}
    signature = ("turns", "toolCalls", "errors", "toolFailures", "tokensUsed")
    previous = None
    samples = idle = 0
    for n, line in enumerate(data.decode("utf-8-sig").splitlines(), 1):
        if not line.strip():
            continue
        where = f"progress.jsonl line {n}: "
        row = json.loads(line)
        check(isinstance(row, dict) and set(row) == counters | {"changed", "distinctTools"},
              where + "missing or unexpected fields")
        check(all(type(row[k]) is int and row[k] >= 0 for k in counters)
              and row["timestampMs"] > 0 and type(row["changed"]) is bool,
              where + "invalid counter or timestamp")
        names = row["distinctTools"]
        check(isinstance(names, list) and len(names) <= 16 and
              all(isinstance(t, str) and re.fullmatch(r"[A-Za-z0-9_.-]{1,80}", t) for t in names),
              where + "invalid tool name")
        if previous:
            delta = row["durationMs"] - previous["durationMs"]
            check(delta >= (20000 if row["changed"] else 60000), where + "sample interval")
            if not row["changed"]:
                check(all(row[k] == previous[k] for k in signature), where + "false idle marker")
        previous = row
        idle += not row["changed"]
        samples += 1
    check(samples >= 2, "need at least two samples to verify a long wait")
    check(previous["toolCalls"] > 0, "no child tool calls recorded")
    print(f"PASS progress format only: {samples} samples, {idle} idle, "
          f"{previous['toolCalls']} calls, {previous['toolFailures']} failures")
    if not idle:
        print("Idle sampling unverified. Run the W06 idle scenario or its unit test.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("diagnostics", nargs="*", help="Desktop diagnostic ZIP paths")
    parser.add_argument("--wait", action="store_true", help="audit W06 instead of grep")
    parser.add_argument("--child", help="subagent ID for W06")
    args = parser.parse_args()
    if args.child and not args.wait:
        parser.error("--child requires --wait")
    if args.wait and not args.diagnostics:
        parser.error("--wait requires a diagnostic ZIP")
    baseline()
    for diagnostic in args.diagnostics:
        try:
            if args.wait:
                audit_wait(diagnostic, args.child)
            else:
                audit(diagnostic)
        except (OSError, ValueError, KeyError, zipfile.BadZipFile) as error:
            raise SystemExit(f"FAIL: invalid diagnostic ({type(error).__name__})") from None
