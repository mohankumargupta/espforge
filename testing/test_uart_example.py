from pytest_embedded import Dut


def test_uart_example(dut: Dut) -> None:
    dut.expect(r"UART ready; type a line terminated by newline")
