#!/usr/bin/env python3
"""
vim_mouse - control the mouse from the keyboard (Linux X11 and Windows).

Idle      every key reaches your apps as usual.
          tap Left Shift  -> grid mode
          tap Left Ctrl   -> free mode

Grid      two letters pick a cell (row, column); the pointer jumps there.
          1-9 refine inside the cell (3x3 subgrid).
          Space click (press again quickly for double / triple click)
          Shift+Space right click
          Alt+Space start a drag: pick the drop point, Space drops it
          (tap Ctrl mid-drag to carry it into free mode and scroll)
          Backspace undo last key, tap Alt keep pointer here and close,
          tap Shift next monitor, tap Ctrl switch to free mode,
          Esc close and put the pointer back.

Free      hold h j k l to move (eased, continuous)
          hold s / d / f to go faster (they stack), hold a to go slower
          Space / r / e = left / right / middle button (hold to drag)
          m , . /  scroll up, down, left, right
          Esc or tap Ctrl -> idle, tap Shift -> grid

Every key above can be changed in the config file: ~/.config/vim_mouse/config.yaml
on Linux, %APPDATA%\vim_mouse\config.yaml on Windows
(`python vim_mouse.py --print-default-config` prints a starting file).
Quit from the tray icon or with Ctrl+C in the terminal.
"""
import copy
import os
import signal
import sys
import time
from pathlib import Path

import yaml
from pynput import keyboard
from pynput import mouse as pmouse
from PyQt5.QtCore import QObject, QRect, QRectF, Qt, QTimer, pyqtSignal
from PyQt5.QtGui import QColor, QCursor, QFont, QIcon, QPainter, QPen, QPixmap
from PyQt5.QtWidgets import QAction, QApplication, QLabel, QMenu, QSystemTrayIcon, QWidget

def default_config_path(platform=sys.platform):
    if platform == "win32":
        base = Path(os.environ.get("APPDATA", Path.home() / "AppData" / "Roaming"))
    else:
        base = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    return base / "vim_mouse" / "config.yaml"


CONFIG_PATH = Path(os.environ.get("VIM_MOUSE_CONFIG", default_config_path()))

DEFAULT_CONFIG = {
    "tap_threshold_ms": 250,      # press + release of a lone modifier within this = a tap
    "multi_click_ms": 350,        # grid: time to press Space again for double / triple click
    "hotkeys": {
        "grid": "shift",          # tapped alone (left Shift)
        "free": "ctrl",           # tapped alone (left Ctrl)
    },
    "grid": {
        "rows": 26,
        "cols": 26,
        "keys": "abcdefghijklmnopqrstuvwxyz",   # first key = row, second key = column
        "subgrid_keys": "123456789",            # 3x3, left to right, top to bottom
        "subgrid_size": 96,                     # px
        "click": "space",
        "right_click_modifier": "shift",        # hold while pressing click
        "drag_modifier": "alt",                 # hold while pressing click
        "drag_glide_ms": 120,                   # drags move in steps, not jumps, so apps see them
        "drop_wait_ms": 150,                    # hover over the drop point before releasing
        "move_only": "alt",                     # tap: keep pointer, close grid
        "next_monitor": "shift",                # tap
        "undo": "backspace",
        "cancel": "esc",
    },
    "free": {
        "left": "h", "down": "j", "up": "k", "right": "l",
        "boost": ["s", "d", "f"],
        "slow": "a",
        "click_left": "space", "click_right": "r", "click_middle": "e",
        "scroll_up": "m", "scroll_down": ",", "scroll_left": ".", "scroll_right": "/",
        "exit": "esc",
        "base_speed": 900,        # px per second
        "boost_factor": 1.5,      # each boost key held adds this x base speed
        "slow_factor": 0.25,
        "easing": 0.2,            # 0.1 loose ... 1.0 instant
        "scroll_speed": 12,       # notches per second
        "auto_off_s": 0,          # leave free mode after this idle time; 0 = never
        "tick_ms": 8,
    },
}

# Left-hand modifiers are reported under different names on different backends.
_ALIASES = {"shift_l": "shift", "ctrl_l": "ctrl", "alt_l": "alt", "cmd_l": "cmd"}
MODIFIER_GROUPS = {
    "shift": {"shift", "shift_r"},
    "ctrl": {"ctrl", "ctrl_r"},
    "alt": {"alt", "alt_r", "alt_gr"},
    "cmd": {"cmd", "cmd_r"},
}


# ----------------------------------------------------------------------------
# config and key names
# ----------------------------------------------------------------------------
def _deep_merge(base, override):
    out = copy.deepcopy(base)
    for k, v in (override or {}).items():
        if isinstance(v, dict) and isinstance(out.get(k), dict):
            out[k] = _deep_merge(out[k], v)
        else:
            out[k] = v
    return out


