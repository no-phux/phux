"""Compare every retained row after each resize. usage: reflow_diff.py BLOOD_DUMP GHOSTTY_DUMP"""
import sys
def load(p):
    C=[]
    for l in open(p,errors='replace'):
        l=l.rstrip('\n')
        if l.startswith('CASE '): C.append([])
        elif l.startswith('H '): C[-1].append([l])
        else: C[-1][-1].append(l)
    return C
B,G=load(sys.argv[1]),load(sys.argv[2]); n=len(B); print(n,'histories, rows compared',sum(len(s) for c in B for s in c))
for k,name in enumerate(['80x24 fed','-> 50x24','-> 120x40','-> 80x24']):
    ex=[(b[k],g[k]) for b,g in zip(B,G)]
    tx=sum(b[1:]==g[1:] for b,g in ex); cur=sum(b[0].split()[1:3]==g[0].split()[1:3] for b,g in ex)
    st=lambda r:'\n'.join(r[1:]).rstrip('\n'); j=sum(st(b)==st(g) for b,g in ex)
    print(name,'all rows equal',tx,'| ignoring trailing blanks',j,'| cursor equal',cur)
    bad=[(b,g) for b,g in ex if st(b)!=st(g)]
    if bad:
        b,g=min(bad,key=lambda p:len(p[0])); i=next((i for i,(x,y) in enumerate(zip(b[1:],g[1:])) if x!=y),-1); print('   e.g. row',i,b[0],'|',g[0]); print('   B',b[1+i:4+i]); print('   G',g[1+i:4+i])
