import pytest

from agents import bip340, oracle_service, qrm1

KEYS = [bytes([i + 1]) * 32 for i in range(7)]
NOW = 1_795_870_000


def venues(price):
    return lambda: {"a": price, "b": price * 1.001, "c": price * 0.999}


def oracles(price=0.0258):
    return [oracle_service.Oracle(i, k, venues(price)) for i, k in enumerate(KEYS)]


def test_five_honest_oracles_produce_a_verifiable_batch():
    batch = oracle_service.collect(oracles(), 0.0258, NOW, NOW)
    msg = qrm1.price_message(0.0258, NOW)
    sigs = [bytes([v]) + bytes.fromhex(s) for v, s in zip(batch["voters"], batch["signatures"])]
    parsed = qrm1.verify(qrm1.assemble(msg, sigs), [bip340.pubkey(k) for k in KEYS], NOW)
    assert parsed["records"][0]["value"] == batch["price_e8"] == 2_580_000


def test_oracles_refuse_a_manipulated_proposal():
    with pytest.raises(qrm1.Refusal):
        oracle_service.collect(oracles(0.0258), 0.0300, NOW, NOW)


def test_oracles_refuse_a_stale_proposal():
    with pytest.raises(qrm1.Refusal):
        oracle_service.collect(oracles(), 0.0258, NOW - 1000, NOW)


def test_batch_survives_two_dead_oracles_but_not_three():
    def dead():
        raise qrm1.Refusal("hors ligne")

    ors = oracles()
    for o in ors[:2]:
        o.fetch = dead
    assert len(oracle_service.collect(ors, 0.0258, NOW, NOW)["voters"]) == 5
    ors[2].fetch = dead
    with pytest.raises(qrm1.Refusal):
        oracle_service.collect(ors, 0.0258, NOW, NOW)
