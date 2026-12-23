import ctypes as C,sys,subprocess,glob,os,re,time
from concurrent.futures import ThreadPoolExecutor
class G(C.Structure):_fields_=[('a',C.c_uint32),('b',C.c_uint16),('c',C.c_uint16),('d',C.c_uint8*8)]
def guid(s):
    p=s.split('-');t=bytes.fromhex(p[3]+p[4]);return G(int(p[0],16),int(p[1],16),int(p[2],16),(C.c_uint8*8)(*t))
sdk=sorted(glob.glob(r'C:\Program Files (x86)\Windows Kits\10\bin\10.*\x64\fxc.exe'))[-1]
dxc=os.path.join(os.path.dirname(sdk),'dxc.exe')
lib=C.WinDLL('dxilconv.dll')
def convert(b):
    p=C.c_void_p();h=lib.DxcCreateInstance(C.byref(guid('4900391E-B752-4EDD-A885-6FB76E25ADDB')),C.byref(guid('5F956ED5-78D1-4B15-8247-F7187614A041')),C.byref(p))
    assert h==0,hex(h&0xffffffff)
    vt=C.cast(C.cast(p,C.POINTER(C.c_void_p))[0],C.POINTER(C.c_void_p))
    f=C.WINFUNCTYPE(C.c_long,C.c_void_p,C.c_char_p,C.c_uint32,C.c_wchar_p,C.POINTER(C.c_void_p),C.POINTER(C.c_uint32),C.POINTER(C.c_wchar_p))(vt[3])
    o=C.c_void_p();n=C.c_uint32();d=C.c_wchar_p()
    h=f(p,b,len(b),None,C.byref(o),C.byref(n),C.byref(d));assert h==0,(hex(h&0xffffffff),d.value)
    return C.string_at(o,n.value)
sys.path.insert(0,'diag')
def go(p):
    t=time.time();n=os.path.basename(p)[:-5];e=n.split('__')[0]
    r=subprocess.run([sdk,'/nologo','/T','ps_5_1','/E',e,'/Ges','/Fo',n+'.cso','/Fc',n+'.asm',p],capture_output=True,text=True)
    if r.returncode:return n+' FXC '+r.stdout[-300:]+r.stderr[-300:]
    t=time.time()-t
    asm=open(n+'.asm',errors='replace').read()
    m=re.search(r'dcl_temps (\d+)',asm);loops=len(re.findall(r'^\s*loop',asm,re.M));ins=re.search(r'Approximately (\d+)',asm)
    open(n+'.dxil','wb').write(convert(open(n+'.cso','rb').read()))
    subprocess.run([dxc,'-dumpbin',n+'.dxil','-Fc',n+'.ll'],capture_output=True)
    from stat_ll import stat
    return f'{n:46} fxc {t:5.1f}s temps {m and m[1]} loops {loops} ins {ins and ins[1]} | {stat(n+".ll")}'
fs=sorted(sys.argv[1:] and glob.glob(sys.argv[1]+'/*.hlsl'),key=os.path.getmtime)
with ThreadPoolExecutor(4) as x:
    for l in x.map(go,fs):print(l,flush=True)
