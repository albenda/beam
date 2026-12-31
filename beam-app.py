#!/usr/bin/python3
"""Native GTK3 + WebKit2 Wayland Desktop Shell for Beam."""

import hmac
import json
import os
import secrets
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from pathlib import Path

# Prevent NVIDIA Wayland GBM EGL crash in WebKit2GTK 2.52
os.environ.setdefault("WEBKIT_DISABLE_DMABUF_RENDERER", "1")


def _resolve_beam_root() -> Path:
    if env_root := os.environ.get("BEAM_ROOT"):
        p = Path(env_root)
        if (p / "assets").is_dir():
            return p
    here = Path(__file__).resolve().parent
    if (here / "assets").is_dir():
        return here
    homes = [Path.home() / ".local/share/beam", Path("/usr/share/beam")]
    if here == Path("/usr/bin"):
        homes.reverse()
    for candidate in homes:
        if (candidate / "assets").is_dir():
            return candidate
    return here


def _resolve_engine_bin() -> Path:
    # The installed package uses its own engine, even if an older Beam is still in the home folder.
    installed = Path("/usr/bin/beam-engine")
    if Path(__file__).resolve().parent == installed.parent and installed.is_file():
        return installed
    for candidate in (
        Path.home() / ".local/bin/beam-engine",
        Path("/usr/bin/beam-engine"),
        Path(__file__).resolve().parent / "target/release/beam-engine",
    ):
        if candidate.is_file():
            return candidate
    return Path.home() / ".local/bin/beam-engine"


def read_session() -> dict | None:
    """The address of the running engine and the secret to use it, readable by this user only."""
    base = os.environ.get("BEAM_CONFIG_DIR")
    if not base:
        base = os.path.join(os.environ.get("XDG_CONFIG_HOME") or str(Path.home() / ".config"), "Beam")
    try:
        return json.loads((Path(base) / "session.json").read_text())
    except (OSError, ValueError):
        return None


BEAM_ROOT = _resolve_beam_root()
ENGINE_BIN = _resolve_engine_bin()
ICON_PNG = BEAM_ROOT / "assets/beam-256.png"
ICON_NOTIF = str(BEAM_ROOT / "assets/beam-128.png")

# "beam send --to Mac notes.txt" in a terminal is for the engine, and needs no window.
# A file with one of these names is "./send".
COMMANDS = ("send", "devices", "last", "add", "remove", "mcp", "help", "--help", "-h")
if len(sys.argv) > 1 and sys.argv[1] in COMMANDS:
    os.execv(str(ENGINE_BIN), [str(ENGINE_BIN), *sys.argv[1:]])

try:
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    gi.require_version("WebKit2", "4.1")
    from gi.repository import Gdk, GdkPixbuf, Gio, GLib, Gtk, WebKit2
except Exception:
    os.execv(str(ENGINE_BIN), [str(ENGINE_BIN), "--open-window"])


def uri_to_local_path(uri: str) -> str | None:
    uri = uri.strip()
    if not uri.startswith("file://"):
        return None
    parsed = urllib.parse.urlparse(uri)
    path = urllib.parse.unquote(parsed.path)
    return path if os.path.exists(path) else None


