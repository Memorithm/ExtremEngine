"""stub.py in.hlsl outdir entry f1 f2 ... : writes base and one variant per stubbed function."""
import re,sys,os
src=open(sys.argv[1]).read();out=sys.argv[2];tag=sys.argv[3]
os.makedirs(out,exist_ok=True);open(f'{out}/{tag}__base.hlsl','w').write(src)
def stub(s,f):
    m=re.search(r'^(\w+) '+f+r'\([^\n]*\)\s*\{',s,re.M)
    assert m,f
    d=0;i=m.end()-1
    while True:
        if s[i]=='{':d+=1
        if s[i]=='}':
            d-=1
            if d==0:break
        i+=1
    return s[:m.end()]+f' return ({m[1]})0; '+s[i:]
for spec in sys.argv[4:]:
    s=src
    for f in spec.split('+'): s=stub(s,f)
    open(f'{out}/{tag}__{spec}.hlsl','w').write(s)
