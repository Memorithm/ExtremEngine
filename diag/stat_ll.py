import re,sys
def stat(p):
    infn=False;defs={};blk=0;phi=0;al=0;ins=0;uses=[]
    for l in open(p,errors='replace'):
        if l.startswith('define'):infn=True;blk=0;continue
        if infn and l.startswith('}'):break
        if not infn:continue
        if l.startswith('; <label>') or re.match(r'^[\w.$-]+:',l):blk+=1;continue
        l=l.split(' ;')[0]
        if not l.startswith('  '):continue
        ins+=1
        m=re.match(r'\s+(%[\w.$-]+) = (.*)',l);b=l
        if m:
            defs[m[1]]=(blk,m[2].startswith('alloca'));b=m[2]
            if b.startswith('phi'):phi+=1
            if b.startswith('alloca'):al+=1
        isphi=b.startswith('phi')
        for u in set(re.findall(r'%[\w.$-]+',b)):uses.append((u,-1 if isphi else blk))
    cross={u for u,k in uses if u in defs and defs[u][0]!=k and not defs[u][1]}
    return " ".join(map(str,('ins',ins,'blocks',blk,'phi',phi,'alloca',al,'cross',len(cross),'phi+cross',len(cross)+phi,"total",len(cross)+phi+al)))

