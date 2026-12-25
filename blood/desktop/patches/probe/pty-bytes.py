import pty,os,sys,time,fcntl,termios,struct,select
def sz(fd,r,c): fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',r,c,0,0))
pid,fd=pty.fork()
if pid==0:
    os.environ.update(TERM='xterm-256color'); os.execv(sys.argv[1],['sh','--norc','-i'])
sz(fd,22,27)
def rd(t):
    b=b''
    while select.select([fd],[],[],t)[0]:
        try: b+=os.read(fd,4096)
        except OSError: break
    return b
print('start',rd(.6))
os.write(fd,b"echo TYPED_in_$((40+2)) | tee /tmp/typed.21xtbn; seq 5\n"); print('ran',rd(.5))
for c in [13,14,15,17,19,21,22,24,13]: sz(fd,22,c); print(c,rd(.25))
print('two at once'); sz(fd,22,24); sz(fd,22,13); print(rd(.4))
os.close(fd)
