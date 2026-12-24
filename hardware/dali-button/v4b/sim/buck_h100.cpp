#include <algorithm>
#include <array>
#include <cmath>
#include <cstdlib>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <limits>
#include <string>

constexpr double rtop = 196000., rbot = 62000., reference = .800;
constexpr double nominal_out = reference * (1 + rtop / rbot);
constexpr double min_on = 80e-9, deadtime = 10e-9, refresh_time = 220e-9;
constexpr double rise_store = 5.44453, fall_store = 4.40011, run_delay = .060;
constexpr double soft_time = .004, quiescent = 22e-6, shutdown = 1e-6;
constexpr double iq_other = 65e-6;
constexpr double rs_bulk = .17, rs_cer = .015, rboot = 2., boot_leak = 1e-6;
constexpr double gate_charge = 2e-9, body_drop = .55, cdrive = 6e-6;
constexpr double rs_high = .125, rs_low = .068, rs_inductor = .26;
constexpr double current_limit = 2.5, c_comp = 7.6e-9, r_comp = 18000.;
constexpr double amp_gm = 40e-6, sense_gain = .2, slope_comp = .84;

enum class Switch { Idle, High, Low, Refresh, DeadBeforeLow, DeadBeforeHigh };

struct Params {
    std::string mode;
    double vin, load, duration, dt, inductance, cout, cbulk, ccer, cff, cboot;
    double pfm_peak, loss_scale, f, hysteresis, esr, soft_fixed, iset, bus, vstart, step_load;
    double r47 = 100.;
};

struct State {
    double store_bulk = 0., store_cer = 0., out_cap = 0., fb_diff = 0., current = 0.;
    double boot = 0., drive = 0., comp = 0., t = 0., clock = 0., mode_at = 0.;
    double run_at = -1., enabled_at = -1., cycle_at = 0.;
    Switch sw = Switch::Idle;
    bool enabled = false, ccm = false, supervisor = false;
    int pulses = 0, ccm_pulses = 0, refreshes = 0, restarts = 0;
};

struct Point {
    double vin, out, fb, sw, i_charge, i_buck, i_other, i_boot, load, i_drive, i_drive_load, i_bulk, i_cer;
};

struct Stats {
    double min_out = 1e3, max_out = -1e3, min_store = 1e3, max_store = -1e3;
    double min_boot = 1e3, max_boot = -1e3, min_fb = 1e3, max_fb = -1e3;
    double peak_l = 0., neg_l = 0., pin = 0., pout = 0., charge = 0., iin = 0., isum = 0.;
    double vout_sum = 0., vstore_sum = 0., high = 0., low = 0., idle = 0., window = 0.;
    double startup_3v = -1., min_start = 1e3, lost_rail = 0.;
    double peak_all = 0., out_all_max = 0., energy_first = 0., energy_last = 0.;
    double enabled_store_min = 1e3, enabled_rail_min = 1e3;
    int pulses = 0, ccm = 0, refreshes = 0;
};

bool stiff(const Params& p) { return p.mode == "fixed" || p.mode == "step" || p.mode == "ccm"; }

double limit(double x, double hi) { return std::clamp(x, 0., hi); }
double sat(double x) { return limit(x, 1.); }

constexpr double traffic_half = 1. / 2400;
constexpr double traffic_frame = 50 * traffic_half;
constexpr double traffic_period = traffic_frame + .0149;

bool traffic(const Params& p) { return p.mode == "traffic" || p.mode == "traffic_tx"; }
bool traffic_low(const State& s) {
    double phase = std::fmod(s.t, traffic_period);
    return phase < traffic_frame && int(phase / traffic_half) % 2 == 0;
}
bool own_event(const Params& p, const State& s) {
    return p.mode == "traffic_tx" && int(s.t / traffic_period) == 3;
}

double output_load(const Params& p, const State& s) {
    double target = p.load;
    if (p.mode == "step" && s.t > p.duration * .4 && s.t < p.duration * .7) target = p.step_load;
    if (p.mode == "bus" && s.t > p.duration * .35 && s.t < p.duration * .65) target = p.step_load;
    if (own_event(p,s)) target = p.step_load;
    return (target + 18e-6) * sat((s.out_cap - 1.5) / .4);
}

double charging(const Params& p, const State& s, double v) {
    double line = traffic(p) && traffic_low(s) ? .4 : p.bus;
    double loss = 3. + p.r47 * p.iset;
    return p.iset * sat((line - v - loss) / .30);
}

double rail(const Params& p, const State& s, double load) {
    return (s.out_cap + p.esr * (s.current - load + s.fb_diff / rbot)) / (1. + p.esr / rbot);
}

