"""Exercise the checked-in publish conditions locally, without GitHub credentials."""

import itertools
import os
import subprocess
from configparser import ConfigParser
from pathlib import Path
from tempfile import TemporaryDirectory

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
assert set(needs) == {"web", "rust", "image", "iphone", "server-web", "acceptance", "apple", "dmg", "coverage"}
release = publish["steps"][-1]["run"]
create = next(line for line in release.splitlines() if line.startswith("gh release create "))
assert 'flags=(--prerelease --latest=false)' in release and '"${flags[@]}"' in create
assert create.endswith('--notes-file notes.md "dmg/$asset" "phone/$phone" "$archive"')
assert release.index('sha256sum -c "$phone.sha256"') < release.index("gh release create")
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
assert set(jobs["coverage"]["needs"]) == set(jobs) - {"publish", "coverage", "dmg"}
dmg = jobs["dmg"]
assert dmg["if"] == publish["if"].removeprefix("success() && ")
assert dmg["steps"][0]["with"]["fetch-depth"] == 0
assert "deploy/package-macos.sh" in dmg["steps"][-2]["run"]
assert dmg["steps"][-1]["with"]["name"] == "verified-dmg"
assert jobs["coverage"]["if"] == "${{ !cancelled() }}"
assert jobs["coverage"]["steps"][-1]["if"] == "github.event_name == 'push' && github.ref == 'refs/heads/main'"
assert any("python3 tests/ci_scope.py verify" in step.get("run", "") and "if" not in step
           for step in jobs["coverage"]["steps"])
for name, condition in {
    "server-web": "!= 'apple'", "rust": "== 'full'", "web": "!= 'apple'", "iphone": "!= 'web'", "apple": "!= 'web'",
}.items():
    assert jobs[name]["needs"] == "changes"
    assert jobs[name]["if"] == f"needs.changes.outputs.scope {condition}"
phone_tests, = [step for step in jobs["iphone"]["steps"]
                if "-scheme PhonePlaybackTests" in step.get("run", "")]
assert "if" not in phone_tests and not phone_tests.get("continue-on-error")
phone_script = phone_tests["run"]
subprocess.run(["bash", "-n"], input=phone_script, text=True, check=True)
assert '-destination "id=$device" test' in phone_script
assert "build-for-testing" in phone_script and "variant=Mac Catalyst" in phone_script
# Both consumers must use the current run's tested UI, including on release.
assert [name for name, job in jobs.items() for step in job["steps"]
        if "bun run build" in step.get("run", "")] == ["web"]
upload = jobs["web"]["steps"][-1]
assert upload["uses"].startswith("actions/upload-artifact@")
assert upload["with"]["name"] == "web-dist"
assert upload["with"]["path"] == "web/dist/"
for consumer in ("image", "acceptance"):
    assert jobs[consumer]["needs"] == "web"
    steps = jobs[consumer]["steps"]
    download, = [step for step in steps if step.get("uses", "").startswith("actions/download-artifact@")]
    assert download["with"] == {"name": "web-dist", "path": "web/dist"}
    assert "if" not in download

acceptance = jobs["acceptance"]
assert acceptance["if"] == "github.event_name == 'workflow_dispatch'"
groups = acceptance["strategy"]["matrix"]["include"]
assert len(groups) == 2
assert sorted(suite for group in groups for suite in group["suites"].split()) == sorted(
    "catalog_load overview_browser playback_load playback_paths scan_load m7 posters".split()
)
load = acceptance["steps"][-1]
assert "if" not in load and load["env"]["SUITES"] == "${{ matrix.suites }}"
assert "for suite in $SUITES" in load["run"] and 'python3 "tests/$suite.py"' in load["run"]
assert "ci-deps.sh wait packages python" in load["run"]

steps = jobs["server-web"]["steps"]
checkout, = [step for step in steps if step.get("uses", "").startswith("actions/checkout@")]
assert not checkout.get("with", {}).get("submodules")
modules = ConfigParser()
modules.read(workflow.parents[2] / ".gitmodules")
translator = modules['submodule "server/translation"']
assert translator["path"] == "server/translation"
assert translator["url"] == "https://github.com/guangl/mymedia-translation.git"
assert translator["branch"] == "latest"
update, = [step for step in steps if step.get("run") == "git submodule update --init --remote -- server/translation"]
integration, = [step for step in steps if step.get("id") == "integration"]
assert steps.index(checkout) < steps.index(update) < steps.index(integration)
setup, = [step for step in steps if "ci-deps.sh start postgres" in step.get("run", "")]
browser, = [step for step in steps if "ci-deps.sh start browser" in step.get("run", "")]
ready, = [step for step in steps if "ci-deps.sh wait packages" in step.get("run", "")]
assert steps.index(setup) < steps.index(browser) < steps.index(ready) < steps.index(integration)
assert "pg_isready -h 127.0.0.1" in ready["run"]
assert "ci-deps.sh wait packages postgres pg-image redis-image browser" in ready["run"]
assert all("if" not in step for step in (setup, browser, ready, integration))
assert "bash tests/server-coverage.sh" in integration["run"]
coverage_script = (workflow.parents[2] / "tests/server-coverage.sh").read_text()
translator_build = "cargo build --locked --manifest-path translation/Cargo.toml"
assert coverage_script.index(translator_build) < coverage_script.index("cargo llvm-cov show-env")
for command in ("bun run vitest run --config vitest.coverage.mjs", "python3 tests/web_scenarios.py"):
    assert coverage_script.index(command) < coverage_script.index("python3 tests/check_coverage.py server-web")
