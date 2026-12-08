# shellcheck shell=sh
last_green_push() {
  python3 -I -c '
import json, os, urllib.parse, urllib.request

api = os.environ["API_URL"].rstrip("/")
repo = os.environ["REPO"]
branch = urllib.parse.quote(os.environ.get("TARGET_BRANCH", "main"), safe="")
wf_ref = os.environ.get("GITHUB_WORKFLOW_REF", "").split("@", 1)[0]
if "/.github/workflows/" in wf_ref:
    wf = wf_ref.split("/.github/workflows/", 1)[1]
else:
    wf = os.environ.get("WORKFLOW_FILE", "ci.yml")
wf_enc = urllib.parse.quote(wf, safe="")
url = f"{api}/repos/{repo}/actions/workflows/{wf_enc}/runs?branch={branch}&event=push&status=completed&per_page=20"
req = urllib.request.Request(
    url,
    headers={
        "Authorization": "Bearer " + os.environ["GH_TOKEN"],
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": "2022-11-28",
    },
)
try:
    with urllib.request.urlopen(req, timeout=15) as resp:
        runs = json.load(resp).get("workflow_runs") or []
except Exception:
    runs = []
run_id = os.environ.get("RUN_ID", "")
head = os.environ.get("HEAD_SHA", "")
for r in runs:
    if str(r.get("id", "")) == run_id or r.get("head_sha") == head:
        continue
    if r.get("conclusion") == "success" and r.get("head_sha"):
        print(r["head_sha"])
        break
' 2>/dev/null
}
