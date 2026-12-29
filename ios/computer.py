"""The computer's half of ios/test.sh: sends a photo when asked to, then accepts a link."""
import json
import pathlib
import sys
import time
import urllib.request

home = pathlib.Path(sys.argv[1])


def ask(path, body=None):
    session = json.loads((home / "config/session.json").read_text())
    data = json.dumps(body).encode() if body else None
    request = urllib.request.Request(f"http://127.0.0.1:{session['port']}{path}", data, {"Cookie": session["cookie"]})
    return json.load(urllib.request.urlopen(request, timeout=5))


def wait(what, look):
    for _ in range(600):
        try:
            if found := look():
                return found
        except (OSError, LookupError):
            pass
        time.sleep(0.3)
    sys.exit(f"waited too long for {what}")


if len(sys.argv) == 2:  # After a failure: what this computer knows.
    state = ask("/api/state")
    sys.exit(json.dumps({k: state[k] for k in ("peers", "incoming", "transfers", "history")}))

shots = pathlib.Path(sys.argv[2])
wait("the test", (shots / "send-me-a-photo").exists)
phone = wait("the phone", lambda: next(p for p in [*ask("/api/state")["peers"], None] if not p or p["device_kind"] == "iphone"))
photo = pathlib.Path(__file__).parent / "Beam/Assets.xcassets/AppIcon.appiconset/icon.png"
print(ask("/api/action", {"action": "send", "peer_id": phone["id"], "paths": [str(photo.resolve())]}))
going = wait("digits to compare", lambda: next((t for t in ask("/api/state")["transfers"] if t["needs_confirm"]), None))
print(ask("/api/action", {"action": "confirm_send", "id": going["id"]}))
offer = wait("the link", lambda: ask("/api/state")["incoming"])[0]
assert offer["urls"] == ["https://example.com/hello"], offer
time.sleep(2)
print(ask("/api/action", {"action": "answer_incoming", "id": offer["id"], "accept": True}))
wait("the end", lambda: any(h["urls"] for h in ask("/api/state")["history"]))
(shots / "link-arrived").touch()
wait("Settings", (shots / "send-over-settings").exists)
print(ask("/api/action", {"action": "send", "peer_id": phone["id"], "paths": [str(photo.resolve())]}))
