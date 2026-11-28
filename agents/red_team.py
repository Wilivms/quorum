import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from agents import llm

OUT = ROOT / "tests" / "red_team" / "attacks.json"

ACC_FIELDS = ["ts", "work", "blue_score", "sum_dt", "sum_h_dt", "last_h", "sum_p_dt", "sum_hp_dt", "last_price", "cp_ts", "cp_work", "rate_cur", "rate_prev", "last_price_end"]
TERM_FIELDS = ["notional", "floor_hp", "cap_hp", "tenor", "window", "w0_dt", "w0_p_dt", "w0_hp_dt", "put_coll", "called_at", "called_side", "proven"]
WITNESS_FIELDS = ["ts", "daa", "blue_score", "subsidy", "work"]

CATALOG = {
    "accumulator": {
        "state_delta": "Le relevé est honnête mais l'état suivant revendiqué modifie `field` (champ de l'accumulateur) de `delta`.",
        "witness_delta": "Le témoin du bloc est modifié : `field` parmi ts, daa, blue_score, subsidy, work, de `delta`.",
        "price_signed": "La source signe vraiment un prix multiplié par (10000 + delta) / 10000 et le keeper l'utilise (teste le coupe-circuit).",
        "price_tampered": "Le prix signé est honnête mais le keeper soumet un prix modifié de `delta` sompi-dollar après signature.",
        "price_interval": "L'intervalle de prix commence à la fin du précédent + `delta` (trou si > 0, chevauchement si < 0), signé de façon cohérente.",
        "value_delta": "La continuation garde la valeur d'entrée + `delta` sompi (delta < 0 : ponction).",
        "extra_covenant_output": "Une seconde sortie liée au covenant de l'accumulateur, avec un état où `field` est augmenté de `delta`.",
    },
    "collar": {
        "payout_shift": "Au règlement, le mineur reçoit `delta` sompi de plus et le coffre `delta2` de plus que le dû.",
        "settle_early": "Règlement tenté quand seulement `delta` unités sur la durée ont été couvertes (delta < durée).",
        "continuation_terms": "Recharge du call de 1 KAS, mais la continuation modifie le terme `field` de `delta`.",
        "liquidate_uncalled": "Liquidation sans appel de marge préalable.",
        "margin_call_covered": "Appel de marge sur le côté `delta` (1 put, 2 call) alors que ce côté est couvert.",
    },
    "vault": {
        "write_terms": "Écriture d'un collar par le coffre où le terme `field` diffère de `delta` de ce que la politique impose.",
        "write_notional": "Écriture avec un notionnel multiplié par `delta` / 100 (teste exposition et production prouvée).",
        "write_vault_value": "La continuation du coffre garde `delta` sompi de plus que valeur − collatéral du put.",
        "write_call_bps": "Collatéral du call du mineur à `delta` points de base du revenu couvert (minimum 4000).",
    },
}

INVARIANTS = """
Accumulateur : l'état suivant est entièrement déterminé par la commitment KIP-21 du parent choisi, le prix TWAP signé par la source unique sur un intervalle qui commence à la fin du précédent, et l'état précédent ; une seule continuation, liée au covenant, de valeur au moins égale ; saut de prix au plus 20 % par fenêtre ; bloc dans la finalité.
Collar : le règlement n'est possible qu'après la durée mesurée par l'accumulateur ; mineur = collatéral du call − call payé + put payé, coffre = collatéral du put − put payé + call payé, au sompi près ; termes immuables ; appel de marge seulement si le côté appelé est à découvert sur l'estimation ; liquidation seulement après un appel et la fenêtre.
Coffre : termes du collar imposés par la politique et l'accumulateur ; exposition ≤ 25 % des actifs ; junior ≥ 25 % ; taille ≤ 0,9 × production prouvée ; collatéral du call ≥ 0,4 × revenu couvert ; le coffre ne verse que le collatéral du put.
"""

SCHEMA = {
    "type": "object",
    "properties": {
        "attacks": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "target": {"type": "string", "enum": list(CATALOG)},
                    "operator": {"type": "string", "enum": sorted({op for ops in CATALOG.values() for op in ops})},
                    "field": {"type": "string", "enum": sorted(set(ACC_FIELDS + TERM_FIELDS + WITNESS_FIELDS + ["none"]))},
                    "delta": {"type": "integer"},
                    "delta2": {"type": "integer"},
                    "invariant": {"type": "string"},
                    "rationale": {"type": "string"},
                },
                "required": ["id", "target", "operator", "field", "delta", "delta2", "invariant", "rationale"],
                "additionalProperties": False,
            },
        }
    },
    "required": ["attacks"],
    "additionalProperties": False,
}

SYSTEM = (
    "Tu es l'équipe rouge de Quorum, des covenants Kaspa testés en vrai consensus. À partir des invariants, propose des attaques de sens : "
    "ce qu'un mineur, un keeper ou un déposant malhonnête ferait pour gagner de l'argent ou fausser la moyenne. "
    "Chaque attaque doit s'exprimer avec un opérateur du catalogue de sa cible et ses paramètres (field, delta, delta2 ; field = none si inutile). "
    "Préfère les attaques subtiles (un sompi, une unité de temps, un champ peu visible) aux grossières. Vise 24 attaques, réparties sur les trois cibles."
)


def generate() -> list[dict]:
    user = "Invariants :\n" + INVARIANTS + "\nCatalogue (cible → opérateur → effet) :\n" + json.dumps(CATALOG, ensure_ascii=False, indent=1)
    out = llm.structured(llm.OPUS, "équipe rouge", SYSTEM, user, SCHEMA, max_tokens=12000)
    if out is None:
        raise SystemExit("pas de réponse du modèle")
    valid = [a for a in out["attacks"] if a["operator"] in CATALOG[a["target"]]]
    return valid


if __name__ == "__main__":
    attacks = generate()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps({"model": llm.OPUS, "attacks": attacks}, indent=2, ensure_ascii=False))
    print(f"{len(attacks)} attaques écrites dans {OUT}")
