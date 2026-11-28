import pytest

from agents import bip340, oracle_service, qrm1

KEY = bytes([1]) * 32
NOW = 1_795_870_000


def venues(price):
    def fetch(start, end):
        t0 = start - start % 60
        return {v: [(t, price * k) for t in range(t0, end, 60)] for v, k in (("a", 1.0), ("b", 1.001), ("c", 0.999))}

    return fetch


def test_the_single_signed_source_produces_a_verifiable_envelope():
    b = oracle_service.batch(oracle_service.SignedSource(KEY, venues(0.0258)), bip340.pubkey(KEY), NOW)
    msg = qrm1.price_message(0.0258, NOW, start=NOW - 60)
    assert b["start"] == NOW - 60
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
    src = oracle_service.SignedSource(KEY, lambda s, e: {"a": [(s, 0.0258)], "b": [(s, 0.0300)], "c": [(s, 0.0259)]})
    with pytest.raises(qrm1.Refusal):
        src.quote(NOW)


def test_a_lasting_move_is_signed_once_enough_time_has_passed():
    src = oracle_service.SignedSource(KEY, venues(0.0340), last_price=0.0258, last_ts=NOW - 3 * 3600)
    assert src.quote(NOW)[0] == pytest.approx(0.0340)


def test_twap_weights_each_candle_by_its_overlap():
    candles = [(0, 1.0), (60, 2.0), (120, 4.0)]
    assert qrm1.twap(candles, 30, 150) == (1.0 * 30 + 2.0 * 60 + 4.0 * 30) / 120


def test_the_signed_record_carries_the_interval_start():
    src = oracle_service.SignedSource(KEY, venues(0.0258))
    _, ts, sig = src.quote(NOW, NOW - 600)
    parsed, _ = qrm1.parse(qrm1.assemble(qrm1.price_message(0.0258, ts, start=NOW - 600), [sig]))
    assert parsed["records"][0]["arg"] == NOW - 600


def test_a_venue_without_a_candle_in_a_short_window_uses_its_last_candle():
    c = {"a": [(0, 1.0)], "b": [(60, 1.001)], "c": [(0, 0.999), (120, 5.0)]}
    assert qrm1.consensus_twap(c, 100, 110) == 1.0
