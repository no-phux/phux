import fs from 'fs';
const [,,bf,gf]=process.argv; const C=['ascii','sgr','unicode','tui','gitlog'];
const mk=async f=>{const m=new WebAssembly.Module(fs.readFileSync(f));console.log(f.split('/').pop(),'imports',WebAssembly.Module.imports(m).map(i=>i.name).join()||'none');return new WebAssembly.Instance(m,{env:new Proxy({},{get:()=>()=>0})}).exports};
const b=await mk(bf),g=await mk(gf); b.__wasm_call_ctors?.();
console.log(Object.keys(g).filter(k=>/wasm|alloc/.test(k)).join());
const best=(n,f)=>{let t=1e9;for(let i=0;i<4;i++){const s=performance.now();f();t=Math.min(t,performance.now()-s)}return (n/t*1000/1048576).toFixed(0)};
for(const c of C){const d=fs.readFileSync('corpus/'+c);
 const p=b.blood_alloc(d.length,16)>>>0;new Uint8Array(b.memory.buffer).set(d,p);let r;
 const x=best(d.length,()=>{r=b.bvt_run(p,d.length,200,60)});b.blood_free(p,d.length);
 const q=g.ghostty_alloc(0,d.length)>>>0,h=g.ghostty_alloc(0,8)>>>0;new Uint8Array(g.memory.buffer).set(d,q);let e;
 const y=best(d.length,()=>{e=g.ghostty_terminal_new(0,h,200,60);const t=new DataView(g.memory.buffer).getUint32(h,true);const v=g.ghostty_alloc(0,4)>>>0;new DataView(g.memory.buffer).setUint32(v,2000,true);g.ghostty_terminal_set(t,29,v);new DataView(g.memory.buffer).setUint32(v,0xffffffff,true);g.ghostty_terminal_set(t,28,v);for(let o=0;o<d.length;o+=65536)g.ghostty_terminal_vt_write(t,q+o,Math.min(65536,d.length-o));g.ghostty_terminal_free(t)});g.ghostty_free(0,q,d.length);
 console.log(c,'blood',x,'ghostty',y,'MiB/s  state',r,'new()',e)}
