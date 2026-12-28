"""Loopback fixtures for mymedia.translation.v1.TranslationService."""
from protobuf_wire import fields, integer, text

TRANSLATE = "/mymedia.translation.v1.TranslationService/Translate"


def request(handler):
    assert handler.headers["Connect-Protocol-Version"] == "1"
    assert handler.headers["Content-Type"] == "application/proto"
    body = {"texts": [], "fields": [], "subtitle": False}
    for number, value in fields(handler.rfile.read(int(handler.headers["Content-Length"]))):
        if number == 1:
            body["target_language"] = value.decode()
        elif number == 2:
            body["texts"].append(value.decode())
        elif number == 3:
            body["subtitle"] = bool(value)
        elif number == 4:
            body["fields"].append(value.decode())
        elif number == 5:
            context = {"previous": [], "next": []}
            for tag, item in fields(value):
                if tag == 1:
                    pair = dict(fields(item))
                    context["previous"].append([pair[1].decode(), pair[2].decode()])
                elif tag == 2:
                    context["next"].append(item.decode())
            body["context"] = context
    return body


def reply(handler, translations, proofread=False):
    data = b"".join(text(1, line) for line in translations) + integer(2, int(proofread))
    handler.send_response(200)
    handler.send_header("Content-Type", "application/proto")
    handler.send_header("Content-Length", str(len(data)))
    handler.end_headers()
    handler.wfile.write(data)
