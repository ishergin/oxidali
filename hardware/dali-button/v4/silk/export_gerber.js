const out={};
out.open = await eda.dmt_EditorControl.openDocument("097ac71cfb64d27e336263071aad3bf5");
await new Promise(r => setTimeout(r, 6000));
try { out.drc = await eda.pcb_Drc.check(true,false,true); } catch(e) { out.drcErr = String(e); }
const f = await eda.pcb_ManufactureData.getGerberFile("g");
const buf = new Uint8Array(await f.arrayBuffer());
let s=""; const CH=0x8000;
for (let i=0;i<buf.length;i+=CH) s += String.fromCharCode.apply(null, buf.subarray(i,i+CH));
out.name=f.name; out.size=buf.length; out.b64=btoa(s);
return out;
