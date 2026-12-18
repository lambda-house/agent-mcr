"""Offline counts only. Never print transcript text, identifiers or paths."""

import argparse
import json
import math
import sys


def number(value):
    return value if type(value) is int and value >= 0 else None


def inventory(attachment, counts):
    kind = attachment.get("type")
    names = attachment.get("addedNames")
    if kind == "skill_listing":
        counts["skills"] = number(attachment.get("skillCount"))
        if isinstance(attachment.get("content"), str):
            counts["skill_chars"] = len(attachment["content"])
    elif kind == "deferred_tools_delta":
        if isinstance(names, list):
            counts["deferred"] = counts.get("deferred", 0) + len(names)
        pending = attachment.get("pendingMcpServers")
        if isinstance(pending, list):
            counts["pending_servers"] = len(pending)
    elif kind == "mcp_instructions_delta":
        blocks = attachment.get("addedBlocks")
        if isinstance(blocks, list) and all(isinstance(s, str) for s in blocks):
            counts["mcp_instruction_chars"] = counts.get("mcp_instruction_chars", 0) + sum(map(len, blocks))


def shape_counts(shape):
    counts = {}
    system = shape.get("system")
    if isinstance(system, list) and all(isinstance(b.get("text"), str) for b in system):
        counts["system_chars"] = sum(len(b["text"]) for b in system)
    tools = shape.get("tools")
    if isinstance(tools, list):
        counts["tools"] = len(tools)
        counts["tools_json_chars"] = len(json.dumps(tools, ensure_ascii=False, separators=(",", ":")))
    return counts


def measure(lines):
    counts = {"compactions": 0, "responses": 0, "peak_input": 0}
    shapes, requests, seen = {}, {}, set()
    for line in lines:
        row = json.loads(line)
        if row.get("isSidechain"):
            continue
        kind = row.get("type")
        if kind == "system" and row.get("subtype") == "compact_boundary":
            counts["compactions"] += 1
        if kind == "result":
            cost = row.get("total_cost_usd")
            if type(cost) in (float, int) and math.isfinite(cost) and cost >= 0:
                counts["last_result_usd"] = cost
        if not counts["responses"]:
            if kind == "attachment" and not requests:
                inventory(row["attachment"], counts)
            elif kind == "api-request-shape":
                shapes[row["shapeHash"]] = shape_counts(row["shape"])
            elif kind == "api-request" and row.get("querySource") == "repl_main_thread":
                requests[row["id"]] = shapes.get(row.get("shapeHash"), {})
        if kind != "assistant":
            continue
        message = row["message"]
        if message.get("model") == "<synthetic>" or not message.get("usage"):
            continue
        usage = message["usage"]
        parts = [number(usage.get(key)) for key in
                 ("input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens")]
        if None in parts:
            raise ValueError
        total = sum(parts)
        if not total or message["id"] in seen:
            continue
        seen.add(message["id"])
        if not counts["responses"]:
            counts.update(requests.get(row.get("requestRef"), {}))
            counts.update(first_input=total, uncached=parts[0], cache_read=parts[1], cache_write=parts[2])
        counts["responses"] += 1
        counts["peak_input"] = max(counts["peak_input"], total)
    if not counts["responses"]:
        raise ValueError
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("transcripts", nargs="+", metavar="JSONL")
    args = parser.parse_args()
    runs = []
    for index, path in enumerate(args.transcripts, 1):
        try:
            with open(path, encoding="utf-8") as lines:
                runs.append(measure(lines))
        except (OSError, ValueError, TypeError, KeyError, AttributeError, OverflowError, RecursionError):
            print(f"Run {index}: unreadable, incomplete or unsupported transcript", file=sys.stderr)
            return 1
    print("metric", *[f"run_{i+1}" for i in range(len(runs))], sep="\t")
    for key in sorted(set().union(*runs)):
        print(key, *[r[key] if r.get(key) is not None else "-" for r in runs], sep="\t")
    print("first_input_delta", *[r["first_input"] - runs[0]["first_input"] for r in runs], sep="\t")
    return 0


if __name__ == "__main__":
    sys.exit(main())
