import argparse
import datetime
import secrets
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[4]
PAGE_BYTES = 128
SLOT_PAGES = 736
SIGNATURE_PAGES = 1
IMAGE_PAGES_MIN = 2
IMAGE_ADDRESS = 0x08001000
MAGIC = b"DB4B"
HEADER_OFFSET = 0xC0
HEADER = struct.Struct("<4sI2s2s2s2xI")
HEADER_END = HEADER_OFFSET + HEADER.size
CRC_AT = HEADER_END - 4
RAM_START, RAM_END = 0x20000000, 0x20005000
ELF_HEADER = struct.Struct("<4sBB10xHHIIIIIHHHHHH")
ELF_PROGRAM = struct.Struct("<8I")
ELF_SECTION = struct.Struct("<10I")
ELF_CLASS_32, ELF_LITTLE_ENDIAN, ELF_ARM, ELF_LOAD = 1, 1, 40, 1
SECTION_NO_BITS, SECTION_ALLOCATED = 8, 2
P256_PREFIX = bytes.fromhex("3059301306072a8648ce3d020106082a8648ce3d03010703420004")
COORDINATE_BYTES = 32
CRC16_REFLECTED, CRC16_SEED = 0xA001, 0xFFFF
INFORMATION_BYTES = 0x3D
DEVICE_KEY = b"DB4B\x01\x01" + bytes(10)
GTIN_BYTES, SERIAL_BYTES, SESSION_BYTES = 6, 8, 8
SEPARATOR = "-" * 20
DEVICE_NAME = "DB4B DALI button"


class PackageError(Exception):
    pass


def crc16(data):
    crc = CRC16_SEED
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = crc >> 1 ^ (CRC16_REFLECTED if crc & 1 else 0)
    return crc.to_bytes(2, "big")


def elf_table(record, data, at, size, count):
    if size != record.size:
        raise PackageError("the ELF file has tables of an unexpected layout")
    return [record.unpack_from(data, at + index * size) for index in range(count)]


def elf_sections(data):
    fields = ELF_HEADER.unpack_from(data)
    _, bits, order, _, machine, _, _, programs_at, sections_at, _, _, *sizes, _ = fields
    if (bits, order, machine) != (ELF_CLASS_32, ELF_LITTLE_ENDIAN, ELF_ARM):
        raise PackageError("the ELF file is not a 32-bit little endian Arm image")
    segments = [entry for entry in elf_table(ELF_PROGRAM, data, programs_at, *sizes[:2]) if entry[0] == ELF_LOAD]
    for _, kind, flags, _, offset, size, *_ in elf_table(ELF_SECTION, data, sections_at, *sizes[2:]):
        if kind == SECTION_NO_BITS or not flags & SECTION_ALLOCATED or not size:
            continue
        for _, start, _, physical, held, *_ in segments:
            if start <= offset < start + held:
                yield physical + offset - start, data[offset:offset + size]


def load_image(path):
    data = path.read_bytes()
    if not data.startswith(b"\x7fELF"):
        return data
    image = bytearray()
    for physical, content in elf_sections(data):
        start = physical - IMAGE_ADDRESS
        if start < 0 or start + len(content) > SLOT_PAGES * PAGE_BYTES:
            raise PackageError(f"a section at 0x{physical:08x} is outside the slot at 0x{IMAGE_ADDRESS:08x}")
        image.extend(bytes(max(0, start + len(content) - len(image))))
        image[start:start + len(content)] = content
    return bytes(image)


def check_vectors(image):
    stack, entry = struct.unpack_from("<II", image)
    if not RAM_START < stack <= RAM_END or stack % 8:
        raise PackageError(f"the stack top 0x{stack:08x} is outside RAM")
    if not entry & 1 or not IMAGE_ADDRESS + HEADER_END <= entry < IMAGE_ADDRESS + len(image):
        raise PackageError(f"the reset vector 0x{entry:08x} is outside the image at 0x{IMAGE_ADDRESS:08x}")


