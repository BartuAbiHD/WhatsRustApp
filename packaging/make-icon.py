"""Writes assets/app.ico: the same speech bubble the tray icon draws."""
import math
import struct
import zlib


def pixels(size):
    scale = size / 32
    rows = bytearray()
    for y in range(size):
        rows.append(0)  # PNG filter: none
        for x in range(size):
            px, py = (x + 0.5) / scale, (y + 0.5) / scale
            if math.hypot(px - 16, py - 16) < 14:
                line = 9 <= px < 23 and any(top <= py < top + 1.6 for top in (11, 15, 19))
                rows += bytes((255, 255, 255, 255) if line else (0, 150, 120, 255))
            else:
                rows += bytes(4)
    return bytes(rows)


def png(size):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels(size), 9)) + chunk(b"IEND", b"")


images = [(size, png(size)) for size in (16, 32, 48, 256)]
offset = 6 + 16 * len(images)
entries = b""
for size, data in images:
    entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
with open("assets/app.ico", "wb") as out:
    out.write(struct.pack("<HHH", 0, 1, len(images)) + entries + b"".join(data for _, data in images))
