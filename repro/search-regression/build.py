"""Build a fresh copy of Atlas search and subagent regression v4. No downloads or writes to an existing project."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import sys
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parent
VERSION = "search-v4"
CASE_IDS = [f"S{i:02}" for i in range(1, 17)] + [f"W{i:02}" for i in range(1, 7)]


def fixture():
    base = ROOT / "fixture"
    files = {p.relative_to(base).as_posix(): p.read_text(encoding="utf-8")
             for p in sorted(base.rglob("*")) if p.suffix in (".java", ".xml")}
    for index in range(64):
        name = f"Batch{index:02}Controller"
        folder = "batch/批量接口 src/main/java/demo"
        lines = ["package demo;", "", f'@RequestMapping("/load/{index:02}")',
                 f"final class {name} {{"]
        for item in range(1, 9):
            verb = "Get" if item % 2 else "Post"
            lines.extend([f'    @{verb}Mapping("/{item:02}")',
                          f'    String action{item:02}() {{ return "{index:02}-{item:02}"; }}'])
        files[f"{folder}/{name}.java"] = "\n".join(lines + ["}", ""])
    return files


def digest(files):
    return {key: hashlib.sha256(value.encode("utf-8")).hexdigest()
            for key, value in sorted(files.items())}


def java_check(project):
    with tempfile.TemporaryDirectory() as temp:
        sources = sorted(project.rglob("*.java")) + [ROOT / "VerifyStores.java"]
        subprocess.run(["javac", "-encoding", "UTF-8", "-d", temp, *sources], check=True)
        subprocess.run(["java", "-ea", "-cp", temp, "demo.VerifyStores"], check=True)


def write_runner(out):
    import re
    guide = (ROOT / "CASES.md").read_text(encoding="utf-8")
    body, table = guide.split("## S02 / S04 基准表")
    rows = table.split("## ", 1)[0].strip().splitlines()[2:]
    locations = "\n".join(" · ".join(row.strip("|").split("|")[:2]).strip() for row in rows)
    cases = []
    for section in body.split("\n## ")[1:]:
        if not re.match(r"[SW]\d\d · ", section):
            continue
        title, prompt, answer = section.split("```")
        answer = answer.strip().replace("`", "")
        if title.startswith(("S02", "S04")):
            answer += "\n\n" + locations
        cases.append([title.strip(), prompt.removeprefix("text\n").strip(), answer])
    if [c[0][:3] for c in cases] != CASE_IDS:
        raise ValueError("Expected exactly S01–S16 and W01–W06 in order")
    if not all(prompt and answer for _, prompt, answer in cases):
        raise ValueError("Every case needs a prompt and an acceptance check")
    template = (ROOT / "runner.html").read_text(encoding="utf-8")
    data = json.dumps(cases, ensure_ascii=False).replace("<", "\\u003c")
    (out / "index.html").write_text(template.replace("__VERSION__", VERSION).replace("__CASES__", data), encoding="utf-8")


def build(out, test_java):
    files = fixture()
    hashes = digest(files)
    fingerprint = hashlib.sha256(json.dumps(hashes, sort_keys=True).encode()).hexdigest()
    version = (ROOT / "v1.sha256").read_text(encoding="ascii").strip()
    if fingerprint != version:
        raise SystemExit(f"Unexpected source change ({fingerprint}). Keep v1 fixed.")
    if out.exists():
        raise SystemExit(f"Refusing to overwrite {out}. Choose a new directory.")
    project = out / "project"
    for name, body in files.items():
        path = project / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body.encode("utf-8"))
    siblings = ROOT / "siblings"
    extra = {p.relative_to(siblings).as_posix(): p.read_text(encoding="utf-8")
             for p in sorted(siblings.rglob("*")) if p.suffix in (".java", ".xml", ".md")}
    for name, body in extra.items():
        path = out / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body.encode("utf-8"))
    hashes = {"project/" + name: sha for name, sha in hashes.items()}
    hashes.update(digest(extra))
    for name in ["CASES.md", "check.py"]:
        shutil.copyfile(ROOT / name, out / name)
    write_runner(out)
    (out / "manifest.json").write_text(json.dumps(hashes, indent=2), encoding="utf-8")
    with (out / "results.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        table = csv.writer(stream)
        table.writerow(["样本版本", "用例", "日期", "系统", "Desktop", "CLI 版本及提交",
                        "模型", "耗时(秒)", "结果(PASS/FAIL)", "会话 ID", "备注"])
        for case in CASE_IDS:
            table.writerow([VERSION, case] + [""] * 9)
    subprocess.run([sys.executable, str(out / "check.py")], check=True)
    if test_java:
        java_check(project)
        for directory in ("sibling-orders", "归档 副本"):
            with tempfile.TemporaryDirectory() as classes:
                subprocess.run(["javac", "-encoding", "UTF-8", "-d", classes,
                                *(out / directory).rglob("*.java")], check=True)
    bundle = out / f"atlas-{VERSION}.zip"
    paths = sorted(p for p in out.rglob("*") if p.is_file())
    with ZipFile(bundle, "w", compression=ZIP_DEFLATED) as archive:
        for path in paths:
            archive.write(path, f"atlas-{VERSION}/" + path.relative_to(out).as_posix())
    print("Open only:", project)
    print("Share:", bundle)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="new folder outside the repository")
    parser.add_argument("--java", action="store_true", help="compile and verify with JDK 8+")
    args = parser.parse_args()
    build(args.out.resolve(), args.java)