class DesktopNotifier:
    """Fires native freedesktop/GNOME notifications with clickable Accept/Decline actions."""

    def __init__(self, post_action_cb, present_cb):
        self.post_action = post_action_cb
        self.present_cb = present_cb
        self.bus = None
        self.notif_to_offer: dict[int, tuple[str, dict]] = {}
        try:
            self.bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
            self.bus.signal_subscribe(
                "org.freedesktop.Notifications",
                "org.freedesktop.Notifications",
                "ActionInvoked",
                "/org/freedesktop/Notifications",
                None,
                Gio.DBusSignalFlags.NONE,
                self._on_action_invoked,
            )
        except Exception:
            self.bus = None

    def _notify(self, summary: str, body: str, actions: list[str], urgency: int = 1) -> int:
        if not self.bus:
            return 0
        try:
            hints = {"urgency": GLib.Variant("y", urgency), "desktop-entry": GLib.Variant("s", "beam")}
            res = self.bus.call_sync(
                "org.freedesktop.Notifications",
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "Notify",
                GLib.Variant(
                    "(susssasa{sv}i)",
                    ("Beam", 0, ICON_NOTIF, summary, body, actions, hints, 15000),
                ),
                GLib.VariantType("(u)"),
                Gio.DBusCallFlags.NONE,
                2000,
                None,
            )
            return int(res.unpack()[0])
        except Exception:
            return 0

    def notify_incoming(self, offer: dict, lang: str = "en"):
        he = lang == "he"
        sender = offer.get("sender_name", "מכשיר קרוב" if he else "Nearby Device")
        summary_txt = offer.get("summary", "קובץ" if he else "File")
        title = f"בקשת שיתוף מ־{sender}" if he else f"{sender} wants to share"
        body = GLib.markup_escape_text(summary_txt)
        if code := offer.get("code"):
            # Accept is right here, so the digits to compare must be here too.
            label = "אותו קוד במסך השני?" if he else "Same code on the other screen?"
            body += f"\n{label} \u2066{code[:3]} {code[3:]}\u2069"
        actions = (
            ["accept", "קבל ושמור", "decline", "דחה", "default", "פתח"]
            if he
            else ["accept", "Accept", "decline", "Decline", "default", "Open"]
        )
        nid = self._notify(title, body, actions, urgency=2)
        if nid:
            self.notif_to_offer[nid] = ("incoming", offer)

    def notify_completed(self, entry: dict, lang: str = "en"):
        # Agents that talk to each other don't call for the person each time.
        if entry.get("direction") != "receive" or (entry.get("agent") and entry.get("text")):
            return
        he = lang == "he"
        sender = entry.get("peer_name", "AirDrop")
        summary_txt = entry.get("summary", "קובץ" if he else "File")
        title = f"התקבל ב־Beam מ־{sender}" if he else f"Received from {sender}"
        if entry.get("text"):
            # Only the window can copy, and a notification is no place for what may be a password.
            nid = self._notify(title, "הטקסט מחכה ב־Beam" if he else "The text is waiting in Beam",
                               ["default", "הצג" if he else "Show"], urgency=1)
            if nid:
                self.notif_to_offer[nid] = ("text", entry)
            return
        paths = entry.get("paths") or []
        folder = GLib.markup_escape_text(os.path.basename(os.path.dirname(paths[0]))) if paths else ""
        what = GLib.markup_escape_text(summary_txt)
        if not folder:
            body = what
        elif he:
            body = f"{what} נשמר ב־{folder}"
        else:
            body = f"{what} saved to {folder}"
        actions = (
            ["open", "פתח", "folder", "הצג בתיקייה"]
            if he
            else ["open", "Open", "folder", "Show in Folder"]
        )
        nid = self._notify(title, body, actions, urgency=1)
        if nid:
            self.notif_to_offer[nid] = ("completed", entry)

    def _on_action_invoked(self, _conn, _sender, _path, _iface, _sig, params):
        nid, action_key = params.unpack()
        item = self.notif_to_offer.pop(int(nid), None)
        if not item:
            return
        kind, payload = item
        if kind == "incoming":
            oid = payload.get("id", "")
            if action_key == "accept":
                self.post_action({"action": "answer_incoming", "id": oid, "accept": True, "trust_sender": False})
            elif action_key == "decline":
                self.post_action({"action": "answer_incoming", "id": oid, "accept": False, "trust_sender": False})
            else:
                GLib.idle_add(self.present_cb)
        elif kind == "completed":
            paths = payload.get("paths") or []
            urls = payload.get("urls") or []
            target = (paths[0] if paths else (urls[0] if urls else ""))
            if action_key == "open" and target:
                self.post_action({"action": "open_path", "path": target})
            elif action_key == "folder" and paths:
                self.post_action({"action": "reveal_path", "path": paths[0]})
            else:
                GLib.idle_add(self.present_cb)
        elif kind == "text":
            GLib.idle_add(self.present_cb)


