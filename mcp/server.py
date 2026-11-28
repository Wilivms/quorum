import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import requests
from mcp.server.mcpserver import MCPServer

from agents import advisor, pricing

DEPLOYMENT = ROOT / "out" / "tn10_deployment.json"
CONFIG = ROOT / "mcp" / "config.json"
PAYMENTS = ROOT / "out" / "mcp_payments.json"
TN10_API = "https://api-tn10.kaspa.org"
FLOOR_BPS, CAP_BPS, DECAY_BPS = 8000, 11540, 9715

server = MCPServer(
    name="quorum",
    instructions="Devis, état du coffre et conseil pour le collar de revenu des mineurs Kaspa. Ce serveur ne tient aucune clé : il renvoie des paramètres et des transactions à signer par l'utilisateur.",
)


def deployment() -> dict:
    return json.loads(DEPLOYMENT.read_text()) if DEPLOYMENT.exists() else {}


def config() -> dict:
    return json.loads(CONFIG.read_text())


@server.tool()
def chain_quote(notional_unit_days: int) -> dict:
    """Devis d'un collar à partir de l'accumulateur déployé sur TN10 : H, hashprice, plancher, plafond et collatéraux, comme le coffre les calculera."""
    d = deployment()
    a = d.get("acc_state")
    if not a or a[5] <= 0:
        return {"error": "accumulateur absent ou pas encore relevé"}
    last_h, last_price = a[5], a[8]
    spot_hp = last_price * (last_h // 1000) // 100000
    base = spot_hp * DECAY_BPS // 10000
    revenue = notional_unit_days * last_h
    return {
        "h_sompi_per_unit_day": last_h,
        "price_usd_e8": last_price,
        "floor_hp": base * FLOOR_BPS // 10000,
        "cap_hp": base * CAP_BPS // 10000,
        "put_collateral_sompi": revenue * 6000 // 10000,
        "call_collateral_min_sompi": revenue * 4000 // 10000,
        "note": "TN10 : unité de hashrate 1 kH/s, prix signé par la source de prix unique",
    }


@server.tool()
def market_plan() -> dict:
    """Plancher, plafond et collatéral recommandés par l'agent de prix sur l'historique Kaspa (mainnet)."""
    p = pricing.plan()
    return {k: getattr(p, k) for k in ("date", "regime", "floor_ratio", "cap_ratio", "cap_history", "cap_model", "put_collateral_kas", "h_kas", "price_usd")}


@server.tool()
def vault_status() -> dict:
    """État du coffre sur TN10 : principal et parts des deux tranches, exposition, budget des mineurs sans preuve."""
    d = deployment()
    v = d.get("vault_state")
    if not v:
        return {"error": "coffre absent"}
    keys = ["senior_principal", "junior_principal", "senior_shares", "junior_shares", "exposure", "qsen_cov", "qjun_cov", "unproven_open"]
    out = dict(zip(keys, v))
    out["free_sompi"] = d["vault"]["value"]
    out["open_collar"] = d.get("collar") is not None
    return out


@server.tool()
def advise(request: str, proven_kas_14d: float, free_kas: float, understands_kas_settlement: bool, understands_capped_upside: bool) -> dict:
    """Le conseiller traduit une demande en paramètres de collar ; un validateur déterministe décide. Rien n'est signé ici."""
    d = deployment()
    a = d.get("acc_state") or [0] * 13
    profile = advisor.Profile(proven_kas_14d, a[5] / 1e8, free_kas, understands_kas_settlement, understands_capped_upside)
    p = advisor.propose(request, profile)
    return {"params": p.params, "accepted": p.accepted, "reasons": p.reasons, "call_collateral_kas": p.collateral_kas, "source": p.source}


@server.tool()
def unsigned_write(notional_unit_days: int) -> dict:
    """Décrit la transaction d'écriture à faire signer par le mineur (entrées, sorties, arguments). Le serveur ne signe pas."""
    q = chain_quote(notional_unit_days)
    if "error" in q:
        return q
    d = deployment()
    return {
        "inputs": [
            {"utxo": d["vault"], "entry": "write", "args": {"accIdx": 1, "routerIdx": -1, "collarOut": 2, "notional": notional_unit_days}},
            {"utxo": d["acc"], "entry": "observe"},
            {"utxo": "UTXO P2PK du mineur", "signature": "à faire par le mineur"},
        ],
        "outputs": ["continuation du coffre (valeur − collatéral du put)", "continuation de l'accumulateur", "collar (genèse autorisée par l'entrée du mineur)", "monnaie du mineur"],
        "quote": q,
        "build_and_sign_locally": f"cargo run --release -p quorum-keeper --bin quorum -- write {notional_unit_days}",
    }


def _used() -> list:
    return json.loads(PAYMENTS.read_text()) if PAYMENTS.exists() else []


def payment_ok(txid: str, get=requests.get) -> tuple[bool, str]:
    cfg = config()
    if txid in _used():
        return False, "paiement déjà utilisé"
    r = get(f"{TN10_API}/transactions/{txid}", timeout=15)
    if r.status_code != 200:
        return False, "transaction introuvable sur TN10"
    tx = r.json()
    if not tx.get("is_accepted"):
        return False, "transaction pas encore acceptée"
    paid = sum(o["amount"] for o in tx.get("outputs", []) if o.get("script_public_key_address") == cfg["pay_to"])
    if paid < cfg["price_sompi"]:
        return False, f"paiement insuffisant : {paid} sompi, {cfg['price_sompi']} attendus"
    return True, "ok"


@server.tool()
def paid_quote(notional_unit_days: int, payment_txid: str) -> dict:
    """Devis payé en tKAS : le serveur vérifie sur TN10 que la transaction paie son adresse avant de répondre."""
    ok, why = payment_ok(payment_txid)
    if not ok:
        return {"error": why}
    PAYMENTS.parent.mkdir(exist_ok=True)
    PAYMENTS.write_text(json.dumps(_used() + [payment_txid]))
    return chain_quote(notional_unit_days)


if __name__ == "__main__":
    server.run("stdio")