double switching_node(const State& s, double vin, double out) {
    if (s.sw == Switch::High) return vin - s.current * rs_high;
    if (s.sw == Switch::Low || s.sw == Switch::Refresh) return -s.current * rs_low;
    if (s.current > 0.) return -body_drop;
    if (s.current < 0.) return vin + body_drop;
    return out;
}

Point circuit(const Params& p, const State& s) {
    Point q{};
    q.load = output_load(p, s);
    q.out = rail(p, s, q.load);
    q.fb = q.out - s.fb_diff;
    q.vin = stiff(p) ? p.vin : (s.store_bulk / rs_bulk + s.store_cer / rs_cer) / (1 / rs_bulk + 1 / rs_cer);
    for (int pass = 0; pass < 3; ++pass) {
        q.sw = switching_node(s, q.vin, q.out);
        bool recharge = q.sw < .3 && q.vin > 2.5;
        q.i_boot = recharge ? std::max(0., (std::min(5., q.vin) - .3 - s.boot) / rboot) : 0.;
        q.i_drive = stiff(p) ? 0. : limit((std::min(5., std::max(0.,q.vin-.15))-s.drive)*.01,.025);
        q.i_drive_load = own_event(p,s) && traffic_low(s) ? s.drive/2200. : 0.;
        q.i_other = stiff(p) ? 0. : iq_other * sat(q.vin / 2.) + q.vin/1.1e6 + q.vin/517e3 + q.i_drive;
        double hs = (s.sw == Switch::High || (s.sw != Switch::Low && s.sw != Switch::Refresh && s.current < 0.))
                    ? s.current : 0.;
        q.i_buck = (s.enabled ? quiescent : shutdown) + hs + q.i_boot;
        q.i_charge = stiff(p) ? 0. : charging(p, s, q.vin);
        if (!stiff(p)) q.vin = (s.store_bulk/rs_bulk+s.store_cer/rs_cer+q.i_charge-q.i_buck-q.i_other)
                               /(1./rs_bulk+1./rs_cer);
    }
    q.i_bulk = stiff(p) ? 0. : (q.vin-s.store_bulk)/rs_bulk;
    q.i_cer = stiff(p) ? 0. : (q.vin-s.store_cer)/rs_cer;
    return q;
}

void set_mode(State& s, Switch mode) {
    s.sw = mode;
    s.mode_at = s.t;
}

void enable_state(const Params& p, State& s, const Point& q, double rise = rise_store,
                  double fall = fall_store, double delay = run_delay) {
    if (stiff(p)) return;
    if (s.supervisor && q.vin < fall) {
        s.supervisor = false;
        s.enabled = false;
        s.enabled_at = -1.;
        set_mode(s, Switch::Idle);
        ++s.restarts;
        s.comp = 0.;
    }
    if (!s.supervisor && q.vin >= rise) {
        s.supervisor = true;
        s.run_at = s.t;
    }
    if (s.supervisor && !s.enabled && s.t >= s.run_at + delay && q.vin >= 3.8) {
        s.enabled = true;
        s.enabled_at = s.t;
    }
}

double ss_frac(const State& s) {
    return s.enabled ? sat((s.t - s.enabled_at) / soft_time) : 0.;
}

double peak_request(const Params& p, const State& s, const Point& q) {
    double ss = ss_frac(s);
    double error = reference * ss - q.fb;
    double peak_floor = p.soft_fixed ? p.pfm_peak : std::max(.08, p.pfm_peak * ss);
    double comp_i = (s.comp + r_comp * amp_gm * error) / sense_gain;
    return std::clamp(peak_floor + comp_i, peak_floor, current_limit);
}

double switching_loss(const Params& p, const Point& q, double peak) {
    return p.loss_scale * (.10e-6 + .07e-6 * std::pow(q.vin / 12., 2) + .5 * q.vin * peak * 12e-9);
}