assert coverage_script.index("web_pid=$!") < coverage_script.index("cargo test --locked --workspace")
assert coverage_script.index("cargo test --locked --workspace") < coverage_script.index('wait "$web_pid"') < coverage_script.index("python3 tests/startup.py")
# An intermediate failure in the background subshell must still fail the job.
web_start = coverage_script[coverage_script.index("(\n  cd web"):coverage_script.index("cd server\n")]
web_join = coverage_script[coverage_script.index('wait "$web_pid"'):coverage_script.index("server/target/debug/mymedia --check-images")]
with TemporaryDirectory() as tmp:
    for folder in ("web", "coverage"):
        (Path(tmp) / folder).mkdir()
    for failure in ("build:coverage", "vitest", "browser", "none"):
        script = """set -euo pipefail
bun() { [[ "$2" != "$FAILURE" ]]; }
python3() { [[ "$FAILURE" != browser ]]; }
""" + web_start + web_join
        result = subprocess.run(["bash", "-c", script], cwd=tmp, env=dict(os.environ, FAILURE=failure))
        assert (result.returncode == 0) == (failure == "none"), failure

build, = [step["with"] for step in jobs["image"]["steps"]
          if step.get("uses", "").startswith("docker/build-push-action@")]
assert build["build-contexts"] == "web-assets=./web/dist"
assert build["load"] and not build.get("push")
deploy = workflow.parents[2] / "deploy"
dockerfile = (deploy / "Dockerfile").read_text()
assert "COPY --from=web-assets / ./web/dist" in dockerfile
assert "server/translation" not in dockerfile
translation = yaml.safe_load((deploy / "compose.yaml").read_text())["services"]["translation"]
assert "build" not in translation and "command" not in translation
assert translation["image"] == "ghcr.io/guangl/mymedia-translation:latest"
assert translation["pull_policy"] == "always"
assert translation["profiles"] == ["translation"]

# Manual acceptance probes reuse the instrumented test bundle after coverage export.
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
assert measure["run"].index("bash tests/apple-coverage.sh") < measure["run"].index(
    "python3 tests/coverage_suites.py --mac-acceptance --workers 3")
assert "for suite in scan_load posters offline m7 segments subtitles mount_recovery; do" in measure["run"]
assert "if" not in jobs["image"]

# A setup failure must survive the shell boundary even if the last install succeeds.
helper = workflow.parents[2] / "tests/ci-deps.sh"
with TemporaryDirectory() as tmp:
    env = dict(os.environ, RUNNER_TEMP=tmp)
    for name, command in (("first", "false"), ("second", "true")):
        subprocess.run(["bash", helper, "start", name, command], env=env, check=True)
    result = subprocess.run(["bash", helper, "wait", "first", "second"], env=env,
                            capture_output=True, text=True, timeout=10)
    assert result.returncode == 1 and "first setup failed" in result.stdout
    subprocess.run(["bash", helper, "wait", "second"], env=env, check=True, timeout=10)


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
    # The job outcomes affect only success(), independent of event and ref.
    succeeded = all(value == "success" for value in results)
    for event, enabled in itertools.product(("push", "pull_request", "workflow_dispatch"), (False, True)):
        for ref in ("refs/heads/main", "refs/tags/v0.1.0", "refs/tags/other"):
            predicates = {
                "success()": succeeded,
                "github.event_name == 'workflow_dispatch'": event == "workflow_dispatch",
                "inputs.publish": enabled,
                "startsWith(github.ref, 'refs/tags/v')": ref.startswith("refs/tags/v"),
            }
            if all(predicates[key] for key in conditions):
                allowed.append((results, event, enabled, ref))
assert allowed == [(("success",) * len(needs), "workflow_dispatch", True, "refs/tags/v0.1.0")]
print(f"Publish gate OK: one permitted case in {18 * 4 ** len(needs)} simulations")
