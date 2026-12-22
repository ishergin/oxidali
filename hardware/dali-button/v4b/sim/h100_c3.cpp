#define DB4B_BUCK_LIBRARY
#include "buck_h100.cpp"

struct Case {
    double rise, fall, wait, offset, line;
    bool weak, heavy;
};

double level(const Case& x,double elapsed) {
    if (x.offset<0) return x.line;
    constexpr unsigned word=0x1a55a80;
    double phase=std::fmod(elapsed+x.offset,50./2400+(x.heavy?.0149:.017));
    unsigned index=unsigned(phase*2400.);
    if (index>=50) return x.line;
    bool bit=word&(1u<<(24-index/2));
    return bit!=(index%2!=0) ? .4 : x.line;
}

Params model(const Case& x,double dt) {
    return Params{"delayed",0.,x.heavy?.001:.0008,.010,dt,6.8e-6,x.weak?53e-6:34e-6,
              x.weak?80e-6:100e-6,x.weak?7.3e-6:14.6e-6,100e-12,100e-9,.45,
              x.weak?2.:1.,500e3,.001,.004,0.,.00195732107,x.line,x.rise,.0015};
}

struct Charge {
    double voltage=0.,time=0.,crossing=-1.;
};

Charge precharge(Params& p,const Case& x,bool cold) {
    Charge c{cold?0.:x.rise,0.,cold?-1.:0.};
    double cap=p.cbulk+p.ccer;
    while (c.time<1.0 && (c.crossing<0 || c.time-c.crossing<x.wait-1e-12)) {
        double dt=c.crossing<0?5e-6:std::min(5e-6,c.crossing+x.wait-c.time);
        p.bus=level(x,c.time);
        double loss=(iq_other+shutdown)*sat(c.voltage/2.)+c.voltage*(1./1.1e6+1./517e3);
        double charge=charging(p,State{},c.voltage)-loss;
        c.voltage+=dt*charge/(cap+(cold && c.voltage<5.15?cdrive:0.));
        c.time+=dt;
        if (c.voltage>=x.rise && c.crossing<0) c.crossing=c.time;
        if (c.voltage<x.rise-.005*(11.+1./3.)) c.crossing=-1.;
    }
    return c;
}

struct Result {
    double ready=-1.,minimum=20.,final=0.;
    int dropped=0;
};

Result simulate(Params& p,const Case& x,const Charge& c) {
    p.vstart=c.voltage;
    State s=initial(p);
    s.supervisor=true;
    Result z;
    const int total=int(std::round(p.duration/p.dt));
    for (int i=0;i<total;++i) {
        s.t=i*p.dt;
        p.bus=level(x,s.t+c.time);
        auto q=circuit(p,s);
        enable_state(p,s,q,x.rise,x.fall,0.);
        schedule(p,s,q);
        q=circuit(p,s);
        z.minimum=std::min(z.minimum,q.vin);
        if (q.out>=3. && z.ready<0) z.ready=c.time+s.t;
        z.final=q.out;
        if (s.restarts) {z.dropped=1;break;}
        integrate(p,s,q,p.dt);
    }
    return z;
}

int main() {
    Case x;
    bool cold;
    double ns;
    while (std::cin>>x.rise>>x.fall>>x.wait>>x.offset>>x.line>>x.weak>>x.heavy>>cold>>ns) {
        Params p=model(x,ns*1e-9);
        const auto c=precharge(p,x,cold);
        if (c.crossing<0 || c.time>=1.) return 3;
        const auto z=simulate(p,x,c);
        std::cout<<std::setprecision(9)<<c.crossing*1e3<<" "<<c.voltage<<" "<<z.ready*1e3<<" "
            <<z.minimum<<" "<<z.dropped<<" "<<z.final<<"\n";
    }
}
