"""Minimal protobuf wire helpers for loopback Connect fixtures using varints, fixed64 and bytes."""
from collections.abc import Iterator


def _varint(value: int) -> bytes:
    assert 0 <= value < 1 << 64
    result = bytearray()
    while value >= 128:
        result.append((value & 127) | 128)
        value >>= 7
    result.append(value)
    return bytes(result)


def integer(number: int, value: int) -> bytes:
    return _varint(number << 3) + _varint(value)


def message(number: int, value: bytes) -> bytes:
    return _varint((number << 3) | 2) + _varint(len(value)) + value


def text(number: int, value: str) -> bytes:
    return message(number, value.encode())


def fields(data: bytes) -> Iterator[tuple[int, bytes | int]]:
    cursor = 0

    def read() -> int:
        nonlocal cursor
        result = 0
        for shift in range(0, 64, 7):
            assert cursor < len(data), "truncated varint"
            byte = data[cursor]
            cursor += 1
            result |= (byte & 127) << shift
            if byte < 128:
                return result
        raise ValueError("oversized varint")

    while cursor < len(data):
        tag = read()
        number, wire = tag >> 3, tag & 7
        assert number > 0
        if wire == 0:
            yield number, read()
        elif wire == 1:
            end = cursor + 8
            assert end <= len(data), "truncated fixed64"
            yield number, data[cursor:end]
            cursor = end
        elif wire == 2:
            size = read()
            end = cursor + size
            assert end <= len(data), "truncated field"
            yield number, data[cursor:end]
            cursor = end
        else:
            raise ValueError(f"unsupported fixture wire type {wire}")
