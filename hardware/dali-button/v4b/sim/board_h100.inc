.model brd d(is=8.77e-9 n=1.545 rs=0.0405 ikf=9.77e-3 isr={7.18e-7*brk} nr=6 jtun={7.21e-7*brk} ntun=1e5 keg=3.98e4 xtitun=0 eg=1.11 xti=3 cjo={cbr*0.685} vj=0.6 m=0.34 bv=1100 ibv=0.6 nbv=175 tbv1=-0.55 tnom=25)
.model d4148 d(is=3.98e-9 n=2.185 rs=0.803 ikf=0.372 eg=1.094 xti=3.06 jtun=8.98e-7 ntun=1e5 keg=4.28e4 xtitun=0 bv=100 ibv=1m nbv=1 cjo=1.99p vj=0.81 m=0.056 tt=23n tnom=25)
.model bav170 d(is=3.16e-13 n=1.369 rs=0.554 eg=1.133 xti=2.92 isr=3.13e-12 nr=3.45 cjo=1.9p vj=1.38 m=0.358 tt=1.12u tnom=25)
.model bat54 d(is={isbat} n=1.035 rs=1.188 trs1=2.38e-3 eg=0.62 xti=0.22 jtun={10.9*isbat} ntun=2671 keg=2291 xtitun=0 cjo=17.4p vj=0.334 m=0.405 tnom=25)
.model pmeg d(is={pmegis} n=1.052 rs=0.0965 trs1=6.07e-3 eg=0.598 xti=5 jtun={2.34*pmegis} ntun=822 keg=861 xtitun=0 cjo=129p vj=0.34 m=0.461 tnom=25)
.model z10 d(is=1.5e-14 n=1 rs=15 eg=1.11 xti=3 bv={vz10-0.075} ibv=5m nbv=0.97 tbv1={-5.36e-4*vz10} jtun={zleak*1.0358e-9} ntun=51.77 keg=31.02 xtitun=0 tnom=25)
.model z24 d(is=1.5e-14 n=1 rs=15 eg=1.11 xti=3 bv={vz24-0.075} ibv=5m nbv=8.757 tbv1={-6.18e-4*vz24} jtun={zleak*2.639e-10} ntun=124.55 keg=76.59 xtitun=0 tnom=25)
.model z27 d(is=1.5e-14 n=1 rs=15 eg=1.11 xti=3 bv={vz27-0.075} ibv=5m nbv=10.7 tbv1={-6.08e-4*vz27} jtun={zleak*2.928e-10} ntun=140.12 keg=85.82 xtitun=0 tnom=25)
.model tvs d(is=5e-12 n=1.2 rs={rtvs} eg=1.11 xti=3 bv={bvt-0.592} ibv=1m nbv=2 tbv1={-6e-4*bvt} jtun={tvsleak*1.771e-09} ntun=169.53 keg=105.81 xtitun=0 cjo={ctvs} vj=0.7 m=0.324 tnom=25)
.model tvs24 d(is=5e-12 n=1.2 rs=0.42 eg=1.11 xti=3 bv={bvt24-0.592} ibv=1m nbv=2 tbv1={-6e-4*bvt24} jtun={tvsleak*1.809e-09} ntun=145.46 keg=90.72 xtitun=0 cjo=575p vj=0.7 m=0.331 tnom=25)
.model qn npn(is=2.30e-14 nf=1.02 bf={bfq} ne=2 ise=2.9e-13 ikf=0.102 nkf=0.731 vaf=600 br=4 nr=1.003 nc=2 isc=1e-12 ikr=2.39e-3 rb=2.45 re=0.397 rc=0.2 cje=7.17p vje=0.5 mje=0.258 cjc=3.28p vjc=0.5 mjc=0.223 fc=0.906 tf=1.59n xtf=6.96 itf=0.399 vtf=19.8 tr=62n xti=3 eg=0.929 xtb=0.843 tnom=25)
.model qlim npn(is=3.40e-14 nf=1.02 bf={bfq*0.52} ne=2 ise=2.9e-13 ikf=0.102 nkf=0.731 vaf=600 br=4 nr=1.003 nc=2 isc=1e-12 ikr=2.39e-3 rb=2.45 re=0.397 rc=0.2 cje=29.9p vje=0.5 mje=0.258 cjc=15.8p vjc=0.5 mjc=0.223 fc=0.906 tf=0.530n xtf=6.96 itf=0.399 vtf=19.8 tr=62n xti=3 eg=0.929 xtb=0.843 tnom=25)
.subckt ssm3k341r d g s w=1u vth=1.94 ron=36m cs=1
.param n0=2.821 tn=8.70e-4 th=0.609 fs=0.1763 bex=1.838 tc1=-2.004e-3 tc2=-5.30e-6
.param phi={2*n0*8.617333e-5*298.15} rsx={ron*fs} rch={ron*(1-fs)} vgi={4.5-3*rsx} vdi={3*rch}
.param v0a={vth-0.5}
.param s1a={ln(1+exp((vgi-v0a)/phi))} s2a={ln(1+exp((vgi-v0a-vdi)/phi))}
.param ka={3*(1+th*phi*(s1a+s2a)/2)/(phi*phi/2*(s1a*s1a-s2a*s2a))}
.param v0b={vth-phi*ln(exp(sqrt(2e-4/(ka*phi*phi)))-1)}
.param s1b={ln(1+exp((vgi-v0b)/phi))} s2b={ln(1+exp((vgi-v0b-vdi)/phi))}
.param kb={3*(1+th*phi*(s1b+s2b)/2)/(phi*phi/2*(s1b*s1b-s2b*s2b))}
.param v0c={vth-phi*ln(exp(sqrt(2e-4/(kb*phi*phi)))-1)}
.param s1c={ln(1+exp((vgi-v0c)/phi))} s2c={ln(1+exp((vgi-v0c-vdi)/phi))}
.param kc={3*(1+th*phi*(s1c+s2c)/2)/(phi*phi/2*(s1c*s1c-s2c*s2c))}
.param v0d={vth-phi*ln(exp(sqrt(2e-4/(kc*phi*phi)))-1)}
.param s1d={ln(1+exp((vgi-v0d)/phi))} s2d={ln(1+exp((vgi-v0d-vdi)/phi))}
.param kd={3*(1+th*phi*(s1d+s2d)/2)/(phi*phi/2*(s1d*s1d-s2d*s2d))}
.param v0e={vth-phi*ln(exp(sqrt(2e-4/(kd*phi*phi)))-1)}
.param s1e={ln(1+exp((vgi-v0e)/phi))} s2e={ln(1+exp((vgi-v0e-vdi)/phi))}
.param kk={w/1u*3*(1+th*phi*(s1e+s2e)/2)/(phi*phi/2*(s1e*s1e-s2e*s2e))}
.param vt0={v0e}
.func ssmsp(x) {x>30 ? x : (x<-30 ? exp(x) : ln(1+exp(x)))}
.func ssmphi() {2*n0*(1+tn*(temper-25))*8.617333e-5*(temper+273.15)}
.func ssmvt() {vt0+tc1*(temper-25)+tc2*(temper-25)*(temper-25)}
.func ssmqgd(v) {5.04p*v+108.1p*(v-0.586*ssmsp((v+0.342)/0.586))+115.2p*(v-1.70*ssmsp((v+0.658)/1.70))+59.3p*(v-6.13*ssmsp((v-11.33)/6.13))}
.func ssmqds(v) {66.6p*v+600p*(v-2.032*ssmsp((v+2.85)/2.032))+387.9p*(v-13.89*ssmsp(v/13.89))+60.44p*(v-2.084*ssmsp((v-27.9)/2.084))}
Bch d si I={kk}*pow((temper+273.15)/298.15,-bex)*ssmphi()*ssmphi()/2*(ssmsp((v(g,si)-ssmvt())/ssmphi())**2-ssmsp((v(g,si)-ssmvt()-v(d,si))/ssmphi())**2)/(1+th*ssmphi()*(ssmsp((v(g,si)-ssmvt())/ssmphi())+ssmsp((v(g,si)-ssmvt()-v(d,si))/ssmphi()))/2)
Rsrc si s {rsx}
Cgs g s {540p*cs}
Cgd d g q='cs*(ssmqgd(v(d,g))+295.5p)'
Cds d s q='cs*(ssmqds(v(d,s))+5713p)'
Dbody s d ssmbody
.model ssmbody d(is=2.72e-11 n=1.193 rs=9.95m eg=1.195 xti=0.77 trs1=2.77e-3 bv=66 ibv=10m tnom=25)
.ends ssm3k341r
.subckt ipd95r1k2p7 d g s vth=3.0 ron=1.03 w=1 bv=951 rav=40 ilk=1 igs=0 cs=1 vgi0=0 gd=1
.param kch=8.7483 n0=3.3233 tn=-0.0037181 bex=1.79 tc1=-0.0054344
.param ra1=0.0051458 ra2=1.887e-06 vc0=10.88 cv1=-0.0018121 cv2=1.9872e-05 be=1.4066
.param tbv=9.976e-4
.param phi0={2*n0*8.617333e-5*298.15} kw={kch*w}
.param vt0={vth-phi0*ln(exp(sqrt(2*0.14e-3/(kw*phi0*phi0)))-1)}
.param bq={kw*(10-vt0)} vdc={(bq-sqrt(bq*bq-2*kw*2.7))/kw} vdr={max(2.7*ron-vdc,0.135*ron)}
.param r00={vdr/2.7}
.param r01={vdr/2.7*pow(1-min(pow(2.7*r00/vc0,be),0.95),1/be)}
.param r02={vdr/2.7*pow(1-min(pow(2.7*r01/vc0,be),0.95),1/be)}
.param r03={vdr/2.7*pow(1-min(pow(2.7*r02/vc0,be),0.95),1/be)}
.param r04={vdr/2.7*pow(1-min(pow(2.7*r03/vc0,be),0.95),1/be)}
.param r05={vdr/2.7*pow(1-min(pow(2.7*r04/vc0,be),0.95),1/be)}
.param r06={vdr/2.7*pow(1-min(pow(2.7*r05/vc0,be),0.95),1/be)}
.param r07={vdr/2.7*pow(1-min(pow(2.7*r06/vc0,be),0.95),1/be)}
.param r0={vdr/2.7*pow(1-min(pow(2.7*r07/vc0,be),0.95),1/be)}
.param avs={1e-3*rav/ln(2)}
.func q2sp(x) {x>30 ? x : (x<-30 ? exp(x) : ln(1+exp(x)))}
.func q2dt() {temper-25}
.func q2phi() {2*n0*(1+tn*q2dt())*8.617333e-5*(temper+273.15)}
.func q2vt() {vt0+tc1*q2dt()}
.func q2k() {kw*pow((temper+273.15)/298.15,-bex)}
.func q2r0() {r0*exp(ra1*q2dt()+ra2*q2dt()*q2dt())}
.func q2vc() {vc0*exp(cv1*q2dt()+cv2*q2dt()*q2dt())}
.func q2bv() {bv*(1+tbv*q2dt())}
.func q2ilk() {ilk*10u*pow((temper+273.15)/423.15,1.5)*exp(-6498*(1/(temper+273.15)-1/423.15))}
.func q2qgd(v) {5.875p*v+728.4p*(v-0.5073*q2sp((v-2.649)/0.5073))+89.88p*(v-1.957*q2sp((v-6.997)/1.957))-5.395p*(v-183.3*q2sp((v-643.9)/183.3))}
.func q2qds(v) {4.283p*v+8283p*(v-4.152*q2sp((v+1.516)/4.152))+585.7p*(v-5.631*q2sp((v-11.5)/5.631))+682.8p*(v-0.1583*q2sp((v-19.21)/0.1583))+71.78p*(v-0.4754*q2sp((v-19.06)/0.4754))+62.7p*(v-14.72*q2sp((v-21.38)/14.72))+12.28p*(v-154.1*q2sp((v-47.83)/154.1))}
Rg g gi 1
Bdr d di I=v(d,di)/q2r0()/pow(1+pow(abs(v(d,di))/q2vc()+1e-30,be),1/be)
Vch di dc 0
Rdis d di 1meg
Bch dc s I=q2k()*q2phi()*q2phi()/2*(q2sp((v(gi,s)-q2vt())/q2phi())**2-q2sp((v(gi,s)-q2vt()-v(dc,s))/q2phi())**2)
Cgs gi s {476.4p*cs}
Bpre s gi I={vgi0/(vgi0+1e-12)}*({vgi0}-v(gi,s))*max(0,1-time*{1/30n})
Cgd d gi q='gd*cs*(q2qgd(v(d,gi))-22.204p)'
Cds d s q='cs*(q2qds(v(d,s))+32324p)'
Dbody s d dq2body
.model dq2body d(is=2.951e-13 n=1.0829 rs=0.02739 eg=1.1152 xti=2.922 trs1=0.001825 tt=1.40u cjo=0 tnom=25)
Bav d s I=avs/rav*q2sp((v(d,s)-q2bv())/avs)
Blk d s I=q2ilk()*(1-exp(-max(v(d,s),0)/20))
Bgl gi s I=igs*v(gi,s)/20
.ends ipd95r1k2p7
.func ltfrac(h) {min(1,max(0,pwl(h,0,0,0.2,0.0444,0.4,0.0528,0.6,0.0619,0.8,0.0737,1.0,0.0884,1.1,0.103,1.15,0.1345,1.2,0.2139,1.25,0.3374,1.3,0.4865,1.35,0.6497,1.4,0.8213,1.42,0.8916,1.44,0.9626,1.45,0.9952,1.46,1)))}
.func ltshift(t) {-1.479m*(t-25)-1.611u*(t-25)*(t-25)}
.func tlvhys(t) {1m*pwl(t,-40,3.4,25,5.1,85,7.2,125,7.4)}
.func zljesr(t) {min(0.73,max(0.17,pwl(t,-20,0.73,-10,0.51,20,0.17,105,0.17)))}
Lin pa pl 1u
Rlin pa pl 200
Rf pl pfr {rf}
Ltrk pfr pf {ltrk}
Vif pf daf 0
Vimov daf mvx 0
Bmov mvx pb I=sgn(v(mvx,pb))*1m*(pwr(abs(v(mvx,pb))/({vmov}*(1+{tcmov}*(temper-25))),{nmov})+{kmov}*pwr(abs(v(mvx,pb))/({vmov}*(1+{tcmov}*(temper-25))),{bmov}))/(1+{kmov})/(1+1m/({imov}*(1+{kmov}))*(pwr(abs(v(mvx,pb))/({vmov}*(1+{tcmov}*(temper-25))),{nmov}-{hmov})+{kmov}*pwr(abs(v(mvx,pb))/({vmov}*(1+{tcmov}*(temper-25))),{bmov}-{hmov})))
Rmvs mvx pb 1g
Rmov daf pb 500meg
Cmov daf pb {cmov}
Dbr1 daf rect brd
Dbr2 pb rect brd
Dbr3 brm daf brd
Dbr4 brm pb brd
Vih 0 qd 0
Xq2 qd hvg src ipd95r1k2p7 vth={vthh} ron={rdr} w={isat/9.6} ilk={q2ilk} cs={q2cs} igs={q2igs} vgi0={vcb0} gd={q2gd}
Rs src brm {rs}
Rstr rect hx {rstr}
Db hx hvb d4148
Cb hvb brm {cb} ic={vcb0}
Dz brm hvb z10
Rg hvb hvg {rg}
Igl hvg brm {igl}
Rb3 src b3 100
Vic3 hvg c3 0
Vic4 hvg c4 0
Qlim c3 b3 brm qlim
Bcb3 c3 b3 I={icb}*pow(2,(temper-25)/10)*(1-exp(-max(v(c3,b3),0)/0.25))
Rdet rect hy {rdet}
Dzd hz hy z24
Ds hz b4 d4148
Rbe b4 brm {rbe}
Cbe b4 brm {cbe}
Qov c4 b4 brm qlim
Bcb4 c4 b4 I={icb}*pow(2,(temper-25)/10)*(1-exp(-max(v(c4,b4),0)/0.25))
Vic5 hvb c5 0
Qhold c5 b4 brm qlim
Bcb5 c5 b4 I={icb}*pow(2,(temper-25)/10)*(1-exp(-max(v(c5,b4),0)/0.25))
Vit rect tx0 0
Ltvs tx0 tx {ltvs}
Dt1 tx tm tvs
Dt2 0 tm tvs
C1 rect 0 220p
Viq rect qx 0
Xq1 qx g 0 ssm3k341r w={q1w} vth={vth} ron={q1ron} cs={cs}
Cgs g 0 {c33} ic={vg0}
Cgd g rect {c14}
R9 g 0 100k
R8 gx g {r8}
Cc s1 gx {cc}
Dr 0 gx bat54
Rout drv s1 {rdrv}
Rpd s1 0 {rpd}
Bchg uin chg I={iset}*ltfrac(v(uin,chg)-ltshift(temper))+max(-1m,min(0,v(uin,chg))/138.1k)
Dd2 chg store pmeg
Cst store cesr 120u ic={vst0}
Besr cesr 0 I=v(cesr)/zljesr(temper)
Dzs 0 store z24
Bload store 0 I={iload}*min(1,max(0,(v(store)-3)/0.5))
Ra daf n {rleg}
Rb pb n {rleg}
Dcl 0 n bav170
Bclrev n 0 I=160n*tanh(max(0,v(n))/.05)
R10 n ninp 10k
R11 ninp 0 {rn}
C16 ninp 0 22p
Bcmpin cmpin 0 V=v(ninp)-{vref}-{vos}+(v(rxo)/3.3-0.5)*tlvhys(temper)
Rcmpin cmpin cmpd 1k
Ccmpin cmpd 0 35p
Brxd rxd 0 V=1.65*(1+tanh(v(cmpd)/0.2m))
Rrx1 rxd rx1 1k
Crx1 rx1 0 100p
Rrx2 rx1 rx2 1k
Crx2 rx2 0 100p
Rrx3 rx2 rx3 1k
Crx3 rx3 0 100p
Brx rxo 0 V=v(rx3)
Rref pb 0 1g
Ebus vbus 0 pa pb 1
Emv vmv 0 daf pb 1

.model zcharge d(is=5e-12 n=1.2 rs=30 eg=1.11 xti=3 bv=24.35 ibv=5m nbv=8.757 jtun=2.639e-10 ntun=124.55 keg=76.59 tbv1=-0.022 cjo=5.5e-11 vj=0.7 m=0.331 tnom=25)
Ru rect uin 100
Vl uin lnode 0
Dl chg lnode zcharge
