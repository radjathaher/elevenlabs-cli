#!/usr/bin/env python3
import argparse, json, os, re, sys, urllib.request
from typing import Any, Dict, List, Tuple
try:
    import yaml
except ImportError:
    print("Install PyYAML, or run: uv run --with pyyaml tools/gen_command_tree.py", file=sys.stderr)
    raise

LLMS_URL = "https://elevenlabs.io/docs/llms.txt"
CAMEL_RE = re.compile(r"([a-z0-9])([A-Z])")

def fetch(url: str) -> str:
    req = urllib.request.Request(url, headers={"User-Agent": "elevenlabs-cli-generator"})
    with urllib.request.urlopen(req, timeout=30) as resp:
        return resp.read().decode("utf-8", "replace")

def kebab(value: str) -> str:
    value = value.replace("_", "-").replace("/", "-").replace(".", "-")
    value = CAMEL_RE.sub(r"\1-\2", value)
    value = re.sub(r"[^a-zA-Z0-9-]+", "-", value)
    value = re.sub(r"-+", "-", value).strip("-")
    return value.lower() or "call"

def resolve_ref(spec: Dict[str, Any], ref: str) -> Dict[str, Any]:
    if not ref.startswith("#/"):
        return {}
    cur: Any = spec
    for part in ref[2:].split("/"):
        cur = cur.get(part, {}) if isinstance(cur, dict) else {}
    return cur if isinstance(cur, dict) else {}

def resolve_schema(spec: Dict[str, Any], schema: Dict[str, Any]) -> Dict[str, Any]:
    if not isinstance(schema, dict):
        return {}
    if "$ref" in schema:
        return resolve_schema(spec, resolve_ref(spec, schema["$ref"]))
    if "allOf" in schema:
        merged: Dict[str, Any] = {"type": "object", "properties": {}, "required": []}
        for part in schema.get("allOf", []):
            resolved = resolve_schema(spec, part)
            merged["properties"].update(resolved.get("properties", {}) or {})
            merged["required"].extend(resolved.get("required", []) or [])
        merged["required"] = sorted(set(merged["required"]))
        return merged
    return schema

def kind_for(spec: Dict[str, Any], schema: Dict[str, Any]) -> str:
    schema = resolve_schema(spec, schema)
    if schema.get("format") == "binary":
        return "binary"
    t = schema.get("type")
    if isinstance(t, list):
        t = next((x for x in t if x != "null"), None)
    if t:
        return t
    if schema.get("enum"):
        return "string"
    if schema.get("properties"):
        return "object"
    if schema.get("oneOf") or schema.get("anyOf"):
        return "json"
    return "string"

def items_kind(spec: Dict[str, Any], schema: Dict[str, Any]):
    schema = resolve_schema(spec, schema)
    items = schema.get("items") or {}
    return kind_for(spec, items) if items else None

def arg_from_schema(spec: Dict[str, Any], name: str, schema: Dict[str, Any], source: str, required: bool) -> Dict[str, Any]:
    resolved = resolve_schema(spec, schema)
    kind = kind_for(spec, resolved)
    return {
        "name": name,
        "flag": kebab(name),
        "source": source,
        "required": bool(required),
        "kind": kind,
        "item_kind": items_kind(spec, resolved) if kind == "array" else None,
        "description": resolved.get("description"),
        "enum_values": resolved.get("enum"),
    }

def resource_op_from_url(url: str) -> Tuple[str, str]:
    path = url.split("/docs/", 1)[-1].removesuffix(".md")
    parts = path.split("/")
    i = parts.index("api-reference")
    tail = parts[i + 1:]
    op = kebab(tail[-1]) if tail else "call"
    resource = kebab("-".join(tail[:-1])) if len(tail) > 1 else "api"
    if resource.startswith("elevenapi-"):
        resource = resource.removeprefix("elevenapi-")
    return resource, op

