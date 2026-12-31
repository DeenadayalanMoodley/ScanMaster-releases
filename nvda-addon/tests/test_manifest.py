# The manifest against NVDA's add-on rules (checked in NVDA 2026.3.3's source, source/addonHandler and source/addonAPIVersion.py):
# the version fields are year.major[.minor]; minimumNVDAVersion <= lastTestedNVDAVersion; and the add-on is 64-bit only: NVDA 2026.1
# (add-on API back-compat 2026.1.0: Python 3.13, 64-bit) is the first version that is 64-bit only, so the minimum must be at least that,
# and the add-on holds nothing but Python and the manifest (no DLL, EXE or compiled extension).
import os, re, sys
here = os.path.join(os.path.dirname(__file__), '..', 'scanmaster-equations')
FIRST_64_BIT_ONLY = (2026, 1, 0)       # NVDA's BACK_COMPAT_TO from 2026.1 on
USERS_NVDA = (2026, 3, 3)              # what the user runs; lastTested says so, it is not a claim that we ran it
rx = re.compile(r'^(0|\d{4})\.(\d)(?:\.(\d))?$')
def api(v):
    m = rx.match(v); assert m, 'not an NVDA add-on API version: %r' % v
    return (int(m.group(1)), int(m.group(2)), int(m.group(3) or 0))
fields = {}
for line in open(os.path.join(here, 'manifest.ini'), encoding='utf-8'):
    if ' = ' in line and not line.startswith('"'):
        k, v = line.split(' = ', 1); fields[k.strip()] = v.strip()
for k in ('name', 'summary', 'author', 'version', 'minimumNVDAVersion', 'lastTestedNVDAVersion'):
    assert k in fields, 'manifest lacks ' + k
low, tested = api(fields['minimumNVDAVersion']), api(fields['lastTestedNVDAVersion'])
assert low <= tested, 'minimumNVDAVersion must not be above lastTestedNVDAVersion'
assert low >= FIRST_64_BIT_ONLY, 'the minimum must be a 64-bit-only NVDA (2026.1 or later): %s' % (low,)
assert tested == USERS_NVDA, 'lastTested is the version the user will try it on: %s' % (tested,)
for root, _, files in os.walk(here):
    for f in files:
        assert os.path.splitext(f)[1].lower() not in ('.dll', '.exe', '.pyd', '.so', '.lib'), 'native code in the add-on: ' + f
print('manifest ok')
