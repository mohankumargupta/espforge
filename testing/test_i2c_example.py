from pytest_embedded import Dut


def test_i2c_example(dut: Dut) -> None:
    dut.expect(r"I2C Example")
    dut.expect(r"Sent 3|I2C transfer failed")
