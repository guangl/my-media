"""Exercise the checked-in publish conditions locally, without GitHub credentials."""

import itertools
import subprocess
from pathlib import Path

import yaml

workflow = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
jobs = yaml.safe_load(workflow.read_text())["jobs"]
publish = jobs["publish"]
needs = publish["needs"]
assert set(needs) == {"server-web", "apple", "coverage"}
conditions = publish["if"].split(" && ")
assert set(conditions) == {
    "success()", "github.event_name == 'push'", "startsWith(github.ref, 'refs/tags/v')"
}
assert set(jobs["coverage"]["needs"]) == {"server-web", "apple"}
for name, job in jobs.items():
    for step in job["steps"]:
        script = step.get("run", "")
        subprocess.run(["bash", "-n"], input=script, text=True, check=True)
        if "docker push" in script or "gh release create" in script:
            assert name == "publish"
            assert "if" not in step
            assert not step.get("continue-on-error")
        if name in needs:
            assert not step.get("continue-on-error")
    assert not job.get("continue-on-error")

# Interpret only these three supported Actions predicates. Changes to the
# workflow syntax require updating the test; never execute workflow text.
allowed = []
for results in itertools.product(["success", "failure", "cancelled", "skipped"], repeat=len(needs)):
    for event in ("push", "pull_request", "workflow_dispatch"):
        for ref in ("refs/heads/main", "refs/tags/v0.1.0", "refs/tags/other"):
            predicates = {
                "success()": all(value == "success" for value in results),
                "github.event_name == 'push'": event == "push",
                "startsWith(github.ref, 'refs/tags/v')": ref.startswith("refs/tags/v"),
            }
            if all(predicates[key] for key in conditions):
                allowed.append((results, event, ref))
assert allowed == [(("success",) * 3, "push", "refs/tags/v0.1.0")]
print("Publish gate OK: one permitted case in 576 simulations")
