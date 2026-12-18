#!/usr/bin/env python3
"""
vim_mouse - control the mouse from the keyboard (Linux X11 and Windows).

Idle      every key reaches your apps as usual.
          tap Left Shift  -> grid mode
          tap Left Ctrl   -> free mode
          tap Right Shift -> grid on / off (from any mode)

Grid      two letters pick a cell (row, column); the pointer jumps there.
          1-9 refine inside the cell (3x3 subgrid); more digits zoom into
          the picked box with a finer 3x3, down to a few pixels.
          Space click (press again quickly for double / triple click)
          Shift+Space right click
          Alt+Space start a drag: pick the drop point, Space drops it
          (tap Ctrl mid-drag to carry it into free mode and scroll)
          Backspace undo last key (one zoom level), tap Alt keep pointer here and close,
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
__version__ = "1.1.0"

import copy
import os
import signal
import sys
import time
from pathlib import Path

import yaml
from pynput import keyboard
from pynput import mouse as pmouse
from PyQt5.QtCore import (QEasingCurve, QObject, QPointF, QRect, QRectF, Qt, QTimer,
                          QVariantAnimation, pyqtSignal)
from PyQt5.QtGui import (QColor, QCursor, QFont, QFontMetricsF, QIcon, QPainter, QPainterPath,
                         QPen, QPixmap)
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
        "grid_toggle": "shift_r", # tapped alone (right Shift): grid on / off from any mode
        "free": "ctrl",           # tapped alone (left Ctrl)
        "help": "?",              # in grid or free mode: show / hide the key sheet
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
    "theme": {
        "style": "dark",          # dark | light
        "accent": "#ffd400",      # grid highlight and crosshair
        "free": "#00c878",        # free mode
        "drag": "#ff8c00",        # drags
        "warn": "#e04848",        # warnings
        "dim": 0.3,               # how much the grid darkens (or, light: whitens) the screen, 0..1
        "label_size": 1.0,        # grid label scale
        "animate_ms": 80,         # pointer glide to grid targets; 0 = jump
        "hud": True,              # ring and status chip at the pointer in free mode
        "ripples": True,          # ripple where a click lands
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
    cfg = copy.deepcopy(DEFAULT_CONFIG)     # callers may change it; the defaults must not
    if Path(path).is_file():
        try:
            cfg = _deep_merge(DEFAULT_CONFIG, yaml.safe_load(Path(path).read_text()) or {})
        except (yaml.YAMLError, OSError, AttributeError) as e:
            print(f"vim_mouse: ignoring bad config {path}: {e}", file=sys.stderr)
            cfg = copy.deepcopy(DEFAULT_CONFIG)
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
class Theme:
    """Colours and sizes for everything vim_mouse draws, from the config's theme section."""

    def __init__(self, cfg=None):
        t = (cfg or DEFAULT_CONFIG).get("theme") or {}
        d = DEFAULT_CONFIG["theme"]
        self.dark = str(t.get("style", "dark")).lower() != "light"

        def color(key):
            c = QColor(str(t.get(key, d[key])))
            return c if c.isValid() else QColor(d[key])

        self.accent, self.free, self.drag, self.warn = (color(k) for k in ("accent", "free", "drag", "warn"))
        try:
            dim = min(max(float(t.get("dim", d["dim"])), 0.0), 1.0)
            self.label_scale = min(max(float(t.get("label_size", d["label_size"])), 0.5), 2.0)
        except (TypeError, ValueError):
            dim, self.label_scale = d["dim"], d["label_size"]
        self.tint = QColor(0, 0, 0, int(255 * dim)) if self.dark else QColor(255, 255, 255, int(255 * dim))
        self.ink = QColor(242, 242, 242) if self.dark else QColor(28, 28, 32)
        self.panel = QColor(22, 22, 26, 232) if self.dark else QColor(250, 250, 252, 240)
        self.line = QColor(255, 255, 255, 26) if self.dark else QColor(0, 0, 0, 30)

    @staticmethod
    def alpha(c, a):
        c = QColor(c)
        c.setAlpha(int(a))
        return c

    def kind(self, kind):
        return {"grid": self.accent, "free": self.free, "drag": self.drag,
                "warn": self.warn}.get(kind, self.ink)

    @staticmethod
    def css(c, a=None):
        return f"rgba({c.red()}, {c.green()}, {c.blue()}, {c.alpha() if a is None else a})"


