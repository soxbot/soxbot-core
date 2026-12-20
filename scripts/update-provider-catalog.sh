#!/usr/bin/env bash
# ============================================================================
# update-provider-catalog.sh —— refresh the provider catalog from live model lists.
#
# Refreshes `crates/core/data/provider-catalog.json` (also mirrored to the website
# at `www.sox.bot/public/providers/catalog.json`, served as
# `https://sox.bot/providers/catalog.json`).
#
# What it does
# ------------
# For a fixed set of providers whose `/v1/models` endpoint is PUBLIC, it fetches
# the live model list and updates the capability fields of the models that are
# already listed in the catalog:
#   * openrouter  GET https://openrouter.ai/api/v1/models
#                 id, context_length, top_provider.max_completion_tokens,
#                 supported_parameters (reasoning / tools)
#   * ollama      GET https://ollama.com/v1/models            (ids only)
#   * qwen        GET https://api.qwen.ai/compatible-mode/v1/models
#                 id, context_window_tokens
#   * opencode    GET https://opencode.ai/inference/openai/v1/models
#                 id, limit.context, limit.output, capabilities.*.supported
#
# It does NOT add or remove providers or models: the catalog's provider/model
# list is a curated choice (auth methods, defaults), only the numbers move.
# Unknown live fields leave the existing catalog value untouched.
#
# Why no CI: repository rule R1 forbids CI pipelines; run this locally whenever
# a provider ships a new model. `updatedAt` is stamped with today's date (UTC).
#
# Usage
# -----
#   bash scripts/update-provider-catalog.sh              # fetch + write
#   bash scripts/update-provider-catalog.sh --dry-run    # fetch + report only
#   bash scripts/update-provider-catalog.sh --check      # no write, exit 1 on drift
#
# Exit codes: 0 = ok ; 1 = drift found (--check) ; 2 = fail-closed (bad catalog).
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CATALOG="${ROOT_DIR}/crates/core/data/provider-catalog.json"
WEB_COPY="${ROOT_DIR}/../www.sox.bot/public/providers/catalog.json"
MODE="${1:-write}"

if [ ! -f "${CATALOG}" ]; then
  printf 'update-provider-catalog: missing %s (fail-closed)\n' "${CATALOG}" >&2
  exit 2
fi

python3 - "${CATALOG}" "${WEB_COPY}" "${MODE}" <<'PY'
import datetime
import json
import pathlib
import sys
import urllib.request

catalog_path = pathlib.Path(sys.argv[1])
web_copy = pathlib.Path(sys.argv[2])
mode = sys.argv[3]

try:
    catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
except Exception as exc:  # fail-closed on a broken catalog
    print(f"update-provider-catalog: catalog is not valid JSON: {exc}", file=sys.stderr)
    raise SystemExit(2)

if catalog.get("schemaVersion") != 1 or not catalog.get("providers"):
    print("update-provider-catalog: unexpected catalog shape (schemaVersion/providers)", file=sys.stderr)
    raise SystemExit(2)


def fetch(url: str):
    req = urllib.request.Request(url, headers={"user-agent": "soxbot-catalog-updater"})
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            if not (200 <= resp.status < 300):
                return None
            return json.loads(resp.read().decode("utf-8", "replace"))
    except Exception:
        return None


def by_id(models):
    return {m["id"]: m for m in models if isinstance(m, dict) and m.get("id")}


def update_from_openrouter(cp, live):
    index = by_id(live.get("data", []))
    changed = 0
    for m in cp.get("models", []):
        lm = index.get(m["id"])
        if lm is None:
            print(f"  openrouter: {m['id']} no longer listed (kept as-is)")
            continue
        ctx = lm.get("context_length")
        top = lm.get("top_provider") or {}
        mx = top.get("max_completion_tokens")
        params = lm.get("supported_parameters") or []
        for key, val in (("contextWindow", ctx), ("maxTokens", mx)):
            if isinstance(val, int) and val > 0 and m.get(key) != val:
                m[key] = val
                changed += 1
        if isinstance(params, list):
            has_r = "reasoning" in params
            has_t = "tools" in params
            if m.get("reasoning") != has_r:
                m["reasoning"] = has_r
                changed += 1
            if m.get("supportsTools") != has_t:
                m["supportsTools"] = has_t
                changed += 1
    return changed


