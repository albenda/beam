#!/usr/bin/env python3
"""The window that installs Beam on Linux: one button, and the system asks for the password."""
import locale
import os
import shutil
import subprocess
import sys
import threading
from pathlib import Path

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

FILES = Path(__file__).resolve().parent
HEBREW = (locale.setlocale(locale.LC_ALL, "") or "").startswith("he") if not os.environ.get("BEAM_LANG") \
    else os.environ["BEAM_LANG"] == "he"
T = {
    "title": ("Install Beam", "התקנת Beam"),
    "about": ("Send files between computers and phones on your own network.",
              "שולחים קבצים בין מחשבים וטלפונים ברשת שלכם."),
    "install": ("Install", "להתקין"),
    "update": ("Update", "לעדכן"),
    "note": ("Your computer will ask for your password.", "המחשב יבקש את הסיסמה שלכם."),
    "wait": ("Installing…", "מתקינים…"),
    "queue": ("The computer is finishing another installation. Beam is next.",
              "המחשב מסיים התקנה אחרת. Beam הבא בתור."),
    "done": ("Beam is installed", "Beam מותקן"),
    "find": ("From now on it is with your other apps.", "מעכשיו הוא נמצא עם שאר התוכנות."),
    "open": ("Open Beam", "לפתוח את Beam"),
    "failed": ("Beam was not installed", "ההתקנה לא הצליחה"),
    "again": ("Try again", "לנסות שוב"),
    "busy": ("Another installation is running on this computer. Wait a few minutes and try again.",
             "במחשב רצה עכשיו התקנה אחרת. מחכים כמה דקות ומנסים שוב."),
    "error": ("Check the internet connection and try again.", "בודקים את החיבור לאינטרנט ומנסים שוב."),
    "other": ("This installer is for Ubuntu, Debian, Mint, Fedora and openSUSE on an Intel or AMD computer.",
              "ההתקנה הזאת מתאימה ל־Ubuntu,‏ Debian,‏ Mint,‏ Fedora ו־openSUSE, במחשב Intel או AMD."),
}


def t(key):
    return T[key][HEBREW]


def command():
    """What installs the package on this system. The package itself is next to this file."""
    if os.uname().machine != "x86_64" or not shutil.which("pkexec"):
        return None
    deb, rpm = str(FILES / "beam.deb"), str(FILES / "beam.rpm")
    if shutil.which("apt-get") and shutil.which("dpkg"):
        # Beam needs nothing that a desktop lacks, but if something is missing, the list of
        # packages may be old, so it is refreshed only after a first try.
        return ["apt", deb]
    if shutil.which("dnf"):
        return ["dnf", rpm]
    if shutil.which("zypper"):
        return ["zypper", rpm]
    return None


# Runs as root. The package is copied first: apt reads it as a user who may not enter this folder.
ROOT = r"""
set -e
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; chmod 755 "$T"
case "$1" in
  apt) cp "$2" "$T/beam.deb"; export DEBIAN_FRONTEND=noninteractive
    i() { apt-get install -y -q --allow-downgrades --reinstall -o DPkg::Lock::Timeout=240 "$T/beam.deb"; }
    i || { apt-get update -q; i; } ;;
  dnf) cp "$2" "$T/beam.rpm"; dnf install -y "$T/beam.rpm" ;;
  zypper) cp "$2" "$T/beam.rpm"; zypper --non-interactive install --allow-unsigned-rpm "$T/beam.rpm" ;;
esac
"""


def remove_home_copy():
    """An older Beam that the script put in the home folder would start instead of this one."""
    home = Path.home()
    share = home / ".local/share/beam"
    if not (share / "beam-app.py").is_file():
        return
    subprocess.run(["systemctl", "--user", "disable", "--now", "beam-engine.service"], capture_output=True)
    for path in (home / ".local/bin/beam", home / ".local/bin/beam-engine",
                 home / ".config/systemd/user/beam-engine.service",
                 home / ".local/share/applications/beam.desktop",
                 home / ".local/share/applications/io.beam.App.desktop"):
        path.unlink(missing_ok=True)
    shutil.rmtree(share, ignore_errors=True)