_OVERLAY_FLAGS = (Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool
                  | Qt.X11BypassWindowManagerHint | Qt.WindowTransparentForInput)


class GridOverlay(QWidget):
    """Full-screen grid drawn with QPainter on one monitor. Input passes through it."""

    def __init__(self, cfg):
        super().__init__(None, _OVERLAY_FLAGS)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_ShowWithoutActivating)
        self.theme = Theme(cfg)
        self.drag_from = None   # global point a grid drag started at, drawn as a line
        g = cfg["grid"]
        self.rows, self.cols = g["rows"], g["cols"]
        self.keys = g["keys"].lower()
        self.sub_size = g["subgrid_size"]
        self.sub_keys = [str(k).upper() for k in g["subgrid_keys"]]
        self.reset()

    # -- selection state -------------------------------------------------
    def reset(self):
        self.prefix = ""     # first key typed
        self.cell = None     # (row, col)
        self.subs = []       # digits picked so far, 0..8 each; each one zooms into its box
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
            self.cell, self.subs, self.prefix = None, [], ""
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

    @property
    def sub(self):
        """The last digit picked (0..8), or None."""
        return self.subs[-1] if self.subs else None

    # stop zooming once the next level's boxes would be closer than this
    MIN_SUB_STEP = 3

    def max_sub_depth(self):
        depth, size = 1, self.sub_size / 3
        while size / 3 >= self.MIN_SUB_STEP:
            depth, size = depth + 1, size / 3
        return depth

    def select_sub(self, i):
        """Pick box i of the current 3x3; the next digit refines inside that box.
        At the deepest level a digit replaces the last pick instead."""
        if self.cell is None:
            return None
        if len(self.subs) < self.max_sub_depth():
            self.subs.append(i)
        else:
            self.subs[-1] = i
        self.update()
        return self.target()

    def undo(self):
        """Step back one key. Returns where the pointer should go, or None."""
        pos = None
        if self.subs:
            self.subs.pop()
            pos = self.target()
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

    @staticmethod
    def _box(rect, i):
        step = rect.width() / 3
        return QRectF(rect.x() + (i % 3) * step, rect.y() + (i // 3) * step, step, step)

    def sub_region(self, depth):
        """The square split by the depth-th 3x3 (0 = the panel), global coordinates."""
        r = QRectF(self.sub_rect())
        for i in self.subs[:depth]:
            r = self._box(r, i)
        return r

    def sub_center(self, i):
        """Landing point of digit i on the first-level panel."""
        c = self._box(QRectF(self.sub_rect()), i).center()
        return int(c.x()), int(c.y())

    # -- drawing ------------------------------------------------------------
    def target(self):
        """Where the pointer goes for the current selection (global), or None."""
        if self.cell is None:
            return None
        if not self.subs:
            return self.cell_center(*self.cell)
        c = self.sub_region(len(self.subs)).center()
        return int(c.x()), int(c.y())

    def paintEvent(self, _event):
        t = self.theme
        p = QPainter(self)
        p.setRenderHints(QPainter.Antialiasing | QPainter.TextAntialiasing)
        w, h = self.width(), self.height()
        cw, ch = w / self.cols, h / self.rows
        origin = self.geometry().topLeft()
        p.fillRect(self.rect(), t.tint)

        p.setPen(QPen(t.line, 1))
        for c in range(1, self.cols):
            p.drawLine(round(c * cw), 0, round(c * cw), h)
        for r in range(1, self.rows):
            p.drawLine(0, round(r * ch), w, round(r * ch))

        px = max(9.0, min(cw / 2.6, ch * 0.5) * t.label_scale)
        font = QFont()
        font.setBold(True)
        font.setPixelSize(int(px))
        big = QFont(font)
        big.setPixelSize(int(px * 1.45))
        fm, fm_big = QFontMetricsF(font), QFontMetricsF(big)
        row_sel = self.keys.index(self.prefix) if self.prefix else None

        if row_sel is not None:
            band = QPainterPath()
            band.addRoundedRect(QRectF(2, row_sel * ch + 1, w - 4, ch - 2), 6, 6)
            p.fillPath(band, t.alpha(t.accent, 46))

        faint, row_ink, col_ink = t.alpha(t.ink, 38), t.alpha(t.ink, 245), t.alpha(t.ink, 245)
        # keep labels out from under the 3x3 panel so the page behind it stays clear
        clear = QRectF(self.sub_rect().translated(-origin)).adjusted(-4, -4, 4, 4) if self.cell else None
        for r in range(self.rows):
            for c in range(self.cols):
                if self.cell == (r, c):
                    continue
                rect = QRectF(c * cw, r * ch, cw, ch)
                if clear is not None and clear.intersects(rect):
                    continue
                a, b = self.keys[r].upper(), self.keys[c].upper()
                if row_sel is None:                      # both letters bright
                    self._two_tone(p, font, fm, rect, a, b, row_ink, col_ink)
                elif r == row_sel:                       # only the second key matters now
                    p.setFont(big)
                    p.setPen(t.accent)
                    p.drawText(self._baseline(fm_big, rect, b), b)
                else:
                    self._two_tone(p, font, fm, rect, a, b, faint, faint)

        target = self.target()
        if self.cell is not None:
            r, c = self.cell
            cell = QPainterPath()                        # outline only: no tint over the target
            cell.addRoundedRect(QRectF(c * cw + 1, r * ch + 1, cw - 2, ch - 2), 5, 5)
            p.setPen(QPen(t.alpha(t.accent, 170), 1.5, Qt.DashLine))
            p.drawPath(cell)

            # see-through 3x3 panel: you must see what you are aiming at
            sr = QRectF(self.sub_rect().translated(-origin))
            mark = t.drag if self.drag_from is not None else t.accent
            panel = QPainterPath()
            panel.addRoundedRect(sr, 8, 8)
            p.fillPath(panel, t.alpha(t.tint, 40))
            step = sr.width() / 3
            p.setPen(QPen(QColor(0, 0, 0, 110), 3))       # dark under-stroke: lines show on any page
            p.drawPath(panel)
            p.setPen(QPen(t.alpha(mark, 230), 1.5))
            p.drawPath(panel)
            for k in (1, 2):
                for pen in (QPen(QColor(0, 0, 0, 90), 2.5), QPen(t.alpha(mark, 150), 1)):
                    p.setPen(pen)
                    p.drawLine(QPointF(sr.x() + k * step, sr.y() + 3), QPointF(sr.x() + k * step, sr.bottom() - 3))
                    p.drawLine(QPointF(sr.x() + 3, sr.y() + k * step), QPointF(sr.right() - 3, sr.y() + k * step))

            sub_font = QFont(font)
            sub_font.setPixelSize(max(9, int(step * 0.3)))
            sfm = QFontMetricsF(sub_font)
            first = self.subs[0] if self.subs else None
            for i in range(9):
                box = QRectF(sr.x() + (i % 3) * step, sr.y() + (i // 3) * step, step, step)
                centre = box.center()
                if first == i:                            # chosen box: outline (+ ring if final)
                    hl = QPainterPath()
                    hl.addRoundedRect(box.adjusted(2, 2, -2, -2), 5, 5)
                    p.setPen(QPen(mark, 2.5))
                    p.drawPath(hl)
                    if len(self.subs) == 1:
                        self._ring(p, centre, 7, mark)
                if first == i and self.max_sub_depth() > 1:
                    continue                              # the finer 3x3 is drawn in this box
                # landing dot: exactly where this digit puts the pointer
                p.setPen(QPen(QColor(0, 0, 0, 170), 1.5))
                p.setBrush(mark if first == i else t.alpha(t.ink, 230))
                p.drawEllipse(centre, 2.5, 2.5)
                p.setBrush(Qt.NoBrush)
                # small outlined digit in the top-left corner, clear of the dot
                label = self.sub_keys[i] if i < len(self.sub_keys) else str(i + 1)
                path = QPainterPath()
                path.addText(QPointF(box.x() + 4, box.y() + 4 + sfm.ascent()), sub_font, label)
                p.setPen(QPen(QColor(0, 0, 0, 200), 3, Qt.SolidLine, Qt.RoundCap, Qt.RoundJoin))
                p.drawPath(path)
                p.fillPath(path, mark if first == i else QColor(255, 255, 255))

            # deeper levels: each picked box is split again into a finer 3x3 (same digit layout)
            for depth in range(1, len(self.subs) + 1):
                if depth == len(self.subs) == self.max_sub_depth():
                    break                                 # deepest pick: nothing finer to show
                self._draw_zoom(p, self.sub_region(depth).translated(-origin.x(), -origin.y()),
                                self.subs[depth] if depth < len(self.subs) else None,
                                depth == len(self.subs) - 1, mark)

        if self.drag_from is not None:
            a = QPointF(self.drag_from[0] - origin.x(), self.drag_from[1] - origin.y())
            if target is not None:
                end = target
            else:
                cur = QCursor.pos()
                end = (cur.x(), cur.y())
            b = QPointF(end[0] - origin.x(), end[1] - origin.y())
            pen = QPen(t.drag, 2.5, Qt.DashLine)
            p.setPen(pen)
            p.drawLine(a, b)
            p.setBrush(t.drag)
            p.drawEllipse(a, 5, 5)
            p.setBrush(Qt.NoBrush)

        p.end()

    @staticmethod
    def _ring(p, centre, radius, mark):
        p.setBrush(Qt.NoBrush)
        p.setPen(QPen(QColor(0, 0, 0, 150), 4))
        p.drawEllipse(centre, radius, radius)
        p.setPen(QPen(mark, 2))
        p.drawEllipse(centre, radius, radius)

    def _draw_zoom(self, p, r, chosen, final, mark):
        """A finer 3x3 inside the picked box r: thin lines, a dot per landing point,
        and the chosen box outlined. Too small for digits; they keep the panel's layout."""
        step = r.width() / 3
        for k in (1, 2):
            for pen in (QPen(QColor(0, 0, 0, 90), 2), QPen(self.theme.alpha(mark, 170), 1)):
                p.setPen(pen)
                p.drawLine(QPointF(r.x() + k * step, r.y()), QPointF(r.x() + k * step, r.bottom()))
                p.drawLine(QPointF(r.x(), r.y() + k * step), QPointF(r.right(), r.y() + k * step))
        dot = max(1.2, min(2.5, step / 6))
        for i in range(9):
            box = self._box(r, i)
            if chosen == i:
                p.setBrush(Qt.NoBrush)
                p.setPen(QPen(mark, 1.5))
                p.drawRect(box)
                if final:                                  # around the box: its finer grid stays visible
                    self._ring(p, box.center(), max(5.0, step * 0.75 + 2), mark)
            if step < 6:
                continue                                   # too tight for dots; the lines show it
            p.setPen(QPen(QColor(0, 0, 0, 170), 1))
            p.setBrush(mark if chosen == i else self.theme.alpha(self.theme.ink, 230))
            p.drawEllipse(box.center(), dot, dot)
        p.setBrush(Qt.NoBrush)

    @staticmethod
    def _baseline(fm, rect, text):
        return QPointF(rect.center().x() - fm.horizontalAdvance(text) / 2,
                       rect.center().y() + (fm.ascent() - fm.descent()) / 2)

    def _two_tone(self, p, font, fm, rect, a, b, ink_a, ink_b):
        start = self._baseline(fm, rect, a + b)
        p.setFont(font)
        p.setPen(ink_a)
        p.drawText(start, a)
        p.setPen(ink_b)
        p.drawText(QPointF(start.x() + fm.horizontalAdvance(a), start.y()), b)


class PanelLabel(QLabel):
    """Rich-text label on a rounded panel it paints itself (style sheet backgrounds
    are not drawn on translucent top-level windows)."""

    def __init__(self, text, fill, border, ink, radius, pad=(16, 6)):
        super().__init__()
        self.setWindowFlags(_OVERLAY_FLAGS)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_ShowWithoutActivating)
        self.setTextFormat(Qt.RichText)
        self.fill, self.border, self.radius = fill, border, radius
        self.setContentsMargins(pad[0], pad[1], pad[0], pad[1])
        self.setStyleSheet(f"QLabel {{ color: {Theme.css(ink)}; background: transparent; }}")
        self.setText(text)
        self.adjustSize()

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        path = QPainterPath()
        path.addRoundedRect(QRectF(self.rect()).adjusted(1, 1, -1, -1), self.radius, self.radius)
        p.fillPath(path, self.fill)
        p.setPen(QPen(self.border, 2))
        p.drawPath(path)
        p.end()
        super().paintEvent(event)


class Notifier:
    """Short toasts and one persistent badge, centred at the top of a screen."""

    def __init__(self, theme=None):
        self.theme = theme or Theme()
        self._toasts = []
        self._badge = None

    def _label(self, text, kind):
        t = self.theme
        color = t.kind(kind)
        html = (f'<span style="font-size:14px; font-weight:bold">'
                f'<span style="color:{color.name()}">&#9679;</span>&nbsp;&nbsp;{text}</span>')
        return PanelLabel(html, t.panel, Theme.alpha(color, 200), t.ink, 15)

    @staticmethod
    def _place(lab, y):
        screen = QApplication.screenAt(QCursor.pos()) or QApplication.primaryScreen()
        g = screen.geometry()
        lab.move(g.x() + (g.width() - lab.width()) // 2, g.y() + y)
        lab.show()

    def toast(self, text, kind="info", ms=1500):
        lab = self._label(text, kind)
        self._place(lab, 62 if self._badge else 16)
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
            self._place(self._badge, 16)


class PointerHud(QWidget):
    """Free mode: a ring around the pointer and a chip with mode, speed and held buttons."""

    R, PAD = 15, 6          # ring radius, margin

    def __init__(self, theme):
        super().__init__(None, _OVERLAY_FLAGS)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_ShowWithoutActivating)
        self.theme = theme
        self.state = None
        self.flip = (False, False)          # chip left of / above the ring, near screen edges
        self.resize(200, 2 * (self.R + self.PAD) + 26)

    def set_state(self, state):
        """state = (label, kind, buttons) or None to hide."""
        if state == self.state:
            return
        self.state = state
        if state is None:
            self.hide()
            return
        self.follow()
        self.update()
        self.show()

    def ring_center(self):
        off = self.R + self.PAD
        return (self.width() - off if self.flip[0] else off,
                self.height() - off if self.flip[1] else off)

    def follow(self):
        if self.state is None:
            return
        c = QCursor.pos()
        screen = QApplication.screenAt(c) or QApplication.primaryScreen()
        g = screen.geometry()
        off = self.R + self.PAD
        flip = (c.x() - off + self.width() > g.right(), c.y() - off + self.height() > g.bottom())
        if flip != self.flip:
            self.flip = flip
            self.update()
        cx, cy = self.ring_center()
        if self.pos().x() != c.x() - cx or self.pos().y() != c.y() - cy:
            self.move(c.x() - cx, c.y() - cy)

    def paintEvent(self, _event):
        if self.state is None:
            return
        label, kind, buttons = self.state
        t = self.theme
        color = t.kind(kind)
        p = QPainter(self)
        p.setRenderHints(QPainter.Antialiasing | QPainter.TextAntialiasing)
        c = QPointF(*self.ring_center())
        p.setBrush(t.alpha(color, 40))
        p.setPen(QPen(QColor(0, 0, 0, 120), 4.5))
        p.drawEllipse(c, self.R, self.R)
        p.setPen(QPen(color, 2.5))
        p.drawEllipse(c, self.R, self.R)

        font = QFont()
        font.setBold(True)
        font.setPixelSize(12)
        fm = QFontMetricsF(font)
        p.setFont(font)
        chips = [(label, color, QColor(20, 20, 20))] + [(b, t.panel, t.ink) for b in buttons]
        total = sum(fm.horizontalAdvance(text) + 18 for text, _, _ in chips) - 4
        x = c.x() - self.R + 2 - total if self.flip[0] else c.x() + self.R - 2
        y = c.y() - self.R - 18 if self.flip[1] else c.y() + self.R - 2
        for text, bg, fg in chips:
            wdt = fm.horizontalAdvance(text) + 14
            box = QRectF(x, y, wdt, 20)
            path = QPainterPath()
            path.addRoundedRect(box, 10, 10)
            p.fillPath(path, bg)
            if bg == t.panel:
                p.setPen(QPen(color, 1.2))
                p.drawPath(path)
            p.setPen(fg)
            p.drawText(box, Qt.AlignCenter, text)
            x += wdt + 4
        p.end()


class Ripple(QWidget):
    """A ring that grows and fades where a click landed."""

    SIZE, MS = 70, 380

    def __init__(self, x, y, color):
        super().__init__(None, _OVERLAY_FLAGS)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_ShowWithoutActivating)
        self.color, self.t = color, 0.0
        self.setGeometry(int(x - self.SIZE / 2), int(y - self.SIZE / 2), self.SIZE, self.SIZE)
        self.anim = QVariantAnimation(self)
        self.anim.setStartValue(0.0)
        self.anim.setEndValue(1.0)
        self.anim.setDuration(self.MS)
        self.anim.setEasingCurve(QEasingCurve.OutCubic)
        self.anim.valueChanged.connect(self._step)
        self.anim.finished.connect(self.deleteLater)
        self.show()
        self.anim.start()

    def _step(self, v):
        self.t = v
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        r = 5 + (self.SIZE / 2 - 7) * self.t
        p.setPen(QPen(Theme.alpha(self.color, 230 * (1 - self.t)), 3))
        p.drawEllipse(QPointF(self.SIZE / 2, self.SIZE / 2), r, r)
        p.end()


def key_sheet_html(cfg, theme):
    """The ? help sheet, built from the config so remapped keys show up."""
    g, f, hk = cfg["grid"], cfg["free"], cfg["hotkeys"]
    names = {"space": "Space", "esc": "Esc", "backspace": "Backspace", "shift": "Shift",
             "shift_r": "Right Shift", "ctrl_r": "Right Ctrl", "alt_r": "Right Alt",
             "ctrl": "Ctrl", "alt": "Alt", "enter": "Enter", "tab": "Tab"}
    up = lambda k: names.get(str(k).lower(), str(k))
    acc, fr = theme.accent.name(), theme.free.name()

    def table(title, color, rows):
        body = "".join(f'<tr><td style="padding:3px 14px 3px 0"><b>{k}</b></td>'
                       f'<td style="padding:3px 0">{v}</td></tr>' for k, v in rows)
        return (f'<p style="color:{color}; font-size:15px; margin:10px 0 4px 0"><b>{title}</b></p>'
                f'<table cellspacing="0">{body}</table>')

    grid = table("GRID  &nbsp;(tap left " + up(hk["grid"]) + ")", acc, [
        ("two letters", "pick a cell: row, then column"),
        (" ".join(str(k) for k in g["subgrid_keys"][:3]) + " ...", "refine inside the cell (3x3); more digits zoom in"),
        (up(g["click"]), "left click &nbsp;(again quickly: double / triple)"),
        (up(g["right_click_modifier"]) + "+" + up(g["click"]), "right click"),
        (up(g["drag_modifier"]) + "+" + up(g["click"]), "start a drag; pick the drop point; " + up(g["click"]) + " drops"),
        ("tap " + up(hk["free"]) + " mid-drag", "carry the drag into free mode (scroll, fine-tune)"),
        (up(g["undo"]), "undo the last key"),
        ("tap " + up(g["move_only"]), "keep the pointer here, close"),
        ("tap " + up(g["next_monitor"]), "next monitor"),
        *([("tap " + up(hk["grid_toggle"]), "close the grid, keep the pointer here")]
          if hk.get("grid_toggle") else []),
        (up(g["cancel"]), "close, pointer back where it was"),
    ])
    free = table("FREE  &nbsp;(tap left " + up(hk["free"]) + ")", fr, [
        (" ".join(up(f[k]) for k in ("left", "down", "up", "right")), "move (hold)"),
        (" ".join(up(k) for k in f["boost"]) + " &nbsp;/&nbsp; " + up(f["slow"]), "faster (stack) / slower"),
        (" / ".join(up(f[k]) for k in ("click_left", "click_right", "click_middle")), "left / right / middle button (hold to drag)"),
        (" ".join(up(f[k]) for k in ("scroll_up", "scroll_down", "scroll_left", "scroll_right")), "scroll up, down, left, right"),
        (up(f["exit"]) + " or tap " + up(hk["free"]), "back to normal typing"),
    ])
    foot = (f'<p style="margin-top:12px; color:{Theme.css(theme.ink, 150)}">'
            f'{hk["help"]} or Esc closes this sheet</p>')
    return f'<div style="font-size:14px">{grid}{free}{foot}</div>'


class HelpSheet(PanelLabel):
    def __init__(self, cfg, theme):
        super().__init__(key_sheet_html(cfg, theme), Theme.alpha(theme.panel, 245),
                         Theme.alpha(theme.accent, 180), theme.ink, 16, pad=(26, 16))

    def show_centered(self):
        screen = QApplication.screenAt(QCursor.pos()) or QApplication.primaryScreen()
        g = screen.geometry()
        self.move(g.x() + (g.width() - self.width()) // 2, g.y() + (g.height() - self.height()) // 2)
        self.show()
        self.raise_()


class Effects:
    """Everything drawn beside the grid: pointer HUD, click ripples, help sheet."""

    def __init__(self, cfg, theme):
        t = cfg["theme"]
        self.cfg, self.theme = cfg, theme
        self.hud = PointerHud(theme) if t.get("hud", True) else None
        self.ripples = bool(t.get("ripples", True))
        self.help = None
        self._live = []

    def hud_state(self, state):
        if self.hud is not None:
            self.hud.set_state(state)

    def hud_follow(self):
        if self.hud is not None:
            self.hud.follow()

    def ripple(self, x, y, kind="grid"):
        if self.ripples:
            r = Ripple(x, y, self.theme.kind(kind))
            self._live = [w for w in self._live if not _deleted(w)] + [r]

    def help_visible(self):
        return self.help is not None and self.help.isVisible()

    def toggle_help(self):
        if self.help_visible():
            self.help.hide()
            return
        if self.help is None:
            self.help = HelpSheet(self.cfg, self.theme)
        self.help.show_centered()

    def hide_help(self):
        if self.help is not None:
            self.help.hide()


class NullEffects:
    """Effects that draw nothing (tests, or a headless run)."""

    def hud_state(self, state): pass
    def hud_follow(self): pass
    def ripple(self, x, y, kind="grid"): pass
    def help_visible(self): return False
    def toggle_help(self): pass
    def hide_help(self): pass


def _deleted(widget):
    try:
        widget.isVisible()
        return False
    except RuntimeError:
        return True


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

    def __init__(self, cfg, overlay, notifier, mouse, grab, fx=None):
        super().__init__()
        self.cfg, self.overlay, self.notify, self.mouse = cfg, overlay, notifier, mouse
        self.grab = grab
        self.fx = fx or NullEffects()
        self.drain_timer = QTimer(self)
        self.drain_timer.setInterval(100)
        self.drain_timer.timeout.connect(self.grab.drain)
        g, f = cfg["grid"], cfg["free"]

        self.tap_ms = cfg["tap_threshold_ms"]
        self.hk_grid = norm(cfg["hotkeys"]["grid"])
        self.hk_free = norm(cfg["hotkeys"]["free"])
        self.hk_toggle = norm(cfg["hotkeys"].get("grid_toggle") or "") or None
        self.hk_help = norm(cfg["hotkeys"].get("help", "?"))
        self.g_click, self.g_undo, self.g_cancel = norm(g["click"]), norm(g["undo"]), norm(g["cancel"])
        self.g_right_mod, self.g_drag_mod = norm(g["right_click_modifier"]), norm(g["drag_modifier"])
        self.g_move_only, self.g_next_mon = norm(g["move_only"]), norm(g["next_monitor"])
        self.g_keys = set(g["keys"].lower())
        self.g_sub_keys = [norm(k) for k in g["subgrid_keys"]]
        self.tap_keys = {self.hk_grid, self.hk_free, self.g_move_only, self.g_next_mon}
        if self.hk_toggle:
            self.tap_keys.add(self.hk_toggle)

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
        if self.hk_toggle and kid == self.hk_toggle:
            if self.mode == "idle":
                self.enter_grid()
            elif self.mode == "free":
                self.exit_free()
                self.enter_grid()
            elif self.mode == "grid" and not (self.dragging or self.dropping):
                self._end_grid(restore=False)
            return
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
        if kid == self.hk_help and not self.post_click:
            self.fx.toggle_help()
            return
        if kid == self.g_cancel and self.fx.help_visible():
            self.fx.hide_help()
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
            self._animate_to(*pos)

    def _animate_to(self, x, y):
        """Ease the pointer to a grid target so the eye can follow it (theme.animate_ms)."""
        try:
            n = int(self.cfg["theme"].get("animate_ms", 0)) // self.STEP_MS
        except (TypeError, ValueError, KeyError):
            n = 0
        sx, sy = self.mouse.position()
        if n <= 1 or (sx, sy) == (x, y):
            self.motion_timer.stop()
            self.motion = []
            self.mouse.move_to(x, y)
            return
        self.motion = [("move", round(sx + (x - sx) * e), round(sy + (y - sy) * e))
                       for e in (1 - (1 - i / n) ** 3 for i in range(1, n + 1))]
        if not self.motion_timer.isActive():
            self._run_motion()

    def _settle(self):
        """Finish a running glide at once, so a click lands on the target."""
        if self.motion:
            target = self._motion_target()
            self.motion_timer.stop()
            self.motion = []
            self.mouse.move_to(*target)

    def _grid_click(self):
        if self.dragging:
            self._drop()
            return
        self._settle()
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
            self.overlay.drag_from = (x, y)
            self.notify.toast("DRAG  ·  pick the drop point  ·  Space drops  ·  tap Ctrl to scroll", "drag", 2500)
            return
        if self._held_mod(self.g_right_mod):
            # close first: a context menu (GTK) grabs the keyboard as it opens and
            # closes again at once if vim_mouse still holds it
            self._end_grid(restore=False)
            self.mouse.click("right")
            self.fx.ripple(*self.mouse.position(), "drag")
            return
        button = "left"
        self.overlay.hide()
        self.mouse.click(button)
        self.fx.ripple(*self.mouse.position(), "grid")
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
        self.fx.ripple(*self.mouse.position(), "drag")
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
            self.notify.toast("DRAG continues  ·  hjkl move  ·  m , . / scroll  ·  Space drops",
                              "drag", 2500)
            self._hud()
        else:
            self.mouse.up("left")

    def _end_grid(self, restore):
        if not restore:
            self._settle()                       # e.g. tap Alt mid-glide: keep the target
        self.motion_timer.stop()
        self.motion = []
        self.overlay.drag_from = None
        self.fx.hide_help()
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
        self.notify.badge("FREE  ·  hjkl move  ·  Space click  ·  "
                          f"{self.cfg['hotkeys'].get('help', '?')} all keys  ·  Esc exit", "free")
        self._hud()

    def exit_free(self):
        self.tick.stop()
        for b in list(self.buttons_down):
            self.mouse.up(b)
        self.buttons_down.clear()
        self.notify.badge(None)
        self.mode = "idle"
        self._hud()
        self.fx.hide_help()
        self._suppress(False)

    def _free_press(self, kid, repeat):
        self.last_activity = time.monotonic()
        if repeat:
            return
        if kid == self.hk_help:
            self.fx.toggle_help()
        elif kid == self.f_exit and self.fx.help_visible():
            self.fx.hide_help()
        elif kid == self.f_exit:
            self.exit_free()
        elif kid in self.f_buttons:
            btn = self.f_buttons[kid]
            if btn not in self.buttons_down:     # X11 autorepeat sends release+press pairs
                self.mouse.down(btn)
                self.buttons_down.add(btn)
                self.fx.ripple(*self.mouse.position(), "free")
                self._hud()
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
            self._hud()

    def _hud(self):
        """Tell the pointer HUD the current free-mode state (None outside free mode)."""
        if self.mode != "free":
            self.fx.hud_state(None)
            return
        dragging = "left" in self.buttons_down
        label = "DRAG" if dragging else "FREE"
        boosts = len(self.held & self.f_boost)
        if self.f_slow in self.held:
            label += " · slow"
        elif boosts:
            label += " · fast" + "+" * (boosts - 1)
        buttons = tuple(b[0].upper() for b in ("left", "right", "middle") if b in self.buttons_down)
        self.fx.hud_state((label, "drag" if dragging else "free", buttons))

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
            self.fx.hud_follow()
        self._hud()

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
    help_action = QAction("Key help", menu)
    help_action.triggered.connect(ctl.fx.toggle_help)
    menu.addAction(toggle)
    menu.addAction(help_action)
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
    if "--version" in argv:
        print(f"vim_mouse {__version__}")
        return 0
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
    theme = Theme(cfg)
    ctl = Controller(cfg, GridOverlay(cfg), Notifier(theme), Mouse(), grab, Effects(cfg, theme))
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
