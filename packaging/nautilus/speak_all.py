"""Nautilus (Files) right-click item: "Read aloud with Speak All" for documents.

Installed to /usr/share/nautilus-python/extensions/; needs python3-nautilus. Without it,
Speak All installs a Nautilus script instead (Right-click → Scripts).
"""
import subprocess
from urllib.parse import unquote, urlparse

from gi.repository import GObject, Nautilus

EXTS = (".pdf", ".epub", ".mobi", ".azw", ".azw3", ".docx", ".odt", ".md", ".markdown", ".txt", ".text", ".html", ".htm")


def _path(f):
    uri = f.get_uri()
    return unquote(urlparse(uri).path) if uri.startswith("file://") else None


class SpeakAllMenu(GObject.GObject, Nautilus.MenuProvider):
    def get_file_items(self, *args):
        files = args[-1]  # Nautilus 4 passes (files); 3.x passed (window, files)
        if len(files) != 1 or files[0].is_directory():
            return []
        path = _path(files[0])
        if not path or not path.lower().endswith(EXTS):
            return []
        item = Nautilus.MenuItem(name="SpeakAll::read", label="Read aloud with Speak All", tip="Read this document aloud")
        item.connect("activate", lambda *_: subprocess.Popen(["speak-all", "open", path], start_new_session=True))
        return [item]
