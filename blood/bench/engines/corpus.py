"""Write the seeded corpora into ./corpus. usage: corpus.py GIT_REPO"""
import os
import random,struct,subprocess,sys
R=random.Random(7)
MB=1<<20
os.makedirs("corpus",exist_ok=True)
def fill(f,n=8*MB):
    out=bytearray()
    i=0
    while len(out)<n: out+=f(i); i+=1
    return bytes(out)
W="the quick brown fox jumps over lazy dog error warning compiling linking phux terminal session pane resource wire frame".split()
open('corpus/ascii','wb').write(fill(lambda i:(' '.join(R.choice(W) for _ in range(12))+'\r\n').encode()))
open('corpus/sgr','wb').write(fill(lambda i:(''.join(f'\x1b[{R.choice([1,3,4,7,22])};38;5;{R.randrange(256)}m{R.choice(W)}\x1b[0m ' for _ in range(9))+'\r\n').encode()))
M=(1<<64)-1
def line(i):
    s=0x70687578736c6f67^(i*0x9e3779b97f4a7c15&M); s^=s<<13&M; s^=s>>7; s^=s<<17&M
    return f"{i:05} λ={s:016x} 東京 e\u0301cole \U0001f980 مرحبا\r\n".encode()
open('corpus/unicode','wb').write(fill(line))
def tui(i):
    o='\x1b[?2026h'
    for _ in range(20): o+=f'\x1b[{R.randrange(1,60)};{R.randrange(1,190)}H\x1b[48;2;{R.randrange(256)};{R.randrange(256)};{R.randrange(256)}m{R.choice(W)}\x1b[K'
    return (o+'\x1b[5;50r\x1b[2S\x1b[r\x1b[?2026l').encode()
open('corpus/tui','wb').write(fill(tui))
root=sys.argv[1]
g=subprocess.run(['git','-C',root,'log','-p','-40','--color=always'],capture_output=True).stdout.replace(b'\n',b'\r\n')
open('corpus/gitlog','wb').write((g*(8*MB//max(1,len(g))+1))[:8*MB])
# fuzz: weighted terminal traffic; "core" is what programs emit, "wild" adds rare and malformed input
def tok(r,wild):
    n=lambda hi:r.choice(['',str(r.randrange(hi)),str(r.randrange(hi))])
    k=r.randrange(24 if wild else 17)
    if k<4: return r.choice(W)+' '
    if k==4: return r.choice(['東京','\U0001f980','é','e\u0301','\U0001f468‍\U0001f469‍\U0001f467','ﬁ','한국','Ω','\U0001f1fa\U0001f1f8','\u2764\ufe0f'])
    if k==5: return r.choice(['\r\n','\n','\r','\b','\t'])
    if k==6: return f'\x1b[{n(26)};{n(82)}H'
    if k==7: return f'\x1b[{n(6)}{r.choice("ABCDEFG")}'
    if k==8: return f'\x1b[{r.choice(["","0","1","2"])}{r.choice("JK")}'
    if k==9: return f'\x1b[{r.choice([0,1,2,3,4,5,7,8,9,21,22,24,27,31,44,53,97,103])}m'
    if k==10: return f'\x1b[{r.choice([38,48])};{r.choice(["5;%d"%r.randrange(256),"2;%d;%d;%d"%(r.randrange(256),r.randrange(256),r.randrange(256))])}m'
    if k==11: return f'\x1b[{n(5)}{r.choice("LMPX@ST")}'
    if k==12: a=r.randrange(1,20); return f'\x1b[{a};{r.randrange(a+1,25)}r'
    if k==13: return r.choice(['\x1b7','\x1b8','\x1bM','\x1bD','\x1bE'])
    if k==14: return r.choice(['\x1b[?1049h','\x1b[?1049l','\x1b[?7l','\x1b[?7h','\x1b[?6h','\x1b[?6l','\x1b[?25l'])
    if k==15: return 'x'*r.randrange(1,120)
    if k==16: return r.choice(['\x1b[4:3m','\x1b[58;5;9m','\x1b[59m','\x1b]8;;http://a.b\x1b\\l\x1b]8;;\x1b\\','\x1b]0;t\x07'])
    if k==17: return r.choice(['\x1b(0','\x1b(B','qqx\x0e\x0f'])
    if k==18: return f'\x1b[?69h\x1b[{r.randrange(1,20)};{r.randrange(40,80)}s'
    if k==19: return r.choice(['\x1b[4h','\x1b[4l','\x1b[20h','\x1b[20l','\x1b[?69l'])
    if k==20: return f'\x1b[{n(9)}{r.choice("bIZ`adef")}'
    if k==21: return r.choice(['\x1b[!p','\x1bc','\x1b#8','\x1bH','\x1b[g','\x1b[3g'])
    if k==22: return ''.join(chr(r.randrange(1,128)) for _ in range(6))
    return r.choice(['\x1b[1"q','\x1b[0"q','\x1b[?2J','\x1b[?1K','\x1b[2 q','\x1b[1;2;3;4','\x1b[999999999999C'])
for name,wild,count in(('core',0,3000),('wild',1,3000)):
    with open('corpus/fuzz-'+name,'wb') as f:
        for i in range(count):
            r=random.Random(f'{name}{i}')
            b=('\x1b[?2027h'+''.join(tok(r,wild) for _ in range(r.randrange(5,90)))).encode()
            f.write(struct.pack('<I',len(b))+b)
# reflow: shell-like history for scrollback and resize, in both grapheme modes
r=random.Random(11);W2="the quick brown fox src/main.rs error warning 0x1f ok build https://example.com/a/very/long/path/that/keeps/going 你好 世界 e\u0301 \U0001f469‍\U0001f47b 日本語テキスト -- {}".split()
cases=[]
for _ in range(1000):
    t=''
    for _ in range(r.randint(5,90)):
        k=r.random()
        if k<.1: t+='\r\n'; continue
        l=' '.join(r.choice(W2) for _ in range(r.randint(1,30)))
        if k<.3: l='\x1b[3%dm'%r.randint(1,7)+l+'\x1b[0m'
        if k>.9: l=l.replace(' ','\t',2)
        t+=l+'\r\n'
    cases.append(t+'$ '+'x'*r.randint(0,40))
for m in 'hl':
    with open('corpus/reflow-'+m,'wb') as f:
        for t in cases: b=(f'\x1b[?2027{m}'+t).encode(); f.write(struct.pack('<I',len(b))+b)
