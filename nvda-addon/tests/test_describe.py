import sys
sys.path.insert(0,'D:/Projects/ScanMaster-eqtrial/nvda-addon/scanmaster-equations/appModules')
import types
for n in ['appModuleHandler','core','scriptHandler','speech','ui','logHandler']:
    m=types.ModuleType(n); sys.modules[n]=m
sys.modules['appModuleHandler'].AppModule=type('AppModule',(),{})
sys.modules['scriptHandler'].script=lambda **k:(lambda f:f)
sys.modules['logHandler'].log=None
import scanmaster as s
T='x = (\u2212b \u00b1 \u221a(b\u00b2 \u2212 4ac))/(2a)'
d=lambda i: s.describe_char(T,i)
exp={0:'x',2:'equals',4:'start of numerator',5:'minus',6:'b',8:'plus or minus',10:'square root',11:'start of root',12:'b',13:'squared',15:'minus',17:'4',18:'a',19:'c',20:'end of root',21:'end of numerator',22:'over',23:'start of denominator',24:'2',25:'a',26:'end of denominator'}
for i,w in exp.items():
    assert d(i)==w,(i,T[i],d(i),w)
assert s.describe(T,12,14)=='b squared'
assert s.describe(T,2,3)=='equals' and s.describe('a b',1,2)=='space'
assert s.describe('x\u207f\u207a\u00b9',1,4)=='superscript n plus 1'
assert s.describe('\u03b1 \u0393',0,1)=='alpha' and s.describe('\u03b1 \u0393',2,3)=='capital gamma'
base=dict(inside=True,text='x = y + z',caret=2,wasInside=True,unit='char',selecting=False)
assert s.what_to_say(dict(base))==['equals']
assert s.what_to_say(dict(base,wasInside=False,caret=0))==['Equation','x']
assert s.what_to_say(dict(base,unit='part',partStart=4,partEnd=5,caret=4))==['y']
assert s.what_to_say(dict(base,selecting=True,grew=True,moved=' ',movedFrom=1,caret=2))==['space','selected']
assert s.what_to_say(dict(base,selecting=True,grew=False,moved='=',movedFrom=2,caret=2))==['equals','unselected']
assert s.what_to_say(dict(base,inside=False))==None
print('describe ok')
