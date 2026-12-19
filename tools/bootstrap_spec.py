#!/usr/bin/env python3
"""Generate lossless Rust const schema modules under src/spec/ from job.schema.json,
src/ops.rs, docs/REFERENCE.md, and AGENTS.md.

Zero third-party dependencies (Python 3 stdlib only).
"""

from __future__ import annotations

import json
import math
import re
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCHEMA_PATH = ROOT / "job.schema.json"
OPS_RS_PATH = ROOT / "src" / "ops.rs"
REF_MD_PATH = ROOT / "docs" / "REFERENCE.md"
AGENTS_MD_PATH = ROOT / "AGENTS.md"
OUT_DIR = ROOT / "src" / "spec"

DOMAINS = ("modeling", "rigging", "motion", "lookdev", "cinematic", "pipeline")
DOMAIN_VARIANT = {
    "modeling": "DomainId::Modeling",
    "rigging": "DomainId::Rigging",
    "motion": "DomainId::Motion",
    "lookdev": "DomainId::Lookdev",
    "cinematic": "DomainId::Cinematic",
    "pipeline": "DomainId::Pipeline",
}

ALLOWED_KEYWORDS = {
    "type",
    "title",
    "description",
    "$ref",
    "default",
    "const",
    "enum",
    "minimum",
    "exclusiveMinimum",
    "maximum",
    "exclusiveMaximum",
    "minLength",
    "pattern",
    "items",
    "minItems",
    "maxItems",
    "uniqueItems",
    "required",
    "properties",
    "additionalProperties",
    "oneOf",
    "anyOf",
    "allOf",
    "not",
    "if",
    "then",
    "else",
    "deprecated",
    "x-time",
    "x-pos",
    "x-span",
}


def rust_str(s: str) -> str:
    out = ['"']
    for ch in s:
        code = ord(ch)
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif code < 0x20 or code == 0x7F:
            out.append(f"\\u{{{code:04x}}}")
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


def rust_f64(v: int | float) -> str:
    assert not isinstance(v, bool), f"bool passed to rust_f64: {v!r}"
    fv = float(v)
    assert math.isfinite(fv), f"non-finite float: {v!r}"
    if fv == 0.0:
        return "-0.0" if math.copysign(1.0, fv) < 0 else "0.0"
    s = repr(fv)
    if "." not in s and "e" not in s and "E" not in s:
        s += ".0"
    return s


def ident_upper(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9]+", "_", name).strip("_").upper()


def emit_const_val(v) -> str:
    if v is None:
        return "ConstVal::Null"
    if isinstance(v, bool):
        return f"ConstVal::Bool({'true' if v else 'false'})"
    if isinstance(v, (int, float)):
        return f"ConstVal::Num({rust_f64(v)})"
    if isinstance(v, str):
        return f"ConstVal::Str({rust_str(v)})"
    if isinstance(v, list):
        if not v:
            return "ConstVal::Arr(&[])"
        inner = ", ".join(emit_const_val(x) for x in v)
        return f"ConstVal::Arr(&[{inner}])"
    if isinstance(v, dict):
        if not v:
            return "ConstVal::Obj(&[])"
        # Sort by key to match BTreeMap<String, J> order.
        items = ", ".join(
            f"({rust_str(k)}, {emit_const_val(val)})" for k, val in sorted(v.items())
        )
        return f"ConstVal::Obj(&[{items}])"
    raise TypeError(f"unsupported ConstVal: {type(v)!r} {v!r}")


