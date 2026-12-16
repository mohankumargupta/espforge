from pytest_embedded import Dut


def test_local_driver(dut: Dut) -> None:
    dut.expect(r"local driver example")
    dut.expect(r"fixture reading|fixture read failed")
