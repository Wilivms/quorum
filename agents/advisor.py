import json
import re
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

from agents import llm

ROOT = Path(__file__).resolve().parent.parent
JOURNAL = ROOT / "out" / "advisor_journal.jsonl"

SCHEMA = {
    "type": "object",
    "properties": {
        "notional_unit_days": {"type": "integer"},
        "tenor_days": {"type": "integer"},
        "floor_pct": {"type": "integer"},
        "explanation": {"type": "string"},
    },
    "required": ["notional_unit_days", "tenor_days", "floor_pct", "explanation"],
    "additionalProperties": False,
}

SYSTEM = (
    "Tu es le conseiller de Quorum. Un mineur Kaspa décrit en langage naturel la protection de revenu qu'il veut. "
    "Tu proposes un collar mensuel : notionnel en unités-jours (hashrate couvert × jours), durée en jours, plancher en %. "
    "Les règles du produit : durée 30 jours ; plancher 80 % en régime calme, 60 % pendant une vague d'ASIC ; plafond fixé par le coffre ; "
    "réglé en KAS sur la moyenne du mois ; le mineur rend ce qui dépasse le plafond. "
    "Tu reprends fidèlement ce que demande le mineur, même si cela sort des règles : un validateur déterministe vérifie ensuite. "
    "L'explication, en français simple et en trois phrases au plus, dit ce que le mineur gagne et ce qu'il abandonne."
)


@dataclass
class Profile:
    proven_kas_14d: float
    h_kas: float
    free_kas: float
    understands_kas_settlement: bool
    understands_capped_upside: bool
    regime: str = "calm"
    paused: bool = False


@dataclass
class Proposal:
    request: str
    params: dict
    accepted: bool
    reasons: list = field(default_factory=list)
    collateral_kas: float = 0.0
    source: str = "règles"
    ts: int = 0


def rule_parse(text: str) -> dict:
    t = text.lower()
    units = int(m.group(1)) if (m := re.search(r"(\d+)\s*(?:unités?|unit)", t)) else 1
    floor = int(m.group(1)) if (m := re.search(r"(\d+)\s*%", t)) else 80
    tenor = int(m.group(1)) if (m := re.search(r"(\d+)\s*(?:jours|days)", t)) else 30
    return {"notional_unit_days": units * 30 if "par jour" not in t else units, "tenor_days": tenor, "floor_pct": floor, "explanation": "Proposition tirée de la demande par des règles fixes (sans modèle)."}


def validate(params: dict, p: Profile) -> tuple[bool, list, float]:
    reasons = []
    n = params["notional_unit_days"]
    revenue = n * p.h_kas
    if not (p.understands_kas_settlement and p.understands_capped_upside):
        reasons.append("adéquation : le mineur n'a pas confirmé comprendre le règlement en KAS et l'abandon de la hausse au-delà du plafond")
    if params["tenor_days"] != 30:
        reasons.append("durée : seul le contrat de 30 jours existe")
    expected_floor = 60 if p.regime == "wave" else 80
    if params["floor_pct"] != expected_floor:
        reasons.append(f"plancher : {expected_floor} % dans le régime actuel, pas {params['floor_pct']} %")
    if n <= 0:
        reasons.append("taille nulle")
    cap = 0.9 * p.proven_kas_14d * 30 / 14
    if revenue > cap:
        reasons.append(f"taille : {revenue:.0f} KAS de revenu couvert, au-delà de 0,9 × la production prouvée ({cap:.0f} KAS)")
    collateral = 0.4 * revenue
    if collateral > p.free_kas:
        reasons.append(f"liquidité : collatéral du call {collateral:.0f} KAS, {p.free_kas:.0f} KAS disponibles")
    if p.paused:
        reasons.append("pause : le hashrate a monté de plus de 15 % en 3 jours, le coffre n'écrit pas")
    return not reasons, reasons, collateral


def propose(request: str, profile: Profile, use_llm: bool = True) -> Proposal:
    params = None
    source = "règles"
    if use_llm:
        params = llm.structured(llm.OPUS, "conseiller", SYSTEM, f"Profil : {json.dumps(asdict(profile))}\nDemande : {request}", SCHEMA, max_tokens=2000)
        if params is not None:
            source = llm.OPUS
    if params is None:
        params = rule_parse(request)
    accepted, reasons, collateral = validate(params, profile)
    prop = Proposal(request, params, accepted, reasons, collateral, source, int(time.time()))
    JOURNAL.parent.mkdir(exist_ok=True)
    with JOURNAL.open("a") as f:
        f.write(json.dumps(asdict(prop), ensure_ascii=False) + "\n")
    return prop