def emit_schema(node: dict, indent: int = 1) -> str:
    unknown = set(node.keys()) - ALLOWED_KEYWORDS
    if unknown:
        raise ValueError(f"unexpected JSON Schema keywords: {sorted(unknown)} in {node}")

    pad = "    " * indent
    fpad = "    " * (indent + 1)
    fields: list[str] = []

    if "type" in node:
        ty = node["type"]
        if isinstance(ty, str):
            fields.append(f"{fpad}ty: TypeSpec::One({rust_str(ty)}),")
        elif isinstance(ty, list):
            inner = ", ".join(rust_str(t) for t in ty)
            fields.append(f"{fpad}ty: TypeSpec::Many(&[{inner}]),")
        else:
            raise ValueError(f"unexpected type: {ty!r}")

    if "title" in node:
        fields.append(f"{fpad}title: Some({rust_str(node['title'])}),")

    if "description" in node:
        fields.append(f"{fpad}description: Some({rust_str(node['description'])}),")

    if "$ref" in node:
        ref = node["$ref"]
        if not ref.startswith("#/$defs/"):
            raise ValueError(f"unexpected $ref: {ref!r}")
        fields.append(f"{fpad}ref_name: Some({rust_str(ref[8:])}),")

    if "default" in node:
        fields.append(f"{fpad}default: Some({emit_const_val(node['default'])}),")

    if "const" in node:
        fields.append(f"{fpad}const_val: Some({emit_const_val(node['const'])}),")

    if "enum" in node:
        vals = node["enum"]
        inner = ", ".join(emit_const_val(x) for x in vals)
        fields.append(f"{fpad}enum_vals: Some(&[{inner}]),")

    if "minimum" in node:
        fields.append(f"{fpad}minimum: Some({rust_f64(node['minimum'])}),")

    if "exclusiveMinimum" in node:
        fields.append(
            f"{fpad}exclusive_minimum: Some({rust_f64(node['exclusiveMinimum'])}),"
        )

    if "maximum" in node:
        fields.append(f"{fpad}maximum: Some({rust_f64(node['maximum'])}),")

    if "exclusiveMaximum" in node:
        fields.append(
            f"{fpad}exclusive_maximum: Some({rust_f64(node['exclusiveMaximum'])}),"
        )

    if "minLength" in node:
        ml = node["minLength"]
        assert isinstance(ml, int) and not isinstance(ml, bool) and ml >= 0
        fields.append(f"{fpad}min_length: Some({ml}),")

    if "pattern" in node:
        fields.append(f"{fpad}pattern: Some({rust_str(node['pattern'])}),")

    if "items" in node:
        item_expr = emit_schema(node["items"], indent + 1)
        fields.append(f"{fpad}items: Some(&{item_expr}),")

    if "minItems" in node:
        mi = node["minItems"]
        assert isinstance(mi, int) and not isinstance(mi, bool) and mi >= 0
        fields.append(f"{fpad}min_items: Some({mi}),")

    if "maxItems" in node:
        ma = node["maxItems"]
        assert isinstance(ma, int) and not isinstance(ma, bool) and ma >= 0
        fields.append(f"{fpad}max_items: Some({ma}),")

    if "uniqueItems" in node:
        assert node["uniqueItems"] is True, f"unexpected uniqueItems: {node['uniqueItems']!r}"
        fields.append(f"{fpad}unique_items: true,")

    if "required" in node:
        req = node["required"]
        if req:
            inner = ", ".join(rust_str(r) for r in req)
            fields.append(f"{fpad}required: &[{inner}],")
        else:
            fields.append(f"{fpad}explicit_empty_required: true,")

    if "properties" in node:
        props = node["properties"]
        if props:
            lines = [f"{fpad}properties: &["]
            for pk, pv in sorted(props.items()):
                pv_expr = emit_schema(pv, indent + 2)
                lines.append(
                    f"{fpad}    FieldSpec {{ name: {rust_str(pk)}, schema: {pv_expr} }},"
                )
            lines.append(f"{fpad}],")
            fields.append("\n".join(lines))

    if "additionalProperties" in node:
        ap = node["additionalProperties"]
        if ap is False:
            fields.append(f"{fpad}additional_properties: AddlProps::Closed,")
        elif ap is True:
            raise ValueError("unexpected additionalProperties: true")
        elif isinstance(ap, dict):
            ap_expr = emit_schema(ap, indent + 1)
            fields.append(f"{fpad}additional_properties: AddlProps::Schema(&{ap_expr}),")
        else:
            raise ValueError(f"unexpected additionalProperties: {ap!r}")

    for json_k, rust_k in (("oneOf", "one_of"), ("anyOf", "any_of"), ("allOf", "all_of")):
        if json_k in node:
            arr = node[json_k]
            if arr:
                lines = [f"{fpad}{rust_k}: &["]
                for item in arr:
                    lines.append(f"{fpad}    {emit_schema(item, indent + 2)},")
                lines.append(f"{fpad}],")
                fields.append("\n".join(lines))

    for json_k, rust_k in (
        ("not", "not"),
        ("if", "if_schema"),
        ("then", "then_schema"),
        ("else", "else_schema"),
    ):
        if json_k in node:
            sub = emit_schema(node[json_k], indent + 1)
            fields.append(f"{fpad}{rust_k}: Some(&{sub}),")

    if "deprecated" in node:
        assert node["deprecated"] is True, f"unexpected deprecated: {node['deprecated']!r}"
        fields.append(f"{fpad}deprecated: true,")

    if "x-time" in node:
        fields.append(f"{fpad}x_time: Some({rust_str(node['x-time'])}),")

    if "x-pos" in node:
        assert node["x-pos"] is True, f"unexpected x-pos: {node['x-pos']!r}"
        fields.append(f"{fpad}x_pos: true,")

    if "x-span" in node:
        xs = node["x-span"]
        if xs:
            inner = ", ".join(rust_str(s) for s in xs)
            fields.append(f"{fpad}x_span: &[{inner}],")

    if not fields:
        return "SchemaSpec::EMPTY"

    body = "\n".join(fields)
    return f"SchemaSpec {{\n{body}\n{fpad}..SchemaSpec::EMPTY\n{pad}}}"


