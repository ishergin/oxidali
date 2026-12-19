.model brd d(is={2n*brk} n=1.9 rs=0.08 bv=1000 ibv=5u cjo=15p)
.model d4148 d(is=3n n=1.8 rs=1 cjo=2p bv=100)
.model bav170 d(is=1p n=1.30 rs=1 cjo=4p tt=800n bv=85 ibv=1u)
.model bat54 d(is=1u n=1.05 rs=2 cjo=10p bv=30)
.model pmeg d(is=1u n=1.05 rs=0.3 cjo=60p bv=40)
.model z10 d(bv={vz10} ibv=1m rs=5 is=1e-14 cjo=30p)
.model z24 d(bv={vz24} ibv=20u rs=30 is=1e-14 cjo=20p)
.model z24s d(bv={vz24} ibv=1m rs=30 is=1e-14 cjo=20p)
.model tvs d(bv={bvt} ibv=1m rs=0.7 is=1e-12 n=1.5 cjo=300p)
.model qn npn(is=1e-14 bf={bfq} rb=50 cje=8p cjc=4p tf=0.5n vaf=80)
.model qch nmos(level=1 vto={vthh+1} kp=20)
.model dav d(bv=990 ibv=1m rs=5 is=1e-14)
.model dbd d(is=1e-11 n=1.1 rs=0.1)
.model fet nmos(level=1 vto={vth} kp={1/(0.051*(4.5-vth))})
.model body d(is=1e-11 n=1.1 rs=0.3 bv=66 ibv=10m)
.model lt d(is=1e-12 n=1 rs=5 bv=42 ibv=1m)
Lin pa pl 1u
Rlin pa pl 200
Rf pl pf {rf}
Vif pf daf 0
Vimov daf mvx 0
Bmov mvx pb I=1m*sgn(v(mvx,pb))*pwr(abs(v(mvx,pb))/{vmov},{amov})
Rmvs mvx pb 1g
Rmov daf pb 500meg
Cmov daf pb 140p
Dbr1 daf rect brd
Dbr2 pb rect brd
Dbr3 brm daf brd
Dbr4 brm pb brd
Vih 0 qd 0
Bdr qd dm I={isat}*tanh(v(qd,dm)/({isat}*{rdr}))
Rdr qd dm 10meg
Cdm dm src 30p
Mh dm hvg src src qch w=1u l=1u
Cgsh hvg src 470p
Cgdh hvg qd 12p
Cdsh qd src 20p
Dav src qd dav
Dbh src qd dbd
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
Qlim c3 b3 brm qn
Rdet rect hy {rdet}
Dzd hz hy z24
Ds hz b4 d4148
Rbe b4 brm {rbe}
Cbe b4 brm {cbe}
Qov c4 b4 brm qn
Vic5 hvb c5 0
Qhold c5 b4 brm qn
Vit rect tx 0
Dt1 tx tm tvs
Dt2 0 tm tvs
C1 rect 0 2.2n
Viq rect qx 0
Mtx qx g 0 0 fet w={q1w} l=1u
Dq 0 rect body
Cgs g 0 {c33+515p} ic={vg0}
Cgd g rect {c14+35p}
Cds rect 0 265p
R9 g 0 100k
R8 gx g {r8}
Cc s1 gx {cc}
Dr 0 gx bat54
Rout drv s1 {rdrv}
Rpd s1 0 {rpd}
Bchg rect chg I={iset}*min(1,max(0,(v(rect,chg)-1.3)/0.3))
Dlt chg rect lt
Dd2 chg store pmeg
Cst store 0 120u ic={vst0}
Dzs 0 store z24s
Bload store 0 I={iload}*min(1,max(0,(v(store)-3)/0.5))
Ra daf n {rleg}
Rb pb n {rleg}
Dcl 0 n bav170
Bclrev n 0 I=160n*tanh(max(0,v(n))/.05)
R10 n ninp 10k
R11 ninp 0 {rn}
C16 ninp 0 22p
Brx rxo 0 V=1.65*(1+tanh((v(ninp)-{vref})/2m))
Rref pb 0 1g
Ebus vbus 0 pa pb 1
Emv vmv 0 daf pb 1
