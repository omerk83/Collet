import json,sys
d=json.load(open(sys.argv[1]))
print(d['kernel'])
for r in d['results']: print({k:(float('%.3g'%v) if isinstance(v,float) and k not in('volume','expected') else v) for k,v in r.items()})
