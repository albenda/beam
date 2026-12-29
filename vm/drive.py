import http.server,json,os,queue,socket,subprocess,sys,threading,time
V=sys.argv[1]; cmds,outs=queue.Queue(),queue.Queue(); seen=threading.Event()
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(s,*a): super().__init__(*a,directory='www')
    def log_message(s,*a): pass
    def do_GET(s):
        if s.path!='/next':
            print('GET',s.path,flush=True); return super().do_GET()
        seen.set()
        try: b=cmds.get(timeout=10).encode()
        except queue.Empty: b=b''
        s.send_response(200); s.send_header('Content-Length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_POST(s):
        outs.put(s.rfile.read(int(s.headers['Content-Length'])).decode(errors='replace')); s.send_response(200); s.send_header('Content-Length','0'); s.end_headers()
threading.Thread(target=http.server.ThreadingHTTPServer(('0.0.0.0',8000),H).serve_forever,daemon=True).start()
q=subprocess.Popen(['qemu-system-x86_64','-enable-kvm','-cpu','host','-smp','4','-m','9000','-cdrom','/mnt/iso/u.iso','-kernel','vmlinuz','-initrd','initrd','-append','boot=casper ds=nocloud;s=http://10.0.2.2:8000/ci/ console=tty0 console=ttyS0 --- ','-serial','file:out/serial.log','-display','none','-device','virtio-vga,xres=1280,yres=800','-device','qemu-xhci','-device','usb-tablet','-device','usb-kbd','-nic','user,model=virtio-net-pci','-qmp','unix:qmp,server,nowait'])
time.sleep(2); S=socket.socket(socket.AF_UNIX); S.connect('qmp'); F=S.makefile('rw')
def qmp(c,**a):
    F.write(json.dumps({'execute':c,'arguments':a})+'\n'); F.flush()
    while True:
        r=json.loads(F.readline())
        if 'return' in r or 'error' in r:
            if 'error' in r: print(r)
            return r
F.readline(); qmp('qmp_capabilities')
n=0
def shot(name):
    global n; n+=1; p=os.path.abspath(f'out/{n:02d}-{name}.png'); qmp('screendump',filename=p,format='png'); print('SHOT',p,flush=True); return p
def ev(*e): qmp('input-send-event',events=list(e))
def click(x,y,times=1):
    ev({'type':'abs','data':{'axis':'x','value':int(x*32767/1280)}},{'type':'abs','data':{'axis':'y','value':int(y*32767/800)}}); time.sleep(.2)
    for _ in range(times):
        for d in (True,False): ev({'type':'btn','data':{'button':'left','down':d}}); time.sleep(.05)
def key(*k):
    qmp('send-key',keys=[{'type':'qcode','data':x} for x in k]); time.sleep(.15)
def text(s):
    for c in s: key(c)
def g(c,t=130):
    cmds.put(c)
    try: r=outs.get(timeout=t)
    except queue.Empty: r='NO ANSWER'
    print('$',c,'\n'+r,flush=True); return r
def u(c): return g("U=$(id -nu 1000); E=$(tr '\\0' '\\n' </proc/$(pgrep -u 1000 -x gnome-shell|head -1)/environ | grep -E '^(DISPLAY|WAYLAND_DISPLAY|XDG_[A-Z_]*|DBUS_SESSION_BUS_ADDRESS|LANG|XAUTHORITY|DESKTOP_SESSION|GNOME[A-Z_]*|HOME)=' | tr '\\n' ' '); cd /home/$U; W=$(ls /run/user/1000/wayland-0 2>/dev/null); sudo -u $U env $E ${W:+WAYLAND_DISPLAY=wayland-0} DISPLAY=:0 bash -c "+repr(c).replace("\\'","'\\''"))
t0=time.time()
if not seen.wait(300): shot('no-agent'); print(open('out/serial.log',errors='replace').read()[-3000:]); sys.exit()
print('agent after',time.time()-t0)
for _ in range(60):
    if g('pgrep -u 1000 -x gnome-shell').strip(): break
    time.sleep(3)
time.sleep(25); shot('desktop')
exec(open('vm/steps.py').read())
qmp('quit')
