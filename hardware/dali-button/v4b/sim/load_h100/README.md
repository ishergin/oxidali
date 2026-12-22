# H100 combined Cortex-M0+ load

This experiment runs the `device` image with `NFC_PROVISION=1` in Renode 1.17.1:
the clock, STORE and tag drivers all execute, along with TIM2, the PendSV wire
service and the service loop. It is an optional stress case; the
[same traffic without the tag](../clock_h100/README.md) is the normal workload
and also holds the sweep of the traffic phase for both images.

The case drives an idle PA0 before traffic, holds K1 long enough to qualify,
and sends foreign 24-bit 0x000000, 24-bit 0x010000 and 16-bit 0x00FF frames
at 333.4 µs half-bit intervals. The fixture deliberately supplies an out-of-range
7000-tick reference span on the second calibration; a valid retry then runs
while the local button event and NFC provisioning are active. The initial
peer pulse gives PA0 a deterministic high idle after the emulator connects
the GPIO. The first all-zero frame is included in the ordered capture-history
oracle.

## Reproduce

From the firmware directory, with Renode, the Rust toolchain of the
repository and objdump available:

```sh
platform=/opt/homebrew/Cellar/renode/1.17.1/libexec/platforms/cpus/stm32l071.repl
python3 load_emulate.py "$platform" --out /tmp/db4bload --name nominal --trace
python3 load_emulate.py "$platform" --out /tmp/db4bload --name margin --mips 2
python3 load_measure.py /tmp/db4bload/nominal --out /tmp/db4bload/report
python3 load_emulate.py "$platform" --out /tmp/db4bload --name min-clock --clock 3788800 --trace
python3 load_measure.py /tmp/db4bload/min-clock --clock 3788800 --out /tmp/db4bload/min-report
python3 -B ../sim/test_load_controller.py
```

Use the platform description from the local Renode installation if the
path differs. The monitor scripts, executable and full instruction trace
remain in the specified output directory. The simulator validates its
time scaling using the existing two-NOP-sled speed probe.

## Results

| Metric | 4.194304 MHz, 2.397 MIPS | 3.7888 MHz, 2.165 MIPS |
| --- | ---: | ---: |
| ADC conversion results | 226 | 204 |
| Longest STORE sample interval, limit 20 ms | 11.5 ms | 12.7 ms |
| TIM2 response, cycles of the limit | 775 of 1371 | 766 of 1238 |
| Longest TIM2, TIM21, TIM6 handler, cycles | 508, 67, 167 | 499, 67, 167 |
| Longest PendSV pass, service pass, cycles | 6494, 4351 | 6494, 5046 |
| Interrupt-masked section, cycles | 267 | 267 |
| Transmit load, receive load, limit 0.9 | 0.53, 0.78 | 0.55, 0.84 |
| Interrupt share of the busiest 5, 10, 20 ms | 98 %, 96 %, 96 % | 98 %, 97 %, 96 % |
| Reference captures, I²C bytes | 27, 161 | 27, 161 |

Each run transmits one local 0x828002, receives the three foreign frames in
order, and shows no compare miss, overcapture or collision. STORE reads 7978 mV
and the transmit gate stays open. One NFC session writes 59 bytes, and the final
NDEF length is 48. The run at 2.000 MIPS passes the same checks with a longest
STORE interval of 11.5 ms. The PA1 waveforms decode with all half and double
pulse widths inside 400–433.3 and 800–866.7 µs.

Provisioning under the same traffic depends on when the traffic starts. Of 14
starts 10 ms apart at 2.000 MIPS it completes in 13; in the last one the tag is
released before the record is complete, while the button, the reception and the
STORE samples pass.

The service runs in an interrupt of its own, so the interrupt share includes
it. The handlers are priced with the instruction-cycle table in
`cycle_budget.py`. This is an observed path bound: simultaneous interrupt
arrivals or bus wait states can increase the physical latency, and the share
of a single millisecond cannot be inferred from it.

The linked flash binary has the SHA-256
`bc86b8c9f864361f12bb7f16910ee19be0f89aa2433b4b2e46cd43b62bfe31a6`.

[Nominal monitor log](nominal.log), [margin monitor log](margin.log),
[nominal PA1 times](pa1_nominal.csv), [margin PA1 times](pa1_margin.csv),
[cycle statistics](cycle_summary.json),
[1 ms cycle demand and peripheral access counts](load_bins.csv). At the low clock:
[monitor log](min_clock/monitor.log), [PA1 edges](min_clock/pa1_edges.csv),
[cycle statistics](min_clock/cycle_summary.json), [1 ms series](min_clock/load_bins.csv).

## Fixture scope

The existing stock Renode TIM2 models capture and compare; the virtual echo
uses one fixed 40 µs delay. The added fixture models the LSE timer's
8-edge capture division, IRQ and flags, an ADC at PCLK/4 that works only
while its bit of RCC_APB2ENR is set, with timed
calibration and two conversion results, and the tag's byte-level I²C
register interactions and memory. Factory VREF code is 1650, STORE code
900 and reference code 1500. The I²C fixture uses the configured byte
rate and returns readiness flags; it simplifies START/STOP setup,
electrical rise times, NACK conditions and EEPROM internal timing.
It does not model actual oscillator noise, sensor analog settling,
physical input-filter phase, flash fetch timing, or the power consumption
of the MCU and NFC tag.

The 1 ms trace series attributes instruction costs between consecutive
TIM2 CNT reads and distributes the charges into overlapping bins.
Its timestamps originate at TIM2 start, and access counts are placed at
the next CNT-read anchor. It is an estimate of cycle demand rather than
a hardware logic-analyzer timing acquisition. Passing Renode's lower
instruction-throughput run screens software scheduling and output timing;
the analog/electrical qualification and measured silicon execution-time
and current gates still apply.