def load_config(path=CONFIG_PATH):
    cfg = DEFAULT_CONFIG
    if Path(path).is_file():
        try:
            cfg = _deep_merge(DEFAULT_CONFIG, yaml.safe_load(Path(path).read_text()) or {})
        except (yaml.YAMLError, OSError, AttributeError) as e:
            print(f"vim_mouse: ignoring bad config {path}: {e}", file=sys.stderr)
            cfg = DEFAULT_CONFIG
    g = cfg["grid"]
    if len(g["keys"]) < max(g["rows"], g["cols"]) or len(set(g["keys"])) != len(g["keys"]):
        print("vim_mouse: grid.keys must be unique and cover rows and cols; using defaults",
              file=sys.stderr)
        cfg = _deep_merge(cfg, {"grid": {k: DEFAULT_CONFIG["grid"][k] for k in ("rows", "cols", "keys")}})
    if len(cfg["grid"]["subgrid_keys"]) != 9:
        print("vim_mouse: grid.subgrid_keys needs 9 keys; using defaults", file=sys.stderr)
        cfg = _deep_merge(cfg, {"grid": {"subgrid_keys": DEFAULT_CONFIG["grid"]["subgrid_keys"]}})
    return cfg


def norm(name):
    """Config key name -> the id that key_id() produces."""
    name = str(name)
    if len(name) == 1:
        return name.lower()
    name = _ALIASES.get(name.lower(), name.lower())
    try:
        name = keyboard.Key[name].name
    except KeyError:
        pass
    return _ALIASES.get(name, name)


def key_id(key):
    """pynput key -> stable string id ('a', ',', 'space', 'shift', ...), or None."""
    if isinstance(key, keyboard.Key):
        return _ALIASES.get(key.name, key.name)
    ch = getattr(key, "char", None)
    return ch.lower() if ch else None


def phys_id(key):
    """The physical key behind a pynput key, or None. Shift changes what a key is
    called between its press and its release ('_' down, '-' up when Shift comes up
    first), so releases are matched to presses by this instead of by name."""
    code = getattr(key, "_vm_code", None)           # X11: hardware keycode, see KeycodeListener
    if code is not None:
        return ("x11", code)
    if sys.platform == "win32" and getattr(key, "vk", None) is not None:
        return ("vk", key.vk)                       # Windows virtual-key codes ignore Shift
    return None


def make_listener_class():
    """pynput's X11 listener drops the hardware keycode; keep it on each key."""
    base = keyboard.Listener
    if not hasattr(base, "_event_to_key"):
        return base

    class KeycodeListener(base):
        def _event_to_key(self, display, event):
            key = super()._event_to_key(display, event)
            if isinstance(key, keyboard.KeyCode):   # Key enum members are shared singletons
                key._vm_code = getattr(event, "detail", None)
            return key

    return KeycodeListener


# ----------------------------------------------------------------------------
# mouse output
# ----------------------------------------------------------------------------
class Mouse:
    """Pointer moves go through Qt so they share Qt's (logical) coordinates;
    buttons and wheel go through pynput (XTest on X11)."""

    BUTTONS = {"left": pmouse.Button.left, "right": pmouse.Button.right,
               "middle": pmouse.Button.middle}

    def __init__(self):
        self._ctl = pmouse.Controller()

    def position(self):
        p = QCursor.pos()
        return p.x(), p.y()

    def move_to(self, x, y):
        QCursor.setPos(int(x), int(y))

    def move_by(self, dx, dy):
        x, y = self.position()
        self.move_to(x + dx, y + dy)

    def click(self, button="left"):
        self._ctl.click(self.BUTTONS[button])

    def down(self, button="left"):
        self._ctl.press(self.BUTTONS[button])

    def up(self, button="left"):
        self._ctl.release(self.BUTTONS[button])

    def scroll(self, notches):
        """Positive = up."""
        self._ctl.scroll(0, notches)

    def hscroll(self, notches):
        """Positive = right."""
        self._ctl.scroll(notches, 0)


# ----------------------------------------------------------------------------
# overlay and notifications (GUI thread only)
# ----------------------------------------------------------------------------
_OVERLAY_FLAGS = (Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool
                  | Qt.X11BypassWindowManagerHint | Qt.WindowTransparentForInput)


