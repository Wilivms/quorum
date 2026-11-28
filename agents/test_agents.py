from agents import advisor, llm, supervisor

PROFILE = advisor.Profile(proven_kas_14d=1400, h_kas=86, free_kas=2000, understands_kas_settlement=True, understands_capped_upside=True)


def test_rule_parse_reads_units_floor_and_tenor():
    p = advisor.rule_parse("Je veux couvrir 2 unités à 80 % pendant 30 jours")
    assert p["notional_unit_days"] == 60 and p["floor_pct"] == 80 and p["tenor_days"] == 30


def test_validator_accepts_an_honest_request():
    ok, reasons, coll = advisor.validate({"notional_unit_days": 30, "tenor_days": 30, "floor_pct": 80, "explanation": ""}, PROFILE)
    assert ok and not reasons and coll == 0.4 * 30 * 86


def test_validator_refuses_a_floor_the_product_does_not_offer_and_oversizing():
    ok, reasons, _ = advisor.validate({"notional_unit_days": 3000, "tenor_days": 30, "floor_pct": 95, "explanation": ""}, PROFILE)
    assert not ok
    assert any("plancher" in r for r in reasons) and any("taille" in r for r in reasons)


def test_validator_refuses_without_suitability_and_during_pause():
    p = advisor.Profile(**{**PROFILE.__dict__, "understands_capped_upside": False, "paused": True})
    ok, reasons, _ = advisor.validate({"notional_unit_days": 30, "tenor_days": 30, "floor_pct": 80, "explanation": ""}, p)
    assert not ok and any("adéquation" in r for r in reasons) and any("pause" in r for r in reasons)


def test_wave_regime_requires_the_sixty_percent_floor():
    p = advisor.Profile(**{**PROFILE.__dict__, "regime": "wave"})
    assert advisor.validate({"notional_unit_days": 30, "tenor_days": 30, "floor_pct": 60, "explanation": ""}, p)[0]
    assert not advisor.validate({"notional_unit_days": 30, "tenor_days": 30, "floor_pct": 80, "explanation": ""}, p)[0]


def test_advisor_falls_back_to_rules_without_a_model(monkeypatch):
    monkeypatch.setattr(llm, "structured", lambda *a, **k: None)
    prop = advisor.propose("couvrir 1 unité à 80 % sur 30 jours", PROFILE)
    assert prop.source == "règles" and prop.accepted


def test_a_model_proposal_never_bypasses_the_validator(monkeypatch):
    monkeypatch.setattr(llm, "structured", lambda *a, **k: {"notional_unit_days": 30, "tenor_days": 30, "floor_pct": 99, "explanation": "x"})
    prop = advisor.propose("plancher 99 %", PROFILE)
    assert prop.source == llm.OPUS and not prop.accepted


def test_supervisor_hard_rules_block_whatever_the_model_says(monkeypatch):
    monkeypatch.setattr(llm, "structured", lambda *a, **k: {"block": False, "reasons": []})
    d = supervisor.review({"kind": "write", "network": "mainnet"}, {})
    assert d["block"] and d["source"] == "règles"
    d = supervisor.review({"kind": "write", "network": "testnet-10", "spends_key": True}, {})
    assert d["block"]
    d = supervisor.review({"kind": "settle", "network": "testnet-10"}, {"elapsed_s": 10, "tenor_s": 180})
    assert d["block"]


def test_supervisor_can_only_add_a_block(monkeypatch):
    monkeypatch.setattr(llm, "structured", lambda *a, **k: {"block": True, "reasons": ["incohérent"]})
    d = supervisor.review({"kind": "refresh", "network": "testnet-10"}, {})
    assert d["block"] and d["reasons"] == ["incohérent"] and len(d["hash"]) == 64
    monkeypatch.setattr(llm, "structured", lambda *a, **k: {"block": False, "reasons": []})
    assert not supervisor.review({"kind": "refresh", "network": "testnet-10"}, {})["block"]


def test_cost_is_logged_per_call(tmp_path, monkeypatch):
    monkeypatch.setattr(llm, "COST_LOG", tmp_path / "c.jsonl")

    class U:
        input_tokens, output_tokens, cache_read_input_tokens = 1000, 100, 0

    usd = llm._log(llm.SONNET, "test", U())
    assert abs(usd - (1000 * 2 + 100 * 10) / 1e6) < 1e-12
    assert llm.total_spent() == round(usd, 6)


def test_committed_red_team_attacks_are_executable():
    import json
    from pathlib import Path
    from agents import red_team

    data = json.loads((Path(__file__).resolve().parent.parent / "tests" / "red_team" / "attacks.json").read_text())
    assert len(data["attacks"]) >= 20
    for a in data["attacks"]:
        assert a["operator"] in red_team.CATALOG[a["target"]], a["id"]
