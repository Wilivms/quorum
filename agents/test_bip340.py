from agents import bip340

SK0 = bytes.fromhex("0000000000000000000000000000000000000000000000000000000000000003")
PK0 = bytes.fromhex("F9308A019258C31049344F85F89D5229B531C845836F99B08601F113BCE036F9")
SIG0 = bytes.fromhex(
    "E907831F80848D1069A5371B402410364BDF1C5F8307B0084C55F1CE2DCA8215"
    "25F66A4A85EA8B71E482A74F382D2CE5EBEEE8FDB2172F477DF4900D310536C0"
)


def test_official_vector_zero_pubkey_and_signature():
    assert bip340.pubkey(SK0) == PK0
    assert bip340.sign(SK0, bytes(32)) == SIG0
    assert bip340.verify(PK0, bytes(32), SIG0)


def test_rejects_altered_message_signature_and_key():
    assert not bip340.verify(PK0, b"\x01" + bytes(31), SIG0)
    assert not bip340.verify(PK0, bytes(32), SIG0[:-1] + b"\x00")
    other = bip340.pubkey(bytes(31) + b"\x04")
    assert not bip340.verify(other, bytes(32), SIG0)


def test_roundtrip_with_arbitrary_message():
    sk = bytes([7]) * 32
    msg = bytes(range(32))
    assert bip340.verify(bip340.pubkey(sk), msg, bip340.sign(sk, msg))
