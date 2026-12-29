import subprocess,time,urllib.request as u
while True:
    try:
        c=u.urlopen('http://10.0.2.2:8000/next',timeout=60).read().decode()
        if not c: time.sleep(.3); continue
        try: r=subprocess.run(['bash','-c',c],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=120).stdout
        except subprocess.TimeoutExpired as e: r=(e.stdout or b'')+b'\nTIMEOUT'
        u.urlopen('http://10.0.2.2:8000/out',data=r or b'\n',timeout=20)
    except Exception as e: time.sleep(1)
