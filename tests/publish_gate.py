"""Exercise the checked-in publish conditions locally, without GitHub credentials."""

import itertools
import os
import subprocess
from configparser import ConfigParser
from pathlib import Path
from tempfile import TemporaryDirectory

import yaml

from ci_scope import FULL_JOBS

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

config = yaml.safe_load(workflow.read_text())
events = config[True]  # PyYAML reads the unquoted "on" key as a boolean.
assert events["push"]["branches"] == ["main"]
assert {"web/**", "apple/**"} <= set(events["push"]["paths-ignore"])
assert not {"web/**", "apple/**"}.intersection(events["pull_request"]["paths-ignore"])
assert events["workflow_dispatch"]["inputs"]["publish"]["default"] is False
community = yaml.safe_load(workflow.with_name("community.yml").read_text())
assert set(community[True]) == {"workflow_dispatch", "pull_request"}
assert community["jobs"]["docs"]["if"] == (
    "github.event_name == 'workflow_dispatch' || github.event.pull_request.head.repo.full_name != github.repository"
)
jobs = config["jobs"]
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
full = "needs.changes.outputs.scope == 'full'"
assert set(jobs["coverage"]["needs"]) == FULL_JOBS | {"changes"}
assert jobs["coverage"]["if"] == "${{ !cancelled() && needs.changes.outputs.scope == 'full' }}"
assert any("python3 tests/ci_scope.py verify" in step.get("run", "") and "if" not in step
           for step in jobs["coverage"]["steps"])
plan, = [step for step in jobs["changes"]["steps"] if step.get("id") == "plan"]
assert plan["env"]["HEAD_REPO"] == "${{ github.event.pull_request.head.repo.full_name }}"
assert plan["run"] == "python3 tests/ci_scope.py plan"
for name in ("server-web", "rust", "web", "iphone", "apple"):
    assert jobs[name]["needs"] == "changes"
    assert jobs[name]["if"] == full
phone_tests, = [step for step in jobs["iphone"]["steps"]
                if "-scheme PhonePlaybackTests" in step.get("run", "")]
assert "if" not in phone_tests and not phone_tests.get("continue-on-error")
phone_script = phone_tests["run"]
subprocess.run(["bash", "-n"], input=phone_script, text=True, check=True)
assert '-destination "id=$device" test' in phone_script
assert "build-for-testing" in phone_script and "variant=Mac Catalyst" in phone_script
# Full runs must use the same tested UI for acceptance and the release image.
assert [name for name, job in jobs.items() for step in job["steps"]
        if "bun run build" in step.get("run", "")] == ["web"]
upload = jobs["web"]["steps"][-1]
assert upload["uses"].startswith("actions/upload-artifact@")
assert upload["with"]["name"] == "web-dist"
assert upload["with"]["path"] == "web/dist/"
for consumer in ("image", "acceptance"):
    steps = jobs[consumer]["steps"]
    download, = [step for step in steps if step.get("uses", "").startswith("actions/download-artifact@")]
    assert download["with"] == {"name": "web-dist", "path": "web/dist"}
    if consumer == "image":
        assert download["if"] == full
    else:
        assert "if" not in download
assert jobs["image"]["needs"] == ["changes", "web"]
assert " ".join(jobs["image"]["if"].split()) == (
    "!cancelled() && needs.changes.result == 'success' && "
    "((needs.changes.outputs.scope == 'linux' && needs.web.result == 'skipped') || "
    "(needs.changes.outputs.scope == 'full' && needs.web.result == 'success'))"
)

acceptance = jobs["acceptance"]
assert acceptance["needs"] == "web" and "if" not in acceptance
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
update, = [step for step in steps if step.get("run", "").startswith("git submodule update --init -- ")]
services = {"metadata", "subtitles", "organizer", "inspector", "subscriptions", "translation"}
assert set(update["run"].split(" -- ")[1].split()) == {f"server/{service}" for service in services}
assert all("--remote" not in step.get("run", "") for step in steps)
install, = [step for step in steps if step.get("run") == "bun install --frozen-lockfile"]
contracts, = [step for step in steps if step.get("run") == "python3 tests/service_contracts.py"]
integration, = [step for step in steps if step.get("id") == "integration"]
assert steps.index(checkout) < steps.index(update) < steps.index(install)
assert steps.index(install) < steps.index(contracts) < steps.index(integration)
assert all("if" not in step and not step.get("continue-on-error") for step in (update, install, contracts))
setup, = [step for step in steps if "ci-deps.sh start postgres" in step.get("run", "")]
browser, = [step for step in steps if "ci-deps.sh start browser" in step.get("run", "")]
ready, = [step for step in steps if "ci-deps.sh wait packages" in step.get("run", "")]
assert steps.index(setup) < steps.index(browser) < steps.index(ready) < steps.index(integration)
assert "pg_isready -h 127.0.0.1" in ready["run"]
assert "ci-deps.sh wait packages postgres pg-image valkey-image browser" in ready["run"]
assert all("if" not in step for step in (setup, browser, ready, integration))
assert "bash tests/server-coverage.sh" in integration["run"]
coverage_script = (workflow.parents[2] / "tests/server-coverage.sh").read_text()
for service in ("translation", "subtitles", "metadata"):
    command = f"cargo build --locked --manifest-path {service}/Cargo.toml"
    assert coverage_script.index(command) < coverage_script.index("cargo llvm-cov show-env")
