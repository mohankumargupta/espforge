from pytest_embedded import Dut


def test_blink(dut: Dut) -> None:
    dut.expect(r"blink example")
