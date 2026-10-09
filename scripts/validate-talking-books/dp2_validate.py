"""Validates a DAISY book with DAISY Pipeline 2, running as a local web service (validate.ps1 starts it).
usage: dp2_validate.py daisy202|dtbook <file>  - prints the job's warnings and the validation report as text."""
import sys, time, urllib.request, pathlib, re, zipfile, io
WS = "http://localhost:8181/ws"
script = {"daisy202": "daisy202-validator", "dtbook": "dtbook-validator"}[sys.argv[1]]
src = pathlib.Path(sys.argv[2]).resolve().as_uri()
req = f'''<jobRequest xmlns="http://www.daisy.org/ns/pipeline/data">
<script href="{WS}/scripts/{script}"/>
<input name="source"><item value="{src}"/></input>
</jobRequest>'''
r = urllib.request.urlopen(urllib.request.Request(f"{WS}/jobs", data=req.encode(), headers={"Content-Type": "application/xml"}, method="POST"))
job = r.read().decode()
jid = re.search(r'<job [^>]*id="([^"]+)"', job).group(1)
for _ in range(300):
    time.sleep(1)
    job = urllib.request.urlopen(f"{WS}/jobs/{jid}").read().decode()
    status = re.search(r'<job [^>]*status="([^"]+)"', job).group(1)
    if status not in ("IDLE", "RUNNING"):
        break
print(f"{script}: job {status}")
for m in re.finditer(r'<message content="([^"]*)" level="(ERROR|WARNING)"', job):
    print(f"  {m.group(2)}: {m.group(1)[:300]}")
data = urllib.request.urlopen(f"{WS}/jobs/{jid}/result").read()
z = zipfile.ZipFile(io.BytesIO(data))
for n in z.namelist():
    if n.endswith(".html") or n.endswith(".xml"):
        body = z.read(n).decode("utf-8", "replace")
        body = re.sub(r"(?s)<style.*?</style>", "", body)
        body = re.sub(r"(?s)<script.*?</script>", "", body)
        text = re.sub(r"<[^>]+>", "\n", body)
        lines = [re.sub(r"\s+", " ", line).strip() for line in text.splitlines()]
        lines = [line for line in lines if line]
        print(f"  [{n}]")
        for line in lines[:80]:
            print("   ", line[:1200])
urllib.request.urlopen(urllib.request.Request(f"{WS}/jobs/{jid}", method="DELETE"))
