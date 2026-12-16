from hil.sniffer import monitor_line_matches, parse_line

TOPIC = "/wb-dali/wb-dali_19_bus_1/bus_monitor"


def test_a_stamped_monitor_line_is_read_as_a_monitor_line():
    entry = parse_line("1761465922.796 " + TOPIC
                       + " 08:05:22.796 << fffe3d FF24.QueryApplicationControlEnabled (fc: 4204)")
    assert entry["kind"] == "monitor" and entry["direction"] == "rx"
    assert entry["fc"] == 4204 and entry["text"].startswith("fffe3d")


def test_a_stamped_request_line_keeps_its_lunatone_mark():
    entry = parse_line("1761465925.882 " + TOPIC
                       + " 08:08:25.882 >> 0b90 QueryStatus(A5) (from lunatone) - 00 0")
    assert entry["direction"] == "tx" and entry["lunatone"]


def test_an_unstamped_monitor_line_still_reads():
    entry = parse_line("1761465922.796 " + TOPIC + " <<   a372 FF16 DTR0(114) (fc: 29786)")
    assert entry["direction"] == "rx" and entry["fc"] == 29786


def test_our_line_is_matched_by_its_first_token_and_its_lunatone_mark():
    ours = parse_line("1761465925.882 " + TOPIC
                      + " 08:08:25.882 >> 00b4 DAPC(A0, 180) (from lunatone)")
    sweep = parse_line("1761465926.101 " + TOPIC
                       + " 08:08:26.101 >> 01a0 QueryActualLevel(A0) - 00b4 180")
    assert monitor_line_matches(ours, "00b4", "tx", ours=True)
    assert not monitor_line_matches(sweep, "00b4", "tx", ours=True)
    assert monitor_line_matches(sweep, "00b4", "tx")


SPORADIC = "/devices/wb-dali_19/controls/bus_1_monitor_sporadic_frame_1"


def _sporadic(data, nbits, flags, counter=7):
    raw = (counter << 48) | (flags << 40) | (nbits << 32) | data
    return parse_line("1761465922.796 %s %d" % (SPORADIC, raw))


def test_a_forward_frame_in_an_answer_window_is_routed_by_its_length():
    frame = _sporadic(0x0178, 16, 0x01)
    assert not frame["backward"]
    assert frame["in_answer_window"]
    assert not frame["decoded"].startswith("backward")


def test_an_eight_bit_frame_is_a_backward_frame_without_the_window_flag():
    frame = _sporadic(0xFF, 8, 0x00)
    assert frame["backward"]
    assert frame["decoded"] == "backward 0xFF (255)"
