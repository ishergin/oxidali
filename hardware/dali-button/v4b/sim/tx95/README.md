# H100 · timing, transmit headroom, EEPROM and buck startup

**Historical baseline.** The [updated hardware and replay](../precision_h100/README.md) use 470 kΩ and 47 kΩ. The tables below retain the original divider labels.

This analysis applies to the 38 mm H100, AP63200, R2 120 Ω, F1 3.3 Ω, C1 220 pF and 3 mA J1 target. The as-built divider is 1 MΩ / 100 kΩ. All measurements below are simulation results. CAD and assembly files retain their original values. NFC is idle. Firmware on a real board and high-voltage qualification are outside this analysis.

## Clock and digital validation

The [four clock runs](../clock_h100/README.md) use the compiled address-0 bench binary. VOS range 2 precedes MSI range 6. The measured reference window covers 3.7888–4.5056 MHz. DS10690 characterizes range 6 temperature drift at 3.3 V as −4.7% to +2.0% over the wider datasheet temperature interval. The simulations use deliberate firmware endpoints. The TIM21 LSE measurement calibrates time conversion. [ST DS10690 table 48](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=84) and [RM0377](https://www.st.com/resource/en/reference_manual/dm00108282.pdf#page=140) describe MSI and core/flash constraints.

After the ADC restart delay change from 12 to 9 ms, maximum conversion-pair spacing decreased from 21.895 to 19.298 ms in the slow margin case. The 0.702 ms reserve is small. Maximum observed capture-to-CCR1 read latency was 33.52 µs. That interval excludes signal propagation, input filtering and later protocol processing. The active, sleeping, fixed board and enabled ADC estimates of 1.00, 0.28, 0.08 and 0.07 mA in [power replay](power.csv) are engineering load points. CPU activity is binned from trace cycles. The reduced charge envelope imposes 3 V headroom plus R47. PA1 is replayed open loop, so STORE before TX in this file does not mean the firmware would grant TX.

## STORE admission at 9.5 V

[Electrical cases](electrical.csv) use the H100 analog input model, an averaged 50% efficient buck, 88 µF STORE, 45 µA additional leakage, weak charging and 100 nF bus capacitance. The 9.506 V source allows 6 mV wiring drop. These are powered runs with 0.88 s of history. The last 150 ms provide the phase sweep. The alternate initial charges bound convergence. P3 uses 24 successive 24-bit frames, with 17 ms settling. [ADC replay](availability.csv) uses 10 µs sample phases and 200 µs channel spacing. The fraction is the share of fresh observations that admit a new transmission. No medium arbitration or retry success is implied.

[ADC aperture](aperture.csv) checks the two-capacitor solution against ngspice. [Static gates](static.csv) use a 1 mV grid, 3.30 V VDDA, the real C conversion and TX predicate, 8 pF sample capacitor, 1 kΩ switch, 160.5 sample cycles at 1.1264 MHz, C18 1 nF, ±50 nA leakage, ±4 LSB per channel, 0/VDD precharge limits and a synthetic VREFINT factory code of 1650 at 3 V. The error envelope applies ±5 mV directly to the reference, 100 ppm/K, 2000 ppm/V and 1000 ppm aging. This intentionally stacks separate errors. It is neither a statistical yield estimate nor an ADC accuracy guarantee. R14/R15 use opposed 1% and 100 ppm/K errors. Their nominal Thévenin resistance is 90.9 kΩ, above the 50 kΩ specified by [ST DS10690 tables 62–64](https://www.st.com/resource/en/datasheet/stm32l071cz.pdf#page=98). Long sampling and C18 reduce charge-sharing error but cannot extend that specification.

The fitted divider's calculated 6 V gate spans 5.605–6.364 V over −20/25/85 °C. Rows labeled precision outside the precision folder change the measurement on the same waveform. The [two additional circuits](precision/electrical.csv) include the physical replacement load. Use their [precision rows](precision/availability.csv) for the replacement. A 470 kΩ / 47 kΩ 0.1%, 25 ppm/K pair preserves the scale with 42.7 kΩ source resistance. Catalog candidates are [Viking C319591](https://www.lcsc.com/de/product-detail/C319591.html) and [FH C5152005](https://www.lcsc.com/product-detail/C5152005.html). Verify assembly availability before substitution.

[Ripple](ripple.csv) holds input at each cold busy minimum and resamples a switched 3V3 rail at five PA2/VREFINT separations. At 0.8 and 1 mA, the minimum estimated voltages are 6074 and 5969 mV fitted, or 6248 and 6136 mV with the precision pair. In this test the regulator follows a stiff input and the two sample instants move through switching phases. This is a sensitivity analysis separate from the ARM feedback loop.

[ARM result](arm/result.json), [PA1](arm/edges.csv) and [post-TX samples](arm/rearm.csv) show the initialized 6.55 V reservoir at −20 °C, 0.8 mA background and 1.5 mA transmit load. ADC codes and comparator edges from ngspice feed Renode until PA1 converges. The firmware accepts 01A0 and transmits 008002 with 46 edges. Admission returns at 168 ms, about 40 ms after the last edge, with 1 ms polling resolution. The in-flight threshold is 4.95 V. Post-collision fast retry needs 7.2 V. A later ordinary start needs 6.0 V. The [early admission stress](early.csv) imposes an already scheduled transmission at 5.6 V or 5.3 V and sweeps sixteen timer phases with 72 µF, high reading bias and heavy driver. The lower voltage represents additional discharge since a prior sample. This test checks scheduling and echo under stress, with no proof of a successful admission at 5.3 V.

## Permanent storage

Use the separate experimental profile [device](../../firmware/README.md#persistent-configuration). The numeric bench profile retains its fixed test address. [Word bursts](write.csv) stress the averaged storage stage at 1.2 mA baseline plus 2.5 mA for each full 7.88 ms word, including a no-harvest condition. These are imposed loads. The gate uses a new sample for each operation, measured STORE ≥5.70 V and age below 2 ms. With 5.321 V initial STORE, no harvest and 4 ms before one word, the modeled 72 µF minimum is 4.706 V. This includes additional delay for sampling and software. Previous committed data remain available if a new record fails.

[Journal and switching replay](save.csv) drives the real C state machine through a mock word port on the closed-loop switching model. A recycled record requires 17 operations. The time axis starts with a consumed sample. Each operation draws 2.5 mA for up to 7.88 ms, including marker operations. A stationary, corner-specific true voltage is used as an equivalent threshold for the port. This isolates old and new thresholds on identical power histories. The common reduced 9.5 V envelope represents an electrical stress across all sensor temperatures. The bus is idle. Runs ending at 405 ms with committed=0 are censored. For the fitted cold under-reading case the new guard completes in 260, 237.5 and 280 ms at 10.5, 13.5 and 16 ms cadence. The 19.5 ms sustained stress takes 339.5 ms. A high-temperature sensor error combined with the pessimistic envelope can take 344 ms even at 10.5 ms, since the gate skips some samples. The 300 ms SAVE deadline is conditional.

## Switching reserve

The [AP63200 study](../buck_h100.md) covers 65 cases and an independent gate replay. [Enable sweep](reserve.csv) varies the actual voltage when switching starts, using the weak corner at four integration steps. 5.750 V is the first common tested point retaining 4.6 V. It is a sensitivity target for initial stored charge. Increasing the divider threshold alone would also move the falling threshold.

[Supervisor pairs](paired.csv) compare the independent extreme combination with correlated MAX16052 input thresholds using nominal resistors, typical 5 mV hysteresis, identical input current on both edges and the specified CDELAY bounds. The 2.85–4 ms calculations represent short and typical delay with C3 = 1 nF. Longer delays explore more charge before enabling. All three correlated pairs stay enabled. With independent extremes and the extra-loss corner, 16 ms produces 4.666 V minimum. A fully discharged initial state and an imposed early-enable state have different dynamics. Check actual capacitance under bias, startup waveforms and threshold correlation on hardware. [MAX16052 electrical characteristics](https://www.analog.com/media/en/technical-documentation/data-sheets/max16052-max16053.pdf#page=2).

## Reproduction

Use the environment for [system verification](../h100/README.md), the [clock workload](../clock_h100/README.md) and [switching model](../buck_h100.md). The commands below run the current hardware revision. The former precision case is now the default. Set `platform` to the Renode platform path and run in the sim directory.

```sh
out="$(mktemp -d)"
python3 tx95.py "$out/analog"
python3 tx95.py "$out/legacy" --legacy
python3 tx95_adc.py "$out/analog"
python3 tx95_adc.py "$out/legacy"
python3 tx95_ripple.py "$out"
python3 tx95_arm.py "$platform" "$out/arm"
python3 tx95_power.py "$out/power.csv"
python3 tx95_write.py "$out/write.csv"
python3 tx95_reserve.py "$out/reserve.csv"
python3 tx95_policy.py "$out"
python3 -c 'from pathlib import Path; from release_h100 import stage; import sys; stage(Path(sys.argv[1]))' "$out/staged"
python3 "$out/staged/sim/tx95_early.py" "$out/early.csv"
python3 -m unittest discover
python3 -m unittest buck_h100_test
```

The early stress runs in a private staged H100 directory to leave both board decks intact. See the firmware instructions for the reset and low-voltage experiments.