def collect_refs(node, out: set[str]) -> None:
    if isinstance(node, dict):
        if "$ref" in node and isinstance(node["$ref"], str) and node["$ref"].startswith("#/$defs/"):
            out.add(node["$ref"][8:])
        for v in node.values():
            collect_refs(v, out)
    elif isinstance(node, list):
        for x in node:
            collect_refs(x, out)


def parse_ops_rs() -> list[tuple[str, str]]:
    src = OPS_RS_PATH.read_text(encoding="utf-8")
    block = src.split("pub static OPS: &[OpDef] = &[", 1)[1].split("\n];", 1)[0]
    pairs = re.findall(r'row\(\s*"([^"]+)",\s*"([^"]+)"', block)
    assert len(pairs) == 42, f"expected 42 ops in src/ops.rs, got {len(pairs)}"
    return pairs


def parse_reference_md() -> dict[str, tuple[str, str, str]]:
    src = REF_MD_PATH.read_text(encoding="utf-8")
    ref_map: dict[str, tuple[str, str, str]] = {}
    cur_group = None
    in_map = False
    for line in src.splitlines():
        if line.startswith("## 42 Operations Map"):
            in_map = True
            continue
        if in_map and line.startswith("## "):
            break
        if not in_map:
            continue
        m = re.match(r"### ([ABCD])\.", line)
        if m:
            cur_group = m.group(1)
            continue
        if line.startswith("| `"):
            parts = [p.strip() for p in re.split(r"(?<!\\)\|", line.strip().strip("|"))]
            if len(parts) == 3:
                name = parts[0].strip("`")
                if name == "op":
                    continue
                assert cur_group is not None
                ref_map[name] = (cur_group, parts[1], parts[2])
    return ref_map


def parse_agents_md(op_names: list[str]) -> dict[str, str]:
    src = AGENTS_MD_PATH.read_text(encoding="utf-8")
    goals: dict[str, str] = {}
    for line in src.splitlines():
        if line.startswith("| ") and not line.startswith("| 목표") and not line.startswith("|---"):
            parts = [p.strip() for p in re.split(r"(?<!\\)\|", line.strip().strip("|"))]
            if len(parts) == 3:
                goal = parts[0]
                body = parts[1]
                for name in op_names:
                    if name not in goals and re.search(
                        r"(?<![a-z0-9-])" + re.escape(name) + r"(?![a-z0-9-])", body
                    ):
                        goals[name] = goal
    return goals


