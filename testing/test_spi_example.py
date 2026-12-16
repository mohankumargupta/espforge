from pytest_embedded import Dut


def test_spi_example(dut: Dut) -> None:
    dut.expect(r"SPI Example")
    dut.expect(r"Sent 0x03|SPI Transfer failed")