class GridOverlay(QWidget):
    """Full-screen grid drawn with QPainter on one monitor. Input passes through it."""

    def __init__(self, cfg):
        super().__init__(None, _OVERLAY_FLAGS)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_ShowWithoutActivating)
        g = cfg["grid"]
        self.rows, self.cols = g["rows"], g["cols"]
        self.keys = g["keys"].lower()
        self.sub_size = g["subgrid_size"]
        self.reset()

    # -- selection state -------------------------------------------------
    def reset(self):
        self.prefix = ""     # first key typed
        self.cell = None     # (row, col)
        self.sub = None      # 0..8
        self.update()

    def show_on(self, screen):
        self.setGeometry(screen.geometry())
        self.reset()
        self.show()
        self.raise_()

    def type_key(self, k):
        """Feed one grid key. Returns the new pointer position, or None."""
        idx = self.keys.find(k)
        if idx < 0:
            return None
        if self.cell is not None:          # start a new selection
            self.cell, self.sub, self.prefix = None, None, ""
        if not self.prefix:
            if idx < self.rows:
                self.prefix = k
            self.update()
            return None
        if idx >= self.cols:
            return None
        self.cell = (self.keys.index(self.prefix), idx)
        self.prefix = ""
        self.update()
        return self.cell_center(*self.cell)

    def select_sub(self, i):
        if self.cell is None:
            return None
        self.sub = i
        self.update()
        return self.sub_center(i)

    def undo(self):
        """Step back one key. Returns where the pointer should go, or None."""
        pos = None
        if self.sub is not None:
            self.sub = None
            pos = self.cell_center(*self.cell)
        elif self.cell is not None:
            self.prefix = self.keys[self.cell[0]]
            self.cell = None
        else:
            self.prefix = ""
        self.update()
        return pos

    # -- geometry (global coordinates) ------------------------------------
    def _cell_size(self):
        g = self.geometry()
        return g.width() / self.cols, g.height() / self.rows

    def cell_center(self, r, c):
        g = self.geometry()
        cw, ch = self._cell_size()
        return int(g.x() + (c + 0.5) * cw), int(g.y() + (r + 0.5) * ch)

    def sub_rect(self):
        g = self.geometry()
        cx, cy = self.cell_center(*self.cell)
        s = self.sub_size
        x = min(max(cx - s // 2, g.left()), g.left() + g.width() - s)
        y = min(max(cy - s // 2, g.top()), g.top() + g.height() - s)
        return QRect(x, y, s, s)

    def sub_center(self, i):
        r = self.sub_rect()
        step = r.width() / 3
        return int(r.x() + (i % 3 + 0.5) * step), int(r.y() + (i // 3 + 0.5) * step)

    # -- drawing ------------------------------------------------------------
    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.TextAntialiasing)
        w, h = self.width(), self.height()
        cw, ch = w / self.cols, h / self.rows
        p.fillRect(self.rect(), QColor(0, 0, 0, 70))

        p.setPen(QPen(QColor(90, 90, 90, 160), 1))
        for c in range(1, self.cols):
            p.drawLine(round(c * cw), 0, round(c * cw), h)
        for r in range(1, self.rows):
            p.drawLine(0, round(r * ch), w, round(r * ch))

        font = QFont()
        font.setBold(True)
        font.setPixelSize(max(9, int(min(cw / 2.6, ch * 0.5))))
        p.setFont(font)
        row_sel = self.keys.index(self.prefix) if self.prefix else None
        bright, dim, hot = QColor(235, 235, 235, 230), QColor(130, 130, 130, 110), QColor(255, 220, 0)
        for r in range(self.rows):
            for c in range(self.cols):
                if self.cell == (r, c):
                    continue
                if row_sel is None:
                    p.setPen(bright)
                else:
                    p.setPen(hot if r == row_sel else dim)
                p.drawText(QRectF(c * cw, r * ch, cw, ch), Qt.AlignCenter,
                           (self.keys[r] + self.keys[c]).upper())

        if self.cell is not None:
            r, c = self.cell
            p.fillRect(QRectF(c * cw, r * ch, cw, ch), QColor(255, 220, 0, 60))
            sr = self.sub_rect().translated(-self.geometry().topLeft())
            p.fillRect(sr, QColor(20, 20, 20, 240))
            step = sr.width() / 3
            font.setPixelSize(max(10, int(step * 0.45)))
            p.setFont(font)
            for i in range(9):
                cell = QRectF(sr.x() + (i % 3) * step, sr.y() + (i // 3) * step, step, step)
                if self.sub == i:
                    p.fillRect(cell, QColor(255, 220, 0, 90))
                p.setPen(QPen(QColor(90, 90, 90, 200), 1))
                p.drawRect(cell)
                p.setPen(QColor(255, 90, 90))
                p.drawText(cell, Qt.AlignCenter, str(i + 1))
        p.end()


class Notifier:
    """Short toasts and one persistent badge, centred at the top of a screen."""

    COLORS = {"info": "60, 60, 60", "grid": "255, 220, 0", "free": "0, 200, 120",
              "drag": "255, 140, 0", "warn": "220, 60, 60"}

    def __init__(self):
        self._toasts = []
        self._badge = None

    def _label(self, text, kind):
        lab = QLabel(text)
        lab.setWindowFlags(_OVERLAY_FLAGS)
        lab.setAttribute(Qt.WA_ShowWithoutActivating)
        fg = "255, 255, 255" if kind in ("info", "warn") else "0, 0, 0"
        lab.setStyleSheet(f"""QLabel {{ color: rgb({fg}); background-color: rgba({self.COLORS[kind]}, 215);
            border-radius: 6px; padding: 8px 14px; font: bold 16px; }}""")
        lab.adjustSize()
        return lab

    @staticmethod
    def _place(lab, y):
        screen = QApplication.screenAt(QCursor.pos()) or QApplication.primaryScreen()
        g = screen.geometry()
        lab.move(g.x() + (g.width() - lab.width()) // 2, g.y() + y)
        lab.show()

    def toast(self, text, kind="info", ms=1500):
        lab = self._label(text, kind)
        self._place(lab, 70 if self._badge else 20)
        self._toasts.append(lab)
        QTimer.singleShot(ms, lambda: self._drop(lab))

    def _drop(self, lab):
        if lab in self._toasts:
            self._toasts.remove(lab)
            lab.hide()
            lab.deleteLater()

    def badge(self, text=None, kind="free"):
        if self._badge is not None:
            self._badge.hide()
            self._badge.deleteLater()
            self._badge = None
        if text:
            self._badge = self._label(text, kind)
            self._place(self._badge, 20)


# ----------------------------------------------------------------------------
# keyboard capture
# ----------------------------------------------------------------------------
class Win32KeyboardGrab:
    """
    Windows: pynput's low-level keyboard hook delivers each key to our
    callbacks first and then, if the listener's `suppress` flag is set, stops
    it from reaching other apps. Flipping that flag per mode gives the same
    behaviour as the X11 grab: we always see keys, others only in idle.
    """

    def __init__(self):
        self.active = False
        self._listener = None

    def attach(self, listener):
        self._listener = listener
        listener._suppress = self.active   # pynput reads this on every event

    def set(self, on):
        self.active = on
        if self._listener is not None:
            self._listener._suppress = on
        return True

    def drain(self):
        pass

    def close(self):
        self.set(False)


class X11KeyboardGrab:
    """
    Takes the X11 keyboard on a connection of our own, so other apps stop
    seeing keys while grid or free mode is on. The pynput listener (XRecord)
    still sees every key. Doing this ourselves instead of pynput's
    suppress=True matters: pynput only releases its grab when the next key
    arrives, and that key is lost.
    """

    def __init__(self):
        from Xlib import X, display   # python-xlib comes with pynput on Linux
        self._X = X
        self._d = display.Display()
        self._root = self._d.screen().root
        self.active = False

    def set(self, on):
        """Grab or release. Returns False if the grab could not be taken."""
        X = self._X
        if on == self.active:
            return True
        if on:
            for _ in range(20):        # another client may hold it for a moment
                status = self._root.grab_keyboard(False, X.GrabModeAsync, X.GrabModeAsync,
                                                  X.CurrentTime)
                if status == X.GrabSuccess:
                    self.active = True
                    return True
                time.sleep(0.01)
            return False
        self._d.ungrab_keyboard(X.CurrentTime)
        self._d.flush()
        self.active = False
        self.drain()
        return True

    def drain(self):
        """Discard the grabbed key events queued on our connection."""
        while self._d.pending_events():
            self._d.next_event()

    def close(self):
        self.set(False)
        self._d.close()


# ----------------------------------------------------------------------------
# controller
# ----------------------------------------------------------------------------
class Controller(QObject):
    """
    Owns the pynput listener, the keyboard grab and all modes. The listener
    never suppresses and runs for the whole session; its thread only emits
    key_event, and the slot runs on the GUI thread. Keys stop reaching other
    apps only while `grab` is active (grid and free mode).
    """

    key_event = pyqtSignal(int, object, bool)   # generation, key, pressed

    def __init__(self, cfg, overlay, notifier, mouse, grab):
        super().__init__()
        self.cfg, self.overlay, self.notify, self.mouse = cfg, overlay, notifier, mouse
        self.grab = grab
        self.drain_timer = QTimer(self)
        self.drain_timer.setInterval(100)
        self.drain_timer.timeout.connect(self.grab.drain)
        g, f = cfg["grid"], cfg["free"]

        self.tap_ms = cfg["tap_threshold_ms"]
        self.hk_grid = norm(cfg["hotkeys"]["grid"])
        self.hk_free = norm(cfg["hotkeys"]["free"])
        self.g_click, self.g_undo, self.g_cancel = norm(g["click"]), norm(g["undo"]), norm(g["cancel"])
        self.g_right_mod, self.g_drag_mod = norm(g["right_click_modifier"]), norm(g["drag_modifier"])
        self.g_move_only, self.g_next_mon = norm(g["move_only"]), norm(g["next_monitor"])
        self.g_keys = set(g["keys"].lower())
        self.g_sub_keys = [norm(k) for k in g["subgrid_keys"]]
        self.tap_keys = {self.hk_grid, self.hk_free, self.g_move_only, self.g_next_mon}

        self.f = f
        self.f_dir = {norm(f["left"]): (-1, 0), norm(f["right"]): (1, 0),
                      norm(f["up"]): (0, -1), norm(f["down"]): (0, 1)}
        self.f_boost = {norm(k) for k in f["boost"]}
        self.f_slow = norm(f["slow"])
        self.f_buttons = {norm(f["click_left"]): "left", norm(f["click_right"]): "right",
                          norm(f["click_middle"]): "middle"}
        self.f_scroll = {norm(f["scroll_up"]): (0, 1), norm(f["scroll_down"]): (0, -1),
                         norm(f["scroll_left"]): (-1, 0), norm(f["scroll_right"]): (1, 0)}
        self.f_exit = norm(f["exit"])

        self.mode = "idle"            # idle | grid | free
        self.enabled = True
        self.held = set()
        self.held_phys = {}           # physical key -> id it was pressed as
        self.tap = None               # (key id, press time) of a candidate tap
        self.gen = 0
        self.listener = None

        # grid state
        self.saved_pos = None
        self.screen_idx = 0
        self.dragging = False
        self.post_click = False
        self.post_timer = QTimer(self)
        self.post_timer.setSingleShot(True)
        self.post_timer.timeout.connect(lambda: self._end_grid(restore=False))
        self.motion = []              # queued drag steps: ("move", x, y) | ("wait", ms) | ("call", fn)
        self.motion_timer = QTimer(self)
        self.motion_timer.setSingleShot(True)
        self.motion_timer.timeout.connect(self._run_motion)
        self.dropping = False

        # free state
        self.vel = [0.0, 0.0]
        self.move_acc = [0.0, 0.0]
        self.scroll_acc = [0.0, 0.0]
        self.buttons_down = set()
        self.last_activity = 0.0
        self.last_tick = 0.0
        self.tick = QTimer(self)
        self.tick.setInterval(f["tick_ms"])
        self.tick.timeout.connect(self._tick)

        self.key_event.connect(self._on_key)
        self._start_listener()

    # ---- listener and grab ------------------------------------------------------
    def _start_listener(self):
        self.gen += 1
        gen = self.gen

        def on_press(key):
            self.key_event.emit(gen, key, True)

        def on_release(key):
            self.key_event.emit(gen, key, False)

        self.listener = make_listener_class()(on_press=on_press, on_release=on_release)
        if hasattr(self.grab, "attach"):
            self.grab.attach(self.listener)
        self.listener.start()

    def _suppress(self, on):
        """Start or stop keeping keys from other apps. False = could not grab."""
        self.tap = None
        ok = self.grab.set(on)
        if on and ok:
            self.drain_timer.start()
        elif not on:
            self.drain_timer.stop()
        if not ok:
            self.notify.toast("Another app is holding the keyboard; try again", "warn", 2500)
        return ok

    def _held_mod(self, group):
        return bool(self.held & MODIFIER_GROUPS.get(group, {group}))

    # ---- event entry (GUI thread) -------------------------------------------
    def _on_key(self, gen, key, pressed):
        if gen != self.gen or not self.enabled:
            return
        kid, pid = key_id(key), phys_id(key)
        if not pressed and pid in self.held_phys:
            kid = self.held_phys.pop(pid)            # release under the name it was pressed as
        if kid is None:
            return
        now = time.monotonic()
        if pressed:
            repeat = kid in self.held
            if not repeat:
                self.tap = (kid, now) if kid in self.tap_keys and not self.held else None
                self.held.add(kid)
                if pid is not None:
                    self.held_phys[pid] = kid
            self._press(kid, repeat)
        else:
            if kid not in self.held:
                return
            self.held.discard(kid)
            is_tap = (self.tap is not None and self.tap[0] == kid
                      and (now - self.tap[1]) * 1000 <= self.tap_ms)
            if self.tap is not None and self.tap[0] == kid:
                self.tap = None
            self._release(kid)
            if is_tap:
                self._on_tap(kid)

    def _press(self, kid, repeat):
        if self.mode == "grid":
            self._grid_press(kid, repeat)
        elif self.mode == "free":
            self._free_press(kid, repeat)

    def _release(self, kid):
        if self.mode == "free":
            self._free_release(kid)

    def _on_tap(self, kid):
        if self.mode == "idle":
            if kid == self.hk_grid:
                self.enter_grid()
            elif kid == self.hk_free:
                self.enter_free()
        elif self.mode == "grid" and not self.post_click:
            if kid == self.g_next_mon:
                self.next_monitor()
            elif kid == self.g_move_only and not self.dragging:
                self._end_grid(restore=False)
            elif kid == self.hk_free and not self.dropping:
                if self.dragging:
                    self._drag_to_free()
                else:
                    self._end_grid(restore=False)
                    self.enter_free()
        elif self.mode == "free":
            if kid == self.hk_free:
                self.exit_free()
            elif kid == self.hk_grid:
                self.exit_free()
                self.enter_grid()

    # ---- grid mode -------------------------------------------------------------
    def _screens(self):
        return QApplication.screens()

    def enter_grid(self):
        if not self._suppress(True):
            return
        self.mode = "grid"
        self.saved_pos = self.mouse.position()
        screens = self._screens()
        here = QApplication.screenAt(QCursor.pos())
        self.screen_idx = screens.index(here) if here in screens else 0
        self.overlay.show_on(screens[self.screen_idx])

    def next_monitor(self):
        screens = self._screens()
        self.screen_idx = (self.screen_idx + 1) % len(screens)
        self.overlay.show_on(screens[self.screen_idx])

    def _grid_press(self, kid, repeat):
        if repeat or self.dropping:
            return
        if self.post_click:
            if kid == self.g_click:
                self._grid_click()
            else:
                self._end_grid(restore=False)
            return
        if kid == self.g_cancel:
            if self.dragging:
                self._drop()                     # Esc drops where the pointer is
            else:
                self._end_grid(restore=True)
        elif kid == self.g_undo:
            self._grid_move(self.overlay.undo())
        elif kid == self.g_click:
            self._grid_click()
        elif kid in self.g_sub_keys:
            self._grid_move(self.overlay.select_sub(self.g_sub_keys.index(kid)))
        elif kid in self.g_keys:
            self._grid_move(self.overlay.type_key(kid))

    def _grid_move(self, pos):
        if not pos:
            return
        if self.dragging:
            self._glide(*pos)
        else:
            self.mouse.move_to(*pos)

    def _grid_click(self):
        if self.dragging:
            self._drop()
            return
        if self._held_mod(self.g_drag_mod) and not self.post_click:
            x, y = self.mouse.position()
            self.mouse.down("left")
            self.dragging = True
            # apps only treat a press as a drag (Chrome: as a text selection) once the
            # pointer moves with the button down; a scroll before that drops it. Nudge
            # out and back so the drag is live at once, even with no move before scrolling.
            self.motion = [("move", x + d, y) for d in (4, 8, 12, 8, 4, 0)]
            self._run_motion()
            self.overlay.reset()
            self.notify.toast("DRAG - pick the drop point, Space drops, Esc drops here, tap Ctrl to scroll", "drag", 2500)
            return
        if self._held_mod(self.g_right_mod):
            # close first: a context menu (GTK) grabs the keyboard as it opens and
            # closes again at once if vim_mouse still holds it
            self._end_grid(restore=False)
            self.mouse.click("right")
            return
        button = "left"
        self.overlay.hide()
        self.mouse.click(button)
        # stay in grid mode briefly so a repeated Space becomes a double / triple click
        self.post_click = True
        self.post_timer.start(self.cfg["multi_click_ms"])

    # ---- drag motion ------------------------------------------------------------
    # Apps only recognise a drag from pointer *motion* while the button is held.
    # A single jump puts the pointer on the target in the very event that starts
    # the drag, so the target never sees the drag enter and ignores the drop
    # (file managers, toolbars, other windows). So drags glide in steps, and the
    # drop wiggles and hovers on the target before the button goes up.
    STEP_MS = 10

    def _glide(self, x, y):
        sx, sy = self.mouse.position()
        n = max(1, self.cfg["grid"]["drag_glide_ms"] // self.STEP_MS)
        self.motion = [("move", round(sx + (x - sx) * i / n), round(sy + (y - sy) * i / n))
                       for i in range(1, n + 1)]
        if not self.motion_timer.isActive():
            self._run_motion()

    def _motion_target(self):
        moves = [m for m in self.motion if m[0] == "move"]
        return moves[-1][1:] if moves else self.mouse.position()

    def _run_motion(self):
        while self.motion:
            step = self.motion.pop(0)
            if step[0] == "move":
                self.mouse.move_to(step[1], step[2])
                self.motion_timer.start(self.STEP_MS)
                return
            if step[0] == "wait":
                self.motion_timer.start(step[1])
                return
            step[1]()

    def _stop_motion(self, finish_moves=True):
        """Cancel queued steps; with finish_moves, put the pointer where the glide was going."""
        target = self._motion_target()
        self.motion_timer.stop()
        self.motion = []
        if finish_moves:
            self.mouse.move_to(*target)

    def _drop(self):
        self.dropping = True
        self.overlay.hide()
        x, y = self._motion_target()
        self.motion += [("move", x + 3, y), ("move", x - 3, y), ("move", x, y),
                        ("wait", self.cfg["grid"]["drop_wait_ms"]), ("call", self._finish_drop)]
        if not self.motion_timer.isActive():
            self._run_motion()

    def _finish_drop(self):
        self.mouse.up("left")
        self.dragging = self.dropping = False
        self._end_grid(restore=False)

    def _drag_to_free(self):
        """Carry a grid drag into free mode: the button stays down, hjkl move, m , . / scroll."""
        self._stop_motion()
        self.dragging = False
        self._end_grid(restore=False)
        self.enter_free()
        if self.mode == "free":
            self.buttons_down.add("left")
            self.notify.toast("DRAG continues - hjkl move, m , . / scroll, Space or Esc drops",
                              "drag", 2500)
        else:
            self.mouse.up("left")

    def _end_grid(self, restore):
        self.motion_timer.stop()
        self.motion = []
        self.post_timer.stop()
        self.post_click = False
        self.overlay.hide()
        if restore and self.saved_pos:
            self.mouse.move_to(*self.saved_pos)
        self.mode = "idle"
        self._suppress(False)

    # ---- free mode --------------------------------------------------------------
    def enter_free(self):
        if not self._suppress(True):
            return
        self.mode = "free"
        self.vel = [0.0, 0.0]
        self.move_acc = [0.0, 0.0]
        self.scroll_acc = [0.0, 0.0]
        self.last_activity = self.last_tick = time.monotonic()
        self.tick.start()
        self.notify.badge("FREE  hjkl move · s/d/f faster · a slower · "
                          "Space/r/e click · m , . / scroll · Esc exit", "free")

    def exit_free(self):
        self.tick.stop()
        for b in list(self.buttons_down):
            self.mouse.up(b)
        self.buttons_down.clear()
        self.notify.badge(None)
        self.mode = "idle"
        self._suppress(False)

    def _free_press(self, kid, repeat):
        self.last_activity = time.monotonic()
        if repeat:
            return
        if kid == self.f_exit:
            self.exit_free()
        elif kid in self.f_buttons:
            btn = self.f_buttons[kid]
            if btn not in self.buttons_down:     # X11 autorepeat sends release+press pairs
                self.mouse.down(btn)
                self.buttons_down.add(btn)
        elif kid in self.f_scroll:
            sx, sy = self.f_scroll[kid]          # first notch at once, then continuous
            if sy:
                self.scroll_acc[1] = 0.0
                self.mouse.scroll(sy)
            if sx:
                self.scroll_acc[0] = 0.0
                self.mouse.hscroll(sx)

    def _free_release(self, kid):
        if kid in self.f_buttons:
            # wait a moment: an autorepeat press for the same key cancels the release
            QTimer.singleShot(40, lambda: self._maybe_button_up(kid))

    def _maybe_button_up(self, kid):
        btn = self.f_buttons[kid]
        if self.mode == "free" and kid not in self.held and btn in self.buttons_down:
            self.mouse.up(btn)
            self.buttons_down.discard(btn)

    def _speed_factor(self):
        n = len(self.held & self.f_boost)
        factor = 1 + self.f["boost_factor"] * n
        if self.f_slow in self.held:
            factor *= self.f["slow_factor"]
        return factor

    def _tick(self):
        now = time.monotonic()
        dt, self.last_tick = now - self.last_tick, now
        if self.f["auto_off_s"] and now - self.last_activity > self.f["auto_off_s"]:
            self.exit_free()
            return
        self.step(min(dt, 0.05))

    def step(self, dt):
        """Advance free-mode motion and scrolling by dt seconds."""
        factor = self._speed_factor()
        dx = sum(self.f_dir[k][0] for k in self.held if k in self.f_dir)
        dy = sum(self.f_dir[k][1] for k in self.held if k in self.f_dir)
        norm_len = (dx * dx + dy * dy) ** 0.5 or 1.0
        target = [dx / norm_len * self.f["base_speed"] * factor,
                  dy / norm_len * self.f["base_speed"] * factor]
        ease = self.f["easing"]
        for i in (0, 1):
            self.vel[i] += (target[i] - self.vel[i]) * ease
            if target[i] == 0 and abs(self.vel[i]) < 1:
                self.vel[i] = 0.0
            self.move_acc[i] += self.vel[i] * dt
        ix, iy = int(self.move_acc[0]), int(self.move_acc[1])
        if ix or iy:
            self.move_acc[0] -= ix
            self.move_acc[1] -= iy
            self.mouse.move_by(ix, iy)

        sx = sum(self.f_scroll[k][0] for k in self.held if k in self.f_scroll)
        sy = sum(self.f_scroll[k][1] for k in self.held if k in self.f_scroll)
        rate = self.f["scroll_speed"] * factor * dt
        self.scroll_acc[0] += sx * rate
        self.scroll_acc[1] += sy * rate
        nx, ny = int(self.scroll_acc[0]), int(self.scroll_acc[1])
        if ny:
            self.scroll_acc[1] -= ny
            self.mouse.scroll(ny)
        if nx:
            self.scroll_acc[0] -= nx
            self.mouse.hscroll(nx)

    # ---- app control ----------------------------------------------------------
    def leave_mode(self):
        if self.mode == "free":
            self.exit_free()
        elif self.mode == "grid":
            if self.dragging:
                self._stop_motion(finish_moves=False)
                self.mouse.up("left")
                self.dragging = self.dropping = False
            self._end_grid(restore=False)

    def set_enabled(self, enabled):
        if not enabled:
            self.leave_mode()
        self.enabled = enabled

    def shutdown(self):
        self.leave_mode()
        self.tick.stop()
        if self.listener is not None:
            self.listener.stop()
        self.grab.set(False)


# ----------------------------------------------------------------------------
# app
# ----------------------------------------------------------------------------
def _tray_icon():
    pm = QPixmap(64, 64)
    pm.fill(Qt.transparent)
    p = QPainter(pm)
    p.setRenderHint(QPainter.Antialiasing)
    p.setBrush(QColor(255, 220, 0))
    p.setPen(Qt.NoPen)
    p.drawRoundedRect(4, 4, 56, 56, 10, 10)
    p.setPen(QPen(QColor(40, 40, 40), 4))
    for v in (23, 41):
        p.drawLine(v, 10, v, 54)
        p.drawLine(10, v, 54, v)
    p.end()
    return QIcon(pm)


def make_tray(app, ctl):
    if not QSystemTrayIcon.isSystemTrayAvailable():
        return None
    tray = QSystemTrayIcon(_tray_icon(), app)
    menu = QMenu()
    toggle = QAction("Enabled", menu, checkable=True, checked=True)
    toggle.toggled.connect(ctl.set_enabled)
    quit_action = QAction("Quit", menu)
    quit_action.triggered.connect(app.quit)
    menu.addAction(toggle)
    menu.addAction(quit_action)
    tray.setContextMenu(menu)
    tray.setToolTip("vim_mouse")
    tray.show()
    tray._menu = menu   # keep a reference
    return tray


def make_grab(platform=sys.platform):
    """The way to keep keys from other apps on this platform."""
    return Win32KeyboardGrab() if platform == "win32" else X11KeyboardGrab()


def main(argv=None):
    argv = sys.argv if argv is None else argv
    if "--print-default-config" in argv:
        print(yaml.safe_dump(DEFAULT_CONFIG, sort_keys=False, allow_unicode=True), end="")
        return 0
    if sys.platform == "darwin":
        print("vim_mouse: macOS is not supported.", file=sys.stderr)
        return 1
    if sys.platform.startswith("linux") and os.environ.get("XDG_SESSION_TYPE") == "wayland":
        print("vim_mouse: Wayland is not supported; log in to an X11 session.", file=sys.stderr)

    cfg = load_config()
    app = QApplication(argv)
    app.setQuitOnLastWindowClosed(False)
    grab = make_grab()
    ctl = Controller(cfg, GridOverlay(cfg), Notifier(), Mouse(), grab)
    app.aboutToQuit.connect(ctl.shutdown)
    tray = make_tray(app, ctl)  # noqa: F841 (kept alive by this frame)

    signal.signal(signal.SIGINT, lambda *_: app.quit())
    wake = QTimer()             # lets Python see Ctrl+C while Qt's loop runs
    wake.start(250)
    wake.timeout.connect(lambda: None)

    ctl.notify.toast("vim_mouse ready · tap Left Shift: grid · tap Left Ctrl: free mode", "info", 2500)
    return app.exec_()


if __name__ == "__main__":
    sys.exit(main())
