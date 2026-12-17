"""Exercise the checked-in publish conditions locally, without GitHub credentials."""

import itertools
import subprocess
from pathlib import Path

import yaml

workflow = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
restore = yaml.safe_load(workflow.with_name("restore-image.yml").read_text())
assert restore["permissions"] == {"contents": "read", "packages": "write"}
mirror = restore["jobs"]["restore"]
assert mirror["if"] == "github.ref == 'refs/heads/main'"
verify, push = [step["run"] for step in mirror["steps"] if "run" in step]
for script in (verify, push):
    subprocess.run(["bash", "-n"], input=script, text=True, check=True)
assert ".sha256" not in verify and "org.opencontainers.image.revision" in verify
assert verify.index("| .digest") < verify.index('echo "${digest#sha256:}  $archive" | sha256sum -c -') < verify.index("docker load")
assert "git merge-base --is-ancestor" in verify and "gh release download" in verify
assert push.index("imagetools inspect") < push.index("docker push")
assert "docker build " not in verify + push

jobs = yaml.safe_load(workflow.read_text())["jobs"]
publish = jobs["publish"]
needs = publish["needs"]
assert set(needs) == {"web", "rust", "image", "iphone", "server-web", "apple", "coverage"}
release = publish["steps"][-1]["run"]
create = next(line for line in release.splitlines() if line.startswith("gh release create "))
assert create.endswith('--notes-file notes.md "dmg/$asset" "$archive"')
assert "$archive.sha256" not in release
assert release.index('sha256sum -c "$asset.sha256"') < release.index("gh release create")
assert release.index("sha256sum -c image.tar.gz.sha256") < release.index("gh release create")
assert release.index("gh release create") < release.index("docker push") < release.index("--draft=false")
assert "for delay in 0 10 30" in release
assert 'docker push "$image" && docker buildx imagetools inspect "$image"' in release
conditions = publish["if"].split(" && ")
assert set(conditions) == {
    "success()", "inputs.publish", "github.event_name == 'workflow_dispatch'", "startsWith(github.ref, 'refs/tags/v')"
}
assert set(needs) == set(jobs) - {"publish", "changes"}
assert set(jobs["coverage"]["needs"]) == set(jobs) - {"publish", "coverage"}
assert jobs["coverage"]["if"] == "${{ !cancelled() }}"
assert jobs["coverage"]["steps"][-1]["if"] == "github.event_name == 'push' && github.ref == 'refs/heads/main'"
assert any("python3 tests/ci_scope.py verify" in step.get("run", "") and "if" not in step
           for step in jobs["coverage"]["steps"])
for name, condition in {
    "rust": "== 'full'", "web": "!= 'apple'", "iphone": "!= 'web'", "apple": "!= 'web'",
}.items():
    assert jobs[name]["needs"] == "changes"
    assert jobs[name]["if"] == f"needs.changes.outputs.scope {condition}"
# Both consumers must use the current run's tested UI, including on release.
assert [name for name, job in jobs.items() for step in job["steps"]
        if "bun run build" in step.get("run", "")] == ["web"]
upload = jobs["web"]["steps"][-1]
assert upload["uses"].startswith("actions/upload-artifact@")
assert upload["with"]["name"] == "web-dist"
assert upload["with"]["path"] == "web/dist/"
for consumer in ("image", "server-web"):
    assert jobs[consumer]["needs"] == "web"
    assert any(step.get("uses", "").startswith("actions/download-artifact@")
               and step["with"] == {"name": "web-dist", "path": "web/dist"}
               for step in jobs[consumer]["steps"])
build, = [step["with"] for step in jobs["image"]["steps"]
          if step.get("uses", "").startswith("docker/build-push-action@")]
assert build["build-contexts"] == "web-assets=./web/dist"
assert build["load"] and not build.get("push")
assert "COPY --from=web-assets / ./web/dist" in (workflow.parents[2] / "deploy/Dockerfile").read_text()

# Manual release checks may rebuild the Swift tests without instrumentation.
# Save only the coverage products and always execute the measurement on cache hits.
apple_steps = jobs["apple"]["steps"]
restore_tests, = [step for step in apple_steps if step.get("id") == "swift"]
save_tests, = [step for step in apple_steps if step.get("uses", "").startswith("actions/cache/save@")]
measure, = [step for step in apple_steps if step.get("id") == "measure"]
assert apple_steps.index(restore_tests) < apple_steps.index(save_tests) < apple_steps.index(measure)
assert save_tests["with"]["path"] == restore_tests["with"]["path"]
assert "restore-keys" not in restore_tests["with"]
assert all(part in restore_tests["with"]["key"] for part in (
    "runner.arch", "steps.xcode.outputs.build", "apple/Package.*", "apple/Sources/**", "apple/Tests/**",
))
assert "if" not in measure and "bash tests/apple-coverage.sh" in measure["run"]
assert "if" not in jobs["server-web"] and "if" not in jobs["image"]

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

# Interpret only these four supported Actions predicates. Changes to the
# workflow syntax require updating the test; never execute workflow text.
allowed = []
for results in itertools.product(["success", "failure", "cancelled", "skipped"], repeat=len(needs)):
    for event, enabled in itertools.product(("push", "pull_request", "workflow_dispatch"), (False, True)):
        for ref in ("refs/heads/main", "refs/tags/v0.1.0", "refs/tags/other"):
            predicates = {
                "success()": all(value == "success" for value in results),
                "github.event_name == 'workflow_dispatch'": event == "workflow_dispatch",
                "inputs.publish": enabled,
                "startsWith(github.ref, 'refs/tags/v')": ref.startswith("refs/tags/v"),
            }
            if all(predicates[key] for key in conditions):
                allowed.append((results, event, enabled, ref))
assert allowed == [(("success",) * len(needs), "workflow_dispatch", True, "refs/tags/v0.1.0")]
print(f"Publish gate OK: one permitted case in {18 * 4 ** len(needs)} simulations")