def finalise(raw, firmware, hardware):
    if raw[HEADER_OFFSET:HEADER_OFFSET + len(MAGIC)] != MAGIC or len(raw) <= HEADER_END:
        raise PackageError(f"the image reserves no header at 0x{HEADER_OFFSET:x}")
    pages = max(IMAGE_PAGES_MIN, -(-len(raw) // PAGE_BYTES))
    if pages + SIGNATURE_PAGES > SLOT_PAGES:
        raise PackageError(f"{pages} pages and the signature exceed the {SLOT_PAGES} pages of a slot")
    image = bytearray(raw.ljust(pages * PAGE_BYTES, b"\0"))
    check_vectors(image)
    HEADER.pack_into(image, HEADER_OFFSET, MAGIC, len(image), firmware, *hardware, 0)
    crc = zlib.crc32(image[HEADER_END:], zlib.crc32(image[:CRC_AT]))
    image[CRC_AT:HEADER_END] = struct.pack("<I", crc)
    return bytes(image)


def openssl(*arguments):
    try:
        result = subprocess.run(["openssl", *map(str, arguments)], capture_output=True)
    except FileNotFoundError:
        raise PackageError("the openssl command is missing") from None
    if result.returncode:
        raise PackageError("openssl: " + result.stderr.decode(errors="replace").strip())
    return result.stdout


def public_key(key):
    encoded = openssl("ec", "-in", key, "-pubout", "-outform", "DER")
    if not encoded.startswith(P256_PREFIX) or len(encoded) != len(P256_PREFIX) + 2 * COORDINATE_BYTES:
        raise PackageError(f"{key} is not a P-256 key")
    return encoded[len(P256_PREFIX):]


def der_integer(data, at):
    if data[at] != 0x02:
        raise PackageError("openssl returned an unexpected signature encoding")
    end = at + 2 + data[at + 1]
    return int.from_bytes(data[at + 2:end], "big").to_bytes(COORDINATE_BYTES, "big"), end


def sign(image, key):
    public_key(key)
    with tempfile.TemporaryDirectory() as work:
        message = Path(work) / "image"
        message.write_bytes(image)
        encoded = openssl("dgst", "-sha256", "-sign", key, message)
    if encoded[0] != 0x30 or encoded[1] != len(encoded) - 2:
        raise PackageError("openssl returned an unexpected signature encoding")
    r, at = der_integer(encoded, 2)
    s, _ = der_integer(encoded, at)
    return r + s


def signed_image(image, key):
    return image + sign(image, key).ljust(SIGNATURE_PAGES * PAGE_BYTES, b"\0")


def sealed(body):
    return body + crc16(body)


def information_block(total, gtin, hardware, from_firmware, session):
    body = bytes((INFORMATION_BYTES, 0)) + total.to_bytes(3, "big") + gtin.to_bytes(GTIN_BYTES, "big")
    body += b"".join(hardware) + b"".join(from_firmware)
    body += bytes(SERIAL_BYTES) + b"\xff" * SERIAL_BYTES + session + DEVICE_KEY
    return sealed(body)


def data_block(number, page, session):
    return sealed(len(page).to_bytes(2, "big") + session + number.to_bytes(3, "big") + crc16(page) + page)


def blocks(signed, gtin, hardware, from_firmware, session):
    pages = [signed[at:at + PAGE_BYTES] for at in range(0, len(signed), PAGE_BYTES)]
    yield information_block(len(pages), gtin, hardware, from_firmware, session)
    for number, page in enumerate(pages, 1):
        yield data_block(number, page, session)


def dotted(version):
    return f"{version[0]}.{version[1]}"


def release_notes(date, firmware, gtin, hardware, notes):
    lines = [f"{date.isoformat()} Release {dotted(firmware)}",
             f"{DEVICE_NAME}, GTIN {gtin}, hardware {dotted(hardware[0])} to {dotted(hardware[1])}",
             *notes.splitlines()]
    if SEPARATOR in lines:
        raise PackageError("the release notes contain the separator line")
    return lines


def update_file(notes, content):
    lines = [*notes, SEPARATOR, *(f"{number:06X} {block.hex().upper()}" for number, block in enumerate(content))]
    return "".join(line + "\n" for line in lines).encode()


def version(text):
    major, minor = (int(part) for part in text.split("."))
    return bytes((major, minor))


def version_range(text):
    first, last = (version(part) for part in text.split("-"))
    if first > last:
        raise ValueError(text)
    return first, last


def gtin_number(text):
    number = int(text)
    if not 0 < number < 1 << 8 * GTIN_BYTES:
        raise ValueError(text)
    return number


def arguments():
    parser = argparse.ArgumentParser(description="Finalise, sign and pack a DB4B application")
    parser.add_argument("application", type=Path, nargs="?", help="linked ELF or raw image")
    parser.add_argument("--key", type=Path, required=True, help="PEM private key kept outside the repository")
    parser.add_argument("--print-public-key", action="store_true")
    parser.add_argument("--image-only", action="store_true", help="write the signed image for wired programming")
    parser.add_argument("--firmware", type=version, help="version of this image, 1.2")
    parser.add_argument("--hardware", type=version_range, help="hardware it runs on, 4.0-4.255")
    parser.add_argument("--from-firmware", type=version_range, default="0.0-255.255", help="versions it replaces")
    parser.add_argument("--gtin", type=gtin_number)
    parser.add_argument("--date", type=datetime.date.fromisoformat, default=datetime.date.today())
    parser.add_argument("--notes", type=Path, help="text of the change log")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    needed = [] if args.print_public_key else ["application", "firmware", "hardware", "out"]
    needed += [] if args.print_public_key or args.image_only else ["gtin", "notes"]
    missing = [name for name in needed if getattr(args, name) is None]
    if missing:
        parser.error("missing " + ", ".join(missing))
    return args


def run(args):
    if REPOSITORY in args.key.resolve().parents:
        raise PackageError("the private key lies inside the repository")
    if args.print_public_key:
        print(",".join(f"0x{byte:02x}" for byte in public_key(args.key)))
        return
    image = finalise(load_image(args.application), args.firmware, args.hardware)
    signed = signed_image(image, args.key)
    content = signed
    if not args.image_only:
        notes = release_notes(args.date, args.firmware, args.gtin, args.hardware, args.notes.read_text())
        session = secrets.token_bytes(SESSION_BYTES)
        content = update_file(notes, blocks(signed, args.gtin, args.hardware, args.from_firmware, session))
    args.out.write_bytes(content)
    print(f"{args.out}: {len(image)} bytes of image, {len(signed) // PAGE_BYTES} pages with the signature")


if __name__ == "__main__":
    try:
        run(arguments())
    except PackageError as error:
        sys.exit(f"FAIL {error}")