class BeamApplication(Gtk.Application):
    def __init__(self, screenshot_path: str | None = None):
        super().__init__(
            application_id="io.beam.App",
            flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE,
        )
        self.window: Gtk.ApplicationWindow | None = None
        self.webview: WebKit2.WebView | None = None
        self.engine_proc: subprocess.Popen | None = None
        self.session: dict | None = None
        self.screenshot_path = screenshot_path
        self.pending_cli_files: list[str] = []
        self.page_loaded = False
        self.sse_stop = False
        self.awake = 0
        self.notifier = DesktopNotifier(self._post_action_bg, self._present_window)

    def _request(self, path: str, data: bytes | None = None, session: dict | None = None):
        session = session or self.session or {}
        return urllib.request.Request(
            f"http://127.0.0.1:{session.get('port', 0)}{path}",
            data=data,
            headers={"Cookie": session.get("cookie", ""), "Content-Type": "application/json"},
        )

    def _find_engine(self) -> bool:
        session = read_session()
        if not session:
            return False
        try:
            # The file may be left over from a crash, and the port may belong to somebody else's
            # program by now. Whoever answers has to show that they know the key.
            ask = secrets.token_hex(16)
            url = f"http://127.0.0.1:{int(session['port'])}/hello?ask={ask}"
            with urllib.request.urlopen(url, timeout=0.6) as resp:
                said = resp.read(200).decode("ascii", "replace")
            known = hmac.new(session["key"].encode(), f"beam {session['port']} {ask}".encode(), "sha256")
            if hmac.compare_digest(said, known.hexdigest()):
                self.session = session
                return True
        except Exception:
            pass
        return False

    def _ensure_engine(self):
        if self._find_engine():
            return
        env = os.environ.copy()
        env["BEAM_ROOT"] = str(BEAM_ROOT)
        bin_path = ENGINE_BIN if ENGINE_BIN.exists() else (BEAM_ROOT / "target/release/beam-engine")
        self.engine_proc = subprocess.Popen(
            [str(bin_path)],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        deadline = time.time() + 5.0
        while time.time() < deadline and self.engine_proc.poll() is None:
            if self._find_engine():
                return
            time.sleep(0.08)

    def _load_window(self):
        if self.webview and self.session:
            self.webview.load_uri(self.session["url"])
        return False

    def _start_sse_watcher(self):
        def worker():
            cur_lang = "en"
            while not self.sse_stop:
                try:
                    with urllib.request.urlopen(self._request("/api/events"), timeout=45) as resp:
                        for raw in resp:
                            if self.sse_stop:
                                return
                            line = raw.decode("utf-8", errors="replace").strip()
                            if not line.startswith("data: "):
                                continue
                            msg = json.loads(line[6:])
                            mtype = msg.get("type")
                            data = msg.get("data") or {}
                            if mtype == "state":
                                cur_lang = (data.get("me") or {}).get("language", cur_lang)
                                moving = any(t.get("status") == "transferring" for t in data.get("transfers") or [])
                                GLib.idle_add(self._stay_awake, moving, cur_lang == "he")
                            elif mtype == "incoming_prompt":
                                GLib.idle_add(self._present_window)
                                GLib.idle_add(self.notifier.notify_incoming, data, cur_lang)
                            elif mtype == "transfer_completed":
                                GLib.idle_add(self.notifier.notify_completed, data, cur_lang)
                except Exception:
                    time.sleep(1.0)
                    if not self.sse_stop:
                        before = self.session
                        self._ensure_engine()
                        if self.session != before:
                            # A restarted engine has a new secret, so the page must log in again.
                            GLib.idle_add(self._load_window)

        t = threading.Thread(target=worker, daemon=True)
        t.start()

    def _post_action_bg(self, payload: dict):
        def run():
            try:
                req = self._request("/api/action", json.dumps(payload).encode("utf-8"))
                urllib.request.urlopen(req, timeout=4).read()
            except Exception:
                pass
        threading.Thread(target=run, daemon=True).start()

    def _stay_awake(self, moving: bool, he: bool):
        """Hours of copying are often left alone, so the computer must not fall asleep in the middle."""
        if moving and not self.awake:
            why = "קבצים בהעברה" if he else "Files are on their way"
            self.awake = self.inhibit(self.window, Gtk.ApplicationInhibitFlags.SUSPEND, why)
        elif not moving and self.awake:
            self.uninhibit(self.awake)
            self.awake = 0
        return False

    def _present_window(self):
        if self.window:
            self.window.present()
        return False

    def do_command_line(self, command_line: Gio.ApplicationCommandLine) -> int:
        args = command_line.get_arguments()[1:]
        files = []
        i = 0
        while i < len(args):
            if args[i] == "--screenshot" and i + 1 < len(args):
                self.screenshot_path = args[i + 1]
                i += 2
                continue
            p = os.path.abspath(args[i])
            if os.path.exists(p):
                files.append(p)
            i += 1

        self.activate()
        if files:
            if self.page_loaded:
                self._inject_files(files, "send")
            else:
                self.pending_cli_files.extend(files)
        return 0

    def do_startup(self):
        Gtk.Application.do_startup(self)
        GLib.set_prgname("beam")

    def do_activate(self):
        if self.window is not None:
            if self.webview is not None:
                self._load_window()
            self.window.present()
            return

        self._ensure_engine()
        self._start_sse_watcher()

        Gtk.Window.set_default_icon_name("beam")
        self.window = Gtk.ApplicationWindow(application=self, title="Beam")
        self.window.set_default_size(940, 640)
        self.window.set_size_request(680, 500)
        if ICON_PNG.exists():
            try:
                self.window.set_icon_from_file(str(ICON_PNG))
            except Exception:
                pass

        # Native sleek GTK HeaderBar blending seamlessly with Beam's chrome
        header = Gtk.HeaderBar()
        header.set_show_close_button(True)
        header.set_title("Beam")
        self.window.set_titlebar(header)

        content_mgr = WebKit2.UserContentManager()
        content_mgr.register_script_message_handler("beam")
        content_mgr.connect("script-message-received::beam", self._on_js_message)

        self.webview = WebKit2.WebView.new_with_user_content_manager(content_mgr)
        settings = self.webview.get_settings()
        settings.set_enable_webaudio(True)
        settings.set_enable_webgl(True)  # draws the glass

        # Native OS file drag-and-drop into window
        self.webview.drag_dest_add_uri_targets()
        self.webview.connect("drag-data-received", self._on_drag_data_received)
        self.webview.connect("load-changed", self._on_load_changed)

        self.window.add(self.webview)
        self.window.connect("destroy", self._on_destroy)
        self.window.show_all()

        self._load_window()

    def _on_load_changed(self, view: WebKit2.WebView, event: WebKit2.LoadEvent):
        if event == WebKit2.LoadEvent.FINISHED:
            self.page_loaded = True
            if self.pending_cli_files:
                files = list(self.pending_cli_files)
                self.pending_cli_files.clear()
                GLib.timeout_add(250, lambda: (self._inject_files(files, "send"), False)[1])
            if self.screenshot_path:
                GLib.timeout_add(900, self._take_snapshot)

    def _take_snapshot(self):
        if not self.webview or not self.screenshot_path:
            return False

        def on_snap(view, res, _data):
            try:
                surface = view.get_snapshot_finish(res)
                surface.write_to_png(self.screenshot_path)
            except Exception as e:
                print(f"Snapshot error: {e}", file=sys.stderr)
            self.quit()

        self.webview.get_snapshot(
            WebKit2.SnapshotRegion.VISIBLE,
            WebKit2.SnapshotOptions.NONE,
            None,
            on_snap,
            None,
        )
        return False

    def _inject_files(self, paths: list[str], mode: str = "send", point: tuple[int, int] | None = None):
        if not self.webview or not paths:
            return
        where = {"x": point[0], "y": point[1]} if point else None
        js = f"window.beamReceiveNativeFiles && window.beamReceiveNativeFiles({json.dumps(paths)}, {json.dumps(mode)}, {json.dumps(where)});"
        self.webview.evaluate_javascript(js, -1, None, None, None, None, None)

    def _on_drag_data_received(self, _widget, _ctx, x, y, data, _info, _time):
        uris = data.get_uris() or []
        paths = [p for u in uris if (p := uri_to_local_path(u))]
        if paths:
            self._inject_files(paths, "send", (x, y))

    def _on_js_message(self, _mgr, js_result):
        try:
            val = js_result.get_js_value().to_string()
            msg = json.loads(val)
        except Exception:
            return
        cmd = msg.get("cmd")
        if cmd == "pick_files":
            mode = msg.get("mode", "send")
            GLib.idle_add(self._open_file_dialog, mode, msg.get("lang") == "he")
        elif cmd == "pick_folder":
            GLib.idle_add(self._open_folder_dialog, msg.get("lang") == "he", str(msg.get("from") or ""))
        elif cmd == "paste_clipboard":
            GLib.idle_add(self._paste_clipboard)
        elif cmd == "quit":
            # The page asks the engine to stop too; leave it a moment to do so.
            self.sse_stop = True
            GLib.timeout_add(400, self._quit_now)

    def _quit_now(self):
        self.quit()
        return False

    def _open_file_dialog(self, mode: str, he: bool = False):
        dlg = Gtk.FileChooserNative.new(
            "בחירת קבצים לשליחה" if he else "Choose files to send",
            self.window,
            Gtk.FileChooserAction.OPEN,
            "בחירה" if he else "Choose",
            "ביטול" if he else "Cancel",
        )
        dlg.set_select_multiple(True)
        res = dlg.run()
        if res == Gtk.ResponseType.ACCEPT:
            paths = [f for f in dlg.get_filenames() if f and os.path.exists(f)]
            self._inject_files(paths, mode)
        dlg.destroy()
        return False

    def _open_folder_dialog(self, he: bool = False, now: str = ""):
        dlg = Gtk.FileChooserNative.new(
            "התיקייה לקבצים שמגיעים" if he else "Folder for received files",
            self.window,
            Gtk.FileChooserAction.SELECT_FOLDER,
            "בחירה" if he else "Choose",
            "ביטול" if he else "Cancel",
        )
        if os.path.isdir(now):
            dlg.set_current_folder(now)
        if dlg.run() == Gtk.ResponseType.ACCEPT and (path := dlg.get_filename()) and self.webview:
            js = f"window.beamReceiveNativeFolder && window.beamReceiveNativeFolder({json.dumps(path)});"
            self.webview.evaluate_javascript(js, -1, None, None, None, None, None)
        dlg.destroy()
        return False

    def _paste_clipboard(self):
        cb = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        uris = cb.wait_for_uris() or []
        paths = [p for u in uris if (p := uri_to_local_path(u))]
        if paths:
            self._inject_files(paths, "send")
            return False

        # A copied picture, such as a screenshot, becomes a file.
        pixbuf = cb.wait_for_image()
        if pixbuf is not None:
            folder = tempfile.mkdtemp(prefix="beam-")
            out_path = f"{folder}/Screenshot-{int(time.time())}.png"
            try:
                pixbuf.savev(out_path, "png", [], [])
                self._inject_files([out_path], "send")
                return False
            except Exception:
                pass

        # Words open in the text sheet, where the person sees them before they go anywhere.
        text = cb.wait_for_text()
        if text and self.webview:
            js = f"window.beamReceiveNativeText && window.beamReceiveNativeText({json.dumps(text)});"
            self.webview.evaluate_javascript(js, -1, None, None, None, None, None)
        return False

    def _on_destroy(self, *_args):
        self.sse_stop = True
        self.quit()


def main():
    # Crucial for Wayland GNOME Shell to bind window app_id -> beam.desktop & Beam icon!
    GLib.set_prgname("beam")
    GLib.set_application_name("Beam")

    shot = None
    if "--screenshot" in sys.argv:
        idx = sys.argv.index("--screenshot")
        if idx + 1 < len(sys.argv):
            shot = sys.argv[idx + 1]

    app = BeamApplication(screenshot_path=shot)
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    sys.exit(app.run(sys.argv))


if __name__ == "__main__":
    main()