def extract_operation(spec: Dict[str, Any], source_url: str):
    servers = spec.get("servers") or []
    endpoint = (servers[0] or {}).get("url") if servers else "https://api.elevenlabs.io"
    paths = spec.get("paths") or {}
    if not paths:
        return None, endpoint
    path, item = next(iter(paths.items()))
    method = next((m for m in ["get", "post", "put", "patch", "delete"] if isinstance(item, dict) and m in item), None)
    if not method:
        return None, endpoint
    data = item[method]
    resource, op_name = resource_op_from_url(source_url)
    args: List[Dict[str, Any]] = []
    seen = set()
    for p in data.get("parameters") or []:
        if p.get("name") == "xi-api-key":
            continue
        source = p.get("in") or "query"
        if source == "header":
            continue
        arg = arg_from_schema(spec, p.get("name", "param"), p.get("schema") or {}, source, p.get("required", False))
        key = (arg["source"], arg["name"])
        if key not in seen:
            seen.add(key); args.append(arg)
    content = ((data.get("requestBody") or {}).get("content") or {})
    content_type = None
    if "application/json" in content:
        content_type = "application/json"
        schema = resolve_schema(spec, (content["application/json"] or {}).get("schema") or {})
        props = schema.get("properties") or {}
        required = set(schema.get("required") or [])
        for name, prop_schema in props.items():
            arg = arg_from_schema(spec, name, prop_schema, "body", name in required)
            key = (arg["source"], arg["name"])
            if key not in seen:
                seen.add(key); args.append(arg)
    elif "multipart/form-data" in content:
        content_type = "multipart/form-data"
        schema = resolve_schema(spec, (content["multipart/form-data"] or {}).get("schema") or {})
        props = schema.get("properties") or {}
        required = set(schema.get("required") or [])
        for name, prop_schema in props.items():
            arg = arg_from_schema(spec, name, prop_schema, "form", name in required)
            key = (arg["source"], arg["name"])
            if key not in seen:
                seen.add(key); args.append(arg)
    responses = data.get("responses") or {}
    ok_content = ((responses.get("200") or {}).get("content") or {})
    response_binary = any(k == "application/octet-stream" or "audio" in k for k in ok_content.keys())
    args.sort(key=lambda a: (a["source"], a["name"]))
    return {
        "resource": resource,
        "op": {
            "name": op_name,
            "method": method.upper(),
            "path": path,
            "content_type": content_type,
            "response_binary": response_binary,
            "summary": data.get("summary"),
            "description": data.get("description"),
            "args": args,
        }
    }, endpoint

def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", default="schemas/command_tree.json")
    parser.add_argument("--limit", type=int)
    args = parser.parse_args()
    llms = fetch(LLMS_URL)
    urls = []
    for url in re.findall(r"https://elevenlabs\.io/docs/(?:api-reference|eleven-agents/api-reference)/[^)\s]+\.md", llms):
        if url not in urls:
            urls.append(url)
    if args.limit:
        urls = urls[:args.limit]
    resources: Dict[str, Dict[str, Any]] = {}
    endpoint = "https://api.elevenlabs.io"
    failures = 0
    for i, url in enumerate(urls, 1):
        try:
            page = fetch(url)
            m = re.search(r"```yaml\n(.*?)```", page, re.S)
            if not m:
                continue
            spec = yaml.safe_load(m.group(1))
            entry, ep = extract_operation(spec, url)
            if ep and ep.startswith("https://api."):
                endpoint = ep
            if not entry:
                continue
            res = resources.setdefault(entry["resource"], {"name": entry["resource"], "ops": []})
            if not any(o["name"] == entry["op"]["name"] for o in res["ops"]):
                res["ops"].append(entry["op"])
        except Exception as exc:
            failures += 1
            print(f"warn: {url}: {exc}", file=sys.stderr)
    output = {
        "version": 1,
        "endpoint": endpoint,
        "resources": sorted(
            [{"name": r["name"], "ops": sorted(r["ops"], key=lambda o: o["name"])} for r in resources.values()],
            key=lambda r: r["name"],
        ),
    }
    os.makedirs(os.path.dirname(args.out), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(output, f, indent=2, sort_keys=True)
    print(f"{args.out}: {sum(len(r['ops']) for r in output['resources'])} ops, {len(output['resources'])} resources, {failures} failures")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