double schedule(const Params& p, State& s, const Point& q) {
    double target = peak_request(p, s, q);
    double requested = reference * ss_frac(s) - q.fb;
    bool clock = s.t + p.dt*.1 >= s.clock;
    if (clock) {
        s.cycle_at = s.t;
        s.clock = s.t + 1. / p.f;
    }
    if (!s.enabled) return 0.;
    if (s.sw == Switch::High && s.t-s.mode_at >= min_on) {
        double duty = std::clamp(q.out / std::max(q.vin, .1), 0., .99);
        double slope = s.ccm ? slope_comp / sense_gain * (duty-(s.t-s.mode_at)*p.f) : 0.;
        if (s.current >= std::min(current_limit, target + slope) || (clock && duty < .95))
            set_mode(s, Switch::DeadBeforeLow);
    }
    if (s.sw == Switch::DeadBeforeLow && s.t-s.mode_at >= deadtime)
        set_mode(s, s.current > 0. ? Switch::Low : Switch::Idle);
    if (s.sw == Switch::Low && s.current <= 0.) set_mode(s, Switch::Idle);
    if (s.sw == Switch::Refresh && s.t-s.mode_at >= refresh_time) set_mode(s, Switch::Idle);
    if ((s.sw == Switch::Idle || s.sw == Switch::Low) && clock && s.boot < 2.3) {
        set_mode(s, Switch::Refresh);
        ++s.refreshes;
    } else if ((s.sw == Switch::Idle || s.sw == Switch::Low) && clock &&
               (requested >= p.hysteresis || s.comp > .01) && s.boot > 2.3) {
        s.ccm = s.current > .02;
        set_mode(s, Switch::DeadBeforeHigh);
    }
    if (s.sw == Switch::DeadBeforeHigh && s.t-s.mode_at >= deadtime) {
        set_mode(s, Switch::High);
        ++s.pulses;
        s.ccm_pulses += s.ccm;
        s.boot -= gate_charge/p.cboot;
        double loss = switching_loss(p, q, target);
        if (!stiff(p)) s.store_cer -= loss / (std::max(q.vin, 1.) * p.ccer);
        return loss;
    }
    return 0.;
}

void integrate(const Params& p, State& s, const Point& q, double dt) {
    s.out_cap += dt*(s.current-q.load-q.fb/rbot)/p.cout;
    s.fb_diff += dt*(q.fb/rbot-s.fb_diff/rtop)/p.cff;
    double derivative = (q.sw-q.out-s.current*rs_inductor)/p.inductance;
    double next_i = s.current + dt*derivative;
    if (s.sw == Switch::Idle || s.sw == Switch::DeadBeforeLow || s.sw == Switch::DeadBeforeHigh) {
        if (s.current*next_i <= 0.) next_i = 0.;
    }
    if (s.sw == Switch::Low && next_i < 0.) next_i = 0.;
    s.current = next_i;
    s.store_bulk += dt*q.i_bulk/p.cbulk;
    s.store_cer += dt*q.i_cer/p.ccer;
    s.drive += dt*(q.i_drive-q.i_drive_load)/cdrive;
    s.boot = std::clamp(s.boot+dt*(q.i_boot-boot_leak)/p.cboot,0.,5.5);
    double error = reference*ss_frac(s)-q.fb;
    s.comp = limit(s.comp+dt*amp_gm*error/c_comp,.41);
}

void observe(const Params& p, const State& s, const Point& q, Stats& z, double loss, double dt,
             int before_p, int before_c, int before_r) {
    z.peak_all = std::max(z.peak_all,s.current);
    z.out_all_max = std::max(z.out_all_max,q.out);
    if (s.enabled) {
        z.enabled_store_min = std::min(z.enabled_store_min,q.vin);
        if (z.startup_3v >= 0.) z.enabled_rail_min = std::min(z.enabled_rail_min,q.out);
    }
    if (s.enabled && z.min_start > q.vin && (z.startup_3v < 0. || s.t < z.startup_3v+.002))
        z.min_start = q.vin;
    if (z.startup_3v < 0. && q.out >= 3.) z.startup_3v = s.t;
    z.charge += q.vin*q.i_charge*dt;
    double start = (traffic(p) || p.mode=="step" || p.mode=="bus") ? .15 : .6;
    if (s.t < p.duration*start) return;
    double energy = .5*p.cout*s.out_cap*s.out_cap;
    if (z.window==0.) z.energy_first = energy;
    z.energy_last = energy;
    z.window += dt;
    z.min_out = std::min(z.min_out,q.out); z.max_out = std::max(z.max_out,q.out);
    z.min_store = std::min(z.min_store,q.vin); z.max_store = std::max(z.max_store,q.vin);
    z.min_boot = std::min(z.min_boot,s.boot); z.max_boot = std::max(z.max_boot,s.boot);
    z.min_fb = std::min(z.min_fb,q.fb); z.max_fb = std::max(z.max_fb,q.fb);
    z.peak_l = std::max(z.peak_l,s.current); z.neg_l = std::min(z.neg_l,s.current);
    z.pin += q.vin*q.i_buck*dt + loss; z.pout += q.out*(q.load+q.fb/rbot)*dt;
    z.iin += q.i_buck*dt + loss/std::max(1.,q.vin); z.isum += s.current*s.current*dt;
    z.vout_sum += q.out*dt; z.vstore_sum += q.vin*dt;
    z.high += s.sw==Switch::High ? dt : 0.; z.low += s.sw==Switch::Low ? dt : 0.;
    z.idle += s.sw==Switch::Idle ? dt : 0.;
    z.pulses += s.pulses-before_p; z.ccm += s.ccm_pulses-before_c;
    z.refreshes += s.refreshes-before_r;
    z.lost_rail += q.out<3. ? dt : 0.;
}

