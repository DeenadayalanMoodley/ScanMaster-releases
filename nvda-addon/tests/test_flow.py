# The add-on's flow with stubbed NVDA modules: what is said and what is left to NVDA for each move in the file.
import json, os, sys, tempfile, types
spoken, said, inter, calls = [], [], [], []
D = tempfile.mkdtemp(); os.makedirs(os.path.join(D, 'app')); open(os.path.join(D, 'portable.marker'), 'w').write('portable')
class AppModule:
    def __init__(self, *a, **k): self.processID = 4242; self.appPath = os.path.join(D, 'app', 'ScanMaster.exe')
    def terminate(self): pass
def mod(name, **kw):
    m = types.ModuleType(name); m.__dict__.update(kw); sys.modules[name] = m
mod('appModuleHandler', AppModule=AppModule)
mod('core', callLater=lambda ms, f: types.SimpleNamespace(Stop=lambda: None))
mod('scriptHandler', script=lambda **k: (lambda f: f))
mod('speech', cancelSpeech=lambda: calls.append('cancel'), speak=lambda s: spoken.append(s))
mod('ui', message=lambda m: said.append(m))
mod('logHandler', log=types.SimpleNamespace(debugWarning=lambda *a, **k: None))
mod('mathPres', interactWithMathMl=lambda m: inter.append(m))
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'scanmaster-equations', 'appModules'))
import scanmaster
a = scanmaster.AppModule()
assert os.path.isfile(os.path.join(D, 'nvda-addon-4242.json')), 'the add-on tells ScanMaster it is there (portable copy: next to the marker)'
def write(seq, **kw):
    d = dict(seq=seq, pid=4242, inside=True, text='x = y + z', caret=0, wasInside=False, unit='char', selecting=False, mathml='<math>M</math>')
    d.update(kw); json.dump(d, open(os.path.join(D, 'nvda-equation-4242.json'), 'w'))
def caret():
    calls.clear(); a.event_caret(None, lambda: calls.append('default'))
write(1); caret()
assert calls == ['default', 'cancel'] and spoken[-1] == ['Equation', 'x'], (calls, spoken)
write(2, caret=1, wasInside=True); caret()
assert spoken[-1] == ['space'], spoken
caret()   # nothing new in the file: NVDA's own speech only
assert calls == ['default'] and len(spoken) == 2
write(3, inside=False, caret=9, wasInside=True); caret()
assert calls == ['default'] and spoken[-1] == ['Out of equation'], (calls, spoken)
write(4, caret=4, wasInside=True); a.script_interactWithEquation(None); assert inter == ['<math>M</math>']
write(5, inside=False, caret=-1, wasInside=False); a.script_interactWithEquation(None); assert 'Not on an equation' in said[-1]
write(6, pid=1); caret(); assert len(spoken) == 3   # another program's file is ignored
write(7); other = os.path.join(D, 'nvda-equation-9999.json'); json.dump(dict(seq=99, pid=9999, inside=True, text='q', caret=0, wasInside=False, unit='char', selecting=False, mathml='<math/>'), open(other, 'w')); n = len(spoken); caret(); assert spoken[-1] != ['Equation', 'q'], 'another running copy is not mixed in'
a.terminate(); assert not os.path.exists(os.path.join(D, 'nvda-addon-4242.json')), 'the add-on note goes when NVDA lets the program go'
print('flow ok')