assert 'export MYMEDIA_TEST_SUBTITLES_BIN="$PWD/subtitles/target/debug/mymedia-subtitles"' in coverage_script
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
assert build["platforms"] == "linux/amd64"
assert build["build-contexts"] == "${{ needs.changes.outputs.scope == 'full' && 'web-assets=./web/dist' || '' }}"
assert build["load"] and not build.get("push")
deploy = workflow.parents[2] / "deploy"
dockerfile = (deploy / "Dockerfile").read_text()
assert "COPY --from=ui /src/web/dist/ /" in dockerfile
assert "COPY --from=web-assets / ./web/dist" in dockerfile
assert [line for line in dockerfile.splitlines() if "server/translation" in line] == [
    "COPY server/translation/core/ translation/core/"
]
for package in ("acquisition", "subscriptions"):
    expected = [
        f"COPY server/{package}/Cargo.toml server/{package}/build.rs {package}/",
        f"COPY server/{package}/src/ {package}/src/",
    ]
    if package == "subscriptions":
        expected.insert(1, "COPY server/subscriptions/core/ subscriptions/core/")
    assert [line for line in dockerfile.splitlines() if f"server/{package}" in line] == expected
for config in deploy.glob("compose*.yaml"):
    for service, settings in yaml.safe_load(config.read_text())["services"].items():
        if service in services:
            for key in settings.get("environment", {}):
                assert not any(token in key.upper() for token in ("DATABASE", "POSTGRES", "VALKEY", "REDIS")), (config, service, key)
compose = yaml.safe_load((deploy / "compose.yaml").read_text())
base = compose["services"]
assert compose["networks"]["backend"]["internal"] is True
assert base["mymedia"]["networks"] == ["backend"]
upstream = {"metadata", "subtitles", "discovery", "integrations", "translation"}
for config in deploy.glob("compose*.yaml"):
    group = yaml.safe_load(config.read_text())["services"]
    host = group.get("mymedia", {})
    assert host.get("networks", ["backend"]) == ["backend"], config
    for key in host.get("environment", {}):
        assert key not in {
            "QB_URL", "QB_USER", "QB_PASSWORD", "WEBHOOK", "WEBHOOK_AUTHORIZATION",
            "MYMEDIA_RELEASE_URL", "MYMEDIA_QBITTORRENT_URL", "MYMEDIA_QBITTORRENT_PASSWORD",
            "MYMEDIA_APPRISE_URL", "MYMEDIA_APPRISE_KEY", "XUNLEI_URL", "XUNLEI_API_KEY",
            "TMDB_API_KEY", "MYMEDIA_SUBTITLE_MIRROR",
            "MYMEDIA_METADATA_TRANSLATION_URL", "MYMEDIA_METADATA_TRANSLATION_TOKEN",
            "MYMEDIA_METADATA_TMDB", "MYMEDIA_SUBTITLE_FALLBACK_MIRRORS", "MYMEDIA_OPENSUBTITLES_API_KEY",
        }, (config, key)
    for name in upstream.intersection(group):
        service = group[name]
        assert set(service["networks"]) == {"backend", "upstream"}, name
        assert service["read_only"] and "volumes" not in service, name
metadata = yaml.safe_load((deploy / "compose.metadata.yaml").read_text())["services"]
for name in ("MYMEDIA_TMDB_API_KEY", "MYMEDIA_BANGUMI_TOKEN"):
    assert metadata["metadata"]["environment"][name] == "${" + name + ":-}"
    assert name not in base["mymedia"]["environment"] and name not in metadata["mymedia"]["environment"]
translation = base["translation"]
assert translation["build"] == "../server/translation"
assert "image" not in translation and "command" not in translation
assert translation["profiles"] == ["translation"]
tools = yaml.safe_load((deploy / "compose.tools.yaml").read_text())["services"]
assert tools["mymedia"]["environment"]["MYMEDIA_SUBTITLE_FALLBACK_ENABLED"] == "${MYMEDIA_SUBTITLE_FALLBACK_MIRRORS:+1}"
assert tools["subtitles"]["environment"]["MYMEDIA_SUBTITLE_FALLBACK_MIRRORS"] == "${MYMEDIA_SUBTITLE_FALLBACK_MIRRORS:-}"
for service, port in (("inspector", 8793), ("organizer", 8792), ("subtitles", 8791)):
    name = f"MYMEDIA_{service.upper()}_URL"
    assert service not in base and base["mymedia"]["environment"][name] == "${" + name + ":-}"
    assert tools["mymedia"]["environment"][name] == f"http://{service}:{port}"
    assert tools[service]["build"] == f"../server/{service}"
    assert tools[service]["read_only"] and "ports" not in tools[service] and "volumes" not in tools[service]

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
runtime, = [step for step in jobs["image"]["steps"] if "tests/release.py" in step.get("run", "")]
assert "if" not in runtime and "MYMEDIA_MONITOR_TEST=1" in runtime["run"]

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
