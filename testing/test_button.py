from pytest_embedded import Dut


def test_button(dut: Dut) -> None:
    dut.expect(r"Button Example")
