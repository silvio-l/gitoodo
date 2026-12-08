# dmgbuild settings for the Gitoodo disk image (scripts/release-mac.sh).
# dmgbuild writes the Finder layout itself, so the build needs no Finder window and runs headless.
# Defines passed with -D: app (path to the stapled Gitoodo.app), background (path to the TIFF).
# Icon positions must match the arrow in scripts/dmg/make-background.sh.
import os.path

app = defines["app"]  # noqa: F821 (provided by dmgbuild)
appname = os.path.basename(app)

format = "UDZO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
hide_extension = [appname]

background = defines["background"]  # noqa: F821
window_rect = ((200, 120), (660, 400))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
icon_size = 112
text_size = 13
icon_locations = {appname: (180, 200), "Applications": (480, 200)}
