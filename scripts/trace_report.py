#!/usr/bin/env python3
"""Summarise a Codifa agent trace: rounds, wire tokens, prompt composition.

Usage: python3 scripts/trace_report.py <trace.jsonl> [run_id]
Read-only analysis helper for cost tuning; no app code depends on it.
"""
import json
import re
import sys
import collections


def load(path):
    rows = []
    with open(path) as fh:
        for line in fh:
            line = line.strip()
            if not line:
                continue
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    return rows


def runs_summary(rows):
    agg = collections.defaultdict(lambda: collections.Counter())
    wire = collections.Counter()
    for row in rows:
        run = row.get("run")
        if run is None:
            continue
        agg[run][row.get("kind")] += 1
        if row.get("kind") == "llm":
            wire[run] += (row.get("detail") or {}).get("wire_tokens_est") or 0
    print(f"{'run':>4} {'llm':>4} {'tool':>5} {'fold':>5} {'retry':>6} {'wire':>9}")
    for run in sorted(agg, key=lambda r: -wire[r]):
        c = agg[run]
        print(
            f"{run:>4} {c['llm']:>4} {c['tool']:>5} {c['fold']:>5} "
            f"{c['retry']:>6} {wire[run]:>9}"
        )
    print(f"TOTAL wire {sum(wire.values())}")


BLOCK = re.compile(r"(?m)^\[(system|assistant|user|tool[^\]]*)\]")


def composition(prompt, label):
    parts = BLOCK.split(prompt)
    chars = collections.Counter()
    count = collections.Counter()
    for i in range(1, len(parts) - 1, 2):
        role = parts[i].split()[0]
        body = parts[i + 1]
        chars[role] += len(body)
        count[role] += 1
    total = sum(chars.values()) or 1
    print(f"--- {label}: {len(prompt)} chars")
    for role, size in chars.most_common():
        print(f"    {role:<10} {size:>8} chars ~{size // 4:>7} tok  blocks={count[role]}")


def composition_series(rows, run):
    """Per-round prompt size split by role, for one run."""
    for row in rows:
        if row.get("run") != run or row.get("kind") != "llm":
            continue
        detail = row["detail"]
        prompt = row.get("prompt") or ""
        parts = BLOCK.split(prompt)
        chars = collections.Counter()
        for i in range(1, len(parts) - 1, 2):
            chars[parts[i].split()[0]] += len(parts[i + 1])
        print(
            f"step {detail.get('step'):>3} wire={detail.get('wire_tokens_est'):>7} "
            f"sys={chars['system']:>6} asst={chars['assistant']:>7} "
            f"tool={chars['tool']:>7} user={chars['user']:>6} "
            f"calls={detail.get('tool_calls')} lone={detail.get('lone_call_hints')}"
        )


def tool_breakdown(rows):
    tools = [r for r in rows if r.get("kind") == "tool"]
    chars = collections.Counter()
    calls = collections.Counter()
    cut = collections.Counter()
    for row in tools:
        name = (row.get("detail") or {}).get("name")
        chars[name] += (row.get("detail") or {}).get("model_chars") or 0
        calls[name] += 1
        if (row.get("detail") or {}).get("result_cut"):
            cut[name] += 1
    print(f"{'tool':<24} {'calls':>6} {'chars':>9} {'cut':>5}")
    for name, size in chars.most_common():
        print(f"{name:<24} {calls[name]:>6} {size:>9} {cut[name]:>5}")
    print(f"{'TOTAL':<24} {sum(calls.values()):>6} {sum(chars.values()):>9}")


def retry_breakdown(rows):
    retries = [r for r in rows if r.get("kind") == "retry"]
    buckets = collections.Counter()
    for row in retries:
        err = row.get("error") or ""
        key = "other"
        for marker in ("Credits exhaus", "503", "429", "hung", "no response headers"):
            if marker in err:
                key = marker
                break
        buckets[(key, (row.get("detail") or {}).get("tool"))] += 1
    for key, value in buckets.most_common():
        print(f"{value:>4} {key}")


def duplicates(rows):
    seen = collections.defaultdict(list)
    for row in rows:
        if row.get("kind") != "tool":
            continue
        name = (row.get("detail") or {}).get("name")
        seen[(name, (row.get("prompt") or "").strip())].append(
            (row.get("detail") or {}).get("model_chars") or 0
        )
    waste = 0
    for (name, args), sizes in seen.items():
        if len(sizes) < 2:
            continue
        waste += sum(sizes[1:])
        print(f"{len(sizes)}x {name} chars={sizes} :: {args[:120]}")
    print(f"re-sent chars by duplicate calls: {waste}")


def main():
    rows = load(sys.argv[1])
    what = sys.argv[2] if len(sys.argv) > 2 else "all"
    if what in ("all", "runs"):
        runs_summary(rows)
    if what in ("all", "tools"):
        print()
        tool_breakdown(rows)
    if what in ("all", "retry"):
        print()
        retry_breakdown(rows)
    if what in ("all", "dup"):
        print()
        duplicates(rows)
    if what == "series":
        composition_series(rows, int(sys.argv[3]))
    if what == "prompt":
        target = int(sys.argv[3])
        picks = [r for r in rows if r.get("kind") == "llm" and r.get("run") == target]
        if len(sys.argv) > 4:
            picks = [picks[int(sys.argv[4])]]
        for row in picks:
            composition(row.get("prompt") or "", f"run {target} step {row['detail'].get('step')}")


if __name__ == "__main__":
    main()
