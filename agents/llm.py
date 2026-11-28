import hashlib
import json
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COST_LOG = ROOT / "out" / "llm_costs.jsonl"
CACHE_DIR = ROOT / "out" / "llm_cache"
BUDGET_WARNING_USD = 50.0

OPUS = "claude-opus-5-5"
SONNET = "claude-sonnet-5-5"
HAIKU = "claude-haiku-5-5"

PRICES_PER_MTOK = {OPUS: (4.00, 20.00), SONNET: (2.00, 10.00), HAIKU: (0.10, 0.50)}


def api_key() -> str | None:
    env = ROOT / ".env"
    if not env.exists():
        return None
    for line in env.read_text().splitlines():
        if line.startswith("ANTHROPIC_API_KEY="):
            return line.split("=", 1)[1].strip() or None
    return None


def total_spent() -> float:
    if not COST_LOG.exists():
        return 0.0
    return sum(json.loads(l)["usd"] for l in COST_LOG.read_text().splitlines() if l.strip())


def _log(model: str, purpose: str, usage) -> float:
    pin, pout = PRICES_PER_MTOK[model]
    cached = getattr(usage, "cache_read_input_tokens", 0) or 0
    usd = (usage.input_tokens * pin + cached * pin * 0.1 + usage.output_tokens * pout) / 1_000_000
    COST_LOG.parent.mkdir(exist_ok=True)
    with COST_LOG.open("a") as f:
        f.write(json.dumps({"ts": int(time.time()), "model": model, "purpose": purpose, "in": usage.input_tokens, "out": usage.output_tokens, "usd": round(usd, 6)}) + "\n")
    return usd


def structured(model: str, purpose: str, system: str, user: str, schema: dict, max_tokens: int = 4000, use_cache: bool = True) -> dict | None:
    key = api_key()
    if key is None:
        return None
    digest = hashlib.sha256(json.dumps([model, system, user, schema], sort_keys=True).encode()).hexdigest()
    cache_file = CACHE_DIR / f"{digest}.json"
    if use_cache and cache_file.exists():
        return json.loads(cache_file.read_text())
    import anthropic

    client = anthropic.Anthropic(api_key=key)
    try:
        response = client.beta.messages.create(
            betas=["server-side-fallback-2026-07-01"],
            fallbacks="default",
            model=model,
            max_tokens=max_tokens,
            system=system,
            messages=[{"role": "user", "content": user}],
            output_config={"format": {"type": "json_schema", "schema": schema}},
        )
    except anthropic.APIConnectionError:
        return None
    except anthropic.APIStatusError:
        return None
    _log(model, purpose, response.usage)
    if total_spent() > BUDGET_WARNING_USD:
        print(f"ATTENTION : dépense API au-delà de {BUDGET_WARNING_USD} $")
    if response.stop_reason != "end_turn":
        return None
    text = next((b.text for b in response.content if b.type == "text"), None)
    if text is None:
        return None
    try:
        data = json.loads(text)
    except json.JSONDecodeError:
        return None
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    cache_file.write_text(json.dumps(data))
    return data
