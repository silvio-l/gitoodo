# shellcheck shell=sh
last_green_push() {
  python3 -I -c '
import json, os, subprocess, urllib.error, urllib.request

api = os.environ["API_URL"].rstrip("/")
repo = os.environ["REPO"]
workflow = os.environ["WORKFLOW_NAME"]
contexts = {
    f"{workflow} / {os.environ[key]} (push)"
    for key in ("FULL_JOB_NAME", "DOCS_JOB_NAME")
}
# The combined-status endpoint returns the latest status in each context on both forges.
# A successful docs job also proves the tree had no code changes since a verified baseline.
# Never use the current commit, a PR/manual status, or a skipped/cancelled full job.
ancestors = subprocess.check_output(
    ["git", "rev-list", "--first-parent", "--max-count=21", os.environ["HEAD_SHA"]],
    text=True,
).splitlines()[1:]
for sha in ancestors:
    request = urllib.request.Request(
        f"{api}/repos/{repo}/commits/{sha}/status?limit=100",
        headers={"Authorization": "token " + os.environ["GH_TOKEN"]},
    )
    try:
        with urllib.request.urlopen(request, timeout=3) as response:
            statuses = json.load(response).get("statuses") or []
    except urllib.error.HTTPError as error:
        if error.code == 404:
            continue
        break
    except (OSError, ValueError):
        break
    # Older Forgejo versions record skips as success, with a different description.
    if any(
        s.get("context") in contexts
        and s.get("status") == "success"
        and (s.get("description") or "").startswith("Successful in ")
        for s in statuses
    ):
        print(sha)
        break
' 2>/dev/null
}
