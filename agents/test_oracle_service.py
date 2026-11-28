import pytest

from agents import bip340, oracle_service, qrm1

KEY = bytes([1]) * 32
NOW = 1_795_870_000


def venues(price):
    return lambda: {"a": price, "b": price * 1.001, "c": price * 0.999}


def test_the_single_signed_source_produces_a_verifiable_envelope():
    b = oracle_service.batch(oracle_service.SignedSource(KEY, venues(0.0258)), bip340.pubkey(KEY), NOW)
    msg = qrm1.price_message(0.0258, NOW)
    env = qrm1.assemble(msg, [bytes([0]) + bytes.fromhex(b["signature"])])
    assert qrm1.verify(env, [bip340.pubkey(KEY)], NOW)["records"][0]["value"] == b["price_e8"] == 2_580_000


def test_circuit_breaker_refuses_a_jump_above_twenty_percent():
    src = oracle_service.SignedSource(KEY, venues(0.0310), last_price=0.0258)
    with pytest.raises(qrm1.Refusal):
        src.quote(NOW)


def test_circuit_breaker_accepts_a_normal_move():
    src = oracle_service.SignedSource(KEY, venues(0.0270), last_price=0.0258)
    assert src.quote(NOW)[0] == pytest.approx(0.0270)


def test_source_refuses_when_venues_diverge():
    src = oracle_service.SignedSource(KEY, lambda: {"a": 0.0258, "b": 0.0300, "c": 0.0259})
    with pytest.raises(qrm1.Refusal):
        src.quote(NOW)


def test_a_lasting_move_is_signed_once_enough_time_has_passed():
    src = oracle_service.SignedSource(KEY, venues(0.0340), last_price=0.0258, last_ts=NOW - 3 * 3600)
    assert src.quote(NOW)[0] == pytest.approx(0.0340)
