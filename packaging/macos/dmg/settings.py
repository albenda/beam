# The window of the disk image, for dmgbuild: dmgbuild -s settings.py -D app=... -D picture=... Beam out.dmg
app = defines["app"]  # noqa: F821

format = "UDZO"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = app + "/Contents/Resources/Beam.icns"
background = defines["picture"]  # noqa: F821

# The picture is 430 high, and the title bar takes 32 more.
window_rect = ((300, 260), (660, 462))
default_view = "icon-view"
show_status_bar = show_tab_view = show_toolbar = show_pathbar = show_sidebar = False
icon_size = 120
text_size = 14
icon_locations = {"Beam.app": (170, 200), "Applications": (490, 200)}
