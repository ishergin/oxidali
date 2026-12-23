#define DB4B_BUCK_LIBRARY
#include "buck_h100.cpp"
extern "C" {
#include "nv.h"
}
#include <cassert>

static std::array<std::array<uint32_t,NV_BANK_WORDS>,NV_BANKS> cells;
static NvStore journal;
static unsigned busy_until, stamp, consumed, sampled;
static unsigned address;
static uint32_t proposed;
static uint16_t sensed;

bool nv_port_init() { return true; }
uint32_t nv_port_read(NvBank bank, unsigned i) { return cells.at(bank).at(i); }
bool nv_port_begin(unsigned index, uint32_t value) {
    assert(stamp >= busy_until);
    address=index;
    proposed=value;
    busy_until=stamp+7880;
    consumed=sampled;
    return true;
}

NvIo nv_port_poll() {
    if (stamp < busy_until) return NV_IO_BUSY;
    cells.at(NV_WRITE_BANK).at(address)=proposed;
    return NV_IO_DONE;
}

void request_save() {
    for (auto& bank : cells) bank.fill(0xaaaaaaaa);
    if (!nv_boot(&journal)) std::abort();
    std::array<uint32_t,BUTTON_VARIABLE_WORDS> changed;
    changed.fill(7);
    nv_request(&journal,NV_VARIABLES,changed.data(),0,true);
}

void service(unsigned cadence, double voltage, double threshold) {
    if (stamp%cadence==0) {
        sampled=stamp;
        sensed=static_cast<uint16_t>(NV_START_MV+1000*(voltage-threshold));
    }
    bool ready=consumed!=sampled && nv_power_ready(true,sensed,stamp-sampled);
    nv_service(&journal,stamp,ready);
}

struct Limits {
    double store_min=20, store_max=0, rail_min=20, since=0;
};

void advance_step(Params& p, State& s, Limits& z, double rise, double fall, double delay) {
    Point q=circuit(p,s);
    enable_state(p,s,q,rise,fall,delay);
    schedule(p,s,q);
    q=circuit(p,s);
    if (s.enabled) {
        if (!z.since) z.since=q.vin;
        z.store_min=std::min(z.store_min,q.vin);
        z.store_max=std::max(z.store_max,q.vin);
        z.rail_min=std::min(z.rail_min,q.out);
    }
    integrate(p,s,q,p.dt);
}

void run(Params p, unsigned cadence, double threshold, double rise, double fall, double delay) {
    State s=initial(p);
    Limits z;
    if (cadence) request_save();
    auto steps=std::lround(p.duration/p.dt);
    const auto interval=std::lround(.0005/p.dt);
    for (long k=0;k<steps;++k) {
        s.t=k*p.dt;
        stamp=std::lround(s.t*1e6);
        if (cadence && k%interval==0) {
            service(cadence,circuit(p,s).vin,threshold);
            if (journal.commits) break;
        }
        if (cadence) p.load=.0012+(stamp<busy_until ? .0025 : 0.);
        advance_step(p,s,z,rise,fall,delay);
    }
    std::cout<<std::setprecision(8)<<z.since<<" "<<z.store_min<<" "<<z.store_max<<" "
        <<z.rail_min<<" "<<s.restarts<<" "<<journal.writes<<" "<<journal.commits<<" "<<stamp<<"\n";
}

int main(int argc,char** argv) {
    if (argc!=7) return 2;
    unsigned cadence=std::atoi(argv[1]);
    double rise=std::atof(argv[3]), fall=std::atof(argv[4]), delay=std::atof(argv[5]);
    Params p{cadence?"residual":"delayed",0.,.0006,cadence?.405:delay+.035,std::atof(argv[6]),
             6.8e-6,53e-6,80e-6,7.3e-6,100e-12,100e-9,.45,2.,500e3,.001,.004,0.,
             .00198814967,9.5,cadence?6.15:rise,.0015};
    run(p,cadence,std::atof(argv[2]),rise,fall,delay);
}
