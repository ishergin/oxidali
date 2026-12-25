import datetime
import hashlib
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

import package

HERE = Path(__file__).resolve().parent
GTIN = 4012345678901
FIRMWARE = bytes((1, 2))
HARDWARE = (bytes((4, 0)), bytes((4, 255)))
OTHER_HARDWARE = (bytes((5, 0)), bytes((5, 255)))
PRODUCT, SERVICE = 0, 1
ANY_FIRMWARE = (bytes((0, 0)), bytes((255, 255)))
SESSION = b"sessionk"
CODE_BYTES = 5000
STACK_TOP = 0x20005000


def raw_image(code_bytes=CODE_BYTES, hardware=HARDWARE, purpose=PRODUCT):
    entry = package.IMAGE_ADDRESS + package.HEADER_END | 1
    vectors = struct.pack("<48I", STACK_TOP, *[entry] * 47)
    code = b"".join(hashlib.sha256(struct.pack("<I", i)).digest() for i in range(code_bytes // 32 + 1))
    return vectors + package.HEADER.pack(package.MAGIC, 0, bytes(2), *hardware, purpose, 0) + code[:code_bytes]


def elf(sections, base):
    span = max(physical + len(content) for physical, content in sections) - base
    loaded = bytearray(span)
    for physical, content in sections:
        loaded[physical - base:physical - base + len(content)] = content
    records = [(1, 2, physical, physical - base, len(content)) for physical, content in sections]
    records.append((8, 3, 0x20000000, 0, 4096))
    table = b"".join(package.ELF_SECTION.pack(0, kind, flags, address, offset, size, 0, 0, 4, 0)
                     for kind, flags, address, offset, size in records)
    programs_at = package.ELF_HEADER.size
    header = package.ELF_HEADER.pack(b"\x7fELF", 1, 1, 2, 40, 1, 0, programs_at, span, 0, programs_at, 32, 1, 40,
                                     len(records), 0)
    loaded[:len(header) + 32] = header + package.ELF_PROGRAM.pack(1, 0, base, base, span, span, 5, 4)
    return bytes(loaded) + table


def fixtures(directory):
    notes = package.release_notes(datetime.date(2026, 1, 1), FIRMWARE, GTIN, HARDWARE, "Test image")
    image = package.finalise(raw_image(), FIRMWARE)
    other = package.finalise(raw_image(hardware=OTHER_HARDWARE), FIRMWARE)
    blocks = package.blocks(image, GTIN, HARDWARE, ANY_FIRMWARE, SESSION)
    files = {"image.bin": image, "other-hardware.bin": other, "update.txt": package.update_file(notes, blocks)}
    for name, content in files.items():
        (directory / name).write_bytes(content)


class PackageTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.work = tempfile.TemporaryDirectory()
        cls.directory = Path(cls.work.name)

    @classmethod
    def tearDownClass(cls):
        cls.work.cleanup()

    def refused(self, text, call, *arguments):
        with self.assertRaisesRegex(package.PackageError, text):
            call(*arguments)

    def test_crc16_matches_both_vectors_of_the_standard(self):
        self.assertEqual(package.crc16(bytes.fromhex("1A2B3C4D")).hex(), "01a6")
        self.assertEqual(package.crc16(bytes.fromhex("12345678")).hex(), "107b")

    def test_the_header_is_filled_in_and_the_crc_leaves_itself_out(self):
        raw = raw_image()
        image = package.finalise(raw, FIRMWARE)
        magic, length, firmware, low, high, purpose, crc = package.HEADER.unpack_from(image, package.HEADER_OFFSET)
        self.assertEqual((magic, length, firmware, low, high, purpose),
                         (b"DB4B", len(image), FIRMWARE, *HARDWARE, PRODUCT))
        self.assertEqual(len(image) % package.PAGE_BYTES, 0)
        self.assertEqual(image[package.HEADER_END:].rstrip(b"\0"), raw[package.HEADER_END:].rstrip(b"\0"))
        self.assertEqual(crc, zlib.crc32(image[:package.CRC_AT] + image[package.HEADER_END:]))

    def test_an_elf_gives_the_same_image_as_its_binary(self):
        raw = raw_image()
        path = self.directory / "app.elf"
        split = package.HEADER_END + 100
        sections = [(package.IMAGE_ADDRESS, raw[:split]), (package.IMAGE_ADDRESS + split, raw[split:])]
        path.write_bytes(elf(sections, 0x08000000))
        self.assertEqual(package.load_image(path), raw)
        path.write_bytes(elf([(0x08000100, raw)], 0x08000000))
        self.refused("outside the slot", package.load_image, path)

    def test_an_image_without_its_header_or_vectors_is_refused(self):
        raw = raw_image()
        self.refused("reserves no header", package.finalise, bytes(len(raw)), FIRMWARE)
        self.refused("reset vector", package.finalise, raw[:4] + bytes(4) + raw[8:], FIRMWARE)
        self.refused("stack top", package.finalise, bytes(4) + raw[4:], FIRMWARE)
        nowhere = raw_image(hardware=(bytes(2), bytes(2)))
        self.refused("what hardware", package.finalise, nowhere, FIRMWARE)

    def test_the_slot_holds_the_largest_image_exactly(self):
        room = package.SLOT_PAGES * package.PAGE_BYTES - package.HEADER_END
        self.assertEqual(len(package.finalise(raw_image(room), FIRMWARE)), 736 * package.PAGE_BYTES)
        self.refused("exceed", package.finalise, raw_image(room + 1), FIRMWARE)

    def test_the_blocks_carry_every_field_in_its_place(self):
        image = bytes(range(256))
        first, *data = package.blocks(image, GTIN, HARDWARE, ANY_FIRMWARE, SESSION)
        self.assertEqual(len(first), 0x3D)
        self.assertEqual(first[:5], bytes((0x3D, 0, 0, 0, 2)))
        self.assertEqual(int.from_bytes(first[5:0x0B], "big"), GTIN)
        self.assertEqual(first[0x0B:0x13], bytes((4, 0, 4, 255, 0, 0, 255, 255)))
        self.assertEqual(first[0x13:0x2B], bytes(8) + b"\xff" * 8 + SESSION)
        self.assertEqual(first[0x2B:0x3B], b"DB4B\x01\x01" + bytes(10))
        for number, block in enumerate(data, 1):
            page = image[(number - 1) * 128:number * 128]
            self.assertEqual(block[:0x0D], b"\0\x80" + SESSION + bytes((0, 0, number)))
            self.assertEqual(block[0x0D:0x8F], package.crc16(page) + page)
        self.assertTrue(all(package.crc16(block[:-2]) == block[-2:] for block in (first, *data)))

    def test_the_file_is_the_one_of_annex_a(self):
        notes = package.release_notes(datetime.date(2026, 12, 22), FIRMWARE, GTIN, HARDWARE, "Fixes\nMore")
        lines = package.update_file(notes, [b"\x3d\x00", b"\xab"]).decode().split("\n")
        self.assertEqual(lines[0], "2026-12-22 Release 1.2")
        self.assertEqual(lines[-4:], ["-" * 20, "000000 3D00", "000001 AB", ""])
        self.refused("separator", package.release_notes, datetime.date.today(), FIRMWARE, GTIN, HARDWARE, "-" * 20)

    def command(self, *arguments):
        return subprocess.run([sys.executable, HERE / "package.py", *map(str, arguments)], capture_output=True, text=True)

    def test_the_command_line_writes_a_package_and_a_wired_image(self):
        raw, notes, out = (self.directory / name for name in ("app.bin", "notes.txt", "out"))
        raw.write_bytes(raw_image())
        notes.write_text("Change log\n")
        common = [raw, "--firmware", "1.2", "--out", out]
        self.assertEqual(self.command(*common, "--image-only").returncode, 0)
        wired = out.read_bytes()
        result = self.command(*common, "--gtin", GTIN, "--notes", notes)
        self.assertEqual(result.returncode, 0, result.stderr)
        text, _, body = out.read_text().partition("\n" + "-" * 20 + "\n")
        self.assertRegex(text, r"^\d{4}-\d\d-\d\d Release 1\.2\n")
        self.assertIn("hardware 4.0 to 4.255", text)
        pages = [bytes.fromhex(line[7:])[0x0F:-2] for line in body.splitlines()[1:]]
        self.assertEqual(b"".join(pages), wired)
        self.assertNotEqual(self.command(*common).returncode, 0, "a package needs its GTIN and notes")

    def test_a_service_image_is_written_for_a_programmer_only(self):
        raw, notes, out = (self.directory / name for name in ("service.bin", "service.txt", "service"))
        raw.write_bytes(raw_image(purpose=SERVICE))
        notes.write_text("Change log\n")
        common = [raw, "--firmware", "1.2", "--out", out]
        result = self.command(*common, "--gtin", GTIN, "--notes", notes)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("service image", result.stderr)
        self.assertFalse(out.exists())
        self.assertEqual(self.command(*common, "--image-only").returncode, 0)
        self.assertEqual(package.built_for(out.read_bytes()), (HARDWARE, SERVICE))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--fixtures"]:
        fixtures(Path(sys.argv[2]))
    else:
        unittest.main()
