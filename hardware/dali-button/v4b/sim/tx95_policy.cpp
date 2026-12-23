#define DB4B_BUCK_LIBRARY
#include "buck_h100.cpp"
struct Progress { unsigned writes, commits, busy_until; };
extern "C" {
unsigned save_start_mv();
void save_request();
Progress save_step(uint32_t now, uint32_t sampled, uint16_t mv);
}

static Progress progress;
static unsigned stamp, sampled;
static uint16_t sensed;

void service(unsigned cadence, double voltage, double threshold) {
    if (stamp%cadence==0) {
        sampled=stamp;
        sensed=static_cast<uint16_t>(save_start_mv()+1000*(voltage-threshold));
    }
    progress=save_step(stamp,sampled,sensed);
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
    if (cadence) save_request();
    auto steps=std::lround(p.duration/p.dt);
    const auto interval=std::lround(.0005/p.dt);
    for (long k=0;k<steps;++k) {
        s.t=k*p.dt;
        stamp=std::lround(s.t*1e6);
        if (cadence && k%interval==0) {
            service(cadence,circuit(p,s).vin,threshold);
            if (progress.commits) break;
        }
        if (cadence) p.load=.0012+(stamp<progress.busy_until ? .0025 : 0.);
        advance_step(p,s,z,rise,fall,delay);
    }
    std::cout<<std::setprecision(8)<<z.since<<" "<<z.store_min<<" "<<z.store_max<<" "
        <<z.rail_min<<" "<<s.restarts<<" "<<progress.writes<<" "<<progress.commits<<" "<<stamp<<"\n";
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
