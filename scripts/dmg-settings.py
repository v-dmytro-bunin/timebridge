# dmgbuild settings for Timebridge.dmg (see scripts/make-dmg.sh). `app` and `background` come in
# with -D from the script.
import os.path

app = defines.get("app", "dist/Timebridge.app")  # noqa: F821 (dmgbuild injects `defines`)
background = defines.get("background", "dist/dmg-background.tiff")  # noqa: F821

format = "UDZO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = "assets/Timebridge.icns"  # the mounted volume's icon

window_rect = ((200, 160), (660, 420))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
icon_size = 128
text_size = 13
icon_locations = {
    os.path.basename(app): (170, 200),
    "Applications": (490, 200),
}