def main() -> None:
    schema = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
    defs: dict = schema["$defs"]
    op_pairs = parse_ops_rs()
    op_names = [n for n, _ in op_pairs]
    op_domain = {n: d for n, d in op_pairs}

    ref_map = parse_reference_md()
    missing_ref = set(op_names) - set(ref_map.keys())
    assert not missing_ref, f"ops missing from REFERENCE.md: {sorted(missing_ref)}"

    agents_map = parse_agents_md(op_names)
    missing_agents = set(op_names) - set(agents_map.keys())
    assert not missing_agents, f"ops missing from AGENTS.md: {sorted(missing_agents)}"

    # Verify root oneOf order matches op_*
    oneof_order = []
    for entry in schema["oneOf"]:
        assert list(entry.keys()) == ["$ref"]
        r = entry["$ref"]
        assert r.startswith("#/$defs/op_")
        oneof_order.append(r[11:])
    assert set(oneof_order) == set(op_names), "oneOf ops mismatch src/ops.rs"

    # Compute reachability of non-op defs from each domain's op_* and result_* roots.
    def_domains: dict[str, set[str]] = defaultdict(set)
    for op_name, dom in op_pairs:
        roots = [f"op_{op_name}"]
        res_key = f"result_{op_name}"
        if res_key in defs:
            roots.append(res_key)
            def_domains[res_key].add(dom)
        seen: set[str] = set()
        stack = list(roots)
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            refs: set[str] = set()
            collect_refs(defs[cur], refs)
            for r in refs:
                if not r.startswith("op_"):
                    def_domains[r].add(dom)
                    if r not in seen:
                        stack.append(r)

    domain_ops: dict[str, list[str]] = {d: [] for d in DOMAINS}
    for n, d in op_pairs:
        domain_ops[d].append(n)

    domain_facets: dict[str, list[str]] = {d: [] for d in DOMAINS}
    shared_facets: list[str] = []
    facet_owner: dict[str, str | None] = {}

    for def_name in sorted(defs.keys()):
        if def_name.startswith("op_"):
            continue
        owners = def_domains.get(def_name, set())
        if len(owners) == 1:
            owner = next(iter(owners))
            domain_facets[owner].append(def_name)
            facet_owner[def_name] = owner
        else:
            shared_facets.append(def_name)
            facet_owner[def_name] = None

    OUT_DIR.mkdir(parents=True, exist_ok=True)

    header = (
        "// Generated by tools/bootstrap_spec.py from job.schema.json, docs/REFERENCE.md, and AGENTS.md.\n"
        "// Do not hand-edit generated schema tables; regenerate via `python tools/bootstrap_spec.py`.\n"
        "#![allow(clippy::approx_constant, clippy::excessive_precision, clippy::needless_update)]\n\n"
        "use super::{AddlProps, ConstVal, FieldSpec, RefGroup, SchemaSpec, TypeSpec};\n\n"
    )

    for dom in DOMAINS:
        parts = [header]
        for op_name in domain_ops[dom]:
            uid = ident_upper(op_name)
            rg, rdesc, rkeys = ref_map[op_name]
            agoal = agents_map[op_name]
            parts.append(f"pub const OP_{uid}_REF_GROUP: RefGroup = RefGroup::{rg};\n")
            parts.append(f"pub const OP_{uid}_REF_DESC: &str = {rust_str(rdesc)};\n")
            parts.append(f"pub const OP_{uid}_REF_KEYS: &str = {rust_str(rkeys)};\n")
            parts.append(f"pub const OP_{uid}_AGENTS_GOAL: &str = {rust_str(agoal)};\n")
            schema_expr = emit_schema(defs[f"op_{op_name}"], 0)
            parts.append(f"pub const OP_{uid}_SCHEMA: SchemaSpec = {schema_expr};\n\n")

        for fname in domain_facets[dom]:
            fid = ident_upper(fname)
            fexpr = emit_schema(defs[fname], 0)
            parts.append(f"pub const FACET_{fid}: SchemaSpec = {fexpr};\n\n")

        out_path = OUT_DIR / f"{dom}.rs"
        out_path.write_text("".join(parts), encoding="utf-8")
        print(
            f"wrote {out_path.relative_to(ROOT)}: {len(domain_ops[dom])} ops, {len(domain_facets[dom])} facets"
        )

    # Generate shared.rs
    sparts = [
        "// Generated by tools/bootstrap_spec.py from job.schema.json.\n"
        "// Do not hand-edit generated schema tables; regenerate via `python tools/bootstrap_spec.py`.\n"
        "#![allow(clippy::approx_constant, clippy::excessive_precision, clippy::needless_update)]\n\n"
        "use super::{AddlProps, ConstVal, DomainId, FacetSpec, FieldSpec, SchemaSpec, TypeSpec};\n\n"
    ]
    sparts.append(f"pub const SCHEMA_URI: &str = {rust_str(schema['$schema'])};\n")
    sparts.append(f"pub const SCHEMA_TITLE: &str = {rust_str(schema['title'])};\n")
    sparts.append(f"pub const SCHEMA_VERSION: u64 = {schema['version']};\n")
    oneof_items = ", ".join(rust_str(o) for o in oneof_order)
    sparts.append(f"pub const ROOT_ONEOF_ORDER: &[&str] = &[{oneof_items}];\n")
    sparts.append(
        f"pub const CLI_STREAM_HELP: &str = {rust_str(schema['x-cli']['stream'])};\n\n"
    )
    sparts.append(
        f"pub const WORKFLOWS_SPEC: ConstVal = {emit_const_val(schema['x-workflows'])};\n\n"
    )
    sparts.append(
        f"pub const CLI_SPEC: ConstVal = {emit_const_val(schema['x-cli'])};\n\n"
    )

    for fname in shared_facets:
        fid = ident_upper(fname)
        fexpr = emit_schema(defs[fname], 0)
        sparts.append(f"pub const FACET_{fid}: SchemaSpec = {fexpr};\n\n")

    sparts.append("pub static FACETS: &[FacetSpec] = &[\n")
    for fname in sorted(facet_owner.keys()):
        owner = facet_owner[fname]
        fid = ident_upper(fname)
        if owner is None:
            dom_expr = "None"
            ref_expr = f"FACET_{fid}"
        else:
            dom_expr = f"Some({DOMAIN_VARIANT[owner]})"
            ref_expr = f"super::{owner}::FACET_{fid}"
        sparts.append(
            f"    FacetSpec {{ name: {rust_str(fname)}, domain: {dom_expr}, schema: {ref_expr} }},\n"
        )
    sparts.append("];\n")

    shared_path = OUT_DIR / "shared.rs"
    shared_path.write_text("".join(sparts), encoding="utf-8")
    print(f"wrote {shared_path.relative_to(ROOT)}: {len(shared_facets)} shared facets, {len(facet_owner)} total FACETS")


if __name__ == "__main__":
    main()