State initial(const Params& p) {
    State s;
    double v0 = stiff(p) ? p.vin : (p.mode == "cold" ? 0. : p.vstart);
    s.store_bulk = s.store_cer = v0;
    s.drive = std::min(5.,std::max(0.,v0-.15));
    s.boot = std::max(0., std::min(5.,v0)-.3);
    if (stiff(p) || p.mode == "bus" || p.mode == "residual" || traffic(p)) {
        s.enabled = s.supervisor = true;
        s.enabled_at = -soft_time;
        s.out_cap = nominal_out;
        s.fb_diff = nominal_out-reference;
    }
    if (p.mode == "start") {
        s.supervisor = true;
        s.run_at = -run_delay;
    }
    return s;
}

void report(const Params& p, const State& s, const Stats& z) {
    auto w = z.window;
    Point q = circuit(p,s);
    std::cout << std::setprecision(10)
        << "vout_mean=" << z.vout_sum/w << ",vout_min=" << z.min_out << ",vout_max=" << z.max_out
        << ",store_mean=" << z.vstore_sum/w << ",store_min=" << z.min_store << ",store_max=" << z.max_store
        << ",boot_min=" << z.min_boot << ",boot_max=" << z.max_boot
        << ",fb_min=" << z.min_fb << ",fb_max=" << z.max_fb
        << ",peak_l_a=" << z.peak_l << ",negative_l_a=" << z.neg_l << ",rms_l_a=" << std::sqrt(z.isum/w)
        << ",pin_w=" << z.pin/w << ",pout_w=" << z.pout/w << ",iin_a=" << z.iin/w
        << ",efficiency=" << (z.pin>0. ? (z.pout+z.energy_last-z.energy_first)/z.pin : 0.)
        << ",peak_l_all_a=" << z.peak_all << ",out_all_max=" << z.out_all_max
        << ",enabled_store_min=" << z.enabled_store_min << ",enabled_rail_min=" << z.enabled_rail_min
        << ",pulses=" << z.pulses << ",pulse_hz=" << z.pulses/w << ",ccm_pulses=" << z.ccm
        << ",bootstrap_refreshes=" << z.refreshes << ",hs_time=" << z.high << ",ls_time=" << z.low
        << ",idle_time=" << z.idle << ",charge_in_j=" << z.charge << ",startup_3v_s=" << z.startup_3v
        << ",startup_store_min=" << z.min_start << ",restarts=" << s.restarts << ",lost_rail_s=" << z.lost_rail
        << ",vout_final=" << q.out << ",store_final=" << q.vin << "\n";
}

#ifndef DB4B_BUCK_LIBRARY
int main(int argc, char** argv) {
    if (argc != 22 && argc != 23) return 2;
    Params p{argv[1],std::atof(argv[2]),std::atof(argv[3]),std::atof(argv[4]),std::atof(argv[5]),
        std::atof(argv[6]),std::atof(argv[7]),std::atof(argv[8]),std::atof(argv[9]),std::atof(argv[10]),
        std::atof(argv[11]),std::atof(argv[12]),std::atof(argv[13]),std::atof(argv[14]),std::atof(argv[15]),
        std::atof(argv[16]),std::atof(argv[17]),std::atof(argv[18]),std::atof(argv[19]),std::atof(argv[20]),std::atof(argv[21])};
    State s=initial(p); Stats z;
    std::ofstream trace;
    if (argc==23) { trace.open(argv[22]); trace << "s,store,out,fb,il,sw,boot,buck_a,mode\n"; }
    const long n=std::lround(p.duration/p.dt), stride=std::max(1L, std::lround(.1e-6/p.dt));
    auto prior_mode = s.sw;
    for (long k=0;k<n;++k) {
        s.t=k*p.dt;
        Point q=circuit(p,s);
        enable_state(p,s,q);
        int pn=s.pulses, cn=s.ccm_pulses, rn=s.refreshes;
        double loss=schedule(p,s,q);
        q=circuit(p,s);
        observe(p,s,q,z,loss,p.dt,pn,cn,rn);
        if (trace && (k%stride==0 || prior_mode!=s.sw)) trace << s.t << ',' << q.vin << ',' << q.out << ',' << q.fb << ','
          << s.current << ',' << q.sw << ',' << s.boot << ',' << q.i_buck << ',' << int(s.sw) << '\n';
        prior_mode = s.sw;
        integrate(p,s,q,p.dt);
    }
    report(p,s,z);
}
#endif
