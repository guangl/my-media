"""Connect request and response handling shared by subscription service fixtures."""
import json

from protobuf_wire import fields, text

EXECUTE = "/mymedia.subscriptions.v1.SubscriptionsService/Execute"


def request(handler):
    assert handler.path == EXECUTE
    assert handler.headers["Content-Type"] == "application/proto"
    assert handler.headers["Connect-Protocol-Version"] == "1"
    body = dict(fields(handler.rfile.read(int(handler.headers["Content-Length"]))))
    return body[1].decode(), json.loads(body[2])


def reply(handler, result):
    data = text(1, json.dumps(result))
    handler.send_response(200)
    handler.send_header("Content-Type", "application/proto")
    handler.send_header("Content-Length", str(len(data)))
    handler.end_headers()
    handler.wfile.write(data)
