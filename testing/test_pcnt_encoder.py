from pytest_embedded import Dut


def test_pcnt_encoder(dut: Dut) -> None:
    dut.expect(r"PCNT example: a pulse counter and a rotary encoder")
    dut.expect(r"pulses: \d+, detents: \d+")
