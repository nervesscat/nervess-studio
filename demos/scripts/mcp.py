import json, urllib.request, sys
URL = "http://127.0.0.1:7340/mcp"
_id = [0]
_sess = [None]
def rpc(method, params=None):
    _id[0] += 1
    body = json.dumps({"jsonrpc":"2.0","id":_id[0],"method":method,"params":params or {}}).encode()
    h = {"Content-Type":"application/json","Accept":"application/json, text/event-stream"}
    if _sess[0]: h["Mcp-Session-Id"] = _sess[0]
    req = urllib.request.Request(URL, body, h)
    with urllib.request.urlopen(req, timeout=600) as r:
        s = r.headers.get("Mcp-Session-Id")
        if s: _sess[0] = s
        txt = r.read().decode()
    if txt.startswith("event") or txt.startswith("data"):
        txt = [l[5:] for l in txt.splitlines() if l.startswith("data:")][-1]
    return json.loads(txt)
def init():
    return rpc("initialize", {"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"producer","version":"1"}})
def call(_tool, **args):
    name=_tool
    r = rpc("tools/call", {"name":name, "arguments":args})
    if "error" in r: raise RuntimeError(f"{name}: {r['error']}")
    res = r["result"]
    if res.get("isError"): raise RuntimeError(f"{name}: {res['content'][0]['text']}")
    return res.get("structuredContent", res["content"][0]["text"])
def http(method, path, body=None):
    req = urllib.request.Request("http://127.0.0.1:7340"+path, json.dumps(body).encode() if body is not None else None, {"Content-Type":"application/json"}, method=method)
    with urllib.request.urlopen(req, timeout=600) as r: return json.loads(r.read() or "null")