CSS = b"""
window, .page { background: #17171a; color: #f5f5f7; }
.big { font-size: 26px; font-weight: 700; color: #f5f5f7; }
.text { font-size: 15px; color: #c3c3ca; }
.note { font-size: 13px; color: #a9a9b0; }
button.go { background: #2f78ee; color: #fff; border: 0; box-shadow: none; text-shadow: none;
  border-radius: 22px; min-height: 44px; min-width: 220px; font-size: 16px; font-weight: 600; }
button.go label { color: #fff; }
button.go:hover { background: #4387f4; }
button.go:focus { outline: 2px solid #9cc3ff; outline-offset: 2px; }
spinner { color: #6aa5ff; min-width: 40px; min-height: 40px; }
"""


class Window(Gtk.Window):
    def __init__(self):
        super().__init__(title=t("title"))
        self.set_default_size(500, 440)
        self.set_resizable(False)
        self.set_position(Gtk.WindowPosition.CENTER)
        icon = str(FILES / "beam.png")
        self.set_icon_from_file(icon)
        style = Gtk.CssProvider()
        style.load_from_data(CSS + b'.icon { background: url("%s") center / contain no-repeat; }'
                             % Path(icon).as_uri().encode())
        Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), style,
                                                 Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14, valign=Gtk.Align.CENTER,
                      margin=36)
        # Drawn by the style, so that it stays sharp on a dense screen.
        image = Gtk.Box(halign=Gtk.Align.CENTER, width_request=104, height_request=104)
        image.get_style_context().add_class("icon")
        self.big, self.text, self.note = (self.label(c) for c in ("big", "text", "note"))
        self.button = Gtk.Button(halign=Gtk.Align.CENTER, margin_top=12)
        self.button.get_style_context().add_class("go")
        self.button.connect("clicked", self.clicked)
        self.spinner = Gtk.Spinner(halign=Gtk.Align.CENTER, margin_top=14)
        for part in (image, self.big, self.text, self.button, self.spinner, self.note):
            box.add(part)
        self.add(box)
        self.connect("delete-event", lambda *_: self.busy)
        self.connect("destroy", Gtk.main_quit)
        self.busy, self.finished = False, False
        self.how = command()
        self.show_all()
        old = Path("/usr/bin/beam-engine").exists()
        if self.how:
            self.page(t("title"), t("about"), t("update" if old else "install"), t("note"))
        else:
            self.page(t("title"), t("other"))

    @staticmethod
    def label(name):
        label = Gtk.Label(wrap=True, justify=Gtk.Justification.CENTER, max_width_chars=44)
        label.get_style_context().add_class(name)
        return label

    def page(self, big, text="", button="", note="", wait=False):
        self.big.set_text(big)
        self.text.set_text(text)
        self.note.set_text(note)
        self.button.set_label(button)
        self.button.set_visible(bool(button))
        self.spinner.set_visible(wait)
        (self.spinner.start if wait else self.spinner.stop)()
        if button:
            self.button.grab_focus()

    def clicked(self, _button):
        if self.finished:
            self.open_beam()
            return
        self.busy = True
        self.page(t("wait"), wait=True)
        threading.Thread(target=self.install, daemon=True).start()

    def install(self):
        run = subprocess.Popen(["pkexec", "/bin/sh", "-c", ROOT, "beam-install", *self.how],
                               stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               text=True, errors="replace")
        output = ""
        for line in run.stdout:
            output += line
            GLib.idle_add(self.text.set_text, t("queue") if "Waiting for" in line else "")
        code = run.wait()
        if code == 0:
            remove_home_copy()
        GLib.idle_add(self.ended, code, output)

    def ended(self, code, output):
        self.busy = False
        if code == 0:
            self.finished = True
            self.page(t("done"), t("find"), t("open"))
        elif code == 126:  # the password window was closed
            self.page(t("title"), t("about"), t("install"), t("note"))
        else:
            print(output, file=sys.stderr)
            lines = [x for x in output.strip().splitlines() if x.strip()]
            self.page(t("failed"), t("busy" if "lock" in output else "error"), t("again"),
                      lines[-1][:160] if lines else "")

    def open_beam(self):
        subprocess.Popen(["/usr/bin/beam"], start_new_session=True, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, cwd=str(Path.home()))
        self.button.set_sensitive(False)
        GLib.timeout_add(1200, Gtk.main_quit)


if __name__ == "__main__":
    if HEBREW:
        Gtk.Widget.set_default_direction(Gtk.TextDirection.RTL)
    Gtk.Settings.get_default().set_property("gtk-application-prefer-dark-theme", True)
    Window()
    Gtk.main()
