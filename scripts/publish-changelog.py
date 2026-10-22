"""Publishes CHANGELOG.md to the public releases repository (main), where Help > Release Notes > Refresh from
GitHub reads it. Run after the changelog changes, as part of every release:  python scripts/publish-changelog.py
Needs the GitHub CLI (gh) signed in with write access to the repository."""
import base64, json, os, subprocess, sys, tempfile

REPO = "DeenadayalanMoodley/ScanMaster-releases"
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

def gh(*args, stdin=None):
    r = subprocess.run(["gh", *args], capture_output=True, text=True)
    return r

current = gh("api", f"repos/{REPO}/contents/CHANGELOG.md", "--jq", ".sha")
payload = {
    "message": "Publish the changelog (read by Help > Release Notes > Refresh from GitHub)",
    "content": base64.b64encode(open(os.path.join(root, "CHANGELOG.md"), "rb").read()).decode(),
}
if current.returncode == 0 and current.stdout.strip():
    payload["sha"] = current.stdout.strip()
with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
    json.dump(payload, f)
    path = f.name
try:
    r = gh("api", "-X", "PUT", f"repos/{REPO}/contents/CHANGELOG.md", "--input", path, "--jq", ".commit.sha")
finally:
    os.unlink(path)
if r.returncode != 0:
    sys.exit("could not publish the changelog: " + r.stderr.strip())
print("changelog published, commit", r.stdout.strip())
