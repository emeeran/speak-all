// Speak All menu at the mouse pointer.
//
// Linux apps can't add items to other apps' right-click menus, and on Wayland an app can't
// place a window at the pointer. The shell can: this extension shows a real menu where the
// mouse is. `speak-all menu` (the Speak menu shortcut and mouse button) asks for it over
// D-Bus, and falls back to Speak All's own pop-up window when this extension isn't running.
//
// The menu doesn't take focus from the window being read, so "Speak selected" and "Speak
// from cursor" read that window.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import * as BoxPointer from 'resource:///org/gnome/shell/ui/boxpointer.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const BUS_NAME = 'org.speakall.Menu';
const OBJECT_PATH = '/org/speakall/Menu';
const IFACE = `
<node>
  <interface name="org.speakall.Menu">
    <method name="Show"/>
    <property name="Version" type="u" access="read"/>
  </interface>
</node>`;

const ITEMS = [
    ['Speak selected', 'read-selection'],
    ['Speak from cursor', 'read-cursor'],
];

export default class SpeakAllMenu extends Extension {
    enable() {
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this);
        this._dbus.export(Gio.DBus.session, OBJECT_PATH);
        this._owner = Gio.bus_own_name_on_connection(Gio.DBus.session, BUS_NAME, Gio.BusNameOwnerFlags.REPLACE, null, null);
    }

    disable() {
        this._close();
        if (this._owner) {
            Gio.bus_unown_name(this._owner);
            this._owner = 0;
        }
        this._dbus?.unexport();
        this._dbus = null;
        if (this._timeout) {
            GLib.source_remove(this._timeout);
            this._timeout = 0;
        }
    }

    get Version() {
        return 1;
    }

    Show() {
        // Called from D-Bus: build the menu on the next turn of the main loop.
        GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
            this._open();
            return GLib.SOURCE_REMOVE;
        });
    }

    _open() {
        this._close();
        const [x, y] = global.get_pointer();
        Main.layoutManager.setDummyCursorGeometry(x, y, 0, 0);
        const source = Main.layoutManager.dummyCursor;
        const menu = new PopupMenu.PopupMenu(source, 0, St.Side.TOP);
        menu.actor.add_style_class_name('background-menu');
        for (const [label, command] of ITEMS) {
            menu.addAction(label, () => this._run(command));
        }
        Main.layoutManager.uiGroup.add_child(menu.actor);
        menu.actor.hide();
        const manager = new PopupMenu.PopupMenuManager(source);
        manager.addMenu(menu);
        menu.connect('open-state-changed', (_m, open) => {
            if (!open) {
                GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
                    if (this._menu === menu)
                        this._close();
                    return GLib.SOURCE_REMOVE;
                });
            }
        });
        this._menu = menu;
        this._manager = manager;
        menu.open(BoxPointer.PopupAnimation.NONE);
        // Keyboard: the first item is ready for Enter, arrows move, Esc closes.
        menu.firstMenuItem?.grab_key_focus();
    }

    _close() {
        if (!this._menu)
            return;
        const menu = this._menu;
        this._menu = null;
        this._manager?.removeMenu(menu);
        this._manager = null;
        menu.destroy();
    }

    _run(command) {
        // Let the menu's input grab end first, so the window being read is active again.
        if (this._timeout)
            GLib.source_remove(this._timeout);
        this._timeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 120, () => {
            this._timeout = 0;
            try {
                // ~/.local/bin (scripts/install.sh) is often not on the shell's PATH.
                const local = GLib.build_filenamev([GLib.get_home_dir(), '.local', 'bin', 'speak-all']);
                const bin = GLib.find_program_in_path('speak-all') ?? local;
                Gio.Subprocess.new([bin, command], Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE);
            } catch (e) {
                Main.notify('Speak All', `Could not run speak-all: ${e.message}`);
            }
            return GLib.SOURCE_REMOVE;
        });
    }
}
