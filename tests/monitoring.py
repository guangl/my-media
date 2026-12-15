"""Optional release fixture. No host ports, credentials or persistent volumes."""

import io
import json
import secrets
import tarfile
from pathlib import Path
from urllib.parse import quote


def monitor(stack, client, net, app, browser, eventually, call, read_range):
    password = secrets.token_hex(18)
    def sample():
        return {k: float(v) for k, v in (line.split() for line in call("/metrics").splitlines()
                if line.startswith("mymedia_"))}

    def exercise(label):
        before = sample()
        for _ in range(6):
            call("Catalog", {"query": "film", "allLibraries": True})
            read_range()
        after = sample()
        delta = {k: after[k] - before[k] for k in (
            "mymedia_rpc_requests_total", "mymedia_playback_bytes_total",
            "mymedia_rpc_headers_microseconds_total", "mymedia_cpu_seconds_total")}
        assert delta["mymedia_rpc_requests_total"] >= 6
        assert delta["mymedia_playback_bytes_total"] == 6 * 56
        assert delta["mymedia_rpc_headers_microseconds_total"] > 0
        print(label, delta, "RSS", after["mymedia_resident_bytes"])

    exercise("Before scrape")
    prom = client.containers.create(
        "prom/prometheus:v3.5.0", ["--config.file=/etc/prometheus/sample.yml"],
        network=net.name,
    )
    stack.callback(prom.remove, force=True, v=True)
    config = json.dumps({
        "global": {"scrape_interval": "2s", "scrape_timeout": "1s"},
        "scrape_configs": [{"job_name": "mymedia", "static_configs": [
            {"targets": [app.name + ":8787"]}
        ]}],
    }).encode()
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as archive:
        entry = tarfile.TarInfo("sample.yml")
        entry.size = len(config)
        archive.addfile(entry, io.BytesIO(config))
    prom.put_archive("/etc/prometheus", buf.getvalue())
    prom.start()
    grafana = client.containers.run(
        "grafana/grafana:12.1.1", detach=True, network=net.name,
        environment={"GF_SECURITY_ADMIN_PASSWORD": password, "GF_ANALYTICS_REPORTING_ENABLED":"false",
                     "GF_PLUGINS_PREINSTALL_DISABLED":"true", "GF_ANALYTICS_CHECK_FOR_UPDATES":"false"},
    )
    stack.callback(grafana.remove, force=True, v=True)

    def request(path, body=None):
        script = """
        const [url,password,body]=process.argv.slice(1)
        const headers={'Authorization':'Basic '+Buffer.from('admin:'+password).toString('base64'),
                       'Content-Type':'application/json'}
        const r=await fetch(url,{headers,method:body?'POST':'GET',body:body||undefined,signal:AbortSignal.timeout(3000)})
        console.log(await r.text());if(!r.ok)process.exit(1)
        """
        code, text = browser.exec_run([
            "node","--input-type=module","-e",script,
            "http://" + grafana.name + ":3000/api/" + path,password,
            json.dumps(body) if body else "",
        ])
        if code:
            raise OSError(text[:350])
        return json.loads(text)

    eventually(lambda: request("health")["database"], "ok")
    uid = "mymedia-prometheus"
    request("datasources", {
        "name":"MyMedia", "uid":uid, "type":"prometheus", "access":"proxy",
        "url":"http://" + prom.name + ":9090",
    })
    dashboard = Path(__file__).resolve().parents[1] / "deploy/monitoring/dashboard.json"
    panels = json.loads(dashboard.read_text())
    assert request("dashboards/db", {"dashboard":panels})["status"] == "success"
    assert len(request("dashboards/uid/mymedia-local")["dashboard"]["panels"]) == 8

    def query(expr):
        result = request("datasources/proxy/uid/" + uid + "/api/v1/query?query=" + quote(expr, safe=""))
        return result["data"]["result"]

    eventually(lambda: bool(query('up{job="mymedia"} == 1')), True)
    exercise("During scrape")
    clip = call("Catalog", {"query": "film", "allLibraries": True})["items"][0]
    call("ChangeItems", {"libraryId": clip["libraryId"], "action": "refresh",
                         "ids": [clip["id"]], "revisions": [clip["revision"]]})
    # Enqueue and worker completion each advance the revision.
    def refreshed():
        latest = call("Catalog", {"query": "film", "allLibraries": True})["items"][0]
        return int(latest["revision"]) >= int(clip["revision"]) + 2

    eventually(refreshed, True)
    for panel in panels["panels"]:
        for target in panel["targets"]:
            expr = target["expr"]
            eventually(lambda: bool(query(expr)), True)
            value = query(expr)[0]["value"][1]
            if panel["id"] in (1, 2, 3, 4, 6):
                assert float(value) > 0, (expr, value)
            print(panel["title"], target["refId"], value)
    prom.stop(timeout=3)
    assert call("/healthz") == "ok" and len(read_range()) == 56
    print("Monitoring OK: all Grafana queries, scrape loss, original playback")
