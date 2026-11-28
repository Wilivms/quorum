import importlib.util
import json
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("quorum_mcp_server", ROOT / "mcp" / "server.py")
srv = importlib.util.module_from_spec(spec)
spec.loader.exec_module(srv)


@pytest.fixture
def files(tmp_path, monkeypatch):
    dep = tmp_path / "dep.json"
    state = [0] * 13
    state[5], state[8] = 8_000_000_000, 2_600_000
    dep.write_text(json.dumps({"acc_state": state, "acc": {"txid": "a"}, "vault": {"txid": "v", "value": 100}, "vault_state": [1, 2, 3, 4, 5, "x", "y", 0]}))
    cfg = tmp_path / "cfg.json"
    cfg.write_text(json.dumps({"pay_to": "kaspatest:qqq", "price_sompi": 10_000_000}))
    monkeypatch.setattr(srv, "DEPLOYMENT", dep)
    monkeypatch.setattr(srv, "CONFIG", cfg)
    monkeypatch.setattr(srv, "PAYMENTS", tmp_path / "pay.json")


class R:
    def __init__(self, code, j):
        self.status_code, self.j = code, j

    def json(self):
        return self.j


def test_quote_matches_the_vault_formulas(files):
    q = srv.chain_quote(2)
    spot = 2_600_000 * (8_000_000_000 // 1000) // 100000
    base = spot * 9715 // 10000
    assert q["floor_hp"] == base * 8000 // 10000
    assert q["put_collateral_sompi"] == 2 * 8_000_000_000 * 6000 // 10000


def test_payment_must_be_accepted_sufficient_and_unused(files):
    ok_tx = {"is_accepted": True, "outputs": [{"script_public_key_address": "kaspatest:qqq", "amount": 10_000_000}]}
    assert srv.payment_ok("t1", lambda *a, **k: R(200, ok_tx)) == (True, "ok")
    low = {"is_accepted": True, "outputs": [{"script_public_key_address": "kaspatest:qqq", "amount": 9_999_999}]}
    assert not srv.payment_ok("t2", lambda *a, **k: R(200, low))[0]
    pending = {"is_accepted": False, "outputs": ok_tx["outputs"]}
    assert not srv.payment_ok("t3", lambda *a, **k: R(200, pending))[0]
    other = {"is_accepted": True, "outputs": [{"script_public_key_address": "kaspatest:zzz", "amount": 10**9}]}
    assert not srv.payment_ok("t4", lambda *a, **k: R(200, other))[0]
    srv.PAYMENTS.write_text(json.dumps(["t1"]))
    assert srv.payment_ok("t1", lambda *a, **k: R(200, ok_tx)) == (False, "paiement déjà utilisé")


def test_the_server_never_reads_keys():
    source = (ROOT / "mcp" / "server.py").read_text()
    assert ".env" not in source and "_KEY" not in source
