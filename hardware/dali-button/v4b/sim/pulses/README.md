# V4B pulse characterization

[Russian decision report](report.RU.md) · [Interactive scope](scope.html) · [Candidate parts](options.csv)

For line recovery comparisons use the [paired H100 and 68 Ω runs](../r47/README.md#line-exposure-and-return-to-dali). The archived h1.csv and h60.csv differ from current STORE peaks. The electrical model forces the return frame with no firmware admission check.

These decks are experiments against the 38 mm board. They do not modify the drawing, copper, BOM or production files. The reference contains 220 pF at C1, 120 Ω at R2 and 1 Ω at R28. The original D1 is retained except for D24.

## Reproduction

Use the simulation directory, ngspice 47, Python with NumPy 2 and a C11 host compiler. The vendor runs require the licensed [Infineon P7 library](https://www.infineon.com/assets/row/public/documents/24/50/infineon-power-coolmos-p7-mosfet-950v-spice-simulationmodels-en.zip) as described by [vendor.py](../vendor.py). The archive omits vendor library binaries. The release checks also read historical controls in the repository. The archive lists freshly generated inputs separately. The fault rerun used a 3600 s process timeout, and the 60 s mains runs allowed 14400 s instead of 3600 s. Circuit parameters and stop times stayed unchanged.

~~~sh
python3 -m unittest test_pulse_review
python3 vendor.py ipd95r1k2p7
mkdir -p replay
for t in calibration impulses corners start precise line traffic vendor extra light light_edges light_mains narrow narrow_edges narrow_start edges slope slopet extremes
do
    python3 pulse_review.py "$t" --jobs 2 > "replay/$t.csv" || exit 1
done
for t in 1 60
do
    python3 pulse_review.py recovery --seconds "$t" > "replay/alt$t.csv" || exit 1
    python3 pulse_review.py recovery --variant H100 --seconds "$t" > "replay/h$t.csv" || exit 1
    python3 mains_msi.py --seconds "$t" || exit 1
    python3 mains_msi.py --seconds "$t" --clamp || exit 1
done
for v in Z47 Z100 T100 Tlight H100
do
    python3 pulse_review.py loop --variant "$v" --out "replay/$v" --jobs 3
done
python3 pulse_check.py "$PWD" replay/H100 replay/Z47 replay/Z100 replay/T100 replay/Tlight > replay/retry.csv
python3 pulse_scope.py replay/raw
python3 pulse_view.py replay/raw replay/scope.html
~~~

The existing [reference regression](../README.md) and the [firmware tests](../../firmware/README.md) run separately. The 60 s runs need substantial CPU time. Use a separate working copy to keep outputs isolated. The generator, probes, fitted models and corner selection are in [pulse_review.py](../pulse_review.py). Both comparison traces and the metrics file come from the same run. The selectable scope has a reduced time grid with the global extrema retained. CSV metrics use the raw adaptive grid.

The reference controller suite expects an immediate recovery retry in the warm case and a deferred retry in the cold case. The five variants in the loop above must wait for a new STORE reading in both cases. The [comparison](retry.csv) keeps the difference from the original PCB visible in `same_as_reference`. Each run checks the expected path, ADC timestamps, eligibility and final frame delivery. A nonzero exit indicates a failed check. Run the reference controller suite in the simulation directory first.

## Interpretation

- The legacy series source reproduces the existing stress tests. The additional passive generator separates the open-circuit voltage shape from the short-circuit current shape. The calibration uses front times from the 30–90% voltage and 10–90% current crossings and the appropriate half-amplitude widths. The 42 Ω test adds 40 Ω at the port. Neither source includes a calibrated coupling network.
- The F1 dashed upper curve was digitized from [Vishay document 28737, page 6](https://www.vishay.com/docs/28737/nfr25.pdf#page=6). The equivalent power duration is the integrated instantaneous heat divided by the peak. Results outside the digitized 1 µs to 10 ms interval have blank rating fields. This is a repetitive pulse screen. No single-shot fusing integral is inferred.
- Channel power uses the synchronous product of channel current magnitude and positive drain-source voltage. The SOA ratios are comparisons with the 1, 10 and 100 µs fixed-width charts. They are not a pulse-width interpolation or an avalanche rating. The low-voltage rising line is excluded as an on-resistance boundary. The chart at 80 °C is marked as out of range at 85 °C. Thermal estimates use the maximum junction-to-case Cauer ladder of the IPD95R1K2P7 L3 model with a fixed case. The L1 circuit model and the fitted circuit are evaluated independently. The estimates omit capacitive switching loss, electrothermal feedback and hot spots.
- The unconditioned vendor run lacks the fitted model's initial gate forcing. Use the extra prebias cases for a matched initial condition. The line cases establish a powered state for 3 ms before the fault. Cold line cases begin at the fault. The long runs test recovery, separately from the fast transient stress tests.
- A local limiter is connected from a new U1 input node to CHARGE, in parallel with the whole current regulator. The positive current bypasses the set resistors. D2 is still between CHARGE and STORE. The source model does not separate SET and OUT. Resistance extrapolated from a test current and the diode temperature law are sensitivity parameters, not manufacturer impulse curves.
