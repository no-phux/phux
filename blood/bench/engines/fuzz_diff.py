"""Categorise cell-by-cell differences. usage: fuzz_diff.py core|wild (reads b.KIND, g.KIND, corpus/)"""
import sys,struct,collections
def load(p):
    cs=[];
    for l in open(p,errors='replace'):
        l=l.rstrip('\n')
        if l.startswith('CASE'): cs.append([])
        else: cs[-1].append(l)
    return cs
def stream(p):
    b=open(p,'rb').read();o=0;r=[]
    while o<len(b): n,=struct.unpack_from('<I',b,o); r.append(b[o+4:o+4+n]); o+=4+n
    return r
k=sys.argv[1]; B,G,Z=load('b.'+k),load('g.'+k),stream('corpus/fuzz-'+k)
print(k,'cases',len(B),len(G),len(Z))
same=0;cat=collections.Counter();ex={}
for i,(b,g) in enumerate(zip(B,G)):
    if b==g: same+=1; continue
    hb,hg=b[0].split(),g[0].split()
    c=[n for n,x,y in zip(('','row','col','pend','alt','sb'),hb,hg) if x!=y]
    db={tuple(l.split()[:2]):l.split()[2:] for l in b[1:]}; dg={tuple(l.split()[:2]):l.split()[2:] for l in g[1:]}
    names=('text','width','fg','bg','ulc','flags','ul')
    for p in set(db)|set(dg):
        x,y=db.get(p),dg.get(p)
        if x==y: continue
        if x is None or y is None:
            c.append('only-'+('blood' if y is None else 'ghostty')+(':'+','.join(n for n,v,dv in zip(names,(x or y),('0','w0','d','d','d','0','u0')) if v!=dv)))
        else: c+= [n for n,u,v in zip(names,x,y) if u!=v]
    key=' '.join(sorted(set(c))); cat[key]+=1
    if key not in ex or len(Z[i])<len(Z[ex[key]]): ex[key]=i
print('identical',same,'of',min(len(B),len(G)))
for key,n in cat.most_common(12): print(n,key,'| shortest #%d'%ex[key],Z[ex[key]][8:230])
