import pytest

from agents import bip340, qrm1

KEYS = [bytes([i + 1]) * 32 for i in range(7)]
PUBS = [bip340.pubkey(k) for k in KEYS]
NOW = 1_795_870_000


def envelope(signers, usd=0.0258, ts=NOW):
    msg = qrm1.price_message(usd, ts)
    return qrm1.assemble(msg, [qrm1.sign_envelope(msg, i, KEYS[i]) for i in signers])


def test_record_is_48_bytes_and_feed_matches_label():
    r = qrm1.record(qrm1.FEED_PRICE, 0, qrm1.price_value(0.0258))
    assert len(r) == 48
    assert qrm1.FEED_PRICE.hex() == __import__("hashlib").sha256(b"quorum-feed:KAS$").hexdigest()


def test_five_of_seven_accepted_and_price_read_back():
    parsed = qrm1.verify(envelope([0, 2, 3, 5, 6]), PUBS, NOW + 10)
    assert parsed["records"][0]["value"] == 2_580_000


def test_four_of_seven_refused():
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(envelope([0, 1, 2, 3]), PUBS, NOW)


def test_duplicate_signer_does_not_count_twice():
    msg = qrm1.price_message(0.0258, NOW)
    sigs = [qrm1.sign_envelope(msg, i, KEYS[i]) for i in (0, 1, 2, 3)] + [qrm1.sign_envelope(msg, 0, KEYS[0])]
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(qrm1.assemble(msg, sigs), PUBS, NOW)


def test_signature_by_wrong_key_is_not_counted():
    msg = qrm1.price_message(0.0258, NOW)
    sigs = [qrm1.sign_envelope(msg, i, KEYS[i]) for i in (0, 1, 2, 3)] + [qrm1.sign_envelope(msg, 4, KEYS[0])]
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(qrm1.assemble(msg, sigs), PUBS, NOW)


def test_altered_price_invalidates_all_signatures():
    env = bytearray(envelope([0, 1, 2, 3, 4]))
    env[18 + 40] ^= 1
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(bytes(env), PUBS, NOW)


def test_stale_future_and_wrong_lane_refused():
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(envelope(range(5)), PUBS, NOW + 3601)
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(envelope(range(5)), PUBS, NOW - 1)
    with pytest.raises(qrm1.Refusal):
        qrm1.verify(envelope(range(5)), PUBS, NOW, lane=b"main")


def test_consensus_price_is_median_and_refuses_divergence_or_few_venues():
    assert qrm1.consensus_price({"a": 0.0258, "b": 0.0259, "c": 0.0257}) == 0.0258
    with pytest.raises(qrm1.Refusal):
        qrm1.consensus_price({"a": 0.0258, "b": 0.0259, "c": 0.0300})
    with pytest.raises(qrm1.Refusal):
        qrm1.consensus_price({"a": 0.0258, "b": 0.0259})


def test_fetch_venues_survives_a_failing_venue():
    class R:
        def __init__(self, j): self.j = j
        def raise_for_status(self): pass
        def json(self): return self.j

    def get(url, params, timeout):
        if "gate" in url:
            return R([{"last": "0.0258"}])
        if "kucoin" in url:
            raise OSError
        return R({"result": {"list": [{"lastPrice": "0.0259"}]}})

    assert qrm1.fetch_venues(get) == {"gate": 0.0258, "bybit": 0.0259}