def update_from_ollama(cp, live):
    # The public Ollama endpoint only lists ids; capability fields stay curated.
    index = by_id(live.get("data", []))
    changed = 0
    for m in cp.get("models", []):
        if m["id"] not in index:
            print(f"  ollama: {m['id']} no longer listed (kept as-is)")
        else:
            changed += 0
    return changed


def update_from_qwen(cp, live):
    index = by_id(live.get("data", []))
    changed = 0
    for m in cp.get("models", []):
        lm = index.get(m["id"])
        if lm is None:
            print(f"  qwen: {m['id']} no longer listed (kept as-is)")
            continue
        ctx = lm.get("context_window_tokens")
        if isinstance(ctx, int) and ctx > 0 and m.get("contextWindow") != ctx:
            m["contextWindow"] = ctx
            changed += 1
    return changed


def update_from_opencode(cp, live):
    index = by_id(live.get("data", []))
    changed = 0
    for m in cp.get("models", []):
        lm = index.get(m["id"])
        if lm is None:
            print(f"  opencode: {m['id']} no longer listed (kept as-is)")
            continue
        limit = lm.get("limit") or {}
        caps = lm.get("capabilities") or {}
        ctx = limit.get("context")
        mx = limit.get("output")
        for key, val in (("contextWindow", ctx), ("maxTokens", mx)):
            if isinstance(val, int) and val > 0 and m.get(key) != val:
                m[key] = val
                changed += 1
        r = (caps.get("reasoning") or {}).get("supported")
        if isinstance(r, bool) and m.get("reasoning") != r:
            m["reasoning"] = r
            changed += 1
        t = (caps.get("tools") or {}).get("supported")
        if isinstance(t, bool) and m.get("supportsTools") != t:
            m["supportsTools"] = t
            changed += 1
    return changed


LIVE = {
    "openrouter": ("https://openrouter.ai/api/v1/models", update_from_openrouter),
    "ollama": ("https://ollama.com/v1/models", update_from_ollama),
    "qwen": ("https://api.qwen.ai/compatible-mode/v1/models", update_from_qwen),
    "opencode": ("https://opencode.ai/inference/openai/v1/models", update_from_opencode),
}

total_changed = 0
for cp in catalog.get("providers", []):
    pid = cp.get("id")
    if pid not in LIVE:
        continue
    url, fn = LIVE[pid]
    live = fetch(url)
    if live is None:
        print(f"  {pid}: live list unavailable (kept as-is)")
        continue
    n = fn(cp, live)
    total_changed += n
    print(f"  {pid}: {n} field(s) updated")

if mode == "--dry-run":
    print(f"update-provider-catalog: dry-run, {total_changed} field(s) would change")
    raise SystemExit(0)

if mode == "--check":
    if total_changed:
        print(f"update-provider-catalog: drift detected ({total_changed} field(s))")
        raise SystemExit(1)
    print("update-provider-catalog: no drift")
    raise SystemExit(0)

today = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
if total_changed or catalog.get("updatedAt") != today:
    catalog["updatedAt"] = today
    text = json.dumps(catalog, ensure_ascii=False, indent=2) + "\n"
    catalog_path.write_text(text, encoding="utf-8")
    if web_copy.parent.is_dir():
        web_copy.write_text(text, encoding="utf-8")
    print(f"update-provider-catalog: wrote {catalog_path} ({total_changed} field(s) updated)")
else:
    print("update-provider-catalog: nothing to change")
PY
