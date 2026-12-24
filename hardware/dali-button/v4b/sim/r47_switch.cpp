#define DB4B_BUCK_LIBRARY
#include "buck_h100.cpp"

struct Energy {
    double input = 0, output = 0, bias = 0, seconds = 0;
    void accumulate(const Point& q, double loss, double dt) {
        input += q.vin * q.i_buck * dt + loss;
        output += q.out * (q.load + q.fb / rbot) * dt;
        bias += q.vin * quiescent * dt;
        seconds += dt;
    }
    void print() const {
        std::cout << "eff=" << output / input << ",eff_excl_iq=" << output / (input - bias)
                  << ",pin_mw=" << 1e3 * input / seconds << ",pout_mw=" << 1e3 * output / seconds;
    }
};

Point advance(Params& p, State& s, Energy* e, bool drive = false) {
    auto q = circuit(p, s);
    enable_state(p, s, q);
    double loss = schedule(p, s, q);
    q = circuit(p, s);
    if (drive) q.i_drive_load = s.drive / 2200.;
    if (e) e->accumulate(q, loss, p.dt);
    integrate(p, s, q, p.dt);
    return q;
}

void fixed(Params& p) {
    auto s = initial(p);
    Energy e;
    int start = -1;
    double initial_energy = 0.;
    for (long i = 0; i < std::lround(.08 / p.dt); ++i) {
        s.t = i * p.dt;
        if (s.t >= .004 && s.sw == Switch::Idle && s.current == 0.) {
            if (start < 0) {
                start = s.pulses;
                initial_energy = .5 * p.cout * s.out_cap * s.out_cap;
            } else if (s.pulses - start >= 20) {
                e.output += .5 * p.cout * s.out_cap * s.out_cap - initial_energy;
                e.print();
                std::cout << ",pulses=" << s.pulses - start << ",window_ms=" << e.seconds * 1e3 << "\n";
                return;
            }
        }
        advance(p, s, start >= 0 ? &e : nullptr);
    }
    throw std::runtime_error("missing complete PFM packets");
}

void replay(Params& p, double begin, double first, double last) {
    auto s = initial(p);
    Energy e;
    double end, level, load, store_tx = 0., store_min = 100., rail_min = 100.;
    int drive;
    long i = 0;
    while (std::cin >> end >> level >> drive >> load) {
        p.bus = level;
        p.load = p.step_load = load;
        for (long n = std::lround(end / p.dt); i < n; ++i) {
            s.t = i * p.dt;
            auto q = advance(p, s, s.t >= begin ? &e : nullptr, drive);
            if (s.t < begin) continue;
            if (i == std::lround(first / p.dt)) store_tx = q.vin;
            if (s.t >= first && s.t <= last) store_min = std::min(store_min, q.vin);
            rail_min = std::min(rail_min, q.out);
        }
    }
    if (s.t < last || !store_tx || s.restarts) throw std::runtime_error("incomplete replay or restart");
    e.print();
    std::cout << ",store_tx=" << store_tx << ",store_tx_min=" << store_min << ",rail_min=" << rail_min << "\n";
}

int main() {
    Params p{"fixed", 6., .0008, .08, 5e-9, 6.8e-6, 40e-6, 80e-6, 8e-6, 100e-12, 100e-9,
             .45, 1., 500e3, .001, .004, 0., .001988, 9.5, 6., .0008};
    if (!(std::cin >> p.mode >> p.dt >> p.inductance >> p.cout >> p.pfm_peak >> p.loss_scale)) return 2;
    std::cout << std::setprecision(10);
    if (p.mode == "fixed" && std::cin >> p.vin >> p.load) fixed(p);
    else {
        double begin, first, last;
        if (p.mode != "bus" || !(std::cin >> p.r47 >> p.iset >> begin >> first >> last)) return 2;
        replay(p, begin, first, last);
    }
}
