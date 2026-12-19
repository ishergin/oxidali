.func ramp(x) {min(1,max(0,x))}
.param tdelay=4m tsoft=4m runhigh=0.5 runlow=0.495
.param r_pull=2.2k c_drive=6u vdrive_max=5 vdrop_drive=0.15
Rsuphi store uvs 1meg
Rsuplo uvs 0 110k
Rhys run uvs 4.7meg
Rpull vdrive run 100k
Bsqi store 0 I=18u*ramp(v(store)/2)
Radc store 0 1.1meg
Buv uva 0 V=ramp((v(uvs)-{runhigh}+({runhigh}-{runlow})*v(uvok))/100u+0.5)
Ruv uva uvok 1k
Cuv uvok 0 18n
Cdelay delay 0 {tdelay*250n}
Bdelay 0 delay I=250n*v(uvok)*ramp((1.02-v(delay))/0.02)-v(delay)*(1-v(uvok))*100u
Brun run 0 I=v(run)*(10n+0.1*ramp((1-v(delay))/0.01))
Cvdrive vdrive 0 {c_drive}
Vdrive_i vdrive_raw vdrive 0
Bdriveout 0 vdrive_raw I=min(0.025,max(0,(min(vdrive_max,max(0,v(store)-vdrop_drive))-v(vdrive))*0.01))
Bdrivein store 0 I=i(Vdrive_i)+1u*ramp(v(store)/2)
Bdriveonly vdrive 0 I=v(cmd)*v(vdrive)/r_pull
Bdrv drv 0 V=v(cmd)*v(vdrive)*ramp((v(rail)-1.6)/0.2)
Bswopen rc 0 V=ramp((v(run)-{ven})/0.05)
Cslope ss 0 {tsoft}
Bslope 0 ss I=v(rc)*ramp((1.02-v(ss))/0.02)-v(ss)*(1-v(rc))*100
Crail rail 0 {crail}
Vrail_i rail_raw rail 0
Brailout 0 rail_raw I=min(0.05,max(0,(min({vout}*min(v(ss),1),max(0,v(store)-0.15))-v(rail))*0.04))
Brailin store 0 I=i(Vrail_i)*({linear}+(1-{linear})*max(v(rail),0)/(max(v(store),1)*{eff}))+{iq}*v(rc)
Braiload rail 0 I=(18u+{ifb}+v(load))*ramp((v(rail)-1.5)/0.4)
