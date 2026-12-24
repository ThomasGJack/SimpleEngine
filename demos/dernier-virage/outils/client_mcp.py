"""Client MCP minimal : python client_mcp.py outil '{"arg": 1}' [outil args …]. Images dans $SE_DEMO_SORTIE/captures.
Le moteur tourne avec --mcp --mcp-port 7899 --mcp-config $SE_DEMO_SORTIE/mcp.toml."""
import base64, json, os, pathlib, sys, time, tomllib, urllib.request
ROOT = pathlib.Path(os.environ.get("SE_DEMO_SORTIE", "sortie"))
conf = tomllib.loads((ROOT / "mcp.toml").read_text(encoding="utf8"))
URL = "http://127.0.0.1:" + os.environ.get("SE_DEMO_PORT", "7899") + "/mcp"
H = {"Authorization": "Bearer " + conf["clients"][0]["token"], "Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
def post(body, wait=True):
    req = urllib.request.Request(URL, json.dumps(body).encode(), H)
    with urllib.request.urlopen(req, timeout=600) as r:
        if r.headers.get("Mcp-Session-Id"): H["Mcp-Session-Id"] = r.headers["Mcp-Session-Id"]
        text = r.read().decode("utf8")
    for line in reversed([l[5:].strip() for l in text.splitlines() if l.startswith("data:")] or [text]):
        if line.startswith("{") and ("result" in line or "error" in line): return json.loads(line)
def start():
    post({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "demo", "version": "1"}}})
    post({"jsonrpc": "2.0", "method": "notifications/initialized"})
def call(name, args=None):
    r = post({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args or {}}})
    if "error" in r: return "ERREUR " + json.dumps(r["error"], ensure_ascii=False)
    out = "ERREUR " if r["result"].get("isError") else ""
    for c in r["result"]["content"]:
        if c["type"] == "text": out += c["text"] + "\n"
        else:
            d = ROOT / "captures"; d.mkdir(exist_ok=True); p = d / f"{name}_{int(time.time()*1000)}.png"
            p.write_bytes(base64.b64decode(c["data"])); out += f"IMAGE {p}\n"
    return out
if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf8"); start(); a = sys.argv[1:]
    for n, j in zip(a[::2], a[1::2]): print("##", n); print(call(n, json.loads(j))[:6000])
