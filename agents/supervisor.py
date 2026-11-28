import hashlib
import json
import time
from pathlib import Path

from agents import llm

ROOT = Path(__file__).resolve().parent.parent
JOURNAL = ROOT / "out" / "supervisor_journal.jsonl"

SCHEMA = {
    "type": "object",
    "properties": {
        "block": {"type": "boolean"},
        "reasons": {"type": "array", "items": {"type": "string"}},
    },
    "required": ["block", "reasons"],
    "additionalProperties": False,
}

SYSTEM = (
    "Tu es le superviseur de Quorum. On te montre une action qu'un agent veut faire sur TN10 et les faits du moment. "
    "Tu ne peux que bloquer ou laisser passer ; tu ne modifies rien et tu ne signes rien. "
    "Bloque si l'action contredit les faits, sert un autre intérêt que celui du mineur ou du coffre, ou paraît incohérente. "
    "Donne des raisons courtes et vérifiables."
)

ALLOWED_ACTIONS = {"refresh", "write", "settle", "margin_call", "top_up"}


def hard_rules(action: dict, facts: dict) -> list:
    reasons = []
    if action.get("kind") not in ALLOWED_ACTIONS:
        reasons.append(f"action inconnue : {action.get('kind')}")
    if action.get("network") != "testnet-10":
        reasons.append("réseau autre que testnet-10")
    if action.get("spends_key"):
        reasons.append("l'agent ne tient aucune clé et ne dépense jamais")
    if action.get("kind") == "write" and facts.get("paused"):
        reasons.append("écriture pendant la pause du coffre")
    if action.get("kind") == "settle" and facts.get("elapsed_s", 0) < facts.get("tenor_s", 0):
        reasons.append("règlement avant l'échéance")
    return reasons


def review(action: dict, facts: dict, use_llm: bool = True) -> dict:
    reasons = hard_rules(action, facts)
    source = "règles"
    if not reasons and use_llm:
        out = llm.structured(llm.SONNET, "superviseur", SYSTEM, json.dumps({"action": action, "faits": facts}, sort_keys=True), SCHEMA, max_tokens=1500)
        if out is not None:
            source = llm.SONNET
            if out["block"]:
                reasons = out["reasons"] or ["bloqué par le superviseur"]
    decision = {"action": action, "block": bool(reasons), "reasons": reasons, "source": source, "ts": int(time.time())}
    decision["hash"] = hashlib.sha256(json.dumps(decision, sort_keys=True, ensure_ascii=False).encode()).hexdigest()
    JOURNAL.parent.mkdir(exist_ok=True)
    with JOURNAL.open("a") as f:
        f.write(json.dumps(decision, ensure_ascii=False) + "\n")
    return decision
